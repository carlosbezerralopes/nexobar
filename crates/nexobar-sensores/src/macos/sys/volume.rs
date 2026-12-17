//! Espaço livre do volume de inicialização.
//!
//! O Swift usa `volumeAvailableCapacityForImportantUsage`, que inclui o espaço que o APFS
//! libera sob demanda (purgável): é o número que o Finder mostra. O `statfs` dá um valor
//! menor, então ele só entra como reserva quando o CoreFoundation não responde.

use core_foundation_sys::base::{Boolean, CFTypeRef, kCFAllocatorDefault};
use core_foundation_sys::error::CFErrorRef;
use core_foundation_sys::string::CFStringRef;
use core_foundation_sys::url::{CFURLCreateWithFileSystemPath, CFURLRef, kCFURLPOSIXPathStyle};
use std::ffi::c_void;
use std::ptr::null_mut;

use super::cf::{self, Dono};
use crate::macos::registro::Valor;

unsafe extern "C" {
    /// `macos(10.13)+`. O `core-foundation-sys` não a declara.
    static kCFURLVolumeAvailableCapacityForImportantUsageKey: CFStringRef;
    fn CFURLCopyResourcePropertyForKey(
        url: CFURLRef,
        chave: CFStringRef,
        valor: *mut c_void,
        erro: *mut CFErrorRef,
    ) -> Boolean;
}

/// Bytes livres para uso importante em `/` (CFURL).
fn livre_para_uso_importante() -> Option<u64> {
    let raiz = cf::cf_string("/")?;
    // SAFETY: `raiz` é uma CFString viva; `Create` devolve +1 ou nulo.
    let url = unsafe {
        Dono::de_posse(
            CFURLCreateWithFileSystemPath(
                kCFAllocatorDefault,
                raiz.ptr().cast(),
                kCFURLPOSIXPathStyle,
                1,
            )
            .cast(),
        )
    }?;
    let mut valor: CFTypeRef = std::ptr::null();
    // SAFETY: `url` é um CFURL vivo; `valor` recebe um objeto +1 (`Copy`) ou fica nulo; o erro
    // não interessa (nulo é aceito). A chave é uma constante do CoreFoundation.
    let ok = unsafe {
        CFURLCopyResourcePropertyForKey(
            url.ptr().cast(),
            kCFURLVolumeAvailableCapacityForImportantUsageKey,
            (&raw mut valor).cast(),
            null_mut(),
        )
    };
    // SAFETY: o retorno de `Copy` tem contagem +1 ou é nulo.
    let dono = unsafe { Dono::de_posse(valor) }?;
    if ok == 0 {
        return None;
    }
    // SAFETY: `dono` mantém o objeto vivo.
    match unsafe { cf::valor(dono.ptr(), 0) } {
        Valor::Num(v) if v.is_finite() && v >= 0.0 => Some(v as u64),
        _ => None,
    }
}

/// Reserva: bytes livres para o usuário em `/` (`statfs`).
fn livre_statfs() -> Option<u64> {
    // SAFETY: `statfs` é uma struct de inteiros e texto; zero é válido. `c"/"` é uma string C.
    let s = unsafe {
        let mut s: libc::statfs = std::mem::zeroed();
        if libc::statfs(c"/".as_ptr(), &mut s) != 0 {
            return None;
        }
        s
    };
    Some(s.f_bavail.saturating_mul(u64::from(s.f_bsize)))
}

/// Bytes livres do volume de inicialização.
pub(crate) fn livre_bytes() -> Option<u64> {
    livre_para_uso_importante().or_else(livre_statfs)
}
