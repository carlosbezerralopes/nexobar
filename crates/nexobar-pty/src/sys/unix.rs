//! Pty do Unix (Linux e macOS). Mesmo contrato do ConPTY (`windows.rs`), com as ordens abaixo.
//!
//! 1. O pty vem de `posix_openpt` com `O_CLOEXEC` atômico: outra thread que dispare uma CLI
//!    nunca herda o master. Sem `forkpty` e sem `fork` manual: o motor tem várias threads, e o
//!    `std::process::Command` já faz o `fork`/`exec` com cuidado. O `pre_exec` só chama
//!    `setsid` e `ioctl(TIOCSCTTY)`, ambos seguros em handler pós-`fork`.
//! 2. O cliente nasce líder de sessão e de grupo (`setsid`): o pgid é o pid. `matar` envia
//!    `SIGKILL` ao grupo. Descendente que chame `setsid` por conta própria escapa do grupo
//!    (limite do mecanismo, igual ao de qualquer gerenciador sem cgroup).
//! 3. O pai fecha a cópia dele do slave logo depois do `spawn`. Sem isso a drenagem nunca vê
//!    o fim da saída.
//! 4. A drenagem lê o master com `poll` e uma flag de parada: um descendente fora do grupo que
//!    segure o slave não prende o encerramento. `EIO` (slave fechado) vale como fim do fluxo.
//! 5. Encerramento: mata o grupo, colhe a raiz (até 2 s), fecha a entrada, para e junta a
//!    drenagem, sai do registro.
//! 6. O pgid fica num `Mutex<Option<i32>>`, zerado sob o lock quando a sessão fecha. Corrida
//!    residual (a mesma do `nexobar-ia`): se a raiz já foi colhida pelo `try_wait` e o grupo
//!    está vazio, um `Pty::encerrar` concorrente sinalizaria um pid que poderia ter outro dono;
//!    com o grupo ainda vivo, o pid fica reservado e o sinal é seguro.

use crate::{
    Acao, Cancelamento, Consulta, ErroPty, Observador, PEDIDO_USAGE, PRAZO_MAXIMO, Pty,
    SAIDA_MAXIMA, TAMANHO,
};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const PASSO: Duration = Duration::from_millis(20);
const ESPERA_DA_RAIZ: Duration = Duration::from_secs(2);
const ESPERA_DO_POLL_MS: libc::c_int = 50;

/// Grupo de uma consulta. O registro guarda um `Arc`.
#[derive(Debug, Default)]
pub(crate) struct Trabalho {
    pgid: Mutex<Option<i32>>,
}

impl Trabalho {
    fn definir(&self, pgid: i32) {
        *self.pgid.lock().unwrap_or_else(PoisonError::into_inner) = Some(pgid);
    }

    /// Mata o grupo. Sem grupo (ainda não criado ou já liberado), não faz nada.
    pub(crate) fn matar(&self, _codigo: u32) {
        let g = self.pgid.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(pgid) = *g {
            // SAFETY: `kill` com pid negativo sinaliza o grupo; o lock impede que o pgid seja
            // liberado durante a chamada.
            unsafe { libc::kill(-pgid, libc::SIGKILL) };
        }
    }

    /// Mata o grupo e libera o pgid, sob o mesmo lock.
    fn matar_e_liberar(&self) {
        let mut g = self.pgid.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(pgid) = g.take() {
            // SAFETY: idem `matar`.
            unsafe { libc::kill(-pgid, libc::SIGKILL) };
        }
    }
}

/// Sem grupo próprio: o `nexobar-ia` usa `process_group(0)` e `kill` no próprio spawn.
#[derive(Debug)]
pub(crate) struct Grupo;

impl Grupo {
    pub(crate) fn novo() -> Self {
        Self
    }

    pub(crate) fn adotar(&self, _filho: &Child) -> io::Result<()> {
        Ok(())
    }

    pub(crate) fn matar(&self) -> bool {
        false
    }
}

#[derive(Debug, Default)]
struct Drenagem {
    novos: Vec<u8>,
    total: usize,
    excedeu: bool,
    erro: Option<io::Error>,
}

struct Sessao<'a> {
    pty: &'a Pty,
    id: u64,
    trabalho: Arc<Trabalho>,
    filho: Option<Child>,
    entrada: Option<File>,
    parar: Arc<AtomicBool>,
    dreno: Option<JoinHandle<()>>,
    drenagem: Arc<Mutex<Drenagem>>,
}

pub(crate) fn consultar<O: Observador>(
    pty: &Pty,
    consulta: &Consulta,
    observador: &mut O,
    cancelamento: &Cancelamento,
) -> Result<O::Saida, ErroPty> {
    let inicio = Instant::now();
    let prazo = consulta.prazo.min(PRAZO_MAXIMO);
    if pty.foi_encerrado() {
        return Err(ErroPty::Encerrado);
    }
    let trabalho = Arc::new(Trabalho::default());
    let id = pty.registrar(Arc::clone(&trabalho))?;
    let mut sessao = Sessao {
        pty,
        id,
        trabalho,
        filho: None,
        entrada: None,
        parar: Arc::new(AtomicBool::new(false)),
        dreno: None,
        drenagem: Arc::default(),
    };
    sessao.conversar(consulta, observador, cancelamento, inicio, prazo)
}

fn erro_c(r: libc::c_int) -> io::Result<libc::c_int> {
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(r)
    }
}

/// Abre o par master/slave com `CLOEXEC` e o tamanho do terminal.
fn abrir_pty() -> io::Result<(OwnedFd, OwnedFd)> {
    // SAFETY: chamadas simples de libc; cada retorno é verificado e o fd novo tem posse única.
    unsafe {
        // A libc da Apple só aceita `O_RDWR | O_NOCTTY` no `posix_openpt` (EINVAL com outras
        // flags): fora do Linux, o `CLOEXEC` vem do `fcntl` logo abaixo, com janela não atômica.
        #[cfg(target_os = "linux")]
        let flags = libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC;
        #[cfg(not(target_os = "linux"))]
        let flags = libc::O_RDWR | libc::O_NOCTTY;
        let m = erro_c(libc::posix_openpt(flags))?;
        let master = OwnedFd::from_raw_fd(m);
        erro_c(libc::grantpt(m))?;
        erro_c(libc::unlockpt(m))?;
        erro_c(libc::fcntl(m, libc::F_SETFD, libc::FD_CLOEXEC))?;
        let nome = nome_do_slave(m)?;
        let s = erro_c(libc::open(
            nome.as_ptr().cast(),
            libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC,
        ))?;
        let slave = OwnedFd::from_raw_fd(s);
        let tamanho = libc::winsize {
            ws_row: TAMANHO.1,
            ws_col: TAMANHO.0,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        erro_c(libc::ioctl(m, libc::TIOCSWINSZ as _, &tamanho))?;
        Ok((master, slave))
    }
}

/// Caminho do slave, com terminador. Linux: `ptsname_r`. Outros: `ptsname` (estático, por isso
/// serializado por um lock) copiado de imediato.
#[cfg(target_os = "linux")]
unsafe fn nome_do_slave(m: libc::c_int) -> io::Result<Vec<u8>> {
    let mut nome = [0 as libc::c_char; 256];
    // SAFETY: buffer local com o tamanho informado.
    let r = unsafe { libc::ptsname_r(m, nome.as_mut_ptr(), nome.len()) };
    if r != 0 {
        return Err(io::Error::from_raw_os_error(r));
    }
    // SAFETY: `ptsname_r` terminou a cadeia em zero dentro do buffer.
    Ok(unsafe { std::ffi::CStr::from_ptr(nome.as_ptr()) }
        .to_bytes_with_nul()
        .to_vec())
}

#[cfg(not(target_os = "linux"))]
unsafe fn nome_do_slave(m: libc::c_int) -> io::Result<Vec<u8>> {
    static TRAVA: Mutex<()> = Mutex::new(());
    let _g = TRAVA.lock().unwrap_or_else(PoisonError::into_inner);
    // SAFETY: o retorno é verificado e copiado antes de soltar o lock.
    let p = unsafe { libc::ptsname(m) };
    if p.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: cadeia terminada em zero devolvida por `ptsname`.
    Ok(unsafe { std::ffi::CStr::from_ptr(p) }
        .to_bytes_with_nul()
        .to_vec())
}

fn definir_nao_bloqueante(fd: &OwnedFd) -> io::Result<()> {
    // SAFETY: fd vivo; só altera as flags de status do arquivo.
    unsafe {
        let f = erro_c(libc::fcntl(fd.as_raw_fd(), libc::F_GETFL))?;
        erro_c(libc::fcntl(
            fd.as_raw_fd(),
            libc::F_SETFL,
            f | libc::O_NONBLOCK,
        ))?;
    }
    Ok(())
}

impl Sessao<'_> {
    fn conversar<O: Observador>(
        &mut self,
        consulta: &Consulta,
        observador: &mut O,
        cancelamento: &Cancelamento,
        inicio: Instant,
        prazo: Duration,
    ) -> Result<O::Saida, ErroPty> {
        let (master, slave) = abrir_pty().map_err(ErroPty::Io)?;
        let mut cmd = Command::new(&consulta.programa);
        cmd.args(&consulta.argumentos)
            .current_dir(&consulta.pasta)
            .env_clear()
            .envs(crate::ambiente(
                std::env::vars_os(),
                consulta.config_dir.as_deref(),
            ));
        let por = |fd: &OwnedFd| fd.try_clone().map(Stdio::from);
        cmd.stdin(por(&slave).map_err(ErroPty::Io)?)
            .stdout(por(&slave).map_err(ErroPty::Io)?)
            .stderr(por(&slave).map_err(ErroPty::Io)?);
        // SAFETY: o gancho só chama `setsid` e `ioctl`, ambos async-signal-safe. O fd 0 é o
        // slave. `TIOCSCTTY` falho não aborta: o cliente segue sem terminal de controle.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() < 0 {
                    return Err(io::Error::last_os_error());
                }
                libc::ioctl(0, libc::TIOCSCTTY as _, 0);
                Ok(())
            });
        }
        let filho = cmd.spawn().map_err(ErroPty::Inicio)?;
        // O `Command` guarda cópias do slave: solta tudo para a drenagem ver o fim.
        drop(cmd);
        drop(slave);
        let pid = i32::try_from(filho.id())
            .map_err(|_| ErroPty::Io(io::Error::other("pid fora da faixa")))?;
        self.trabalho.definir(pid);
        self.filho = Some(filho);

        definir_nao_bloqueante(&master).map_err(ErroPty::Io)?;
        let leitura = File::from(master.try_clone().map_err(ErroPty::Io)?);
        self.entrada = Some(File::from(master));
        self.drenar(leitura)?;

        let interromper = |pty: &Pty| -> Option<ErroPty> {
            if cancelamento.cancelado() {
                Some(ErroPty::Cancelado)
            } else if pty.foi_encerrado() {
                Some(ErroPty::Encerrado)
            } else if inicio.elapsed() >= prazo {
                Some(ErroPty::Prazo)
            } else {
                None
            }
        };
        let relogio = Instant::now();
        let mut pedido_enviado = false;
        loop {
            if let Some(e) = interromper(self.pty) {
                return Err(e);
            }
            let novos = {
                let mut d = self.drenagem.lock().unwrap_or_else(PoisonError::into_inner);
                if d.excedeu {
                    return Err(ErroPty::SaidaExcedida);
                }
                if let Some(e) = d.erro.take() {
                    return Err(ErroPty::Io(e));
                }
                std::mem::take(&mut d.novos)
            };
            match observador.observar(&novos, relogio.elapsed()) {
                Acao::Esperar => {}
                Acao::Concluir(valor) => return Ok(valor),
                Acao::Bloquear(motivo) => return Err(ErroPty::Bloqueado(motivo)),
                Acao::PedirUsage => {
                    if pedido_enviado {
                        return Err(ErroPty::PedidoRepetido);
                    }
                    pedido_enviado = true;
                    self.escrever(PEDIDO_USAGE, inicio, prazo)?;
                }
            }
            if self
                .filho
                .as_mut()
                .is_some_and(|f| matches!(f.try_wait(), Ok(Some(_))))
            {
                // `encerrar` e o cancelamento matam o grupo: a causa é a deles, não a saída
                // espontânea do cliente.
                return Err(interromper(self.pty).unwrap_or(ErroPty::ClienteEncerrou));
            }
            std::thread::sleep(PASSO);
        }
    }

    /// Escreve o pedido no master (não bloqueante), com o prazo da consulta.
    fn escrever(&mut self, bytes: &[u8], inicio: Instant, prazo: Duration) -> Result<(), ErroPty> {
        let entrada = self.entrada.as_mut().ok_or(ErroPty::ClienteEncerrou)?;
        let mut falta = bytes;
        while !falta.is_empty() {
            match entrada.write(falta) {
                Ok(0) => break,
                Ok(n) => falta = &falta[n..],
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    if inicio.elapsed() >= prazo {
                        return Err(ErroPty::Prazo);
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e) => {
                    return Err(ErroPty::Io(io::Error::new(
                        e.kind(),
                        "entrada do cliente fechada",
                    )));
                }
            }
        }
        Ok(())
    }

    /// Thread de drenagem: lê o master com `poll` até a flag de parada ou o fim do fluxo, e
    /// continua descartando depois do limite (o cliente nunca bloqueia na escrita).
    fn drenar(&mut self, mut arquivo: File) -> Result<(), ErroPty> {
        let drenagem = Arc::clone(&self.drenagem);
        let parar = Arc::clone(&self.parar);
        let dreno = std::thread::Builder::new()
            .name("nexobar-pty-dreno".into())
            .spawn(move || {
                let mut buffer = vec![0u8; 16 * 1024];
                while !parar.load(Ordering::SeqCst) {
                    let mut p = libc::pollfd {
                        fd: arquivo.as_raw_fd(),
                        events: libc::POLLIN,
                        revents: 0,
                    };
                    // SAFETY: um `pollfd` válido e vivo durante a chamada.
                    let r = unsafe { libc::poll(&mut p, 1, ESPERA_DO_POLL_MS) };
                    if r < 0 {
                        if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                            continue;
                        }
                        break;
                    }
                    if r == 0 {
                        continue;
                    }
                    match arquivo.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(n) => {
                            let mut d = drenagem.lock().unwrap_or_else(PoisonError::into_inner);
                            d.total = d.total.saturating_add(n);
                            if d.total > SAIDA_MAXIMA {
                                d.excedeu = true;
                                d.novos = Vec::new();
                            } else {
                                d.novos.extend_from_slice(&buffer[..n]);
                            }
                        }
                        Err(e)
                            if matches!(
                                e.kind(),
                                io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                            ) => {}
                        // Linux: slave fechado em todos os processos.
                        Err(e) if e.raw_os_error() == Some(libc::EIO) => break,
                        Err(e) => {
                            let mut d = drenagem.lock().unwrap_or_else(PoisonError::into_inner);
                            d.erro.get_or_insert(e);
                            break;
                        }
                    }
                }
            })
            .map_err(ErroPty::Io)?;
        self.dreno = Some(dreno);
        Ok(())
    }

    /// Solta tudo na ordem do C#.
    fn fechar(&mut self) {
        self.trabalho.matar_e_liberar();
        if let Some(filho) = self.filho.as_mut() {
            let limite = Instant::now() + ESPERA_DA_RAIZ;
            while matches!(filho.try_wait(), Ok(None)) && Instant::now() < limite {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        self.entrada = None;
        self.parar.store(true, Ordering::SeqCst);
        if let Some(dreno) = self.dreno.take() {
            let _ = dreno.join();
        }
        self.filho = None;
        self.pty.remover(self.id);
    }
}

impl Drop for Sessao<'_> {
    fn drop(&mut self) {
        self.fechar();
    }
}
