//! Execução das CLIs de consulta sem terminal: texto de uma passada e JSON-RPC por stdio.
//!
//! Só a std: uma thread lê o stdout, outra descarta o stderr (pipe cheio não trava a CLI), e a
//! espera tem prazo. No fim, ou no primeiro erro, a árvore de processos inteira morre (o
//! `app-server` do Codex continua vivo depois que o stdin fecha, e o shim `.cmd` do Windows
//! deixa o processo real como neto). A saída da CLI nunca vai para mensagem, log ou erro.

use crate::SAIDA_MAXIMA;
use nexobar_pty::Grupo;
use serde_json::Value;
use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

/// Variáveis que tiram qualquer pergunta ao usuário do filho.
const AMBIENTE: [(&str, &str); 9] = [
    // Marca da coleta de IA (contrato, seção 2): os leitores de sessão ignoram o processo.
    ("IA_CONTAS_COLETA", "1"),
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

/// O filho e o que derruba a árvore dele: um Job no Windows (kill-on-close, também se o serviço
/// morrer) e o grupo de processos no Unix.
struct Filho {
    filho: Child,
    grupo: Grupo,
    /// A árvore já foi morta: um segundo `matar_arvore` não faz nada (o pid da raiz, já recolhida,
    /// poderia ter outro dono).
    encerrado: bool,
}

fn preparar(c: &Chamada, com_entrada: bool, flags_extras: u32) -> Command {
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
        cmd.creation_flags(SEM_JANELA | flags_extras);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let _ = flags_extras;
        cmd.process_group(0);
    }
    cmd
}

fn iniciar(c: &Chamada, com_entrada: bool) -> Result<Filho, Motivo> {
    let grupo = Grupo::novo();
    let filho = preparar(c, com_entrada, grupo.flags_de_criacao())
        .spawn()
        .map_err(|_| Motivo::Es("CLI não pôde ser iniciada"))?;
    let mut f = Filho {
        filho,
        grupo,
        encerrado: false,
    };
    // O processo nasce suspenso e só roda depois de entrar no Job: nenhum descendente escapa.
    if f.grupo.adotar(&f.filho).is_err() {
        f.matar_arvore();
        return Err(Motivo::Es("CLI não pôde ser iniciada"));
    }
    Ok(f)
}

impl Filho {
    /// Mata a árvore inteira e recolhe o filho, mesmo que a raiz já tenha saído: um neto pode
    /// segurar o stdout. Windows: `TerminateJobObject` (sem Job, `taskkill /T`). Unix: `kill` ao
    /// grupo. Raiz ainda não recolhida mantém o pid reservado; raiz já recolhida por `try_wait`
    /// deixa uma corrida residual só quando o grupo já está vazio (o pid poderia ter outro dono).
    fn matar_arvore(&mut self) {
        if std::mem::replace(&mut self.encerrado, true) {
            return;
        }
        let pid = self.filho.id().to_string();
        #[cfg(windows)]
        if !self.grupo.matar() && matches!(self.filho.try_wait(), Ok(None)) {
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
        #[cfg(not(any(windows, unix)))]
        let _ = pid;
        let _ = self.filho.kill();
        let _ = self.filho.wait();
    }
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
    descartar(filho.filho.stderr.take());
    let Some(saida) = filho.filho.stdout.take() else {
        filho.matar_arvore();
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
    // Também no sucesso: um neto que sobrou não pode ficar vivo.
    filho.matar_arvore();
    resultado
}

fn esperar_texto(
    filho: &mut Filho,
    rx: &Receiver<Result<Vec<u8>, Motivo>>,
    limite: Instant,
) -> Result<String, Motivo> {
    let passo = Duration::from_millis(10);
    let mut dados: Option<Vec<u8>> = None;
    let mut saiu = false;
    loop {
        if dados.is_none() {
            match rx.recv_timeout(restante(limite).min(passo)) {
                Ok(r) => dados = Some(r?),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(Motivo::Es("Leitura da CLI falhou"));
                }
            }
        }
        if !saiu {
            match filho.filho.try_wait() {
                Ok(Some(status)) if status.success() => {
                    saiu = true;
                    if dados.is_none() {
                        // A raiz saiu e a saída ainda não fechou: um neto a segura. Matar a
                        // árvore fecha o pipe sem perder o que já foi escrito.
                        filho.matar_arvore();
                    }
                }
                Ok(Some(_)) | Err(_) => return Err(Motivo::Es("Consulta da CLI falhou")),
                Ok(None) => {}
            }
        }
        if saiu && let Some(d) = &dados {
            return Ok(String::from_utf8_lossy(d).into_owned());
        }
        if Instant::now() >= limite {
            return Err(Motivo::Tempo);
        }
        if dados.is_some() {
            thread::sleep(passo);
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
    descartar(filho.filho.stderr.take());
    let (Some(mut entrada), Some(saida)) = (filho.filho.stdin.take(), filho.filho.stdout.take())
    else {
        filho.matar_arvore();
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
    filho.matar_arvore();
    resultado
}
