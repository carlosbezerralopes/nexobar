//! Um comando curto com prazo: `ssh ... atual`, `ssh ... confirmar`, `rsync`.
//!
//! O stdout é lido numa thread, até `limite` bytes; o stderr, em outra, só para guardar a última
//! linha (curta e sem controles), como na [sessão](crate::sessao). O chamador espera em fatias
//! e recebe uma chamada a cada fatia (o cão de guarda do central bate nela). Esgotado o prazo,
//! passado o limite ou com a saída já completa, o processo é morto e recolhido pelo handle. Nenhuma
//! thread é esperada sem prazo: um neto (o master do `ControlPersist`, um `ProxyCommand`) pode
//! segurar um pipe aberto.

use crate::sessao::guardar_erro;
use std::io::{self, BufReader, Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Fatia da espera.
pub const FATIA: Duration = Duration::from_millis(100);

/// Espera pela saída do processo depois que o stdout fechou ou a resposta ficou completa.
const ESPERA_SAIDA: Duration = Duration::from_secs(2);

/// Espera pelo fim da thread do stderr depois que o processo saiu.
const ESPERA_ERRO: Duration = Duration::from_millis(200);

/// Tamanho de cada leitura do stdout.
const BLOCO: usize = 16 * 1024;

/// Windows: o processo não abre janela de console.
#[cfg(windows)]
const SEM_JANELA: u32 = 0x0800_0000;

/// Como o comando terminou.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saida {
    /// O stdout, até o limite.
    pub stdout: Vec<u8>,
    /// O stdout passou do limite: o processo foi morto e `stdout` está truncado.
    pub excedeu: bool,
    /// O prazo acabou antes do fim: o processo foi morto.
    pub prazo_esgotado: bool,
    /// O chamador declarou a resposta completa antes do fim do stdout.
    pub pronto: bool,
    /// Código de saída. `None`: morto por sinal ou pelo próprio módulo.
    pub codigo: Option<i32>,
    /// Última linha não vazia do stderr, até 200 caracteres, sem controles.
    pub erro: String,
}

impl Saida {
    /// Motivo curto de uma falha: a última linha do stderr ou o código de saída.
    pub fn motivo(&self) -> String {
        if self.prazo_esgotado {
            return "sem resposta no prazo".to_string();
        }
        if self.excedeu {
            return "resposta acima do limite".to_string();
        }
        if !self.erro.is_empty() {
            return self.erro.clone();
        }
        match self.codigo {
            Some(c) => format!("saiu com código {c}"),
            None => "encerrado por sinal".to_string(),
        }
    }
}

enum Pedaco {
    Dados(Vec<u8>),
    Fim,
}

/// Executa `c` com o stdin `entrada` (ou nulo), até `prazo`.
///
/// - `limite`: teto do stdout; passou, o processo morre e `excedeu` fica verdadeiro.
/// - `pronto`: chamado a cada pedaço do stdout; `true` encerra a espera (o processo ganha
///   [`ESPERA_SAIDA`] para sair sozinho e depois é morto).
/// - `a_cada_fatia`: chamado ao menos a cada [`FATIA`] enquanto o processo roda.
///
/// Erro só quando o processo não inicia.
pub fn executar(
    c: &mut Command,
    entrada: Option<Vec<u8>>,
    limite: usize,
    prazo: Duration,
    pronto: &dyn Fn(&[u8]) -> bool,
    a_cada_fatia: &mut dyn FnMut(),
) -> io::Result<Saida> {
    let inicio = Instant::now();
    c.stdin(if entrada.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(SEM_JANELA);
    }
    let mut filho = c.spawn()?;
    if let (Some(dados), Some(mut stdin)) = (entrada, filho.stdin.take()) {
        // Escritor solto: se o processo não lê, a escrita falha quando ele morre.
        let _ = thread::Builder::new()
            .name("unico-stdin".to_string())
            .stack_size(64 * 1024)
            .spawn(move || {
                let _ = stdin.write_all(&dados);
            });
    }
    let erro = Arc::new(Mutex::new(String::new()));
    let mut erro_fim: Option<Receiver<()>> = None;
    if let Some(e) = filho.stderr.take() {
        let destino = Arc::clone(&erro);
        let (tx, rx) = mpsc::channel();
        erro_fim = Some(rx);
        let _ = thread::Builder::new()
            .name("unico-stderr".to_string())
            .stack_size(64 * 1024)
            .spawn(move || {
                guardar_erro(BufReader::new(e), &destino);
                let _ = tx.send(());
            });
    }
    let (tx, rx) = mpsc::sync_channel::<Pedaco>(4);
    if let Some(mut saida) = filho.stdout.take() {
        let _ = thread::Builder::new()
            .name("unico-stdout".to_string())
            .stack_size(64 * 1024)
            .spawn(move || {
                let mut buf = vec![0u8; BLOCO];
                loop {
                    match saida.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if tx.send(Pedaco::Dados(buf[..n].to_vec())).is_err() {
                                return;
                            }
                        }
                    }
                }
                let _ = tx.send(Pedaco::Fim);
            });
    } else {
        let _ = tx.send(Pedaco::Fim);
    }

    let mut r = Saida {
        stdout: Vec::new(),
        excedeu: false,
        prazo_esgotado: false,
        pronto: false,
        codigo: None,
        erro: String::new(),
    };
    let mut fim = false;
    loop {
        a_cada_fatia();
        let resta = prazo.saturating_sub(inicio.elapsed());
        if resta.is_zero() {
            r.prazo_esgotado = true;
            break;
        }
        match rx.recv_timeout(FATIA.min(resta)) {
            Ok(Pedaco::Dados(d)) => {
                if r.stdout.len() + d.len() > limite {
                    let cabe = limite - r.stdout.len();
                    r.stdout.extend_from_slice(&d[..cabe]);
                    r.excedeu = true;
                    break;
                }
                r.stdout.extend_from_slice(&d);
                if pronto(&r.stdout) {
                    r.pronto = true;
                    break;
                }
            }
            Ok(Pedaco::Fim) | Err(RecvTimeoutError::Disconnected) => {
                fim = true;
                break;
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
    drop(rx);
    let espera = if fim || r.pronto {
        ESPERA_SAIDA.min(prazo.saturating_sub(inicio.elapsed()).max(FATIA))
    } else {
        Duration::ZERO
    };
    let status = recolher(&mut filho, espera, a_cada_fatia);
    r.codigo = status.and_then(|s| s.code());
    if let Some(fim_erro) = &erro_fim {
        let _ = fim_erro.recv_timeout(ESPERA_ERRO);
    }
    r.erro = erro.lock().map(|g| g.clone()).unwrap_or_default();
    Ok(r)
}

/// Espera o processo sair por até `espera` e, depois, mata e recolhe.
fn recolher(
    filho: &mut Child,
    espera: Duration,
    a_cada_fatia: &mut dyn FnMut(),
) -> Option<ExitStatus> {
    let fim = Instant::now() + espera;
    loop {
        match filho.try_wait() {
            Ok(Some(s)) => return Some(s),
            Ok(None) if Instant::now() < fim => {
                a_cada_fatia();
                thread::sleep(Duration::from_millis(20));
            }
            _ => break,
        }
    }
    let _ = filho.kill();
    filho.wait().ok()
}

#[cfg(all(test, unix))]
mod testes {
    use super::*;

    fn sh(script: &str) -> Command {
        let mut c = Command::new("/bin/sh");
        c.arg("-c").arg(script);
        c
    }

    fn rodar(script: &str, entrada: Option<&[u8]>, limite: usize, prazo_ms: u64) -> Saida {
        let mut batidas = 0;
        let r = executar(
            &mut sh(script),
            entrada.map(<[u8]>::to_vec),
            limite,
            Duration::from_millis(prazo_ms),
            &|b: &[u8]| b.ends_with(b"fim\n"),
            &mut || batidas += 1,
        )
        .unwrap();
        assert!(batidas > 0);
        r
    }

    #[test]
    fn le_tudo_e_o_codigo() {
        let r = rodar("printf abc; echo erro >&2; exit 3", None, 100, 5000);
        assert_eq!(r.stdout, b"abc");
        assert_eq!(r.codigo, Some(3));
        assert_eq!(r.erro, "erro");
        assert!(!r.excedeu && !r.prazo_esgotado);
    }

    #[test]
    fn prazo_mata_o_processo() {
        let t = Instant::now();
        let r = rodar("sleep 30", None, 100, 300);
        assert!(r.prazo_esgotado);
        assert!(t.elapsed() < Duration::from_secs(5));
        assert_eq!(r.motivo(), "sem resposta no prazo");
    }

    #[test]
    fn limite_corta() {
        let r = rodar("yes x", None, 1000, 5000);
        assert!(r.excedeu);
        assert_eq!(r.stdout.len(), 1000);
    }

    #[test]
    fn pronto_nao_espera_o_pipe_fechar() {
        // O neto segura o stdout aberto; a resposta completa encerra a espera.
        let t = Instant::now();
        let r = rodar("printf 'a\\nfim\\n'; sleep 30", None, 100, 10_000);
        assert!(r.pronto);
        assert_eq!(r.stdout, b"a\nfim\n");
        assert!(t.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn entrada_vai_ao_stdin() {
        let r = rodar("cat", Some(b"linha 1\nlinha 2\n"), 100, 5000);
        assert_eq!(r.stdout, b"linha 1\nlinha 2\n");
        assert_eq!(r.codigo, Some(0));
    }
}
