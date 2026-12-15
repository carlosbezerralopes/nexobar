//! ConPTY. Porta de `windows/app/ClaudeConPty.cs`; cada ordem abaixo corrige uma falha medida no
//! C# (`windows/docs/CLAUDE-CONPTY.md`).
//!
//! 1. Job com `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` antes de tudo, já no registro do [`Pty`].
//! 2. Pipes sem herança; ConPTY 160×80 com os lados do terminal.
//! 3. `CreateProcessW` suspenso, sem herdar handles, com `STARTF_USESTDHANDLES` e handles nulos:
//!    o cliente não herda os fluxos redirecionados do pai.
//! 4. Os lados do terminal só fecham depois do `CreateProcessW`.
//! 5. O processo entra no Job antes do `ResumeThread`: nenhum descendente nasce fora dele.
//! 6. A drenagem começa antes da retomada e continua depois de erro ou do limite, até o fim do
//!    pipe. Sem isso, o `ClosePseudoConsole` anterior ao Windows 11 24H2 trava no flush.
//! 7. Encerramento: mata o Job, espera a raiz até 2 s, fecha a entrada, fecha a saída se a
//!    drenagem não começou, fecha o ConPTY, espera a drenagem, solta o resto e sai do registro.

use crate::{
    Acao, Cancelamento, Consulta, ErroPty, Observador, PEDIDO_USAGE, PRAZO_MAXIMO, Pty,
    SAIDA_MAXIMA, TAMANHO,
};
use std::ffi::{OsStr, c_void};
use std::fs::File;
use std::io::{self, Read, Write};
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Console::{COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    OpenThread, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, ResumeThread,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, THREAD_SUSPEND_RESUME, TerminateProcess,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

const PASSO: Duration = Duration::from_millis(20);
const ESPERA_DA_RAIZ_MS: u32 = 2000;

/// Job de uma consulta. O registro guarda um `Arc`: o handle só fecha quando a consulta e o
/// registro o soltam, então [`Pty::encerrar`] nunca mata um handle já reaproveitado.
#[derive(Debug)]
pub(crate) struct Trabalho {
    job: OwnedHandle,
}

impl Trabalho {
    fn novo() -> io::Result<Self> {
        // SAFETY: atributos e nome nulos são aceitos; o retorno é verificado.
        let bruto = unsafe { CreateJobObjectW(null(), null()) };
        if bruto.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: handle novo e válido, posse única.
        let job = unsafe { OwnedHandle::from_raw_handle(bruto) };
        // SAFETY: estrutura de dados simples; zero é um valor válido para todos os campos.
        let mut limites: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
        limites.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: ponteiro e tamanho da estrutura local, que vive durante a chamada.
        let ok = unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limites).cast::<c_void>(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { job })
    }

    /// Mata todos os processos do Job. Falha ignorada: o Job pode já estar vazio.
    pub(crate) fn matar(&self, codigo: u32) {
        // SAFETY: o handle vive enquanto `self` vive.
        unsafe { TerminateJobObject(self.job.as_raw_handle(), codigo) };
    }
}

/// Job de um processo sem terminal (CLIs de IA do `nexobar-ia`): criado antes, processo
/// suspenso, adotado, retomado. Fechar o `Grupo` mata a árvore (kill-on-close).
#[derive(Debug)]
pub(crate) struct Grupo {
    trabalho: Option<Trabalho>,
}

impl Grupo {
    pub(crate) fn novo() -> Self {
        Self {
            trabalho: Trabalho::novo().ok(),
        }
    }

    /// `dwCreationFlags` que o processo deve levar: suspenso, se há Job para adotá-lo.
    pub(crate) fn flags_de_criacao(&self) -> u32 {
        if self.trabalho.is_some() {
            CREATE_SUSPENDED
        } else {
            0
        }
    }

    /// Põe o processo no Job e o retoma. Sem Job, não faz nada.
    pub(crate) fn adotar(&self, filho: &std::process::Child) -> io::Result<()> {
        let Some(t) = &self.trabalho else {
            return Ok(());
        };
        // SAFETY: ambos os handles vivem durante a chamada (o `Child` é dono do processo).
        if unsafe { AssignProcessToJobObject(t.job.as_raw_handle(), filho.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        retomar_threads(filho.id())
    }

    /// Mata a árvore. `false` quando não há Job (o chamador usa outro meio).
    pub(crate) fn matar(&self) -> bool {
        match &self.trabalho {
            Some(t) => {
                t.matar(1);
                true
            }
            None => false,
        }
    }
}

/// Retoma as threads do processo recém-criado e suspenso (a `std` não expõe a thread inicial).
fn retomar_threads(pid: u32) -> io::Result<()> {
    // SAFETY: instantâneo de threads; o handle é fechado abaixo.
    let foto = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if foto == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: estrutura simples; `dwSize` é preenchido antes do uso.
    let mut e: THREADENTRY32 = unsafe { zeroed() };
    e.dwSize = size_of::<THREADENTRY32>() as u32;
    let mut retomadas = 0u32;
    // SAFETY: `foto` é válido e `e` tem o tamanho informado.
    let mut tem = unsafe { Thread32First(foto, &mut e) } != 0;
    while tem {
        if e.th32OwnerProcessID == pid {
            // SAFETY: abre a thread só para retomar; o handle é fechado em seguida.
            let t = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, e.th32ThreadID) };
            if !t.is_null() {
                // SAFETY: handle válido da thread.
                if unsafe { ResumeThread(t) } != u32::MAX {
                    retomadas += 1;
                }
                // SAFETY: handle aberto acima.
                unsafe { CloseHandle(t) };
            }
        }
        // SAFETY: mesmos ponteiros válidos.
        tem = unsafe { Thread32Next(foto, &mut e) } != 0;
    }
    // SAFETY: handle do instantâneo.
    unsafe { CloseHandle(foto) };
    if retomadas == 0 {
        return Err(io::Error::other("nenhuma thread do processo foi retomada"));
    }
    Ok(())
}

/// Saída drenada, partilhada entre a thread de leitura e quem consulta.
#[derive(Debug, Default)]
struct Drenagem {
    novos: Vec<u8>,
    total: usize,
    excedeu: bool,
    erro: Option<io::Error>,
}

/// Lista de atributos do `STARTUPINFOEXW`, com memória alinhada.
struct ListaAtributos {
    memoria: Vec<usize>,
    iniciada: bool,
}

impl ListaAtributos {
    fn ponteiro(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.memoria.as_mut_ptr().cast()
    }
}

impl Drop for ListaAtributos {
    fn drop(&mut self) {
        if self.iniciada {
            // SAFETY: lista iniciada por `InitializeProcThreadAttributeList` e ainda viva.
            unsafe { DeleteProcThreadAttributeList(self.ponteiro()) };
        }
    }
}

/// Recursos de uma consulta, soltos na ordem do C# por [`Sessao::fechar`].
struct Sessao<'a> {
    pty: &'a Pty,
    id: u64,
    trabalho: Arc<Trabalho>,
    entrada_terminal: Option<OwnedHandle>,
    entrada: Option<File>,
    saida_terminal: Option<OwnedHandle>,
    saida: Option<OwnedHandle>,
    console: Option<HPCON>,
    atributos: Option<ListaAtributos>,
    processo: Option<OwnedHandle>,
    thread: Option<OwnedHandle>,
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
    let trabalho = Arc::new(Trabalho::novo().map_err(ErroPty::Io)?);
    let id = pty.registrar(Arc::clone(&trabalho))?;
    let mut sessao = Sessao {
        pty,
        id,
        trabalho,
        entrada_terminal: None,
        entrada: None,
        saida_terminal: None,
        saida: None,
        console: None,
        atributos: None,
        processo: None,
        thread: None,
        dreno: None,
        drenagem: Arc::default(),
    };
    // A sessão solta tudo ao cair, também depois de pânico do observador.
    sessao.conversar(consulta, observador, cancelamento, inicio, prazo)
}

fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let mut leitura: HANDLE = null_mut();
    let mut escrita: HANDLE = null_mut();
    // SAFETY: ponteiros para locais; atributos nulos tornam os handles não herdáveis.
    if unsafe { CreatePipe(&mut leitura, &mut escrita, null(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: handles novos e válidos, posse única.
    Ok(unsafe {
        (
            OwnedHandle::from_raw_handle(leitura),
            OwnedHandle::from_raw_handle(escrita),
        )
    })
}

fn largo(texto: &OsStr) -> Vec<u16> {
    texto.encode_wide().chain(std::iter::once(0)).collect()
}

fn bloco_de_ambiente(config_dir: Option<&std::path::Path>) -> Vec<u16> {
    let mut bloco = Vec::new();
    for (chave, valor) in crate::ambiente(std::env::vars_os(), config_dir) {
        bloco.extend(chave.encode_wide());
        bloco.push(u16::from(b'='));
        bloco.extend(valor.encode_wide());
        bloco.push(0);
    }
    if bloco.is_empty() {
        bloco.push(0);
    }
    bloco.push(0);
    bloco
}

fn finalizado(processo: &OwnedHandle) -> bool {
    // SAFETY: handle vivo enquanto a sessão vive.
    unsafe { WaitForSingleObject(processo.as_raw_handle(), 0) == WAIT_OBJECT_0 }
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
        let (entrada_terminal, entrada) = pipe().map_err(ErroPty::Io)?;
        let entrada_terminal = self
            .entrada_terminal
            .insert(entrada_terminal)
            .as_raw_handle();
        self.entrada = Some(File::from(entrada));
        let (saida, saida_terminal) = pipe().map_err(ErroPty::Io)?;
        self.saida = Some(saida);
        let saida_terminal = self.saida_terminal.insert(saida_terminal).as_raw_handle();

        let mut console: HPCON = 0;
        let tamanho = COORD {
            X: TAMANHO.0 as i16,
            Y: TAMANHO.1 as i16,
        };
        // SAFETY: handles vivos; `console` é local.
        let hr = unsafe {
            CreatePseudoConsole(tamanho, entrada_terminal, saida_terminal, 0, &mut console)
        };
        if hr != 0 {
            return Err(ErroPty::Io(io::Error::other(format!(
                "ConPTY indisponível neste Windows (HRESULT {hr:#010x})"
            ))));
        }
        self.console = Some(console);

        let mut bytes = 0usize;
        // SAFETY: consulta de tamanho com lista nula, como a documentação manda; a falha
        // esperada (buffer insuficiente) é ignorada e o tamanho é conferido abaixo.
        unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut bytes) };
        if bytes == 0 {
            return Err(ErroPty::Io(io::Error::last_os_error()));
        }
        let lista = self.atributos.insert(ListaAtributos {
            memoria: vec![0usize; bytes.div_ceil(size_of::<usize>())],
            iniciada: false,
        });
        // SAFETY: memória própria com pelo menos `bytes` bytes, alinhada a `usize`.
        if unsafe { InitializeProcThreadAttributeList(lista.ponteiro(), 1, 0, &mut bytes) } == 0 {
            return Err(ErroPty::Io(io::Error::last_os_error()));
        }
        lista.iniciada = true;
        // SAFETY: o valor do atributo é o próprio HPCON (não um ponteiro para ele), como no C#.
        let ok = unsafe {
            UpdateProcThreadAttribute(
                lista.ponteiro(),
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                console as *const c_void,
                size_of::<HPCON>(),
                null_mut(),
                null(),
            )
        };
        if ok == 0 {
            return Err(ErroPty::Io(io::Error::last_os_error()));
        }

        // SAFETY: estrutura de dados simples; zero é válido para todos os campos.
        let mut partida: STARTUPINFOEXW = unsafe { zeroed() };
        partida.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        // Handles padrão nulos com STARTF_USESTDHANDLES: o cliente usa só o ConPTY.
        // https://github.com/microsoft/terminal/discussions/15814
        partida.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        partida.lpAttributeList = lista.ponteiro();

        let programa = largo(consulta.programa.as_os_str());
        let mut linha = largo(&crate::linha_de_comando(
            std::iter::once(consulta.programa.as_os_str())
                .chain(consulta.argumentos.iter().map(|a| a.as_os_str())),
        ));
        let ambiente = bloco_de_ambiente(consulta.config_dir.as_deref());
        let pasta = largo(consulta.pasta.as_os_str());
        // SAFETY: zero é válido para a estrutura de saída.
        let mut criado: PROCESS_INFORMATION = unsafe { zeroed() };
        // SAFETY: todas as cadeias terminam em zero e vivem durante a chamada; a linha é
        // mutável, como a API exige; sem herança de handles.
        let ok = unsafe {
            CreateProcessW(
                programa.as_ptr(),
                linha.as_mut_ptr(),
                null(),
                null(),
                0,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT,
                ambiente.as_ptr().cast::<c_void>(),
                pasta.as_ptr(),
                &raw const partida.StartupInfo,
                &mut criado,
            )
        };
        if ok == 0 {
            return Err(ErroPty::Inicio(io::Error::last_os_error()));
        }
        // SAFETY: handles novos de `CreateProcessW`, posse única.
        let processo = self
            .processo
            .insert(unsafe { OwnedHandle::from_raw_handle(criado.hProcess) })
            .as_raw_handle();
        // SAFETY: idem.
        let thread = self
            .thread
            .insert(unsafe { OwnedHandle::from_raw_handle(criado.hThread) })
            .as_raw_handle();
        // Os lados do terminal ficam abertos até aqui.
        self.entrada_terminal = None;
        self.saida_terminal = None;

        // SAFETY: handles vivos.
        if unsafe { AssignProcessToJobObject(self.trabalho.job.as_raw_handle(), processo) } == 0 {
            let erro = io::Error::last_os_error();
            // SAFETY: handle vivo; o processo ainda está suspenso.
            unsafe { TerminateProcess(processo, 1) };
            return Err(ErroPty::Io(erro));
        }

        self.drenar()?;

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
        if let Some(e) = interromper(self.pty) {
            return Err(e);
        }
        // SAFETY: handle vivo.
        if unsafe { ResumeThread(thread) } == u32::MAX {
            return Err(ErroPty::Io(io::Error::last_os_error()));
        }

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
                    let entrada = self.entrada.as_mut().ok_or(ErroPty::ClienteEncerrou)?;
                    entrada
                        .write_all(PEDIDO_USAGE)
                        .and_then(|()| entrada.flush())
                        .map_err(|e| {
                            ErroPty::Io(io::Error::new(e.kind(), "entrada do cliente fechada"))
                        })?;
                }
            }
            if self.processo.as_ref().is_some_and(finalizado) {
                return Err(ErroPty::ClienteEncerrou);
            }
            std::thread::sleep(PASSO);
        }
    }

    /// Começa a drenagem da saída numa thread própria. Ela lê até o fim do pipe, também depois
    /// de erro ou do limite: só assim o `ClosePseudoConsole` não trava.
    fn drenar(&mut self) -> Result<(), ErroPty> {
        let Some(saida) = self.saida.take() else {
            return Ok(());
        };
        let mut arquivo = File::from(saida);
        let drenagem = Arc::clone(&self.drenagem);
        let dreno = std::thread::Builder::new()
            .name("nexobar-pty-dreno".into())
            .spawn(move || {
                let mut buffer = vec![0u8; 16 * 1024];
                loop {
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
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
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
        // Mata a árvore antes de desmontar o terminal, também filhos que sobraram da raiz.
        self.trabalho.matar(0);
        if let Some(processo) = &self.processo {
            // SAFETY: handle vivo.
            unsafe { WaitForSingleObject(processo.as_raw_handle(), ESPERA_DA_RAIZ_MS) };
        }
        self.entrada = None;
        self.entrada_terminal = None;
        self.saida_terminal = None;
        // Sem drenagem, a saída fecha antes do ConPTY, que senão trava no flush.
        if self.dreno.is_none() {
            self.saida = None;
        }
        if let Some(console) = self.console.take() {
            // SAFETY: HPCON criado nesta sessão e fechado uma vez só.
            unsafe { ClosePseudoConsole(console) };
        }
        if let Some(dreno) = self.dreno.take() {
            let _ = dreno.join();
        }
        self.processo = None;
        self.thread = None;
        self.atributos = None;
        self.pty.remover(self.id);
    }
}

impl Drop for Sessao<'_> {
    fn drop(&mut self) {
        self.fechar();
    }
}
