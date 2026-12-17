//! Servidor do pipe: uma instância por vez, só saída, uma amostra por conexão.
//!
//! A ACL é a medida no serviço .NET (S2, item 1): leitura para usuários autenticados e controle
//! total para SYSTEM e Administradores. Sem ACE de escrita para usuários, quem pede `GENERIC_WRITE`
//! recebe acesso negado. O pipe é `PIPE_ACCESS_OUTBOUND` (o servidor nunca lê), recusa clientes
//! remotos e não pode ser criado se outro processo já tem o nome (`FILE_FLAG_FIRST_PIPE_INSTANCE`).

use super::{Alca, Evento, largo};
use windows_sys::Win32::Foundation::{
    ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, GetLastError, LocalFree, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_OUTBOUND, WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::WaitForMultipleObjects;

/// DACL do pipe, igual à medida no `NexoBar.Sensors` .NET.
pub const SDDL: &str = "D:(A;;FR;;;AU)(A;;0x1f019f;;;SY)(A;;0x1f019f;;;BA)";
/// Prazo para o cliente conectado ler a amostra.
pub const PRAZO_ESCRITA_MS: u32 = 2_000;
const ESPERA_APOS_FALHA_MS: u32 = 250;

/// Descritor de segurança alocado pelo sistema, liberado no `drop`.
#[derive(Debug)]
struct Descritor(PSECURITY_DESCRIPTOR);

impl Descritor {
    fn de_sddl(sddl: &str) -> std::io::Result<Self> {
        let w = largo(sddl);
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: texto terminado em NUL; o sistema aloca o descritor, liberado no drop.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                w.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self(sd))
    }
}

impl Drop for Descritor {
    fn drop(&mut self) {
        // SAFETY: alocado por ConvertStringSecurityDescriptorToSecurityDescriptorW.
        unsafe { LocalFree(self.0) };
    }
}

/// Uma instância do pipe, ainda sem cliente.
#[derive(Debug)]
pub struct Instancia(Alca);

impl Instancia {
    /// Cria a única instância de `nome` (`\\.\pipe\<nome>`) com a ACL [`SDDL`].
    pub fn criar(nome: &str) -> std::io::Result<Self> {
        let sd = Descritor::de_sddl(SDDL)?;
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: 0,
        };
        let caminho = largo(&format!(r"\\.\pipe\{nome}"));
        // SAFETY: caminho terminado em NUL; `sa` e o descritor vivem durante a chamada.
        let h = unsafe {
            CreateNamedPipeW(
                caminho.as_ptr(),
                PIPE_ACCESS_OUTBOUND | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                0,
                0,
                0,
                &sa,
            )
        };
        Alca::valida(h)
            .map(Self)
            .ok_or_else(std::io::Error::last_os_error)
    }

    #[cfg(test)]
    pub(crate) fn handle(&self) -> windows_sys::Win32::Foundation::HANDLE {
        self.0.0
    }

    /// Espera um cliente e entrega `amostra()` e uma quebra de linha. `false` se `parar`
    /// sinalizou antes do cliente. Cliente que não lê dentro de `prazo_ms` é desconectado.
    ///
    /// A amostra é montada depois da conexão: a instância pode esperar o cliente por tempo
    /// indeterminado, e os leitores recusam amostra com mais de 15 s.
    pub fn atender(
        self,
        amostra: &dyn Fn() -> String,
        parar: &Evento,
        prazo_ms: u32,
    ) -> std::io::Result<bool> {
        let evento = Evento::novo()?;
        let mut ov = Box::new(sobreposto(&evento));
        // SAFETY: `ov` vive até a operação terminar (esperada ou cancelada abaixo).
        let conectou = unsafe { ConnectNamedPipe(self.0.0, &mut *ov) } != 0;
        if !conectou {
            // SAFETY: sem argumentos.
            match unsafe { GetLastError() } {
                ERROR_PIPE_CONNECTED => {}
                ERROR_IO_PENDING => {
                    let alvos = [evento.handle(), parar.handle()];
                    // SAFETY: dois handles válidos.
                    let r = unsafe { WaitForMultipleObjects(2, alvos.as_ptr(), 0, u32::MAX) };
                    if r != WAIT_OBJECT_0 {
                        self.cancelar(&ov);
                        return Ok(false);
                    }
                    let mut n = 0u32;
                    // SAFETY: operação concluída sobre este handle e este OVERLAPPED.
                    if unsafe { GetOverlappedResult(self.0.0, &*ov, &mut n, 0) } == 0 {
                        return Ok(true);
                    }
                }
                _ => return Ok(true),
            }
        }
        let mut corpo = amostra().into_bytes();
        corpo.push(b'\n');
        let tamanho = u32::try_from(corpo.len()).unwrap_or(u32::MAX);
        let evento_escrita = Evento::novo()?;
        let mut ow = Box::new(sobreposto(&evento_escrita));
        // SAFETY: `corpo` e `ow` vivem até a escrita terminar ou ser cancelada.
        let escreveu = unsafe {
            WriteFile(
                self.0.0,
                corpo.as_ptr(),
                tamanho,
                std::ptr::null_mut(),
                &mut *ow,
            )
        } != 0;
        // SAFETY: sem argumentos.
        if !escreveu && unsafe { GetLastError() } == ERROR_IO_PENDING {
            let alvos = [evento_escrita.handle(), parar.handle()];
            // SAFETY: dois handles válidos.
            let r = unsafe { WaitForMultipleObjects(2, alvos.as_ptr(), 0, prazo_ms) };
            if r != WAIT_OBJECT_0 {
                self.cancelar(&ow);
            }
        }
        // Fechar a instância entrega o fim do arquivo ao cliente.
        Ok(true)
    }

    fn cancelar(&self, ov: &OVERLAPPED) {
        let mut n = 0u32;
        // SAFETY: cancela a operação deste OVERLAPPED e espera o fim antes de liberá-lo.
        unsafe {
            CancelIoEx(self.0.0, ov);
            GetOverlappedResult(self.0.0, ov, &mut n, 1);
        }
    }
}

fn sobreposto(evento: &Evento) -> OVERLAPPED {
    OVERLAPPED {
        hEvent: evento.handle(),
        ..Default::default()
    }
}

/// Atende clientes de `nome` até `parar`: cada conexão recebe `amostra()` e uma quebra de linha.
pub fn servir(nome: &str, amostra: &dyn Fn() -> String, parar: &Evento, prazo_ms: u32) {
    while !parar.esperar(0) {
        let instancia = match Instancia::criar(nome) {
            Ok(i) => i,
            Err(_) => {
                parar.esperar(ESPERA_APOS_FALHA_MS);
                continue;
            }
        };
        match instancia.atender(amostra, parar, prazo_ms) {
            Ok(false) => return,
            Ok(true) => {}
            Err(_) => {
                parar.esperar(ESPERA_APOS_FALHA_MS);
            }
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::ffi::c_void;
    use std::sync::Arc;
    use windows_sys::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, GENERIC_READ, GENERIC_WRITE,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SE_KERNEL_OBJECT,
    };
    use windows_sys::Win32::Security::{
        DACL_SECURITY_INFORMATION, GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY,
        TokenElevation,
    };
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, OPEN_EXISTING, ReadFile};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    fn nome_unico(sufixo: &str) -> String {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        format!(
            "NexoBar.Sensors.teste.{}.{}.{sufixo}",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        )
    }

    fn elevado() -> bool {
        let mut token = std::ptr::null_mut();
        // SAFETY: pseudo-handle do processo; token fechado pela Alca.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return false;
        }
        let token = Alca(token);
        let mut e = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut n = 0u32;
        // SAFETY: buffer do tamanho da estrutura.
        let ok = unsafe {
            GetTokenInformation(
                token.0,
                TokenElevation,
                (&mut e as *mut TOKEN_ELEVATION).cast(),
                std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                &mut n,
            )
        };
        ok != 0 && e.TokenIsElevated != 0
    }

    /// Abre o cliente; devolve o handle ou o erro do Win32.
    fn cliente(nome: &str, acesso: u32) -> Result<Alca, u32> {
        let w = largo(&format!(r"\\.\pipe\{nome}"));
        // SAFETY: caminho terminado em NUL.
        let h = unsafe {
            CreateFileW(
                w.as_ptr(),
                acesso,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        // SAFETY: sem argumentos.
        Alca::valida(h).ok_or_else(|| unsafe { GetLastError() })
    }

    fn ler_tudo(a: &Alca) -> Vec<u8> {
        let mut r = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let mut n = 0u32;
            // SAFETY: buffer válido do tamanho informado.
            let ok = unsafe {
                ReadFile(
                    a.0,
                    buf.as_mut_ptr(),
                    buf.len() as u32,
                    &mut n,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                // SAFETY: sem argumentos.
                assert_eq!(unsafe { GetLastError() }, ERROR_BROKEN_PIPE);
                return r;
            }
            if n == 0 {
                return r;
            }
            r.extend_from_slice(&buf[..n as usize]);
        }
    }

    fn dacl(instancia: &Instancia) -> String {
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: handle válido; o sistema aloca `sd`, liberado pelo Descritor.
        let r = unsafe {
            GetSecurityInfo(
                instancia.handle(),
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut sd,
            )
        };
        assert_eq!(r, 0, "GetSecurityInfo");
        let sd = Descritor(sd);
        let mut texto = std::ptr::null_mut();
        // SAFETY: descritor válido; o texto alocado é liberado abaixo.
        let ok = unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                sd.0,
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &mut texto,
                std::ptr::null_mut(),
            )
        };
        assert_ne!(ok, 0);
        let mut n = 0;
        // SAFETY: texto terminado em NUL alocado pelo sistema.
        while unsafe { *texto.add(n) } != 0 {
            n += 1;
        }
        // SAFETY: `n` u16 válidos.
        let s = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(texto, n) });
        // SAFETY: alocado pelo sistema com LocalAlloc.
        unsafe { LocalFree(texto.cast::<c_void>()) };
        s
    }

    #[test]
    fn dacl_e_a_medida_no_servico_dotnet() {
        let i = Instancia::criar(&nome_unico("dacl")).expect("pipe");
        assert_eq!(dacl(&i), SDDL);
    }

    #[test]
    fn usuario_sem_elevacao_le_mas_nao_escreve() {
        if elevado() {
            eprintln!(
                "processo elevado: Administradores têm controle total; teste de escrita pulado"
            );
            return;
        }
        let nome = nome_unico("escrita");
        let _i = Instancia::criar(&nome).expect("pipe");
        assert_eq!(
            cliente(&nome, GENERIC_WRITE).err(),
            Some(ERROR_ACCESS_DENIED)
        );
        assert_eq!(
            cliente(&nome, GENERIC_READ | GENERIC_WRITE).err(),
            Some(ERROR_ACCESS_DENIED)
        );
        assert!(cliente(&nome, GENERIC_READ).is_ok(), "leitura deve abrir");
    }

    #[test]
    fn nome_ja_criado_por_outro_nao_e_reaproveitado() {
        let nome = nome_unico("primeira");
        let _i = Instancia::criar(&nome).expect("pipe");
        assert!(Instancia::criar(&nome).is_err());
    }

    #[test]
    fn servidor_entrega_amostra_que_o_leitor_do_nucleo_aceita() {
        let nome = nome_unico("amostra");
        let parar = Arc::new(Evento::novo().expect("evento"));
        let (n2, p2) = (nome.clone(), parar.clone());
        let t = std::thread::spawn(move || {
            servir(
                &n2,
                &|| {
                    crate::amostra::serializar(
                        super::super::agora_ms(),
                        Some(48.0),
                        &[crate::amostra::Disco {
                            numero: 0,
                            nome: Some("Disco de teste".into()),
                            temperatura: Some(36.0),
                        }],
                        None,
                    )
                },
                &p2,
                PRAZO_ESCRITA_MS,
            )
        });
        for _ in 0..3 {
            let mut c = Err(0);
            for _ in 0..200 {
                c = cliente(&nome, GENERIC_READ);
                if c.is_ok() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let bytes = ler_tudo(&c.expect("cliente"));
            assert!(bytes.ends_with(b"\n"));
            let a = nexobar_sensores::protocolo::interpretar(&bytes, super::super::agora_ms())
                .expect("amostra aceita pelo núcleo");
            assert_eq!(a.temperatura_cpu, Some(48.0));
            assert_eq!(a.discos[0].temperatura, Some(36.0));
        }
        parar.sinalizar();
        t.join().expect("servidor");
    }

    #[test]
    fn amostra_e_montada_depois_da_conexao() {
        use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
        let nome = nome_unico("conexao");
        let parar = Arc::new(Evento::novo().expect("evento"));
        let chamadas = Arc::new(AtomicU32::new(0));
        let montada_em = Arc::new(AtomicI64::new(0));
        let (n2, p2, c2, m2) = (
            nome.clone(),
            parar.clone(),
            chamadas.clone(),
            montada_em.clone(),
        );
        let t = std::thread::spawn(move || {
            servir(
                &n2,
                &move || {
                    c2.fetch_add(1, Ordering::SeqCst);
                    let agora = super::super::agora_ms();
                    m2.store(agora, Ordering::SeqCst);
                    crate::amostra::serializar(agora, Some(48.0), &[], None)
                },
                &p2,
                PRAZO_ESCRITA_MS,
            )
        });
        // Instância ociosa: nenhuma amostra antes do cliente.
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(
            chamadas.load(Ordering::SeqCst),
            0,
            "amostra antes do cliente"
        );
        let antes = super::super::agora_ms();
        let mut c = Err(0);
        for _ in 0..200 {
            c = cliente(&nome, GENERIC_READ);
            if c.is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let bytes = ler_tudo(&c.expect("cliente"));
        assert_eq!(chamadas.load(Ordering::SeqCst), 1);
        assert!(
            montada_em.load(Ordering::SeqCst) >= antes,
            "amostra montada depois da conexão"
        );
        let a = nexobar_sensores::protocolo::interpretar(&bytes, super::super::agora_ms())
            .expect("amostra aceita pelo núcleo");
        assert_eq!(a.temperatura_cpu, Some(48.0));
        parar.sinalizar();
        t.join().expect("servidor");
    }

    #[test]
    fn cliente_que_nao_le_nao_trava_o_servidor() {
        let nome = nome_unico("lento");
        let parar = Arc::new(Evento::novo().expect("evento"));
        let (n2, p2) = (nome.clone(), parar.clone());
        let grande = "x".repeat(60_000);
        let t = std::thread::spawn(move || servir(&n2, &move || grande.clone(), &p2, 200));
        let mut lento = Err(0);
        for _ in 0..200 {
            lento = cliente(&nome, GENERIC_READ);
            if lento.is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let lento = lento.expect("cliente lento");
        // Sem ler: depois do prazo o servidor fecha esta instância e abre a próxima.
        let mut seguinte = Err(0);
        for _ in 0..400 {
            seguinte = cliente(&nome, GENERIC_READ);
            if seguinte.is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            seguinte.is_ok(),
            "o segundo cliente conecta depois do prazo"
        );
        drop(lento);
        parar.sinalizar();
        t.join().expect("servidor");
    }

    #[test]
    fn parar_encerra_o_servidor_ocioso() {
        let parar = Arc::new(Evento::novo().expect("evento"));
        let p2 = parar.clone();
        let nome = nome_unico("parar");
        let t = std::thread::spawn(move || servir(&nome, &String::new, &p2, PRAZO_ESCRITA_MS));
        std::thread::sleep(std::time::Duration::from_millis(50));
        parar.sinalizar();
        t.join().expect("servidor");
    }
}
