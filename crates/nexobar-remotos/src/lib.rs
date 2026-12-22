//! Módulo de remotos do serviço de telemetria do NexoBar (`docs/SERVICO-TELEMETRIA.md`, seção 9).
//!
//! Uma thread por máquina da chave `remotos` do `servico.json`. Cada uma abre o `ssh` do sistema
//! (o NexoBar não guarda credencial: vale o `~/.ssh/config` do usuário), lê o `atual.json` da
//! outra máquina a cada `maquina_s` e grava, em `remotos/`:
//!
//! | Arquivo | Conteúdo |
//! |---|---|
//! | `<nome>.json` | Última leitura, com `recebido` e `rotulo` acrescentados; `ia: false` tira o bloco `ia` |
//! | `<nome>.estado.json` | `conectando`, `conectado` ou `desconectado`, o `desde`, o último erro e o `recebido` |
//! | `<nome>/AAAA-MM-DD.jsonl` | Uma leitura a cada `historico_s` (a retenção é do armazém) |
//!
//! Máquina desligada fica `desconectado` e é tentada de novo a cada 60 s. As tentativas
//! (`remotos[].tentativas`) vão em ordem; a primeira que entrega uma linha encerra a rotação.
//! O estado `conectado` quer dizer "o `ssh` abriu e o remoto respondeu", mesmo com linha vazia
//! (remoto sem `atual.json`). Roteamento (salto, reserva, usuário) é da infraestrutura: vem pronto
//! nos argumentos de cada tentativa.
//!
//! O módulo não depende do motor: quem liga o serviço chama [`Remotos::aplicar`] na partida e a
//! cada recarga do `servico.json`, e esse chamado reinicia só o que mudou.

#![forbid(unsafe_code)]

mod comando;
mod laco;
mod sessao;
pub mod unico;

pub use comando::{comando_remoto, nome_valido};

use nexobar_armazem::pastas::criar_pasta;
use nexobar_contrato::servico::Remoto;
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

/// Espera entre rodadas de tentativas de uma máquina desligada.
pub const NOVA_TENTATIVA: Duration = Duration::from_secs(60);

/// Como o módulo chama o `ssh`.
#[derive(Debug, Clone)]
pub struct Opcoes {
    /// O programa `ssh`. Padrão: `ssh`, pelo `PATH`.
    pub ssh: PathBuf,
    /// Variáveis a mais no ambiente do `ssh`. Os testes usam; o serviço deixa vazio.
    pub ambiente: Vec<(OsString, OsString)>,
    /// Espera entre rodadas de tentativas. Padrão: [`NOVA_TENTATIVA`].
    pub nova_tentativa: Duration,
}

impl Default for Opcoes {
    fn default() -> Self {
        Self {
            ssh: PathBuf::from("ssh"),
            ambiente: Vec::new(),
            nova_tentativa: NOVA_TENTATIVA,
        }
    }
}

/// Uma entrada de `remotos` que o módulo não usou.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recusa {
    /// `nome` da entrada (pode ser vazio ou inválido).
    pub nome: String,
    /// Motivo curto.
    pub motivo: String,
}

/// O que identifica uma conexão: mudou, reconecta.
#[derive(Debug, Clone, PartialEq)]
struct Assinatura {
    nome: String,
    rotulo: Option<String>,
    sistema: String,
    sem_ia: bool,
    tentativas: Vec<Vec<String>>,
    maquina_s: u64,
}

#[derive(Debug)]
struct Ativo {
    assinatura: Assinatura,
    parar: Arc<AtomicBool>,
    historico_ms: Arc<AtomicU64>,
    thread: Option<JoinHandle<()>>,
}

impl Ativo {
    fn parar(&mut self) {
        self.parar.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// As máquinas remotas em andamento.
#[derive(Debug)]
pub struct Remotos {
    pasta: PathBuf,
    opcoes: Opcoes,
    ativos: BTreeMap<String, Ativo>,
}

fn ms(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// Chave de unicidade do nome: o sistema de arquivos pode ignorar maiúsculas.
fn chave(nome: &str) -> String {
    nome.to_ascii_lowercase()
}

fn validar(r: &Remoto, maquina_s: u64) -> Result<Assinatura, String> {
    if !nome_valido(&r.nome) {
        return Err("nome fora de ^[A-Za-z0-9][A-Za-z0-9._-]{0,62}$ ou reservado".to_string());
    }
    if comando_remoto(&r.sistema, maquina_s).is_none() {
        return Err("sistema desconhecido (linux, macos ou windows)".to_string());
    }
    let ok = !r.tentativas.is_empty()
        && r.tentativas
            .iter()
            .all(|t| !t.is_empty() && t.iter().all(|a| !a.is_empty() && !a.contains('\0')));
    if !ok {
        return Err("tentativas vazias ou com argumento vazio".to_string());
    }
    Ok(Assinatura {
        nome: r.nome.clone(),
        rotulo: r.rotulo.valor().cloned(),
        sistema: r.sistema.clone(),
        sem_ia: r.ia == Some(false),
        tentativas: r.tentativas.clone(),
        maquina_s,
    })
}

impl Remotos {
    /// Módulo que grava em `pasta` (a `remotos/` da pasta de telemetria). Ainda sem máquinas.
    pub fn novo(pasta: PathBuf, opcoes: Opcoes) -> Self {
        Self {
            pasta,
            opcoes,
            ativos: BTreeMap::new(),
        }
    }

    /// Faz a lista em vigor igual a `lista`: sobe as entradas novas, reinicia as que mudaram,
    /// para as que saíram (e apaga a leitura e o estado delas) e deixa as iguais como estão.
    /// `maquina_s` é a espera entre leituras no remoto; `historico`, o intervalo do histórico.
    /// Entrada inválida ou repetida vira [`Recusa`]; as outras seguem.
    pub fn aplicar(
        &mut self,
        lista: &[Remoto],
        maquina_s: i64,
        historico: Duration,
    ) -> Vec<Recusa> {
        let maquina_s = u64::try_from(maquina_s).unwrap_or(1).max(1);
        let mut recusas = Vec::new();
        let mut desejadas: BTreeMap<String, Assinatura> = BTreeMap::new();
        if criar_pasta(&self.pasta).is_err() {
            // Falha passageira da pasta: as conexões em andamento ficam como estão.
            return lista
                .iter()
                .map(|r| Recusa {
                    nome: r.nome.clone(),
                    motivo: "a pasta remotos/ não pôde ser criada".to_string(),
                })
                .collect();
        }
        for r in lista {
            let falha = match (validar(r, maquina_s), desejadas.entry(chave(&r.nome))) {
                (Err(m), _) => Some(m),
                // APFS e NTFS não distinguem maiúsculas: `Note` e `note` gravariam no mesmo
                // arquivo.
                (Ok(_), Entry::Occupied(_)) => Some("nome repetido".to_string()),
                (Ok(a), Entry::Vacant(v)) => {
                    v.insert(a);
                    None
                }
            };
            if let Some(motivo) = falha {
                recusas.push(Recusa {
                    nome: r.nome.clone(),
                    motivo,
                });
            }
        }
        let sairam: Vec<String> = self
            .ativos
            .keys()
            .filter(|n| !desejadas.contains_key(*n))
            .cloned()
            .collect();
        for nome in sairam {
            if let Some(mut a) = self.ativos.remove(&nome) {
                a.parar();
                laco::remover_arquivos(&self.pasta, &a.assinatura.nome);
            }
        }
        for (chave, assinatura) in desejadas {
            if let Some(a) = self.ativos.get_mut(&chave) {
                if a.assinatura == assinatura {
                    a.historico_ms.store(ms(historico), Ordering::Relaxed);
                    continue;
                }
                a.parar();
                let antigo = a.assinatura.nome.clone();
                self.ativos.remove(&chave);
                if antigo != assinatura.nome {
                    // Só a caixa mudou: num sistema que a distingue, os arquivos velhos sobrariam.
                    laco::remover_arquivos(&self.pasta, &antigo);
                }
            }
            let nome = assinatura.nome.clone();
            if let Err(motivo) = self.iniciar(assinatura, historico) {
                recusas.push(Recusa { nome, motivo });
            }
        }
        recusas
    }

    fn iniciar(&mut self, assinatura: Assinatura, historico: Duration) -> Result<(), String> {
        let Some(comando) = comando_remoto(&assinatura.sistema, assinatura.maquina_s) else {
            return Err("sistema desconhecido (linux, macos ou windows)".to_string());
        };
        let parar = Arc::new(AtomicBool::new(false));
        let historico_ms = Arc::new(AtomicU64::new(ms(historico)));
        let alvo = laco::Alvo {
            nome: assinatura.nome.clone(),
            rotulo: assinatura.rotulo.clone(),
            sem_ia: assinatura.sem_ia,
            comando,
            tentativas: assinatura.tentativas.clone(),
            ssh: self.opcoes.ssh.clone(),
            ambiente: self.opcoes.ambiente.clone(),
            pasta: self.pasta.clone(),
            historico_ms: Arc::clone(&historico_ms),
            nova_tentativa: self.opcoes.nova_tentativa,
            parar: Arc::clone(&parar),
        };
        let thread = std::thread::Builder::new()
            .name(format!("remoto-{}", assinatura.nome))
            .spawn(move || laco::executar(&alvo))
            .map_err(|_| "a thread não iniciou".to_string())?;
        self.ativos.insert(
            chave(&assinatura.nome),
            Ativo {
                assinatura,
                parar,
                historico_ms,
                thread: Some(thread),
            },
        );
        Ok(())
    }

    /// Nomes das máquinas em andamento, em ordem alfabética.
    pub fn nomes(&self) -> Vec<String> {
        let mut nomes: Vec<String> = self
            .ativos
            .values()
            .map(|a| a.assinatura.nome.clone())
            .collect();
        nomes.sort();
        nomes
    }

    /// Para todas as máquinas e mata os `ssh`. Os arquivos ficam como estão. Também roda no
    /// `Drop`.
    pub fn parar(&mut self) {
        for a in self.ativos.values_mut() {
            a.parar.store(true, Ordering::Relaxed);
        }
        for a in self.ativos.values_mut() {
            a.parar();
        }
        self.ativos.clear();
    }
}

impl Drop for Remotos {
    fn drop(&mut self) {
        self.parar();
    }
}

#[cfg(test)]
mod testes {
    use super::laco::{Descarte, preparar_linha};
    use nexobar_contrato::leitura::{Codificacao, TAM_ATUAL};

    fn prep(l: &str, rotulo: Option<&str>, sem_ia: bool) -> Result<String, Descarte> {
        preparar_linha(l.as_bytes(), rotulo, sem_ia, 99, Codificacao::Utf8)
            .map(|b| String::from_utf8(b).unwrap())
    }

    #[test]
    fn acrescenta_recebido_e_rotulo() {
        let s = prep(
            r#"{"v":1,"host":"h","ts":1,"ia":{"v":1}}"#,
            Some("note"),
            false,
        )
        .unwrap();
        let v: serde_json::Value = serde_json::from_str(&s).unwrap();
        assert_eq!(v["recebido"], 99);
        assert_eq!(v["rotulo"], "note");
        assert_eq!(v["ia"]["v"], 1);
        assert!(s.ends_with('\n') && s.matches('\n').count() == 1);
    }

    #[test]
    fn sem_ia_tira_a_chave_e_sem_rotulo_nao_inventa() {
        let s = prep(r#"{"v":1,"host":"h","ts":1,"ia":null}"#, None, true).unwrap();
        let v: serde_json::Value = serde_json::from_str(&s).unwrap();
        assert!(v.get("ia").is_none() && v.get("rotulo").is_none());
    }

    #[test]
    fn aceita_cr_no_fim_e_recusa_o_resto() {
        assert!(prep("{\"v\":1}\r", None, false).is_ok());
        assert_eq!(prep("", None, false), Err(Descarte::NaoEObjeto));
        assert_eq!(prep("aviso", None, false), Err(Descarte::NaoEObjeto));
        assert_eq!(prep("{\"v\":2}", None, false), Err(Descarte::Invalida));
        assert_eq!(prep("{\"v\":true}", None, false), Err(Descarte::Invalida));
        assert_eq!(prep("{\"v\":1", None, false), Err(Descarte::Invalida));
        assert_eq!(prep("{\"v\":1}x", None, false), Err(Descarte::Invalida));
    }

    #[test]
    fn linha_que_passa_do_limite_com_os_campos_novos_e_descartada() {
        let miolo = "x".repeat(TAM_ATUAL - 20);
        let l = format!("{{\"v\":1,\"k\":\"{miolo}\"}}");
        assert!(l.len() < TAM_ATUAL);
        assert_eq!(
            prep(&l, Some("rotulo-comprido"), false),
            Err(Descarte::Grande)
        );
    }

    #[test]
    fn ascii_escapado_no_windows() {
        let b = preparar_linha(
            "{\"v\":1,\"x\":\"ç\"}".as_bytes(),
            None,
            false,
            1,
            Codificacao::AsciiEscapado,
        )
        .unwrap();
        assert!(b.is_ascii());
        assert!(String::from_utf8(b).unwrap().contains("\\u00e7"));
    }
}
