//! Driver PawnIO por IOCTL, sem a `PawnIOLib.dll`.
//!
//! Códigos e formato conferidos no LibreHardwareMonitorLib 0.9.6 (`PawnIo.ControlCode`:
//! `LoadBinary` = 0xA1B22084, `Execute` = 0xA1B22104) e o caminho `\Device\PawnIO` nas strings da
//! `PawnIOLib.dll` 2.2.0. A execução recebe o nome da função em 32 bytes (ASCII, terminado em NUL)
//! seguido dos argumentos `u64`, e devolve `u64`. Cada handle carrega um só módulo.

use super::{Alca, hash, largo};
use crate::modulos::{ModuloPawnIo, TAMANHO_MAXIMO, aceito};
use std::ffi::c_void;
use std::path::Path;
use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, GetLastError};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

const DISPOSITIVO: &str = r"\\?\GLOBALROOT\Device\PawnIO";
const IOCTL_CARREGAR: u32 = 0xA1B2_2084;
const IOCTL_EXECUTAR: u32 = 0xA1B2_2104;
const NOME_FUNCAO: usize = 32;
const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_PATH_NOT_FOUND: u32 = 3;
const ERROR_ACCESS_DENIED: u32 = 5;

/// Por que o módulo não abriu. O texto vira o `CpuStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Falha {
    ModuloAusente,
    ModuloAlterado,
    DriverAusente,
    SemAcesso,
    Driver(u32),
    Carga(u32),
}

impl Falha {
    pub(crate) fn status(self) -> &'static str {
        match self {
            Falha::ModuloAusente => "indisponível: módulo PawnIO ausente",
            Falha::ModuloAlterado => "indisponível: módulo PawnIO diferente do esperado",
            Falha::DriverAusente => "indisponível: driver PawnIO ausente",
            Falha::SemAcesso => "indisponível: leitor sem elevação",
            Falha::Driver(_) => "indisponível: driver PawnIO não abriu",
            Falha::Carga(_) => "indisponível: driver PawnIO recusou o módulo",
        }
    }
}

/// Handle do PawnIO com um módulo carregado.
#[derive(Debug)]
pub(crate) struct PawnIo(Alca);

impl PawnIo {
    /// Lê o módulo da `pasta`, confere o SHA-256 dos bytes lidos e carrega esses mesmos bytes.
    pub(crate) fn abrir(modulo: &ModuloPawnIo, pasta: &Path) -> Result<Self, Falha> {
        let dados = ler_limitado(&pasta.join(modulo.arquivo)).ok_or(Falha::ModuloAusente)?;
        let digest = hash::sha256(&dados).ok_or(Falha::ModuloAlterado)?;
        if !aceito(modulo, dados.len(), &digest) {
            return Err(Falha::ModuloAlterado);
        }
        let caminho = largo(DISPOSITIVO);
        // SAFETY: caminho terminado em NUL; sem atributos de segurança nem modelo.
        let h = unsafe {
            CreateFileW(
                caminho.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        let alca = Alca::valida(h).ok_or_else(|| {
            // SAFETY: sem argumentos.
            match unsafe { GetLastError() } {
                ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Falha::DriverAusente,
                ERROR_ACCESS_DENIED => Falha::SemAcesso,
                e => Falha::Driver(e),
            }
        })?;
        let mut n = 0u32;
        // SAFETY: `dados` vive durante a chamada; sem saída.
        let ok = unsafe {
            DeviceIoControl(
                alca.0,
                IOCTL_CARREGAR,
                dados.as_ptr().cast::<c_void>(),
                dados.len() as u32,
                std::ptr::null_mut(),
                0,
                &mut n,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            // SAFETY: sem argumentos.
            return Err(Falha::Carga(unsafe { GetLastError() }));
        }
        Ok(Self(alca))
    }

    /// Executa `funcao` do módulo com um argumento e uma saída, como `ioctl_read_msr` e
    /// `ioctl_read_smn`. `None` se o driver ou o módulo recusou.
    pub(crate) fn executar_1(&self, funcao: &str, argumento: u64) -> Option<u64> {
        let entrada = entrada_execucao(funcao, &[argumento])?;
        let mut saida = [0u8; 8];
        let mut n = 0u32;
        // SAFETY: os dois buffers vivem durante a chamada e têm os tamanhos informados.
        let ok = unsafe {
            DeviceIoControl(
                self.0.0,
                IOCTL_EXECUTAR,
                entrada.as_ptr().cast::<c_void>(),
                entrada.len() as u32,
                saida.as_mut_ptr().cast::<c_void>(),
                saida.len() as u32,
                &mut n,
                std::ptr::null_mut(),
            )
        };
        (ok != 0 && n as usize >= saida.len()).then(|| u64::from_le_bytes(saida))
    }
}

/// Nome em 32 bytes (até 31 caracteres ASCII e NUL) seguido dos argumentos em little-endian.
fn entrada_execucao(funcao: &str, argumentos: &[u64]) -> Option<Vec<u8>> {
    if !funcao.is_ascii() || funcao.len() >= NOME_FUNCAO {
        return None;
    }
    let mut b = vec![0u8; NOME_FUNCAO];
    b[..funcao.len()].copy_from_slice(funcao.as_bytes());
    for a in argumentos {
        b.extend_from_slice(&a.to_le_bytes());
    }
    Some(b)
}

fn ler_limitado(caminho: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut dados = Vec::new();
    std::fs::File::open(caminho)
        .ok()?
        .take(TAMANHO_MAXIMO as u64 + 1)
        .read_to_end(&mut dados)
        .ok()?;
    Some(dados)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn entrada_tem_nome_de_32_bytes_e_argumentos_le() {
        let e = entrada_execucao("ioctl_read_msr", &[0x1B1]).expect("entrada");
        assert_eq!(e.len(), 40);
        assert_eq!(&e[..14], b"ioctl_read_msr");
        assert!(e[14..32].iter().all(|&b| b == 0));
        assert_eq!(&e[32..], &0x1B1u64.to_le_bytes());
        assert!(entrada_execucao(&"x".repeat(32), &[]).is_none());
        assert!(entrada_execucao("função", &[]).is_none());
    }

    #[test]
    fn modulo_ausente_ou_alterado_nao_chega_ao_driver() {
        let pasta =
            std::env::temp_dir().join(format!("nexobar-sensores-cpu-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).expect("pasta");
        let m = crate::modulos::INTEL_MSR;
        assert_eq!(PawnIo::abrir(&m, &pasta).err(), Some(Falha::ModuloAusente));
        std::fs::write(pasta.join(m.arquivo), b"modulo falso").expect("escrever");
        assert_eq!(PawnIo::abrir(&m, &pasta).err(), Some(Falha::ModuloAlterado));
        let _ = std::fs::remove_dir_all(&pasta);
    }
}
