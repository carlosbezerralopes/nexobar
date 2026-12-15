//! Uma conexão `ssh`: processo filho, leitura das linhas e do último erro.
//!
//! Uma thread lê o stdout em linhas de até [`TAM_ATUAL`] bytes e outra lê o stderr (pipe cheio
//! não trava o `ssh`). Parar é `kill` mais `wait` pelo handle: nunca por nome. A saída do
//! stderr só vira o último erro, curto e sem controles.

use crate::comando::OPCOES_FIXAS;
use nexobar_contrato::leitura::TAM_ATUAL;
use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// O erro guardado cabe em 200 caracteres.
const ERRO_MAX: usize = 200;

/// Windows: o `ssh` não abre janela de console.
#[cfg(windows)]
const SEM_JANELA: u32 = 0x0800_0000;

/// O que a leitura do stdout entrega.
#[derive(Debug)]
pub(crate) enum Evento {
    /// Uma linha, sem o `\n`.
    Linha(Vec<u8>),
    /// Linha acima do limite: descartada inteira.
    Grande,
    /// O stdout fechou.
    Fim,
    /// Nada chegou no prazo.
    Nada,
}

/// Conexão em andamento.
#[derive(Debug)]
pub(crate) struct Sessao {
    filho: Child,
    rx: Receiver<Evento>,
    erro: Arc<Mutex<String>>,
}

impl Sessao {
    /// Abre `ssh <opções> <tentativa> <comando>` com `WORKER_NAO_ACORDAR=1`, que impede o gatilho
    /// do `~/.ssh/config` de acordar a máquina. `ambiente` vai por cima, para os testes.
    pub(crate) fn abrir(
        ssh: &Path,
        ambiente: &[(OsString, OsString)],
        tentativa: &[String],
        comando: &str,
    ) -> io::Result<Self> {
        let mut c = Command::new(ssh);
        c.args(OPCOES_FIXAS)
            .args(tentativa)
            .arg(comando)
            .env("WORKER_NAO_ACORDAR", "1")
            .envs(ambiente.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(SEM_JANELA);
        }
        let mut filho = c.spawn()?;
        let (tx, rx) = mpsc::channel();
        let erro = Arc::new(Mutex::new(String::new()));
        if let Some(saida) = filho.stdout.take() {
            thread::spawn(move || ler_linhas(BufReader::new(saida), &tx));
        } else {
            let _ = tx.send(Evento::Fim);
        }
        if let Some(e) = filho.stderr.take() {
            let destino = Arc::clone(&erro);
            thread::spawn(move || guardar_erro(BufReader::new(e), &destino));
        }
        Ok(Self { filho, rx, erro })
    }

    /// Espera um evento por até `prazo`.
    pub(crate) fn esperar(&self, prazo: Duration) -> Evento {
        match self.rx.recv_timeout(prazo) {
            Ok(e) => e,
            Err(RecvTimeoutError::Timeout) => Evento::Nada,
            Err(RecvTimeoutError::Disconnected) => Evento::Fim,
        }
    }

    /// Mata o `ssh`, recolhe o processo e devolve o motivo da queda: a última linha do stderr, ou
    /// o código de saída quando o stderr ficou vazio.
    pub(crate) fn encerrar(mut self) -> String {
        let _ = self.filho.kill();
        let saida = self.filho.wait();
        // As threads de leitura acabam sozinhas quando os pipes fecham; esperar por elas
        // prenderia o laço se um neto (ProxyCommand) segurasse o pipe.
        let texto = self.erro.lock().map(|g| g.clone()).unwrap_or_default();
        if !texto.is_empty() {
            return texto;
        }
        match saida {
            Ok(s) => s.code().map_or_else(
                || "ssh encerrado".to_string(),
                |c| format!("ssh saiu com código {c}"),
            ),
            Err(_) => "ssh encerrado".to_string(),
        }
    }
}

/// Lê linhas de até [`TAM_ATUAL`] bytes. O resto de uma linha maior é descartado até o `\n`; uma
/// linha sem `\n` no fim (conexão que caiu no meio) não chega ao armazém.
fn ler_linhas<R: BufRead>(mut r: R, tx: &Sender<Evento>) {
    let limite = TAM_ATUAL as u64 + 1;
    loop {
        let mut buf = Vec::new();
        match (&mut r).take(limite).read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) if buf.last() == Some(&b'\n') => {
                buf.pop();
                if tx.send(Evento::Linha(buf)).is_err() {
                    return;
                }
            }
            Ok(n) if n as u64 >= limite => {
                if !descartar_ate_lf(&mut r) || tx.send(Evento::Grande).is_err() {
                    break;
                }
            }
            Ok(_) => break,
        }
    }
    let _ = tx.send(Evento::Fim);
}

/// Consome até o próximo `\n`. `false`: o fluxo acabou antes.
fn descartar_ate_lf<R: BufRead>(r: &mut R) -> bool {
    loop {
        let (usar, achou) = match r.fill_buf() {
            Ok([]) | Err(_) => return false,
            Ok(b) => match b.iter().position(|&c| c == b'\n') {
                Some(i) => (i + 1, true),
                None => (b.len(), false),
            },
        };
        r.consume(usar);
        if achou {
            return true;
        }
    }
}

/// Guarda a última linha não vazia do stderr, sem controles e com até [`ERRO_MAX`] caracteres.
fn guardar_erro<R: BufRead>(r: R, destino: &Mutex<String>) {
    for linha in r.split(b'\n') {
        let Ok(linha) = linha else { break };
        let texto: String = String::from_utf8_lossy(&linha)
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        let texto = texto.trim();
        if texto.is_empty() {
            continue;
        }
        if let Ok(mut g) = destino.lock() {
            *g = texto.chars().take(ERRO_MAX).collect();
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::io::Cursor;

    fn eventos(entrada: Vec<u8>) -> Vec<Evento> {
        let (tx, rx) = mpsc::channel();
        ler_linhas(Cursor::new(entrada), &tx);
        drop(tx);
        rx.iter().collect()
    }

    #[test]
    fn linhas_inteiras_passam_e_a_parcial_nao() {
        let e = eventos(b"{\"a\":1}\n\nfim sem lf".to_vec());
        assert!(matches!(&e[0], Evento::Linha(l) if l == b"{\"a\":1}"));
        assert!(matches!(&e[1], Evento::Linha(l) if l.is_empty()));
        assert!(matches!(e[2], Evento::Fim));
        assert_eq!(e.len(), 3);
    }

    #[test]
    fn linha_grande_e_descartada_e_a_seguinte_passa() {
        let mut entrada = vec![b'x'; TAM_ATUAL * 3];
        entrada.extend_from_slice(b"\n{\"b\":2}\n");
        let e = eventos(entrada);
        assert!(matches!(e[0], Evento::Grande));
        assert!(matches!(&e[1], Evento::Linha(l) if l == b"{\"b\":2}"));
        assert!(matches!(e[2], Evento::Fim));
    }

    #[test]
    fn linha_no_limite_exato_passa() {
        let mut entrada = vec![b'x'; TAM_ATUAL];
        entrada.push(b'\n');
        let e = eventos(entrada);
        assert!(matches!(&e[0], Evento::Linha(l) if l.len() == TAM_ATUAL));
    }

    #[test]
    fn erro_guarda_a_ultima_linha_curta_e_sem_controle() {
        let d = Mutex::new(String::new());
        let texto = format!("primeira\n\x1b[31mmais {}\x07\n\n", "z".repeat(300));
        guardar_erro(Cursor::new(texto.into_bytes()), &d);
        let g = d.lock().unwrap();
        assert!(g.starts_with("[31mmais z"), "{g}");
        assert_eq!(g.chars().count(), ERRO_MAX);
        assert!(!g.chars().any(char::is_control));
    }
}
