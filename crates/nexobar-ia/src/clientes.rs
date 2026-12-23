//! Os clientes sem terminal como provedores do motor: Codex (JSON-RPC por stdio), Kiro (ACP,
//! com queda para o `/usage` do v2), Antigravity (`agy`) e Copilot (`gh api`).
//!
//! Regras herdadas do `AGENTS.md` e dos clientes Swift e C#:
//! - só a sessão que a CLI já tem; nada de login, de chave ou de prompt ao modelo;
//! - o Antigravity tem um segundo comando, `agy login --status`, só para a conta. Ele roda
//!   depois de uma leitura boa do `/usage`, com cache na memória (1 h com conta, 5 min sem);
//!   nunca outro comando em `agy --print`, que viraria prompt e gastaria cota;
//! - recusa de login, limite de consultas, prazo esgotado e saída grande **não** tentam outro
//!   caminho; só resposta malformada, sem cota ou falha de E/S derruba o Kiro ACP para o v2;
//! - o v2 roda `chat --agent-engine v2 --no-interactive /usage`, que imprime o `/usage` local.
//!   Nunca troque por `/usage` no v3: o v3 o envia ao modelo como pergunta;
//! - o `servico.json` liga e desliga cada cliente (`provedores.<nome>`): cliente desligado não
//!   tem conta e nunca abre processo.

use crate::atividade;
use crate::contagem::{CacheCodex, ClienteContado, EntradaCodex, sessoes_cli, sessoes_codex};
use crate::erro::Erro;
use crate::janelas::janelas_do_contrato;
use crate::localizar::{Executavel, Localizador};
use crate::modelo::Leitura;
use crate::processo::{Chamada, Motivo, Troca, rodar_rpc, rodar_texto};
use crate::sessoes::Processos;
use crate::{antigravity, codex, copilot, kiro};
use nexobar_contrato::Servico;
use nexobar_contrato::servico::Efetivo;
use nexobar_motor::{Atividade, ContaAlvo, Falha, LeituraIa, Provedor};
use serde_json::json;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Prazo de uma consulta.
pub const TEMPO_PADRAO: Duration = Duration::from_secs(20);
/// Prazo do `agy`, que demora mais para abrir (o cliente do Mac usa 70 s).
pub const TEMPO_ANTIGRAVITY: Duration = Duration::from_secs(70);
/// Prazo de `agy login --status`, a consulta da conta (teto, mesmo com prazo maior no provedor).
pub const TEMPO_CONTA: Duration = Duration::from_secs(10);
/// Validade, em segundos, de uma conta achada no cache.
const VALIDADE_CONTA_ACHADA: i64 = 3600;
/// Validade, em segundos, de uma conta ausente no cache.
const VALIDADE_CONTA_AUSENTE: i64 = 300;

const VERSAO: &str = env!("CARGO_PKG_VERSION");

/// Os quatro clientes sem terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cliente {
    /// `codex app-server`.
    Codex,
    /// `kiro-cli acp` (v3) e, na queda, `kiro-cli chat` (v2).
    Kiro,
    /// `agy --print /usage` (cota) e, depois dela, `agy login --status` (conta).
    Antigravity,
    /// `gh api copilot_internal/user`.
    Copilot,
}

impl Cliente {
    /// Nome do cliente no contrato.
    pub fn nome(self) -> &'static str {
        match self {
            Cliente::Codex => "codex",
            Cliente::Kiro => "kiro",
            Cliente::Antigravity => "antigravity",
            Cliente::Copilot => "copilot",
        }
    }

    fn rotulo(self) -> &'static str {
        match self {
            Cliente::Codex => "Codex",
            Cliente::Kiro => "Kiro",
            Cliente::Antigravity => "Antigravity",
            Cliente::Copilot => "Copilot",
        }
    }

    /// Nome do executável procurado.
    pub fn binario(self) -> &'static str {
        match self {
            Cliente::Codex => "codex",
            Cliente::Kiro => "kiro-cli",
            Cliente::Antigravity => "agy",
            Cliente::Copilot => "gh",
        }
    }

    fn ligado(self, ef: &Efetivo) -> bool {
        match self {
            Cliente::Codex => ef.codex,
            Cliente::Kiro => ef.kiro,
            Cliente::Antigravity => ef.antigravity,
            Cliente::Copilot => ef.copilot,
        }
    }

    fn tempo(self) -> Duration {
        match self {
            Cliente::Antigravity => TEMPO_ANTIGRAVITY,
            _ => TEMPO_PADRAO,
        }
    }
}

/// Argumentos fixos de cada consulta. Nada daqui vem de configuração nem de resposta de CLI.
pub mod argumentos {
    /// `codex`.
    pub const CODEX: [&str; 1] = ["app-server"];
    /// `kiro-cli`, ACP sem sessão.
    pub const KIRO_ACP: [&str; 3] = ["acp", "--agent-engine", "v3"];
    /// `kiro-cli`, `/usage` local do v2.
    pub const KIRO_V2: [&str; 5] = ["chat", "--agent-engine", "v2", "--no-interactive", "/usage"];
    /// `agy`.
    pub const ANTIGRAVITY: [&str; 2] = ["--print", "/usage"];
    /// `agy`, só a conta: não abre navegador nem usa o modelo. Saída 0 com login, 1 sem.
    pub const ANTIGRAVITY_CONTA: [&str; 2] = ["login", "--status"];
    /// `gh`.
    pub const COPILOT: [&str; 10] = [
        "api",
        "--hostname",
        "github.com",
        "copilot_internal/user",
        "--header",
        "Editor-Version: vscode/1.99.0",
        "--header",
        "Editor-Plugin-Version: copilot/1.300.0",
        "--header",
        "Accept: application/json",
    ];
}

/// Por que uma consulta não deu leitura.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Fracasso {
    Parser(Erro),
    Processo(Motivo),
}

impl From<Erro> for Fracasso {
    fn from(e: Erro) -> Self {
        Fracasso::Parser(e)
    }
}

impl From<Motivo> for Fracasso {
    fn from(m: Motivo) -> Self {
        Fracasso::Processo(m)
    }
}

impl Fracasso {
    /// O Kiro ACP só cai para o v2 em resposta malformada ou sem cota e em falha de E/S. Recusa,
    /// limite de consultas, saída grande e prazo esgotado terminam a consulta.
    fn permite_queda_v2(&self) -> bool {
        match self {
            Fracasso::Parser(e) => e.permite_queda_v2(),
            Fracasso::Processo(Motivo::Es(_)) => true,
            Fracasso::Processo(Motivo::Tempo | Motivo::Excesso) => false,
        }
    }

    fn para_falha(self) -> Falha {
        match self {
            Fracasso::Parser(Erro::LimiteConsultas) => {
                Falha::limite_de_taxa(Erro::LimiteConsultas.to_string())
            }
            Fracasso::Parser(e) => Falha::indisponivel(e.to_string()),
            Fracasso::Processo(Motivo::Es(m)) => Falha::indisponivel(m),
            Fracasso::Processo(Motivo::Tempo) => {
                Falha::indisponivel("Consulta cancelada ou prazo esgotado")
            }
            Fracasso::Processo(Motivo::Excesso) => Falha::indisponivel(Erro::Excesso.to_string()),
        }
    }
}

/// Provedor de um cliente sem terminal.
#[derive(Debug)]
pub struct ProvedorCli {
    cliente: Cliente,
    localizador: Arc<dyn Localizador>,
    tempo: Duration,
    pasta_base: PathBuf,
    /// `codex.pasta_trabalho` do último `servico.json` que o motor mostrou.
    pasta_codex: Mutex<Option<PathBuf>>,
    /// Conta mascarada do Antigravity e o instante da consulta (`None`: ausente). Só guarda o
    /// valor já mascarado.
    conta_cache: Mutex<Option<(Option<String>, i64)>>,
    /// Home e lista de processos para a atividade (R2e). Sem isso, o provedor não informa atividade.
    atividade: Option<(PathBuf, Arc<dyn Processos>)>,
    /// Raiz do `/proc` para a contagem de sessões do Codex: `/proc` no Linux, nada nos outros.
    raiz_proc: Option<PathBuf>,
    /// Classe e último turno das conversas do Codex, para a contagem não reler arquivo a cada 10 s.
    cache_codex: Mutex<CacheCodex>,
}

impl ProvedorCli {
    /// Provedor de `cliente`, com a busca de CLI em `localizador`.
    pub fn novo(cliente: Cliente, localizador: Arc<dyn Localizador>) -> Self {
        Self {
            cliente,
            localizador,
            tempo: cliente.tempo(),
            pasta_base: std::env::temp_dir().join("NexoBar").join("quota-clients"),
            pasta_codex: Mutex::new(None),
            conta_cache: Mutex::new(None),
            atividade: None,
            raiz_proc: cfg!(target_os = "linux").then(|| PathBuf::from("/proc")),
            cache_codex: Mutex::new(CacheCodex::default()),
        }
    }

    /// Troca a raiz do `/proc` da contagem do Codex (`None`: leitura por arquivos de sessão). Os
    /// testes usam uma pasta sintética.
    #[must_use]
    pub fn com_raiz_proc(mut self, raiz: Option<PathBuf>) -> Self {
        self.raiz_proc = raiz;
        self
    }

    /// Liga a leitura da atividade das sessões locais em `home`.
    #[must_use]
    pub fn com_atividade(mut self, home: PathBuf, processos: Arc<dyn Processos>) -> Self {
        self.atividade = Some((home, processos));
        self
    }

    /// Troca o prazo da consulta (os testes usam prazo curto).
    #[must_use]
    pub fn com_tempo(mut self, tempo: Duration) -> Self {
        self.tempo = tempo;
        self
    }

    /// Troca a pasta de trabalho padrão, criada na primeira consulta.
    #[must_use]
    pub fn com_pasta_base(mut self, pasta: PathBuf) -> Self {
        self.pasta_base = pasta;
        self
    }

    fn pasta_de_trabalho(&self) -> Result<PathBuf, Fracasso> {
        let configurada = self.pasta_codex.lock().ok().and_then(|p| p.clone());
        if self.cliente == Cliente::Codex
            && let Some(p) = configurada
        {
            return if p.is_absolute() && p.is_dir() {
                Ok(p)
            } else {
                Err(Motivo::Es("Pasta de trabalho do Codex inválida").into())
            };
        }
        std::fs::create_dir_all(&self.pasta_base)
            .map_err(|_| Motivo::Es("Pasta temporária inacessível"))?;
        Ok(self.pasta_base.clone())
    }

    fn chamada(&self, args: &[&str]) -> Result<Chamada, Fracasso> {
        let Executavel {
            programa,
            args_iniciais,
        } = self
            .localizador
            .localizar(self.cliente.binario())
            .ok_or(Motivo::Es("CLI não instalada no PATH"))?;
        let mut todos: Vec<OsString> = args_iniciais;
        todos.extend(args.iter().map(OsString::from));
        Ok(Chamada {
            programa,
            args: todos,
            pasta: self.pasta_de_trabalho()?,
        })
    }

    fn texto(&self, args: &[&str]) -> Result<String, Fracasso> {
        Ok(rodar_texto(&self.chamada(args)?, self.tempo)?)
    }

    /// Trava do cache da conta. Um lock envenenado não derruba a leitura: o valor guardado segue.
    fn trava_conta(&self) -> MutexGuard<'_, Option<(Option<String>, i64)>> {
        self.conta_cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Conta mascarada do Antigravity: `agy login --status`, com cache de 1 h (conta achada) ou
    /// 5 min (ausente). Falha, prazo e saída 1 dão `None`. A trava não fica presa durante o processo.
    fn conta_antigravity(&self, agora: i64) -> Option<String> {
        let guardada = self.trava_conta().clone();
        if let Some((conta, em)) = guardada {
            let validade = if conta.is_some() {
                VALIDADE_CONTA_ACHADA
            } else {
                VALIDADE_CONTA_AUSENTE
            };
            if (0..validade).contains(&(agora - em)) {
                return conta;
            }
        }
        let prazo = self.tempo.min(TEMPO_CONTA);
        let conta = self
            .chamada(&argumentos::ANTIGRAVITY_CONTA)
            .ok()
            .and_then(|c| rodar_texto(&c, prazo).ok())
            .and_then(|saida| antigravity::conta_mascarada(&saida));
        *self.trava_conta() = Some((conta.clone(), agora));
        conta
    }

    fn rpc(&self, args: &[&str], troca: &Troca) -> Result<String, Fracasso> {
        Ok(rodar_rpc(&self.chamada(args)?, troca, self.tempo)?)
    }

    fn ler(&self, agora: i64) -> Result<Leitura, Fracasso> {
        match self.cliente {
            Cliente::Codex => {
                let linha = self.rpc(&argumentos::CODEX, &troca_codex())?;
                Ok(codex::interpretar(&linha, agora)?)
            }
            Cliente::Kiro => {
                let acp = self
                    .rpc(&argumentos::KIRO_ACP, &troca_kiro())
                    .and_then(|l| Ok(kiro::interpretar_acp(&l, agora)?));
                match acp {
                    Err(e) if e.permite_queda_v2() => {
                        let texto = self.texto(&argumentos::KIRO_V2)?;
                        Ok(kiro::interpretar_texto(&texto, agora)?)
                    }
                    outro => outro,
                }
            }
            Cliente::Antigravity => {
                let texto = self.texto(&argumentos::ANTIGRAVITY)?;
                Ok(antigravity::interpretar(&texto, agora)?)
            }
            Cliente::Copilot => {
                let texto = self.texto(&argumentos::COPILOT)?;
                Ok(copilot::interpretar(&texto, agora)?)
            }
        }
    }
}

fn troca_codex() -> Troca {
    Troca {
        inicializar: json!({"id": 1, "method": "initialize",
            "params": {"clientInfo": {"name": "nexobar", "version": VERSAO}}})
        .to_string(),
        depois: vec![
            json!({"method": "initialized"}).to_string(),
            json!({"id": 2, "method": "account/rateLimits/read", "params": null}).to_string(),
        ],
    }
}

/// ACP sem sessão: só `initialize` e `_kiro/account/getUsage`. Nunca `session/new` nem
/// `session/prompt`.
fn troca_kiro() -> Troca {
    Troca {
        inicializar: json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": 1,
                "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false},
                    "terminal": false},
                "clientInfo": {"name": "nexobar", "version": VERSAO}}})
        .to_string(),
        depois: vec![
            json!({"jsonrpc": "2.0", "id": 2, "method": "_kiro/account/getUsage", "params": {}})
                .to_string(),
        ],
    }
}

impl Provedor for ProvedorCli {
    fn cliente(&self) -> &str {
        self.cliente.nome()
    }

    fn contas(&self, cfg: &Servico) -> Vec<ContaAlvo> {
        if self.cliente == Cliente::Codex
            && let Ok(mut p) = self.pasta_codex.lock()
        {
            *p = cfg
                .codex
                .as_ref()
                .and_then(|c| c.pasta_trabalho.valor())
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from);
        }
        if !self.cliente.ligado(&cfg.efetivo().0) {
            return Vec::new();
        }
        vec![ContaAlvo {
            id: self.cliente.nome().to_string(),
            rotulo: Some(self.cliente.rotulo().to_string()),
            principal: true,
        }]
    }

    fn consultar(&self, _conta: &ContaAlvo, agora: i64) -> Result<LeituraIa, Falha> {
        let leitura = match self.ler(agora) {
            Ok(l) => l,
            Err(f) => {
                // Sessão recusada: o login pode ter mudado, então a conta guardada não vale mais.
                if self.cliente == Cliente::Antigravity && f == Fracasso::Parser(Erro::Autenticacao)
                {
                    *self.trava_conta() = None;
                }
                return Err(f.para_falha());
            }
        };
        let janelas = janelas_do_contrato(&leitura, true);
        if janelas.is_empty() {
            return Err(Falha::indisponivel("Cliente sem janelas de cota"));
        }
        // A conta só é consultada depois de uma leitura boa de cota. Falha dela mantém a cota.
        let conta = match self.cliente {
            Cliente::Antigravity => self.conta_antigravity(agora),
            _ => None,
        };
        Ok(LeituraIa {
            chave: None,
            conta,
            plano: leitura.plano,
            origem: Some("cli".to_string()),
            janelas,
        })
    }

    fn atividade(&self, _conta: &ContaAlvo, agora: i64) -> Option<Atividade> {
        let (home, processos) = self.atividade.as_ref()?;
        let resumo = match self.cliente {
            Cliente::Codex => atividade::ler_codex(home, agora),
            Cliente::Kiro => atividade::ler_kiro(home, agora),
            Cliente::Antigravity => {
                let agy = self
                    .localizador
                    .localizar(Cliente::Antigravity.binario())
                    .map(|e| std::fs::canonicalize(&e.programa).unwrap_or(e.programa));
                atividade::ler_antigravity(home, &processos.listar(), agy.as_deref(), agora)
            }
            Cliente::Copilot => None,
        };
        resumo?.para_contrato()
    }

    fn sessoes(&self, agora: i64) -> Vec<(String, i64)> {
        let Some((home, processos)) = self.atividade.as_ref() else {
            return Vec::new();
        };
        let procs = processos.listar();
        let servico = std::process::id();
        let n = match self.cliente {
            Cliente::Codex => {
                let mut cache = self
                    .cache_codex
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                sessoes_codex(
                    &EntradaCodex {
                        home,
                        procs: &procs,
                        raiz_proc: self.raiz_proc.as_deref(),
                        agora,
                        servico,
                    },
                    &mut cache,
                )
            }
            Cliente::Kiro => sessoes_cli(ClienteContado::Kiro, &procs, servico),
            Cliente::Antigravity => sessoes_cli(ClienteContado::Antigravity, &procs, servico),
            Cliente::Copilot => None,
        };
        n.map(|n| (self.cliente.nome().to_string(), n))
            .into_iter()
            .collect()
    }
}

/// Os quatro provedores reais, na ordem codex, kiro, antigravity, copilot.
pub fn provedores_sem_terminal(localizador: &Arc<dyn Localizador>) -> Vec<Arc<dyn Provedor>> {
    [
        Cliente::Codex,
        Cliente::Kiro,
        Cliente::Antigravity,
        Cliente::Copilot,
    ]
    .into_iter()
    .map(|c| Arc::new(ProvedorCli::novo(c, Arc::clone(localizador))) as Arc<dyn Provedor>)
    .collect()
}

/// Como [`provedores_sem_terminal`], com a atividade das sessões locais de `home`.
pub fn provedores_sem_terminal_com_atividade(
    localizador: &Arc<dyn Localizador>,
    home: &Path,
    processos: &Arc<dyn Processos>,
) -> Vec<Arc<dyn Provedor>> {
    [
        Cliente::Codex,
        Cliente::Kiro,
        Cliente::Antigravity,
        Cliente::Copilot,
    ]
    .into_iter()
    .map(|c| {
        Arc::new(
            ProvedorCli::novo(c, Arc::clone(localizador))
                .com_atividade(home.to_path_buf(), Arc::clone(processos)),
        ) as Arc<dyn Provedor>
    })
    .collect()
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn so_malformado_sem_cota_e_es_derrubam_o_acp_para_o_v2() {
        let cai = |f: Fracasso| f.permite_queda_v2();
        assert!(cai(Erro::Malformado("x").into()));
        assert!(cai(Erro::Indisponivel("x").into()));
        assert!(cai(Motivo::Es("x").into()));
        assert!(!cai(Erro::Autenticacao.into()));
        assert!(!cai(Erro::LimiteConsultas.into()));
        assert!(!cai(Erro::ConfiguracaoPendente("x").into()));
        assert!(!cai(Erro::Excesso.into()));
        assert!(!cai(Motivo::Excesso.into()));
        assert!(!cai(Motivo::Tempo.into()));
    }

    #[test]
    fn argumentos_do_v2_sao_o_usage_local() {
        assert_eq!(
            argumentos::KIRO_V2.join(" "),
            "chat --agent-engine v2 --no-interactive /usage"
        );
        assert!(!argumentos::KIRO_ACP.contains(&"/usage"));
    }

    #[test]
    fn mensagens_de_falha_cabem_em_120_caracteres() {
        for f in [
            Fracasso::from(Erro::Autenticacao),
            Erro::LimiteConsultas.into(),
            Erro::Excesso.into(),
            Motivo::Tempo.into(),
            Motivo::Es("CLI não pôde ser iniciada").into(),
        ] {
            assert!(f.para_falha().mensagem.chars().count() <= 120);
        }
    }
}
