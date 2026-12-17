//! CPU, memória, uptime e nome do processador.

use crate::cpu_ram::TemposCpu;
use std::mem::size_of;
use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::System::ProcessStatus::{
    ENUM_PAGE_FILE_INFORMATION, EnumPageFilesW, GetPerformanceInfo, PERFORMANCE_INFORMATION,
};
use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows_sys::Win32::System::SystemInformation::{
    GetPhysicallyInstalledSystemMemory, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows_sys::Win32::System::Threading::{
    ALL_PROCESSOR_GROUPS, GetActiveProcessorCount, GetSystemTimes,
};

fn u64_de(f: &FILETIME) -> u64 {
    (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime)
}

/// `GetSystemTimes`.
pub(crate) fn tempos_cpu() -> Option<TemposCpu> {
    let z = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut ocioso, mut nucleo, mut usuario) = (z, z, z);
    // SAFETY: três ponteiros para FILETIME válidos e vivos durante a chamada.
    let ok = unsafe { GetSystemTimes(&mut ocioso, &mut nucleo, &mut usuario) };
    (ok != 0).then(|| TemposCpu {
        ocioso: u64_de(&ocioso),
        nucleo: u64_de(&nucleo),
        usuario: u64_de(&usuario),
    })
}

/// Processadores lógicos ativos em todos os grupos (não muda com a afinidade do processo).
pub(crate) fn processadores_logicos() -> Option<u32> {
    // SAFETY: sem ponteiros; `ALL_PROCESSOR_GROUPS` soma todos os grupos.
    let n = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
    (n > 0).then_some(n)
}

/// RAM física: (total, disponível) em bytes.
pub(crate) fn memoria() -> Option<(u64, u64)> {
    let mut m = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..unsafe_zerado()
    };
    // SAFETY: `m` tem `dwLength` preenchido e vive durante a chamada.
    let ok = unsafe { GlobalMemoryStatusEx(&mut m) };
    (ok != 0 && m.ullTotalPhys > 0).then_some((m.ullTotalPhys, m.ullAvailPhys))
}

fn unsafe_zerado() -> MEMORYSTATUSEX {
    MEMORYSTATUSEX {
        dwLength: 0,
        dwMemoryLoad: 0,
        ullTotalPhys: 0,
        ullAvailPhys: 0,
        ullTotalPageFile: 0,
        ullAvailPageFile: 0,
        ullTotalVirtual: 0,
        ullAvailVirtual: 0,
        ullAvailExtendedVirtual: 0,
    }
}

/// RAM instalada, em bytes (inclui a reservada pelo firmware).
pub(crate) fn memoria_instalada() -> Option<u64> {
    let mut kb = 0u64;
    // SAFETY: ponteiro para u64 válido.
    let ok = unsafe { GetPhysicallyInstalledSystemMemory(&mut kb) };
    (ok != 0 && kb > 0).then(|| kb.saturating_mul(1024))
}

/// Segundos desde o boot.
pub(crate) fn uptime_s() -> i64 {
    // SAFETY: sem argumentos.
    (unsafe { GetTickCount64() } / 1000) as i64
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Modelo do processador, do registro (sem elevação).
pub(crate) fn nome_cpu() -> Option<String> {
    let chave = wide(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0");
    let valor = wide("ProcessorNameString");
    let mut buf = vec![0u16; 256];
    let mut bytes = (buf.len() * 2) as u32;
    // SAFETY: `buf` tem `bytes` bytes; as duas strings terminam em NUL.
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            chave.as_ptr(),
            valor.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if r != 0 {
        return None;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let nome = String::from_utf16_lossy(&buf[..n]);
    let nome: String = nome.trim().chars().take(80).collect();
    (!nome.is_empty()).then_some(nome)
}

unsafe extern "system" fn soma_paginas(
    contexto: *mut std::ffi::c_void,
    info: *mut ENUM_PAGE_FILE_INFORMATION,
    _arquivo: windows_sys::core::PCWSTR,
) -> windows_sys::core::BOOL {
    // SAFETY: `contexto` é o `&mut u64` passado por `swap_usado`; `info` vem do sistema.
    unsafe { *contexto.cast::<u64>() += (*info).TotalInUse as u64 };
    1
}

/// Arquivos de paginação em uso, em bytes (0 sem arquivo de paginação).
pub(crate) fn swap_usado() -> Option<u64> {
    let mut paginas = 0u64;
    // SAFETY: o callback só escreve no `u64` apontado por `contexto`, vivo durante a chamada.
    let ok = unsafe { EnumPageFilesW(Some(soma_paginas), (&mut paginas as *mut u64).cast()) };
    if ok == 0 {
        return None;
    }
    let mut pi = PERFORMANCE_INFORMATION {
        cb: size_of::<PERFORMANCE_INFORMATION>() as u32,
        CommitTotal: 0,
        CommitLimit: 0,
        CommitPeak: 0,
        PhysicalTotal: 0,
        PhysicalAvailable: 0,
        SystemCache: 0,
        KernelTotal: 0,
        KernelPaged: 0,
        KernelNonpaged: 0,
        PageSize: 0,
        HandleCount: 0,
        ProcessCount: 0,
        ThreadCount: 0,
    };
    // SAFETY: `pi.cb` é o tamanho da struct.
    let tam = if unsafe { GetPerformanceInfo(&mut pi, pi.cb) } != 0 && pi.PageSize > 0 {
        pi.PageSize as u64
    } else {
        4096
    };
    Some(paginas.saturating_mul(tam))
}
