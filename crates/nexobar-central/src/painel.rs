//! Estado da coleta de cada máquina e as respostas da API, prontas na memória.
//!
//! A coleta monta o corpo e o `ETag` quando algo muda; o HTTP só clona um `Arc`. Nada calculado
//! na hora da requisição (idade, "agora") entra no corpo: o mesmo conteúdo dá o mesmo `ETag`, e
//! o visualizador que consulta a cada 5 s recebe `304` enquanto nada mudou.

use crate::envelope::{ARQUIVOS, Arquivo, Pasta};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

/// Estado da conexão de uma máquina.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Estado {
    /// Ainda sem resposta desde a partida.
    Conectando,
    /// A última leitura do `atual` deu certo.
    Conectado,
    /// A última leitura falhou; nova tentativa no intervalo da configuração.
    Desconectado,
}

impl Estado {
    pub fn texto(self) -> &'static str {
        match self {
            Self::Conectando => "conectando",
            Self::Conectado => "conectado",
            Self::Desconectado => "desconectado",
        }
    }
}

/// Resultado do último `lote` de uma máquina.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumoLote {
    /// Epoch do fim do `lote`.
    pub fim: i64,
    pub ok: bool,
    /// Arquivos gravados no `storage` (ou já presentes com o mesmo SHA-256).
    pub gravados: usize,
    /// Arquivos com `ok` do `confirmar`.
    pub confirmados: usize,
    /// Arquivos que o teto de `limites.rodada_mib` deixou para a próxima rodada. Não é falha.
    pub adiados: usize,
    /// Os primeiros nomes dos arquivos acima de `limites.arquivo_mib`: a máquina os guarda e o
    /// central nunca os recebe nem os confirma.
    pub grandes: Vec<String>,
    pub erro: Option<String>,
}

/// Tudo que a API mostra de uma máquina.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Situacao {
    pub estado: Estado,
    /// Epoch da última mudança de `estado`.
    pub desde: i64,
    /// Motivo curto da última falha da leitura.
    pub erro: Option<String>,
    /// Epoch em que o conteúdo atual chegou. Leitura igual à anterior não o renova.
    pub recebido: Option<i64>,
    /// O conteúdo veio do `work` na partida e ainda não foi renovado pela coleta.
    pub antigo: bool,
    pub pasta: Option<Pasta>,
    /// Na ordem de [`ARQUIVOS`]. `None`: nada recebido ainda.
    pub arquivos: Option<[Arquivo; 3]>,
    pub lote: Option<ResumoLote>,
    /// Falha ao gravar a última leitura no `work`.
    pub gravacao: Option<String>,
    /// Texto fixo quando a retenção do `storage` está suspensa (relógio fora do esperado).
    pub retencao: Option<&'static str>,
    /// Cresce a cada mudança: o painel ignora uma publicação mais velha que a que já tem.
    pub versao: u64,
}

impl Situacao {
    pub fn inicial(agora: i64) -> Self {
        Self {
            estado: Estado::Conectando,
            desde: agora,
            erro: None,
            recebido: None,
            antigo: false,
            pasta: None,
            arquivos: None,
            lote: None,
            gravacao: None,
            retencao: None,
            versao: 0,
        }
    }

    fn coleta(&self) -> Value {
        json!({
            "estado": self.estado.texto(),
            "desde": self.desde,
            "erro": self.erro,
            "recebido": self.recebido,
            "antigo": self.antigo,
            "gravacao": self.gravacao,
            "retencao": self.retencao,
            "lote": self.lote.as_ref().map(|l| json!({
                "fim": l.fim,
                "ok": l.ok,
                "gravados": l.gravados,
                "confirmados": l.confirmados,
                "adiados": l.adiados,
                "grandes": l.grandes,
                "erro": l.erro,
            })),
        })
    }

    fn resumo(&self, nome: &str) -> Value {
        json!({
            "nome": nome,
            "estado": self.estado.texto(),
            "desde": self.desde,
            "recebido": self.recebido,
            "antigo": self.antigo,
            "erro": self.erro,
        })
    }
}

/// Acrescenta `"chave":<json>` com o JSON cru já validado, ou `null`.
fn cru(corpo: &mut Vec<u8>, chave: &str, valor: Option<&[u8]>) {
    corpo.extend_from_slice(format!(",\"{chave}\":").as_bytes());
    corpo.extend_from_slice(valor.unwrap_or(b"null"));
}

/// Corpo de `GET /v1/maquinas/<nome>`: o estado da coleta e os três arquivos como vieram.
pub fn corpo_maquina(nome: &str, s: &Situacao) -> Vec<u8> {
    let mut corpo = Vec::with_capacity(1024);
    corpo.extend_from_slice(b"{\"v\":1,\"nome\":");
    corpo.extend(serde_json::to_vec(nome).unwrap_or_default());
    corpo.extend_from_slice(b",\"coleta\":");
    corpo.extend(serde_json::to_vec(&s.coleta()).unwrap_or_default());
    corpo.extend_from_slice(b",\"pasta\":");
    corpo.extend(serde_json::to_vec(&s.pasta.map(Pasta::texto)).unwrap_or_default());
    corpo.extend_from_slice(b",\"arquivos\":");
    let situacoes: Option<BTreeMap<&str, &str>> = s.arquivos.as_ref().map(|a| {
        ARQUIVOS
            .iter()
            .zip(a.iter())
            .map(|(n, x)| (*n, x.situacao()))
            .collect()
    });
    corpo.extend(serde_json::to_vec(&situacoes).unwrap_or_default());
    let json = |i: usize| s.arquivos.as_ref().and_then(|a| a[i].json());
    cru(&mut corpo, "atual", json(0));
    cru(&mut corpo, "ia", json(1));
    cru(&mut corpo, "estado", json(2));
    corpo.extend_from_slice(b"}\n");
    corpo
}

/// Uma resposta pronta.
#[derive(Debug, PartialEq, Eq)]
pub struct Resposta {
    pub corpo: Vec<u8>,
    /// `"<16 hex do SHA-256 do corpo>"`, com as aspas.
    pub etag: String,
}

impl Resposta {
    pub fn nova(corpo: Vec<u8>) -> Arc<Self> {
        let h = Sha256::digest(&corpo);
        let mut etag = String::with_capacity(18);
        etag.push('"');
        for b in &h[..8] {
            let _ = write!(etag, "{b:02x}");
        }
        etag.push('"');
        Arc::new(Self { corpo, etag })
    }
}

#[derive(Debug)]
struct Item {
    versao: u64,
    resumo: Value,
    conectado: bool,
    resposta: Arc<Resposta>,
}

#[derive(Debug)]
struct Interno {
    maquinas: BTreeMap<String, Item>,
    lista: Arc<Resposta>,
    saude: Arc<Resposta>,
}

/// As respostas da API.
#[derive(Debug)]
pub struct Painel {
    inicio: i64,
    interno: Mutex<Interno>,
}

impl Painel {
    /// Painel com as máquinas em `iniciais` (nome e situação da partida).
    pub fn novo(inicio: i64, iniciais: &[(String, Situacao)]) -> Self {
        let maquinas = iniciais
            .iter()
            .map(|(n, s)| {
                (
                    n.clone(),
                    Item {
                        versao: s.versao,
                        resumo: s.resumo(n),
                        conectado: s.estado == Estado::Conectado,
                        resposta: Resposta::nova(corpo_maquina(n, s)),
                    },
                )
            })
            .collect();
        let mut i = Interno {
            maquinas,
            lista: Resposta::nova(Vec::new()),
            saude: Resposta::nova(Vec::new()),
        };
        refazer_listas(inicio, &mut i);
        Self {
            inicio,
            interno: Mutex::new(i),
        }
    }

    /// Troca a resposta de `nome`. Publicação com `versao` menor que a atual é ignorada.
    pub fn publicar(&self, nome: &str, s: &Situacao) {
        let resposta = Resposta::nova(corpo_maquina(nome, s));
        let resumo = s.resumo(nome);
        let Ok(mut i) = self.interno.lock() else {
            return;
        };
        let Some(item) = i.maquinas.get_mut(nome) else {
            return;
        };
        if s.versao < item.versao {
            return;
        }
        item.versao = s.versao;
        item.conectado = s.estado == Estado::Conectado;
        item.resposta = resposta;
        let mudou_lista = item.resumo != resumo;
        item.resumo = resumo;
        if mudou_lista {
            refazer_listas(self.inicio, &mut i);
        }
    }

    pub fn maquina(&self, nome: &str) -> Option<Arc<Resposta>> {
        let i = self.interno.lock().ok()?;
        i.maquinas.get(nome).map(|x| Arc::clone(&x.resposta))
    }

    pub fn lista(&self) -> Arc<Resposta> {
        self.interno
            .lock()
            .map(|i| Arc::clone(&i.lista))
            .unwrap_or_else(|_| Resposta::nova(b"{\"v\":1,\"maquinas\":[]}\n".to_vec()))
    }

    pub fn saude(&self) -> Arc<Resposta> {
        self.interno
            .lock()
            .map(|i| Arc::clone(&i.saude))
            .unwrap_or_else(|_| Resposta::nova(b"{\"v\":1,\"ok\":false}\n".to_vec()))
    }
}

fn refazer_listas(inicio: i64, i: &mut Interno) {
    let resumos: Vec<&Value> = i.maquinas.values().map(|x| &x.resumo).collect();
    let mut lista = serde_json::to_vec(&json!({"v": 1, "maquinas": resumos})).unwrap_or_default();
    lista.push(b'\n');
    i.lista = Resposta::nova(lista);
    let conectadas = i.maquinas.values().filter(|x| x.conectado).count();
    let mut saude = serde_json::to_vec(&json!({
        "v": 1,
        "ok": true,
        "inicio": inicio,
        "maquinas": i.maquinas.len(),
        "conectadas": conectadas,
    }))
    .unwrap_or_default();
    saude.push(b'\n');
    i.saude = Resposta::nova(saude);
}

#[cfg(test)]
mod testes {
    use super::*;

    fn com_dados(versao: u64) -> Situacao {
        let mut s = Situacao::inicial(100);
        s.estado = Estado::Conectado;
        s.recebido = Some(200);
        s.pasta = Some(Pasta::Canonica);
        s.arquivos = Some([
            Arquivo::Ok(Arc::from(&b"{\"v\":1,\"ts\":5}"[..])),
            Arquivo::Ausente,
            Arquivo::Invalido,
        ]);
        s.versao = versao;
        s
    }

    #[test]
    fn corpo_e_json_com_os_arquivos_crus() {
        let c = corpo_maquina("note", &com_dados(1));
        let v: Value = serde_json::from_slice(&c).unwrap();
        assert_eq!(v["v"], 1);
        assert_eq!(v["nome"], "note");
        assert_eq!(v["coleta"]["estado"], "conectado");
        assert_eq!(v["coleta"]["recebido"], 200);
        assert_eq!(v["pasta"], "canonica");
        assert_eq!(v["arquivos"]["ia.json"], "ausente");
        assert_eq!(v["arquivos"]["estado.json"], "invalido");
        assert_eq!(v["atual"]["ts"], 5);
        assert!(v["ia"].is_null() && v["estado"].is_null());
        let vazio: Value =
            serde_json::from_slice(&corpo_maquina("x", &Situacao::inicial(1))).unwrap();
        assert!(vazio["atual"].is_null() && vazio["arquivos"].is_null());
    }

    #[test]
    fn etag_muda_com_o_conteudo_e_versao_velha_nao_volta() {
        let p = Painel::novo(1, &[("note".to_string(), Situacao::inicial(1))]);
        let antes = p.maquina("note").unwrap();
        let lista_antes = p.lista();
        p.publicar("note", &com_dados(2));
        let depois = p.maquina("note").unwrap();
        assert_ne!(antes.etag, depois.etag);
        assert_ne!(lista_antes.etag, p.lista().etag);
        // Mesmo conteúdo, mesmo ETag.
        p.publicar("note", &com_dados(3));
        assert_eq!(p.maquina("note").unwrap().etag, depois.etag);
        // Publicação mais velha é ignorada.
        p.publicar("note", &Situacao::inicial(1));
        assert_eq!(p.maquina("note").unwrap().etag, depois.etag);
        assert!(p.maquina("outra").is_none());
        let s: Value = serde_json::from_slice(&p.saude().corpo).unwrap();
        assert_eq!(s["conectadas"], 1);
        assert_eq!(depois.etag.len(), 18);
    }
}
