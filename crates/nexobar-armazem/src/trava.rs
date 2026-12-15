//! Trava de instância única (`servico.lock`) e trava por cliente de IA (`ia.<cliente>.lock`).
//!
//! POSIX: `File::try_lock`, que a biblioteca padrão implementa com `flock(LOCK_EX|LOCK_NB)`.
//! Windows: abertura com `dwShareMode` 0, como o contrato pede. O sistema solta a trava quando
//! o processo morre. O arquivo de trava não guarda PID e nunca é apagado: apagar um arquivo
//! travado deixa dois processos com "a trava" em inodes diferentes.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

/// Falha ao pegar uma trava.
#[derive(Debug)]
pub enum ErroTrava {
    /// Outro processo segura a trava.
    EmUso,
    /// Falha de E/S que não é "em uso" (pasta ausente, acesso negado).
    Io(io::Error),
}

impl std::fmt::Display for ErroTrava {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmUso => f.write_str("trava em uso por outro processo"),
            Self::Io(e) => write!(f, "falha ao abrir a trava: {e}"),
        }
    }
}

impl std::error::Error for ErroTrava {}

/// Trava mantida. Solta ao cair (`Drop`) ou quando o processo morre.
///
/// No POSIX, o `flock` pertence à descrição do arquivo aberto, não ao fd. Um filho entre o
/// `fork` e o `exec` (outro fio do processo lançando um processo) herda a descrição, e o
/// `close` do pai não solta a trava até o filho dar `exec`. Por isso o `Drop` chama `unlock`
/// antes do `close`: a trava sai no ato, com ou sem filho segurando o fd.
#[derive(Debug)]
pub struct Trava {
    #[cfg_attr(windows, allow(dead_code))]
    arquivo: File,
}

impl Drop for Trava {
    fn drop(&mut self) {
        // No Windows, a trava é o `dwShareMode` 0 do handle: fechar o handle a solta.
        #[cfg(not(windows))]
        let _ = self.arquivo.unlock();
    }
}

#[cfg(windows)]
fn abrir(caminho: &Path) -> Result<File, ErroTrava> {
    use std::os::windows::fs::OpenOptionsExt;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(caminho)
        .map_err(|e| {
            if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION) {
                ErroTrava::EmUso
            } else {
                ErroTrava::Io(e)
            }
        })
}

#[cfg(not(windows))]
fn abrir(caminho: &Path) -> Result<File, ErroTrava> {
    use std::fs::TryLockError;
    let mut o = OpenOptions::new();
    o.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let f = o.open(caminho).map_err(ErroTrava::Io)?;
    match f.try_lock() {
        Ok(()) => Ok(f),
        Err(TryLockError::WouldBlock) => Err(ErroTrava::EmUso),
        Err(TryLockError::Error(e)) => Err(ErroTrava::Io(e)),
    }
}

impl Trava {
    /// Tenta pegar a trava sem esperar.
    pub fn tentar(caminho: &Path) -> Result<Self, ErroTrava> {
        abrir(caminho).map(|arquivo| Self { arquivo })
    }

    /// Espera a trava até `prazo`, com espera crescente entre 10 ms e 250 ms. Passado o prazo,
    /// devolve `EmUso`. Prazo zero tenta uma vez.
    pub fn esperar(caminho: &Path, prazo: Duration) -> Result<Self, ErroTrava> {
        let limite = Instant::now() + prazo;
        let mut espera = Duration::from_millis(10);
        loop {
            match Self::tentar(caminho) {
                Err(ErroTrava::EmUso) => {
                    let agora = Instant::now();
                    if agora >= limite {
                        return Err(ErroTrava::EmUso);
                    }
                    std::thread::sleep(espera.min(limite - agora));
                    espera = (espera * 2).min(Duration::from_millis(250));
                }
                outro => return outro,
            }
        }
    }
}

/// `pid` gravado no `estado.json`, para a mensagem "serviço já em execução (pid N)". No Windows
/// a segunda instância não abre o `servico.lock`, então o `estado.json` é a fonte. `None` se o
/// arquivo falta ou não é válido.
pub fn pid_do_servico(estado_json: &Path) -> Option<i64> {
    use nexobar_contrato::estado::Estado;
    use nexobar_contrato::leitura::ler;
    let bytes = crate::atomico::ler_limitado(estado_json, 64 * 1024).ok()?;
    let estado: Estado = ler(&bytes, true, Some(64 * 1024)).ok()?;
    (estado.pid > 0).then_some(estado.pid)
}
