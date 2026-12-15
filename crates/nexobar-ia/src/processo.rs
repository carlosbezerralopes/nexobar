//! Execução das CLIs de consulta sem terminal: texto de uma passada e JSON-RPC por stdio.
//!
//! Só a std: uma thread lê o stdout, outra descarta o stderr (pipe cheio não trava a CLI), e a
//! espera tem prazo. No fim, ou no primeiro erro, a árvore de processos inteira morre (o
//! `app-server` do Codex continua vivo depois que o stdin fecha, e o shim `.cmd` do Windows
//! deixa o processo real como neto). A saída da CLI nunca vai para mensagem, log ou erro.

use crate::SAIDA_MAXIMA;
use serde_json::Value;
use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

/// Variáveis que tiram qualquer pergunta ao usuário do filho.
const AMBIENTE: [(&str, &str); 8] = [
    ("GH_PROMPT_DISABLED", "1"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("CI", "1"),
    ("BROWSER", "false"),
    ("GH_BROWSER", "false"),
    ("NO_COLOR", "1"),
    ("TERM", "dumb"),
    ("KIRO_CHAT_UI", "classic"),
];

/// Windows: o filho não abre janela de console.
#[cfg(windows)]
const SEM_JANELA: u32 = 0x0800_0000;

/// O que se executa: programa, argumentos completos e pasta de trabalho.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Chamada {
    pub(crate) programa: PathBuf,
    pub(crate) args: Vec<OsString>,
    pub(crate) pasta: PathBuf,
}

/// Linhas que o cliente escreve: a de `initialize` (resposta de `id` 1) e as seguintes (a última
/// tem a pergunta de `id` 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Troca {
    pub(crate) inicializar: String,
    pub(crate) depois: Vec<String>,
}

/// Por que a execução não deu texto. Não carrega saída da CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Motivo {
    /// Falha de E/S: não iniciou, saiu com erro, fechou o canal.
    Es(&'static str),
    /// Prazo esgotado.
    Tempo,
    /// Saída maior que o teto.
    Excesso,
}

fn preparar(c: &Chamada, com_entrada: bool) -> Command {
    let mut cmd = Command::new(&c.programa);
    cmd.args(&c.args)
        .current_dir(&c.pasta)
        .stdin(if com_entrada {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (chave, valor) in AMBIENTE {
        cmd.env(chave, valor);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(SEM_JANELA);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd
}

fn iniciar(c: &Chamada, com_entrada: bool) -> Result<Child, Motivo> {
    preparar(c, com_entrada)
        .spawn()
        .map_err(|_| Motivo::Es("CLI não pôde ser iniciada"))
}

/// Mata o processo e os descendentes (`taskkill /T` no Windows; grupo de processos no Unix) e o
/// recolhe. Processo que já saiu não é tocado: o pid poderia ter outro dono.
fn matar_arvore(filho: &mut Child) {
    if matches!(filho.try_wait(), Ok(Some(_))) {
        return;
    }
    let pid = filho.id().to_string();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/PID", &pid, "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(SEM_JANELA)
            .status();
    }
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-KILL", "--", &format!("-{pid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = filho.kill();
    let _ = filho.wait();
}

fn descartar<R: Read + Send + 'static>(fluxo: Option<R>) {
    if let Some(mut f) = fluxo {
        thread::spawn(move || {
            let _ = io::copy(&mut f, &mut io::sink());
        });
    }
}

fn restante(limite: Instant) -> Duration {
    limite.saturating_duration_since(Instant::now())
}

/// Roda a CLI com o stdin fechado e devolve o stdout inteiro. Saída diferente de zero é falha.
pub(crate) fn rodar_texto(c: &Chamada, tempo: Duration) -> Result<String, Motivo> {
    let limite = Instant::now() + tempo;
    let mut filho = iniciar(c, false)?;
    descartar(filho.stderr.take());
    let Some(saida) = filho.stdout.take() else {
        matar_arvore(&mut filho);
        return Err(Motivo::Es("CLI sem saída"));
    };
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut dados = Vec::new();
        let r = saida.take(SAIDA_MAXIMA as u64 + 1).read_to_end(&mut dados);
        let _ = tx.send(match r {
            Err(_) => Err(Motivo::Es("Leitura da CLI falhou")),
            Ok(_) if dados.len() > SAIDA_MAXIMA => Err(Motivo::Excesso),
            Ok(_) => Ok(dados),
        });
    });
    let resultado = esperar_texto(&mut filho, &rx, limite);
    if resultado.is_err() {
        matar_arvore(&mut filho);
    }
    resultado
}

fn esperar_texto(
    filho: &mut Child,
    rx: &Receiver<Result<Vec<u8>, Motivo>>,
    limite: Instant,
) -> Result<String, Motivo> {
    let dados = match rx.recv_timeout(restante(limite)) {
        Ok(r) => r?,
        Err(RecvTimeoutError::Timeout) => return Err(Motivo::Tempo),
        Err(RecvTimeoutError::Disconnected) => return Err(Motivo::Es("Leitura da CLI falhou")),
    };
    loop {
        match filho.try_wait() {
            Ok(Some(status)) if status.success() => {
                return Ok(String::from_utf8_lossy(&dados).into_owned());
            }
            Ok(Some(_)) => return Err(Motivo::Es("Consulta da CLI falhou")),
            Ok(None) if Instant::now() >= limite => return Err(Motivo::Tempo),
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            Err(_) => return Err(Motivo::Es("Consulta da CLI falhou")),
        }
    }
}

enum Item {
    Linha(String),
    Fim,
    Excesso,
}

/// Lê linhas de até `SAIDA_MAXIMA` bytes e, no total, até `SAIDA_MAXIMA`.
fn ler_linhas<R: Read>(fluxo: R, envia: &mpsc::Sender<Item>) {
    let mut leitor = BufReader::new(fluxo);
    let mut total = 0usize;
    loop {
        let mut linha = Vec::new();
        let lido = (&mut leitor)
            .take(SAIDA_MAXIMA as u64 + 1)
            .read_until(b'\n', &mut linha);
        let n = match lido {
            Ok(0) | Err(_) => {
                let _ = envia.send(Item::Fim);
                return;
            }
            Ok(n) => n,
        };
        total += n;
        if n > SAIDA_MAXIMA || total > SAIDA_MAXIMA {
            let _ = envia.send(Item::Excesso);
            return;
        }
        let texto = String::from_utf8_lossy(&linha).trim_end().to_string();
        if envia.send(Item::Linha(texto)).is_err() {
            return;
        }
    }
}

/// Resposta JSON-RPC: objeto sem `method`, com `result` ou `error` e `id` inteiro. Pedidos e
/// notificações do servidor têm `method` e nunca recebem resposta.
fn id_da_resposta(v: &Value) -> Option<i64> {
    let o = v.as_object()?;
    if o.contains_key("method") || !(o.contains_key("result") || o.contains_key("error")) {
        return None;
    }
    o.get("id")?.as_i64()
}

fn esperar_resposta(rx: &Receiver<Item>, id: i64, limite: Instant) -> Result<String, Motivo> {
    loop {
        match rx.recv_timeout(restante(limite)) {
            Ok(Item::Linha(l)) => {
                if serde_json::from_str::<Value>(&l)
                    .ok()
                    .and_then(|v| id_da_resposta(&v))
                    == Some(id)
                {
                    return Ok(l);
                }
            }
            Ok(Item::Fim) | Err(RecvTimeoutError::Disconnected) => {
                return Err(Motivo::Es("RPC fechado"));
            }
            Ok(Item::Excesso) => return Err(Motivo::Excesso),
            Err(RecvTimeoutError::Timeout) => return Err(Motivo::Tempo),
        }
    }
}

fn escrever(entrada: &mut impl Write, linha: &str) -> Result<(), Motivo> {
    writeln!(entrada, "{linha}")
        .and_then(|()| entrada.flush())
        .map_err(|_| Motivo::Es("RPC fechado"))
}

/// Conversa por stdio: escreve `initialize`, espera a resposta de `id` 1, escreve o resto e
/// devolve a linha de resposta de `id` 2 (com `result` ou `error`: quem classifica é o parser).
/// Depois disso a árvore de processos morre.
pub(crate) fn rodar_rpc(c: &Chamada, troca: &Troca, tempo: Duration) -> Result<String, Motivo> {
    let limite = Instant::now() + tempo;
    let mut filho = iniciar(c, true)?;
    descartar(filho.stderr.take());
    let (Some(mut entrada), Some(saida)) = (filho.stdin.take(), filho.stdout.take()) else {
        matar_arvore(&mut filho);
        return Err(Motivo::Es("CLI sem canal"));
    };
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || ler_linhas(saida, &tx));
    let resultado = (|| {
        escrever(&mut entrada, &troca.inicializar)?;
        let primeira = esperar_resposta(&rx, 1, limite)?;
        let recusada = serde_json::from_str::<Value>(&primeira)
            .is_ok_and(|v| v.get("error").is_some_and(|e| !e.is_null()));
        if recusada {
            return Err(Motivo::Es("Consulta RPC recusada"));
        }
        for linha in &troca.depois {
            escrever(&mut entrada, linha)?;
        }
        esperar_resposta(&rx, 2, limite)
    })();
    drop(entrada);
    matar_arvore(&mut filho);
    resultado
}
