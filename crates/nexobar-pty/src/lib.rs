//! Terminal temporário para o `/usage` do Claude Code.
//!
//! O Claude só é consultado por terminal (decisão D-R3). Este crate abre o cliente num terminal
//! falso, entrega os bytes da tela a um [`Observador`] e envia, no máximo uma vez, o pedido fixo
//! [`PEDIDO_USAGE`]. Ele não tem escrita genérica: nada além desse pedido chega ao cliente, então
//! uma tela de login, confiança ou configuração nunca recebe resposta.
//!
//! - Windows: porta de `windows/app/ClaudeConPty.cs` (ConPTY, processo suspenso num Job com
//!   `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, drenagem concorrente, ordem de encerramento).
//! - Unix (Linux e macOS): pty do sistema (`posix_openpt`), cliente em sessão e grupo de processos
//!   próprios (`setsid`), drenagem concorrente com `poll`, encerramento por `SIGKILL` ao grupo.
//!   Sem `fork` manual: o `std::process::Command` faz o `fork` e o `exec`.
//! - Outros sistemas: [`Pty::consultar`] devolve [`ErroPty::NaoSuportado`].
//!
//! A leitura da tela (emulador, telas bloqueadas, parser das cotas) é do `nexobar-ia`. Este crate
//! só transporta bytes.

#![deny(unsafe_code)]

#[cfg(windows)]
pub mod claude;
mod sys;

use std::collections::HashMap;
use std::ffi::OsString;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// Job de um processo sem terminal, para quem não usa o ConPTY (as CLIs de IA do `nexobar-ia`).
///
/// No Windows: crie o grupo, chame [`Grupo::adotar`] logo depois do `spawn` e [`Grupo::matar`] para
/// derrubar a árvore. Soltar o grupo também a mata (kill-on-close). Fica uma janela de
/// microssegundos entre o `spawn` e a adoção: a `std` não cria o processo suspenso nem expõe a
/// thread inicial, e uma varredura de threads para retomá-lo custou ~1 s sob carga (medido). Um
/// descendente só nasce depois da inicialização da CLI, bem depois da adoção. Em outros sistemas o
/// grupo não faz nada.
#[derive(Debug)]
pub struct Grupo(sys::Grupo);

impl Default for Grupo {
    fn default() -> Self {
        Self::novo()
    }
}

impl Grupo {
    /// Cria o Job. Se a criação falhar, o grupo fica inativo e [`Grupo::matar`] devolve `false`.
    pub fn novo() -> Self {
        Self(sys::Grupo::novo())
    }

    /// Põe o processo recém-criado no Job. Em erro, o chamador mata o processo.
    pub fn adotar(&self, filho: &std::process::Child) -> io::Result<()> {
        self.0.adotar(filho)
    }

    /// Mata toda a árvore do Job. `false` quando não há Job.
    pub fn matar(&self) -> bool {
        self.0.matar()
    }
}

/// Único texto que o crate envia ao cliente.
pub const PEDIDO_USAGE: &[u8] = b"/usage\r";

/// Saída máxima lida do cliente. Depois dela, os bytes são descartados e a consulta falha.
pub const SAIDA_MAXIMA: usize = 512 * 1024;

/// Prazo máximo de uma consulta. Um prazo maior é reduzido a este.
pub const PRAZO_MAXIMO: Duration = Duration::from_secs(45);

/// Tamanho do terminal (colunas, linhas).
pub const TAMANHO: (u16, u16) = (160, 80);

/// Argumentos fixos do Claude Code (`windows/docs/CLAUDE-CONPTY.md`).
pub const ARGUMENTOS_CLAUDE: &[&str] = &[
    "--safe-mode",
    "--strict-mcp-config",
    "--tools",
    "",
    "--ax-screen-reader",
    "--settings",
    r#"{"disableRemoteControl":true,"remoteControlAtStartup":false}"#,
];

/// O que abrir no terminal. Fora dos testes, monte só por [`Consulta::claude`]: os campos são
/// abertos para o cliente sintético, não para preferências nem argumentos de usuário.
#[derive(Debug, Clone)]
pub struct Consulta {
    /// Executável nativo. Nenhuma shell é usada.
    pub programa: PathBuf,
    /// Argumentos, sem o `argv[0]`.
    pub argumentos: Vec<OsString>,
    /// Pasta de trabalho.
    pub pasta: PathBuf,
    /// `CLAUDE_CONFIG_DIR` do cliente. `None` remove a variável: a conta principal usa o padrão
    /// do cliente, seja qual for o ambiente herdado.
    pub config_dir: Option<PathBuf>,
    /// Prazo da consulta, limitado a [`PRAZO_MAXIMO`].
    pub prazo: Duration,
}

impl Consulta {
    /// Consulta do Claude Code com os [`ARGUMENTOS_CLAUDE`] e o [`PRAZO_MAXIMO`].
    pub fn claude(programa: PathBuf, pasta: PathBuf, config_dir: Option<PathBuf>) -> Self {
        Self {
            programa,
            argumentos: ARGUMENTOS_CLAUDE.iter().map(OsString::from).collect(),
            pasta,
            config_dir,
            prazo: PRAZO_MAXIMO,
        }
    }
}

/// Resposta do observador a cada passo de 20 ms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Acao<T> {
    /// Continua esperando.
    Esperar,
    /// Envia [`PEDIDO_USAGE`]. Um segundo pedido na mesma consulta falha com
    /// [`ErroPty::PedidoRepetido`].
    PedirUsage,
    /// Encerra com sucesso.
    Concluir(T),
    /// Encerra sem responder ao cliente (login, confiança, configuração, erro da tela).
    Bloquear(String),
}

/// Quem lê a tela. Roda na thread de quem chamou [`Pty::consultar`].
pub trait Observador {
    /// Resultado da consulta.
    type Saida;

    /// Recebe os bytes novos desde o último passo (às vezes nenhum) e o tempo desde a retomada
    /// do cliente. É chamado a cada 20 ms, para medir estabilidade mesmo sem saída nova.
    fn observar(&mut self, novos: &[u8], decorrido: Duration) -> Acao<Self::Saida>;
}

/// Falha de consulta.
#[derive(Debug)]
pub enum ErroPty {
    /// O cliente não iniciou (executável ausente, acesso negado). Traz o erro do sistema.
    Inicio(io::Error),
    /// Terminal, pipe ou Job falhou.
    Io(io::Error),
    /// [`Cancelamento::cancelar`] foi chamado.
    Cancelado,
    /// O prazo da consulta passou.
    Prazo,
    /// [`Pty::encerrar`] foi chamado.
    Encerrado,
    /// O cliente saiu antes de o observador concluir.
    ClienteEncerrou,
    /// O cliente escreveu mais que [`SAIDA_MAXIMA`].
    SaidaExcedida,
    /// O observador pediu [`PEDIDO_USAGE`] duas vezes.
    PedidoRepetido,
    /// O observador recusou a tela.
    Bloqueado(String),
    /// Plataforma sem terminal implementado.
    NaoSuportado,
}

impl fmt::Display for ErroPty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Inicio(e) => write!(f, "o cliente não iniciou: {e}"),
            Self::Io(e) => write!(f, "falha do terminal: {e}"),
            Self::Cancelado => f.write_str("consulta cancelada"),
            Self::Prazo => f.write_str("tempo esgotado"),
            Self::Encerrado => f.write_str("terminal encerrado"),
            Self::ClienteEncerrou => f.write_str("o cliente encerrou antes de informar cotas"),
            Self::SaidaExcedida => f.write_str("saída do cliente excedeu 512 KiB"),
            Self::PedidoRepetido => f.write_str("pedido repetido"),
            Self::Bloqueado(m) => f.write_str(m),
            Self::NaoSuportado => f.write_str("terminal indisponível nesta plataforma"),
        }
    }
}

impl std::error::Error for ErroPty {}

/// Sinal de cancelamento, clonável entre threads.
#[derive(Debug, Clone, Default)]
pub struct Cancelamento(Arc<AtomicBool>);

impl Cancelamento {
    /// Sinal novo, ainda não cancelado.
    pub fn new() -> Self {
        Self::default()
    }

    /// Cancela as consultas que usam este sinal.
    pub fn cancelar(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// Diz se já foi cancelado.
    pub fn cancelado(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Registro das consultas abertas. [`Pty::encerrar`] mata todas e recusa as novas.
#[derive(Debug, Default)]
pub struct Pty {
    registro: Mutex<Registro>,
    encerrado: AtomicBool,
    #[cfg_attr(not(any(windows, unix)), allow(dead_code))]
    proximo: AtomicU64,
}

#[derive(Debug, Default)]
struct Registro {
    encerrado: bool,
    trabalhos: HashMap<u64, Arc<sys::Trabalho>>,
}

impl Pty {
    /// Registro vazio.
    pub fn new() -> Self {
        Self::default()
    }

    /// Abre o cliente, conversa com o observador e encerra tudo o que abriu, também os
    /// descendentes, antes de voltar.
    pub fn consultar<O: Observador>(
        &self,
        consulta: &Consulta,
        observador: &mut O,
        cancelamento: &Cancelamento,
    ) -> Result<O::Saida, ErroPty> {
        sys::consultar(self, consulta, observador, cancelamento)
    }

    /// Consultas abertas agora. Fica zero depois de toda consulta, boa ou não.
    pub fn ativos(&self) -> usize {
        self.registro().trabalhos.len()
    }

    /// Mata as consultas abertas e recusa as próximas. Pode ser chamado de outra thread.
    pub fn encerrar(&self) {
        let registro = {
            let mut r = self.registro();
            r.encerrado = true;
            self.encerrado.store(true, Ordering::SeqCst);
            r
        };
        // O Arc mantém o handle aberto: nenhum Job é fechado e reaproveitado durante o laço.
        for trabalho in registro.trabalhos.values() {
            trabalho.matar(1);
        }
    }

    fn registro(&self) -> MutexGuard<'_, Registro> {
        self.registro
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[cfg_attr(not(any(windows, unix)), allow(dead_code))]
    fn foi_encerrado(&self) -> bool {
        self.encerrado.load(Ordering::SeqCst)
    }

    /// Registra o trabalho. Falha se o registro já foi encerrado.
    #[cfg_attr(not(any(windows, unix)), allow(dead_code))]
    fn registrar(&self, trabalho: Arc<sys::Trabalho>) -> Result<u64, ErroPty> {
        let mut r = self.registro();
        if r.encerrado {
            return Err(ErroPty::Encerrado);
        }
        let id = self.proximo.fetch_add(1, Ordering::SeqCst);
        r.trabalhos.insert(id, trabalho);
        Ok(id)
    }

    #[cfg_attr(not(any(windows, unix)), allow(dead_code))]
    fn remover(&self, id: u64) {
        let removido = self.registro().trabalhos.remove(&id);
        drop(removido);
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        self.encerrar();
    }
}

/// Bloco de ambiente do cliente: o do processo atual, sem `CI` nem
/// `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC`, com `CLAUDE_CONFIG_DIR` da conta (ou sem ela),
/// `TERM`, `DISABLE_AUTOUPDATER`, `IA_CONTAS_COLETA` e um `BROWSER` que não abre navegador. No Windows, as chaves
/// não distinguem maiúsculas e saem em ordem sem caixa (exigência do bloco Unicode); no Unix, a
/// caixa conta (`ci` não é `CI`) e a ordem é a dos bytes.
pub fn ambiente(
    herdado: impl IntoIterator<Item = (OsString, OsString)>,
    config_dir: Option<&std::path::Path>,
) -> Vec<(OsString, OsString)> {
    ambiente_para(herdado, config_dir, cfg!(windows))
}

/// [`ambiente`] com a regra de maiúsculas explícita: o Windows ignora a caixa das chaves, o
/// Unix a respeita. No Unix, o `BROWSER` é `false` (sai sem abrir nada).
pub fn ambiente_para(
    herdado: impl IntoIterator<Item = (OsString, OsString)>,
    config_dir: Option<&std::path::Path>,
    ignora_caixa: bool,
) -> Vec<(OsString, OsString)> {
    let norm = |c: &str| {
        if ignora_caixa {
            c.to_uppercase()
        } else {
            c.to_string()
        }
    };
    let mut mapa: Vec<(String, OsString, OsString)> = Vec::new();
    for (chave, valor) in herdado {
        let k = norm(&chave.to_string_lossy());
        mapa.retain(|(c, _, _)| *c != k);
        mapa.push((k, chave, valor));
    }
    for remover in [
        "CI",
        "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
        "CLAUDE_CONFIG_DIR",
    ] {
        let k = norm(remover);
        mapa.retain(|(c, _, _)| *c != k);
    }
    let mut por = |chave: &str, valor: OsString| {
        let k = norm(chave);
        mapa.retain(|(c, _, _)| *c != k);
        mapa.push((k, chave.into(), valor));
    };
    if let Some(dir) = config_dir {
        por("CLAUDE_CONFIG_DIR", dir.as_os_str().to_owned());
    }
    por("TERM", "xterm-256color".into());
    por("DISABLE_AUTOUPDATER", "1".into());
    // Marca da coleta de IA (contrato, seção 2): os leitores de sessão ignoram o processo.
    por("IA_CONTAS_COLETA", "1".into());
    // A sessão nunca abre navegador: comando fixo que sai sem fazer nada.
    por(
        "BROWSER",
        if ignora_caixa {
            "cmd.exe /d /c exit 1"
        } else {
            "false"
        }
        .into(),
    );
    mapa.sort_by(|a, b| a.0.cmp(&b.0));
    mapa.into_iter().map(|(_, k, v)| (k, v)).collect()
}

/// Linha de comando no padrão do `CommandLineToArgvW`: cada parte entre aspas, barras antes de
/// aspas dobradas. Porta exata do `Quote` do C#.
pub fn linha_de_comando<'a>(partes: impl IntoIterator<Item = &'a std::ffi::OsStr>) -> OsString {
    let mut linha = String::new();
    for (i, parte) in partes.into_iter().enumerate() {
        if i > 0 {
            linha.push(' ');
        }
        linha.push_str(&citar(&parte.to_string_lossy()));
    }
    linha.into()
}

fn citar(valor: &str) -> String {
    let mut r = String::from("\"");
    let mut barras = 0usize;
    for c in valor.chars() {
        if c == '\\' {
            barras += 1;
            continue;
        }
        if c == '"' {
            r.push_str(&"\\".repeat(barras * 2 + 1));
        } else {
            r.push_str(&"\\".repeat(barras));
        }
        r.push(c);
        barras = 0;
    }
    r.push_str(&"\\".repeat(barras * 2));
    r.push('"');
    r
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn cita_como_o_csharp() {
        let partes = [
            r"C:\pasta com espaço\claude.exe",
            "",
            r#"{"a":true}"#,
            r"fim\",
            r#"a\"b"#,
        ];
        let linha = linha_de_comando(partes.iter().map(OsStr::new));
        assert_eq!(
            linha,
            OsString::from(
                r#""C:\pasta com espaço\claude.exe" "" "{\"a\":true}" "fim\\" "a\\\"b""#
            )
        );
    }

    /// Entrada comum dos testes de [`ambiente`]: uma variável por regra de limpeza.
    fn herdado_de_teste() -> Vec<(OsString, OsString)> {
        vec![
            ("Path".into(), "x".into()),
            ("ci".into(), "1".into()),
            ("CLAUDE_CONFIG_DIR".into(), "herdado".into()),
            (
                "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC".into(),
                "1".into(),
            ),
            ("TERM".into(), "dumb".into()),
            ("aaa".into(), "1".into()),
        ]
    }

    fn chaves(bloco: &[(OsString, OsString)]) -> Vec<String> {
        bloco
            .iter()
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect()
    }

    /// Regra do Windows (ConPTY): chaves sem distinção de maiúsculas, em ordem sem caixa, e
    /// `ci` sai junto com `CI`.
    #[test]
    fn ambiente_windows_limpa_e_ordena_sem_caixa() {
        let sem = ambiente_para(herdado_de_teste(), None, true);
        assert_eq!(
            chaves(&sem),
            [
                "aaa",
                "BROWSER",
                "DISABLE_AUTOUPDATER",
                "IA_CONTAS_COLETA",
                "Path",
                "TERM"
            ]
        );
        assert!(sem.contains(&("TERM".into(), "xterm-256color".into())));
        assert!(sem.contains(&("BROWSER".into(), "cmd.exe /d /c exit 1".into())));
        let com = ambiente_para(
            herdado_de_teste(),
            Some(std::path::Path::new("conta")),
            true,
        );
        assert!(com.contains(&("CLAUDE_CONFIG_DIR".into(), "conta".into())));
    }

    /// No Windows, `ambiente` aplica a regra acima.
    #[cfg(windows)]
    #[test]
    fn ambiente_limpa_e_ordena() {
        assert_eq!(
            ambiente(herdado_de_teste(), None),
            ambiente_para(herdado_de_teste(), None, true)
        );
    }

    /// No Unix, as chaves distinguem a caixa: `ci` minúsculo fica (só `CI` sai) e a ordem é a dos
    /// bytes, com as maiúsculas antes das minúsculas.
    #[cfg(not(windows))]
    #[test]
    fn ambiente_limpa_e_ordena() {
        let sem = ambiente(herdado_de_teste(), None);
        assert_eq!(
            chaves(&sem),
            [
                "BROWSER",
                "DISABLE_AUTOUPDATER",
                "IA_CONTAS_COLETA",
                "Path",
                "TERM",
                "aaa",
                "ci"
            ]
        );
        assert!(sem.contains(&("TERM".into(), "xterm-256color".into())));
        assert!(sem.contains(&("BROWSER".into(), "false".into())));
        assert!(sem.contains(&("ci".into(), "1".into())));
        let com = ambiente(herdado_de_teste(), Some(std::path::Path::new("conta")));
        assert!(com.contains(&("CLAUDE_CONFIG_DIR".into(), "conta".into())));
        assert_eq!(com.len(), sem.len() + 1);
    }

    #[test]
    fn ambiente_unix_respeita_a_caixa() {
        let herdado = vec![
            ("Path".into(), "x".into()),
            ("PATH".into(), "y".into()),
            ("ci".into(), "1".into()),
            ("CI".into(), "1".into()),
            ("CLAUDE_CONFIG_DIR".into(), "herdado".into()),
        ];
        let r = ambiente_para(herdado, Some(std::path::Path::new("conta")), false);
        assert!(r.contains(&("Path".into(), "x".into())));
        assert!(r.contains(&("PATH".into(), "y".into())));
        assert!(r.contains(&("ci".into(), "1".into())));
        assert!(!r.iter().any(|(k, _)| k == "CI"));
        assert!(r.contains(&("CLAUDE_CONFIG_DIR".into(), "conta".into())));
        assert!(r.contains(&("BROWSER".into(), "false".into())));
    }

    #[test]
    fn argumentos_do_claude_fixos() {
        let c = Consulta::claude("claude".into(), ".".into(), None);
        assert_eq!(c.argumentos.len(), 7);
        assert_eq!(c.argumentos[3], OsString::new());
        assert_eq!(c.prazo, PRAZO_MAXIMO);
    }
}
