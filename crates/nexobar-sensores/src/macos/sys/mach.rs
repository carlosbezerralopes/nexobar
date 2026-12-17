//! Mach e `sysctl`: ticks de CPU, páginas de memória, nome da CPU, RAM física, swap, carga e boot.

use std::ffi::{CStr, c_int, c_void};
use std::mem::size_of;
use std::ptr::null_mut;

use crate::macos::host::{AmostraMemoria, TicksCpu};

unsafe extern "C" {
    fn host_page_size(host: libc::host_t, tamanho: *mut libc::vm_size_t) -> libc::kern_return_t;
}

/// Páginas de `HOST_VM_INFO64`: o prefixo estável de `vm_statistics64` (152 bytes, 38 inteiros
/// de 32 bits) e uma folga para os campos que versões novas do macOS acrescentam. O kernel
/// recusa um buffer menor que o dele; com a folga, o contador devolvido diz o que ele escreveu.
#[repr(C)]
#[allow(dead_code)] // O layout é o do kernel; só `active`, `wire` e `compressor` são lidos.
struct VmEstatisticas {
    free_count: u32,
    active_count: u32,
    inactive_count: u32,
    wire_count: u32,
    zero_fill_count: u64,
    reactivations: u64,
    pageins: u64,
    pageouts: u64,
    faults: u64,
    cow_faults: u64,
    lookups: u64,
    hits: u64,
    purges: u64,
    purgeable_count: u32,
    speculative_count: u32,
    decompressions: u64,
    compressions: u64,
    swapins: u64,
    swapouts: u64,
    compressor_page_count: u32,
    throttled_count: u32,
    external_page_count: u32,
    internal_page_count: u32,
    total_uncompressed_pages_in_compressor: u64,
    folga: [u32; 64],
}

/// Inteiros de 32 bits do prefixo estável de `vm_statistics64`.
const PREFIXO_VM: u32 = 38;
const _: () = assert!(size_of::<VmEstatisticas>() == 152 + 64 * 4);

/// A porta do host e o tamanho da página do kernel.
#[derive(Debug)]
pub(crate) struct Host {
    porta: libc::host_t,
    tamanho_pagina: u64,
}

impl Host {
    /// A porta do host e a página. `None` se o kernel não informar a página.
    pub(crate) fn novo() -> Option<Self> {
        // SAFETY: `mach_host_self` não tem argumentos. A porta é a mesma durante todo o
        // processo e fica com o `Host`; não se desaloca.
        #[allow(deprecated)] // O aviso só recomenda o crate `mach2`.
        let porta = unsafe { libc::mach_host_self() };
        let mut pagina: libc::vm_size_t = 0;
        // SAFETY: `pagina` é um `vm_size_t` válido.
        let kr = unsafe { host_page_size(porta, &mut pagina) };
        (kr == 0 && pagina > 0).then_some(Self {
            porta,
            tamanho_pagina: pagina as u64,
        })
    }

    /// Ticks acumulados de `HOST_CPU_LOAD_INFO`.
    pub(crate) fn ticks_cpu(&self) -> Option<TicksCpu> {
        let mut info = libc::host_cpu_load_info { cpu_ticks: [0; 4] };
        let mut n = libc::HOST_CPU_LOAD_INFO_COUNT;
        // SAFETY: `info` tem os 4 inteiros que `HOST_CPU_LOAD_INFO` escreve; `n` é a contagem.
        let kr = unsafe {
            libc::host_statistics(
                self.porta,
                libc::HOST_CPU_LOAD_INFO,
                (&raw mut info).cast::<libc::integer_t>(),
                &mut n,
            )
        };
        if kr != 0 || n < libc::HOST_CPU_LOAD_INFO_COUNT {
            return None;
        }
        let t = |i: c_int| u64::from(info.cpu_ticks[i as usize]);
        Some(TicksCpu {
            usuario: t(libc::CPU_STATE_USER),
            sistema: t(libc::CPU_STATE_SYSTEM),
            ocioso: t(libc::CPU_STATE_IDLE),
            nice: t(libc::CPU_STATE_NICE),
        })
    }

    /// Páginas ativas, fixas e do compressor de `HOST_VM_INFO64`.
    pub(crate) fn memoria(&self, total_bytes: u64) -> Option<AmostraMemoria> {
        // SAFETY: a struct só tem inteiros; zero é um valor válido.
        let mut v: VmEstatisticas = unsafe { std::mem::zeroed() };
        let mut n = (size_of::<VmEstatisticas>() / size_of::<libc::integer_t>()) as u32;
        // SAFETY: `v` tem `n` inteiros de 32 bits, que é o que se informa.
        let kr = unsafe {
            libc::host_statistics64(
                self.porta,
                libc::HOST_VM_INFO64,
                (&raw mut v).cast::<libc::integer_t>(),
                &mut n,
            )
        };
        if kr != 0 || n < PREFIXO_VM {
            return None;
        }
        Some(AmostraMemoria {
            ativas: u64::from(v.active_count),
            fixas: u64::from(v.wire_count),
            comprimidas: u64::from(v.compressor_page_count),
            tamanho_pagina: self.tamanho_pagina,
            total_bytes,
        })
    }
}

/// Lê `nome` do `sysctl` em `destino`. `None` se falhar ou se o tamanho não for o esperado.
///
/// # Safety
/// `destino` aponta para `tamanho` bytes graváveis.
unsafe fn sysctl(nome: &CStr, destino: *mut c_void, tamanho: usize) -> Option<usize> {
    let mut n = tamanho;
    // SAFETY: contrato desta função; `nome` é uma string C válida.
    let r = unsafe { libc::sysctlbyname(nome.as_ptr(), destino, &mut n, null_mut(), 0) };
    (r == 0).then_some(n)
}

fn sysctl_valor<T: Copy>(nome: &CStr) -> Option<T> {
    // SAFETY: `T` só é usado com tipos de inteiros e structs de inteiros (`u64`, `xsw_usage`,
    // `timeval`), para os quais zero é válido; o kernel escreve no máximo `size_of::<T>()`.
    unsafe {
        let mut v: T = std::mem::zeroed();
        let n = sysctl(nome, (&raw mut v).cast(), size_of::<T>())?;
        (n == size_of::<T>()).then_some(v)
    }
}

/// `machdep.cpu.brand_string`, como `Apple M5 Pro`.
pub(crate) fn nome_cpu() -> Option<String> {
    let chave = c"machdep.cpu.brand_string";
    // SAFETY: a primeira chamada só mede (`destino` nulo); a segunda grava em `buf`.
    unsafe {
        let mut tamanho = 0usize;
        let r = libc::sysctlbyname(chave.as_ptr(), null_mut(), &mut tamanho, null_mut(), 0);
        if r != 0 || tamanho == 0 || tamanho >= 1024 {
            return None;
        }
        let mut buf = vec![0u8; tamanho];
        sysctl(chave, buf.as_mut_ptr().cast(), tamanho)?;
        let fim = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        let nome = String::from_utf8_lossy(&buf[..fim]).trim().to_string();
        (!nome.is_empty()).then_some(nome)
    }
}

/// RAM física (`hw.memsize`), em bytes.
pub(crate) fn memoria_fisica() -> Option<u64> {
    sysctl_valor::<u64>(c"hw.memsize").filter(|&v| v > 0)
}

/// Swap em uso (`vm.swapusage`), em bytes.
pub(crate) fn swap_usado() -> Option<u64> {
    sysctl_valor::<libc::xsw_usage>(c"vm.swapusage").map(|u| u.xsu_used)
}

/// Carga média de 1 minuto.
pub(crate) fn carga_1min() -> Option<f64> {
    let mut c = [0f64; 3];
    // SAFETY: `c` tem as 3 posições que se pedem.
    let n = unsafe { libc::getloadavg(c.as_mut_ptr(), 3) };
    (n == 3).then_some(c[0])
}

/// Segundos desde o boot (`kern.boottime`), contando o tempo de repouso, como o `uptime`.
pub(crate) fn uptime_s() -> Option<i64> {
    let boot = sysctl_valor::<libc::timeval>(c"kern.boottime")?;
    let agora = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    let s = i64::try_from(agora).ok()?.checked_sub(boot.tv_sec)?;
    (s >= 0).then_some(s)
}
