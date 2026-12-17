//! Leitura do pipe `NexoBar.Sensors.v1` com `GENERIC_READ` apenas, e verificação de que o
//! servidor é o serviço `NexoBarSensors` (mesma regra do `SensorClient.cs`).
//!
//! O handle é assíncrono (`FILE_FLAG_OVERLAPPED`) e a leitura inteira tem prazo ([`PRAZO_LEITURA`]):
//! servidor que conecta e não escreve não trava o laço do motor. A abertura declara o nível de
//! personificação `SECURITY_IDENTIFICATION`, então o servidor não age como o cliente.
//!
//! Não chama `SetNamedPipeHandleState`: com o handle só de leitura ela falha com acesso negado.
//! O pipe já está em modo byte.

use crate::protocolo::{
    EXECUTAVEL_RELATIVO, NOME_CANAL, NOME_SERVICO, TAMANHO_MAXIMO, interpretar, proxima_espera_ms,
};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_NO_DATA,
    ERROR_PIPE_BUSY, ERROR_PIPE_NOT_CONNECTED, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE,
    WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, ReadFile, SECURITY_IDENTIFICATION,
    SECURITY_SQOS_PRESENT,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{GetNamedPipeServerProcessId, WaitNamedPipeW};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfigW,
    QueryServiceStatusEx, SC_HANDLE, SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO,
    SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS_PROCESS,
};
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

/// Limite de tamanho do `QueryServiceConfigW`: o caminho do binário cabe com folga.
const LIMITE_CONFIG_SCM: u32 = 64 * 1024;

/// Prazo total da leitura, depois da abertura. O serviço escreve a amostra de uma vez.
const PRAZO_LEITURA: Duration = Duration::from_millis(500);

/// Quantas vezes a abertura caiu em `ERROR_PIPE_BUSY` (contado só nos testes).
#[cfg(test)]
static OCUPADO_CONTADOS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

struct Alca(HANDLE);

impl Drop for Alca {
    fn drop(&mut self) {
        // SAFETY: o handle foi obtido de CreateFileW/CreateNamedPipeW e é fechado uma vez.
        unsafe { CloseHandle(self.0) };
    }
}

struct Gerenciador(SC_HANDLE);

impl Drop for Gerenciador {
    fn drop(&mut self) {
        // SAFETY: handle obtido de OpenSCManagerW.
        unsafe { CloseServiceHandle(self.0) };
    }
}

struct Servico(SC_HANDLE);

impl Drop for Servico {
    fn drop(&mut self) {
        // SAFETY: handle obtido de OpenServiceW.
        unsafe { CloseServiceHandle(self.0) };
    }
}

fn largo(texto: &str) -> Vec<u16> {
    texto.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Abre o canal só com `GENERIC_READ`. Tenta de novo, pela agenda de [`proxima_espera_ms`], em
/// dois casos: `ERROR_PIPE_BUSY` (outro cliente está no canal) e `ERROR_FILE_NOT_FOUND` (o serviço
/// recria a instância entre um cliente e outro; medido com dois clientes: a janela durou até ~0,5 s).
/// Qualquer outra falha vira `None`.
fn abrir(nome: &[u16], servico_ativo: &impl Fn() -> bool) -> Option<Alca> {
    let mut gasto = 0u32;
    let mut tentativa = 0u32;
    loop {
        // SAFETY: `nome` é UTF-16 terminado em nulo; sem atributos de segurança nem modelo.
        let h = unsafe {
            CreateFileW(
                nome.as_ptr(),
                GENERIC_READ,
                0,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                null_mut(),
            )
        };
        if h != INVALID_HANDLE_VALUE {
            return Some(Alca(h));
        }
        let codigo = std::io::Error::last_os_error().raw_os_error();
        let ocupado = codigo == Some(ERROR_PIPE_BUSY as i32);
        if !ocupado && codigo != Some(ERROR_FILE_NOT_FOUND as i32) {
            return None;
        }
        // Canal ausente só vale a espera se o serviço estiver rodando; parado, devolve na hora.
        if !ocupado && !servico_ativo() {
            return None;
        }
        #[cfg(test)]
        if ocupado {
            OCUPADO_CONTADOS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        let espera = proxima_espera_ms(tentativa, gasto)?;
        if ocupado {
            // SAFETY: mesmo nome UTF-16; o tempo de espera vem da agenda limitada.
            unsafe { WaitNamedPipeW(nome.as_ptr(), espera) };
        } else {
            // WaitNamedPipeW volta na hora quando o canal não existe: a espera é real.
            std::thread::sleep(std::time::Duration::from_millis(u64::from(espera)));
        }
        gasto += espera;
        tentativa += 1;
    }
}

/// Lê o canal até o fim, com a mesma regra do cliente C#: o servidor fecha depois de escrever,
/// o que aparece como `ERROR_BROKEN_PIPE` (fim normal). Acima de [`TAMANHO_MAXIMO`], `None`.
fn ler_canal(
    nome: &[u16],
    verificar: impl Fn(u32) -> bool,
    servico_ativo: impl Fn() -> bool,
) -> Option<Vec<u8>> {
    let h = abrir(nome, &servico_ativo)?;
    let mut pid = 0u32;
    // SAFETY: handle válido e ponteiro para u32 local.
    let ok = unsafe { GetNamedPipeServerProcessId(h.0, &mut pid) };
    if ok == 0 || !verificar(pid) {
        return None;
    }
    // SAFETY: evento de reinício manual, sem nome nem atributos; fechado pelo `Alca`.
    let evento = unsafe { CreateEventW(null(), 1, 0, null()) };
    if evento.is_null() {
        return None;
    }
    let evento = Alca(evento);
    let limite = Instant::now() + PRAZO_LEITURA;
    let mut bytes = Vec::with_capacity(4096);
    let mut bloco = [0u8; 4096];
    loop {
        let mut lidos = 0u32;
        // SAFETY: estrutura de dados simples; zero é um valor válido.
        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        ov.hEvent = evento.0;
        // SAFETY: `bloco` e `ov` vivem até a leitura terminar: abaixo, ou o prazo cancela e espera
        // o cancelamento antes de sair.
        let ok = unsafe {
            ReadFile(
                h.0,
                bloco.as_mut_ptr(),
                bloco.len() as u32,
                &mut lidos,
                &mut ov,
            )
        };
        let mut codigo = if ok != 0 {
            0
        } else {
            std::io::Error::last_os_error().raw_os_error().unwrap_or(-1)
        };
        if ok == 0 && codigo == ERROR_IO_PENDING as i32 {
            let resta = limite.saturating_duration_since(Instant::now());
            let ms = u32::try_from(resta.as_millis()).unwrap_or(u32::MAX);
            // SAFETY: evento válido, dono do `Alca`.
            let espera = unsafe { WaitForSingleObject(evento.0, ms) };
            if espera != WAIT_OBJECT_0 {
                // SAFETY: cancela a leitura pendente deste `ov` e espera o fim dela, para que o
                // sistema não escreva em `bloco` depois que a função sair.
                unsafe {
                    CancelIoEx(h.0, &ov);
                    GetOverlappedResult(h.0, &ov, &mut lidos, 1);
                }
                return None;
            }
            // SAFETY: a leitura terminou (evento sinalizado); mesmos `h` e `ov`.
            let ok = unsafe { GetOverlappedResult(h.0, &ov, &mut lidos, 0) };
            codigo = if ok != 0 {
                0
            } else {
                std::io::Error::last_os_error().raw_os_error().unwrap_or(-1)
            };
        }
        if codigo != 0 {
            // O servidor fechando aparece como ERROR_BROKEN_PIPE, ERROR_NO_DATA (o .NET trata como fim)
            // ou ERROR_PIPE_NOT_CONNECTED (desconectado depois de tudo lido). Conteúdo vazio ou
            // truncado cai em `interpretar`.
            let fim = [ERROR_BROKEN_PIPE, ERROR_NO_DATA, ERROR_PIPE_NOT_CONNECTED]
                .iter()
                .any(|e| codigo == *e as i32);
            return fim.then_some(bytes);
        }
        if lidos == 0 {
            break;
        }
        bytes.extend_from_slice(&bloco[..lidos as usize]);
        if bytes.len() > TAMANHO_MAXIMO {
            return None;
        }
    }
    Some(bytes)
}

/// Confere, pelo Gerenciador de Controle de Serviços, que o processo `pid` é o serviço
/// `NexoBarSensors` e que o binário registrado é `<ProgramFiles>\NexoBar\Sensores\NexoBar.Sensors.exe`.
/// Assim um processo que tome o nome do pipe não alimenta o app.
/// Abre o serviço `NexoBarSensors` com acesso só de consulta, pelo Gerenciador de Controle de Serviços.
fn abrir_servico() -> Option<(Gerenciador, Servico)> {
    // SAFETY: sem nome de máquina nem de base; acesso só de conexão.
    let gerenciador = Gerenciador(unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT) });
    if gerenciador.0.is_null() {
        return None;
    }
    let nome = largo(NOME_SERVICO);
    // SAFETY: nome UTF-16 terminado em nulo; acesso só de consulta.
    let servico = Servico(unsafe {
        OpenServiceW(
            gerenciador.0,
            nome.as_ptr(),
            SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS,
        )
    });
    if servico.0.is_null() {
        return None;
    }
    Some((gerenciador, servico))
}

/// O serviço existe e está em execução (`SERVICE_RUNNING`). Sem ele, o canal ausente não vale espera.
fn servico_ativo() -> bool {
    let Some((_gerenciador, servico)) = abrir_servico() else {
        return false;
    };
    let mut status: SERVICE_STATUS_PROCESS = unsafe { std::mem::zeroed() };
    let mut necessario = 0u32;
    // SAFETY: `status` é a struct do nível SC_STATUS_PROCESS_INFO, com o tamanho dela.
    let ok = unsafe {
        QueryServiceStatusEx(
            servico.0,
            SC_STATUS_PROCESS_INFO,
            (&mut status as *mut SERVICE_STATUS_PROCESS).cast::<u8>(),
            std::mem::size_of::<SERVICE_STATUS_PROCESS>() as u32,
            &mut necessario,
        )
    };
    ok != 0 && status.dwCurrentState == SERVICE_RUNNING
}

fn servidor_e_o_servico(pid: u32) -> bool {
    let caminho_esperado = match std::env::var_os("ProgramFiles") {
        Some(pasta) => std::path::PathBuf::from(pasta).join(EXECUTAVEL_RELATIVO),
        None => return false,
    };
    let Some((_gerenciador, servico)) = abrir_servico() else {
        return false;
    };
    let mut status = SERVICE_STATUS_PROCESS {
        dwServiceType: 0,
        dwCurrentState: 0,
        dwControlsAccepted: 0,
        dwWin32ExitCode: 0,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: 0,
        dwProcessId: 0,
        dwServiceFlags: 0,
    };
    let mut necessario = 0u32;
    // SAFETY: `status` é a struct do nível SC_STATUS_PROCESS_INFO, com o tamanho dela.
    let ok = unsafe {
        QueryServiceStatusEx(
            servico.0,
            SC_STATUS_PROCESS_INFO,
            (&mut status as *mut SERVICE_STATUS_PROCESS).cast::<u8>(),
            std::mem::size_of::<SERVICE_STATUS_PROCESS>() as u32,
            &mut necessario,
        )
    };
    if ok == 0 || status.dwProcessId != pid {
        return false;
    }
    // SAFETY: consulta de tamanho com buffer nulo.
    unsafe { QueryServiceConfigW(servico.0, null_mut(), 0, &mut necessario) };
    if necessario == 0 || necessario > LIMITE_CONFIG_SCM {
        return false;
    }
    // u64 garante o alinhamento de QUERY_SERVICE_CONFIGW.
    let mut buffer = vec![0u64; (necessario as usize).div_ceil(8)];
    let config = buffer.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    // SAFETY: o buffer tem `necessario` bytes e está alinhado para a struct.
    let ok = unsafe { QueryServiceConfigW(servico.0, config, necessario, &mut necessario) };
    if ok == 0 {
        return false;
    }
    // SAFETY: a chamada anterior preencheu a struct e os textos que ela aponta.
    let binario = unsafe { texto_de_ponteiro((*config).lpBinaryPathName) };
    let binario = binario.trim().trim_matches('"');
    binario.to_lowercase() == caminho_esperado.to_string_lossy().to_lowercase()
}

/// Lê um texto UTF-16 terminado em nulo a partir de um ponteiro do Windows.
///
/// # Safety
/// `ponteiro` tem de ser nulo ou apontar para texto UTF-16 terminado em nulo, válido.
unsafe fn texto_de_ponteiro(ponteiro: *const u16) -> String {
    if ponteiro.is_null() {
        return String::new();
    }
    let mut tamanho = 0usize;
    // SAFETY: a leitura para no nulo terminador, pela premissa do contrato.
    while unsafe { *ponteiro.add(tamanho) } != 0 {
        tamanho += 1;
    }
    // SAFETY: `tamanho` elementos válidos, pela leitura anterior.
    let fatia = unsafe { std::slice::from_raw_parts(ponteiro, tamanho) };
    String::from_utf16_lossy(fatia)
}

/// Amostra do serviço, interpretada agora, com a temperatura da CPU. `None` se o serviço não
/// estiver rodando, não for o serviço registrado, a amostra estiver velha ou inválida.
pub(crate) fn temperatura_cpu() -> Option<f64> {
    let nome = largo(&format!(r"\\.\pipe\{NOME_CANAL}"));
    let bytes = ler_canal(&nome, servidor_e_o_servico, servico_ativo)?;
    interpretar(&bytes, agora_ms())?.temperatura_cpu
}

fn agora_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::protocolo::IDADE_MAXIMA_MS;
    use std::sync::{Arc, Barrier};
    use windows_sys::Win32::Storage::FileSystem::{
        FlushFileBuffers, PIPE_ACCESS_OUTBOUND, WriteFile,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_TYPE_BYTE, PIPE_WAIT,
    };

    /// Servidor de teste: um só ciclo de instância, como o serviço (`maxInstances = 1`).
    /// Atende `conexoes` clientes; espera `atraso_ms` antes de escrever, para forçar a disputa.
    struct Servidor {
        nome: Vec<u16>,
        thread: std::thread::JoinHandle<()>,
    }

    fn servidor(nome: &str, conexoes: usize, atraso_ms: u64, corpo: Vec<u8>) -> Servidor {
        let nome_largo = largo(nome);
        let nome_thread = nome_largo.clone();
        let thread = std::thread::spawn(move || {
            // SAFETY: nome UTF-16 válido; instância única, modo byte, sem segurança explícita.
            let h = unsafe {
                CreateNamedPipeW(
                    nome_thread.as_ptr(),
                    PIPE_ACCESS_OUTBOUND,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                    1,
                    4096,
                    0,
                    0,
                    null(),
                )
            };
            assert_ne!(h, INVALID_HANDLE_VALUE, "CreateNamedPipeW");
            for _ in 0..conexoes {
                // SAFETY: handle do servidor; ERROR_PIPE_CONNECTED conta como conectado.
                unsafe { ConnectNamedPipe(h, null_mut()) };
                std::thread::sleep(std::time::Duration::from_millis(atraso_ms));
                let mut escritos = 0u32;
                // SAFETY: `corpo` vive durante a escrita.
                unsafe {
                    WriteFile(
                        h,
                        corpo.as_ptr(),
                        corpo.len() as u32,
                        &mut escritos,
                        null_mut(),
                    );
                    FlushFileBuffers(h);
                    DisconnectNamedPipe(h);
                }
            }
            // SAFETY: fecha a instância criada acima, uma vez.
            unsafe { CloseHandle(h) };
        });
        Servidor {
            nome: nome_largo,
            thread,
        }
    }

    fn nome_unico(sufixo: &str) -> String {
        let agora = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        format!(
            r"\\.\pipe\NexoBar.Teste.{sufixo}.{}.{agora}",
            std::process::id()
        )
    }

    /// Dois clientes em paralelo, rodada a rodada, sem o serviço: o segundo cai em
    /// `ERROR_PIPE_BUSY` e tem de esperar e tentar de novo. Todos têm de ler a amostra inteira.
    #[test]
    fn dois_clientes_em_paralelo_leem_com_nova_tentativa() {
        const RODADAS: usize = 50;
        let corpo = br#"{"SchemaVersion":1,"CapturedAt":"2000-01-01T00:00:00Z","CpuTemperature":42,"Disks":[]}"#.to_vec();
        let nome = nome_unico("paralelo");
        let srv = servidor(&nome, RODADAS * 2, 20, corpo.clone());
        let nome_cliente = srv.nome.clone();
        let barreira = Arc::new(Barrier::new(2));
        let clientes: Vec<_> = (0..2)
            .map(|_| {
                let nome = nome_cliente.clone();
                let barreira = Arc::clone(&barreira);
                std::thread::spawn(move || {
                    let mut lidos = Vec::new();
                    for _ in 0..RODADAS {
                        barreira.wait();
                        lidos.push(ler_canal(&nome, |_| true, || true));
                    }
                    lidos
                })
            })
            .collect();
        for cliente in clientes {
            for lido in cliente.join().expect("cliente") {
                assert_eq!(lido.as_deref(), Some(corpo.as_slice()));
            }
        }
        srv.thread.join().expect("servidor");
        assert!(
            OCUPADO_CONTADOS.load(std::sync::atomic::Ordering::Relaxed) > 0,
            "a disputa não aconteceu"
        );
    }

    /// Servidor que conecta e não escreve nem fecha: a leitura estoura o prazo e devolve `None`.
    #[test]
    fn servidor_que_conecta_e_nao_escreve_estoura_o_prazo() {
        let nome = nome_unico("mudo");
        // Atraso longo: o servidor só escreveria depois do prazo (a thread é solta de propósito).
        let srv = servidor(&nome, 1, 4000, b"{}".to_vec());
        let inicio = Instant::now();
        assert_eq!(ler_canal(&srv.nome, |_| true, || true), None);
        let gasto = inicio.elapsed();
        assert!(gasto < Duration::from_millis(2500), "demorou {gasto:?}");
    }

    /// Um verificador que recusa o servidor faz a leitura falhar, mesmo com o canal aberto.
    #[test]
    fn servidor_recusado_pelo_verificador_nao_entrega_dados() {
        let corpo = b"{}".to_vec();
        let nome = nome_unico("recusado");
        // Sem juntar a thread: o servidor pode ficar bloqueado no Flush depois que o cliente sai.
        let srv = servidor(&nome, 1, 0, corpo);
        assert_eq!(ler_canal(&srv.nome, |_| false, || true), None);
    }

    /// Serviço parado: canal ausente volta na hora, sem gastar o orçamento de espera.
    #[test]
    fn canal_ausente_com_servico_parado_volta_na_hora() {
        let nome = largo(&nome_unico("ausente"));
        let inicio = std::time::Instant::now();
        assert_eq!(ler_canal(&nome, |_| true, || false), None);
        assert!(
            inicio.elapsed() < std::time::Duration::from_millis(50),
            "demorou {:?}",
            inicio.elapsed()
        );
    }

    /// Serviço real: precisa de `NexoBar Sensores` rodando. Roda só com `--ignored`.
    #[test]
    #[ignore = "precisa do serviço NexoBar Sensores rodando"]
    fn dois_clientes_contra_o_servico_real() {
        const RODADAS: usize = 100;
        let nome = largo(&format!(r"\\.\pipe\{NOME_CANAL}"));
        let barreira = Arc::new(Barrier::new(2));
        let clientes: Vec<_> = (0..2)
            .map(|_| {
                let nome = nome.clone();
                let barreira = Arc::clone(&barreira);
                std::thread::spawn(move || {
                    let mut ok = 0;
                    for _ in 0..RODADAS {
                        barreira.wait();
                        if ler_canal(&nome, servidor_e_o_servico, servico_ativo)
                            .and_then(|b| interpretar(&b, agora_ms()))
                            .is_some()
                        {
                            ok += 1;
                        }
                    }
                    ok
                })
            })
            .collect();
        let total: usize = clientes
            .into_iter()
            .map(|c| c.join().expect("cliente"))
            .sum();
        assert_eq!(
            total,
            RODADAS * 2,
            "toda leitura tem de dar amostra válida (idade máxima {IDADE_MAXIMA_MS} ms)"
        );
    }

    /// Temperatura lida pelo cliente Rust é a mesma que um cliente .NET (`pwsh`) lê do mesmo canal.
    /// Repete até as duas leituras darem a mesma temperatura e os mesmos discos.
    #[test]
    #[ignore = "precisa do serviço NexoBar Sensores rodando e de pwsh"]
    fn temperatura_bate_com_o_pipe_lido_pelo_dotnet() {
        const SCRIPT: &str = "$s = New-Object System.IO.Pipes.NamedPipeClientStream('.', 'NexoBar.Sensors.v1', 'In'); \
            $s.Connect(2000); $r = (New-Object System.IO.StreamReader($s)).ReadToEnd(); $s.Dispose(); \
            [Console]::Out.Write($r)";
        let nome = largo(&format!(r"\\.\pipe\{NOME_CANAL}"));
        for _ in 0..10 {
            let rust = ler_canal(&nome, servidor_e_o_servico, servico_ativo)
                .and_then(|b| interpretar(&b, agora_ms()));
            let saida = std::process::Command::new("pwsh")
                .args(["-NoProfile", "-Command", SCRIPT])
                .output()
                .expect("pwsh");
            let net = interpretar(
                String::from_utf8_lossy(&saida.stdout).as_bytes(),
                agora_ms(),
            );
            if let (Some(a), Some(b)) = (rust, net)
                && a == b
            {
                assert!(
                    a.temperatura_cpu.is_some(),
                    "o serviço devolveu temperatura da CPU"
                );
                return;
            }
        }
        panic!("nenhuma rodada com a mesma amostra nas duas leituras");
    }
}
