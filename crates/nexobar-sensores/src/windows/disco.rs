//! Discos sem elevação: volumes e extents, `IOCTL_DISK_PERFORMANCE`, penalidade de busca,
//! tipo de barramento e `StorageDeviceTemperatureProperty` (id 52). Todo handle abre com acesso 0.

use crate::disco::{Contadores, Tipo, Volume, modelo_do_descritor, temperatura_valida};
use std::ffi::c_void;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;

const FILE_SHARE_READ_WRITE: u32 = 3;
const DRIVE_FIXED: u32 = 3;
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;
const IOCTL_DISK_PERFORMANCE: u32 = 0x0007_0020;
const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
const PROPRIEDADE_DISPOSITIVO: u32 = 0;
const PROPRIEDADE_ADAPTADOR: u32 = 1;
const PROPRIEDADE_PENALIDADE_BUSCA: u32 = 7;
const PROPRIEDADE_TEMPERATURA_DISPOSITIVO: u32 = 52;
const BARRAMENTO_NVME: u8 = 17;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Alca(HANDLE);

impl Alca {
    /// Abre sem pedir acesso a dados (`dwDesiredAccess = 0`).
    fn abrir(caminho: &str) -> Option<Self> {
        let w = wide(caminho);
        // SAFETY: `w` termina em NUL; sem atributos de segurança nem modelo.
        let h = unsafe {
            CreateFileW(
                w.as_ptr(),
                0,
                FILE_SHARE_READ_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        (h != INVALID_HANDLE_VALUE && !h.is_null()).then_some(Self(h))
    }

    /// Devolve os bytes escritos pelo driver, ou `None` se o IOCTL falhou.
    fn ioctl(&self, codigo: u32, entrada: &[u8], saida: &mut [u8]) -> Option<usize> {
        let mut n = 0u32;
        // SAFETY: os dois buffers vivem durante a chamada e têm os tamanhos informados.
        let ok = unsafe {
            DeviceIoControl(
                self.0,
                codigo,
                if entrada.is_empty() {
                    std::ptr::null()
                } else {
                    entrada.as_ptr().cast::<c_void>()
                },
                entrada.len() as u32,
                saida.as_mut_ptr().cast::<c_void>(),
                saida.len() as u32,
                &mut n,
                std::ptr::null_mut(),
            )
        };
        (ok != 0).then_some(n as usize)
    }
}

impl Drop for Alca {
    fn drop(&mut self) {
        // SAFETY: handle aberto em `abrir`, fechado uma vez.
        unsafe { CloseHandle(self.0) };
    }
}

fn u32_em(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap_or([0; 4]))
}

fn i64_em(b: &[u8], o: usize) -> i64 {
    i64::from_le_bytes(b[o..o + 8].try_into().unwrap_or([0; 8]))
}

/// Letra (`C:`) do volume da pasta do Windows, lida uma vez na criação do sensor. `None` se a
/// chamada falhar: nenhum volume leva `sistema`.
pub(crate) fn letra_do_sistema() -> Option<String> {
    let mut b = [0u16; 260];
    // SAFETY: o buffer tem 260 posições e vive durante a chamada.
    let n = unsafe { GetSystemWindowsDirectoryW(b.as_mut_ptr(), b.len() as u32) } as usize;
    if n == 0 || n >= b.len() {
        return None;
    }
    crate::disco::letra_da_pasta(&String::from_utf16_lossy(&b[..n]))
}

/// Volumes fixos e prontos, com extent único. Volume em vários discos é ambíguo e fica de fora.
/// `letra_sistema` marca o volume da pasta do Windows. Os contadores saem da mesma alça.
pub(crate) fn volumes(letra_sistema: Option<&str>) -> Vec<Volume> {
    // SAFETY: sem argumentos.
    let mascara = unsafe { GetLogicalDrives() };
    let mut r = Vec::new();
    for i in 0..26u32 {
        if mascara & (1 << i) == 0 {
            continue;
        }
        let letra = char::from(b'A' + i as u8);
        let raiz = wide(&format!("{letra}:\\"));
        // SAFETY: `raiz` termina em NUL.
        if unsafe { GetDriveTypeW(raiz.as_ptr()) } != DRIVE_FIXED {
            continue;
        }
        let (mut livre, mut total, mut livre_total) = (0u64, 0u64, 0u64);
        // SAFETY: três ponteiros para u64 válidos.
        if unsafe { GetDiskFreeSpaceExW(raiz.as_ptr(), &mut livre, &mut total, &mut livre_total) }
            == 0
        {
            continue;
        }
        let Some(h) = Alca::abrir(&format!("\\\\.\\{letra}:")) else {
            continue;
        };
        let mut extents = [0u8; 8 + 24 * 4];
        let Some(n) = h.ioctl(IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[], &mut extents) else {
            continue;
        };
        if n < 12 || u32_em(&extents, 0) != 1 {
            continue;
        }
        let letra = format!("{letra}:");
        r.push(Volume {
            disco: u32_em(&extents, 8),
            sistema: false,
            letra,
            total,
            livre,
            contadores: contadores_da_alca(&h),
            atividade: None,
        });
    }
    crate::disco::marcar_sistema(&mut r, letra_sistema);
    r
}

fn consulta_propriedade(h: &Alca, id: u32, saida: &mut [u8]) -> Option<usize> {
    // STORAGE_PROPERTY_QUERY: PropertyId, QueryType (0 = padrão), 1 byte adicional + 3 de alinhamento.
    let mut q = [0u8; 12];
    q[..4].copy_from_slice(&id.to_le_bytes());
    h.ioctl(IOCTL_STORAGE_QUERY_PROPERTY, &q, saida)
}

/// `IOCTL_DISK_PERFORMANCE` numa alça de disco ou de volume (acesso 0).
fn contadores_da_alca(h: &Alca) -> Option<Contadores> {
    let mut o = [0u8; 88];
    let n = h.ioctl(IOCTL_DISK_PERFORMANCE, &[], &mut o)?;
    (n >= 64).then(|| Contadores {
        bytes_lidos: i64_em(&o, 0),
        bytes_escritos: i64_em(&o, 8),
        ocioso: i64_em(&o, 32),
        consulta: i64_em(&o, 56),
    })
}

/// Sonda de um disco físico (`PhysicalDrive<n>`).
pub(crate) struct Sonda(Alca);

impl Sonda {
    pub(crate) fn abrir(numero: u32) -> Option<Self> {
        Alca::abrir(&format!("\\\\.\\PhysicalDrive{numero}")).map(Self)
    }

    /// `IOCTL_DISK_PERFORMANCE`: os contadores do Monitor de Recursos.
    pub(crate) fn contadores(&self) -> Option<Contadores> {
        contadores_da_alca(&self.0)
    }

    /// NVMe pelo barramento; senão SSD ou HDD pela penalidade de busca.
    pub(crate) fn tipo(&self) -> Option<Tipo> {
        let mut a = [0u8; 64];
        if let Some(n) = consulta_propriedade(&self.0, PROPRIEDADE_ADAPTADOR, &mut a)
            && n > 24
            && a[24] == BARRAMENTO_NVME
        {
            return Some(Tipo::Nvme);
        }
        let mut s = [0u8; 12];
        let n = consulta_propriedade(&self.0, PROPRIEDADE_PENALIDADE_BUSCA, &mut s)?;
        (n >= 9).then(|| if s[8] == 0 { Tipo::Ssd } else { Tipo::Hdd })
    }

    /// Modelo pelo `STORAGE_DEVICE_DESCRIPTOR` (propriedade 0).
    pub(crate) fn modelo(&self) -> Option<String> {
        let mut o = [0u8; 1024];
        let n = consulta_propriedade(&self.0, PROPRIEDADE_DISPOSITIVO, &mut o)?;
        modelo_do_descritor(&o[..n])
    }

    /// `StorageDeviceTemperatureProperty` (id 52): cabeçalho de 24 bytes e itens de 16;
    /// a temperatura do primeiro item (índice 0) fica no deslocamento 26, em °C inteiros.
    pub(crate) fn temperatura(&self) -> Option<f64> {
        let mut o = [0u8; 64];
        let n = consulta_propriedade(&self.0, PROPRIEDADE_TEMPERATURA_DISPOSITIVO, &mut o)?;
        let itens = u16::from_le_bytes([o[12], o[13]]);
        if n < 28 || itens == 0 {
            return None;
        }
        temperatura_valida(f64::from(i16::from_le_bytes([o[26], o[27]])))
    }
}
