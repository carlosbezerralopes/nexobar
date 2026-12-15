//! CoreFoundation: posse de objetos e conversão para [`Valor`].

use core_foundation_sys::base::{CFGetTypeID, CFRelease, CFTypeRef, kCFAllocatorDefault};
use core_foundation_sys::data::{CFDataGetBytePtr, CFDataGetLength, CFDataGetTypeID, CFDataRef};
use core_foundation_sys::dictionary::{
    CFDictionaryGetCount, CFDictionaryGetKeysAndValues, CFDictionaryGetTypeID, CFDictionaryRef,
};
use core_foundation_sys::number::{
    CFBooleanGetTypeID, CFBooleanGetValue, CFBooleanRef, CFNumberGetTypeID, CFNumberGetValue,
    CFNumberRef, kCFNumberFloat64Type,
};
use core_foundation_sys::string::{
    CFStringCreateWithCString, CFStringGetCString, CFStringGetLength,
    CFStringGetMaximumSizeForEncoding, CFStringGetTypeID, CFStringRef, kCFStringEncodingUTF8,
};
use std::ffi::{CString, c_void};

use crate::macos::registro::{Dicionario, Valor};

/// Profundidade máxima de dicionários dentro de dicionários. As propriedades do IORegistry que
/// o NexoBar lê têm no máximo dois níveis.
const PROFUNDIDADE_MAXIMA: u8 = 4;
/// Teto de entradas de um dicionário e de bytes de um CFData que a conversão aceita.
const LIMITE: isize = 1 << 16;

/// Objeto CF com contagem de referência +1 do chamador: o `Drop` o libera.
#[derive(Debug)]
pub(crate) struct Dono(CFTypeRef);

impl Dono {
    /// Assume a posse de `ptr`. Nulo vira `None`.
    ///
    /// # Safety
    /// `ptr` é nulo ou um objeto CF válido cuja contagem +1 pertence ao chamador (retorno de uma
    /// função `Create` ou `Copy`).
    pub(crate) unsafe fn de_posse(ptr: CFTypeRef) -> Option<Self> {
        (!ptr.is_null()).then_some(Self(ptr))
    }

    /// O ponteiro, emprestado.
    pub(crate) fn ptr(&self) -> CFTypeRef {
        self.0
    }
}

impl Drop for Dono {
    fn drop(&mut self) {
        // SAFETY: `self.0` não é nulo e a posse é nossa (`de_posse`).
        unsafe { CFRelease(self.0) };
    }
}

/// Uma CFString nova com o texto dado.
pub(crate) fn cf_string(texto: &str) -> Option<Dono> {
    let c = CString::new(texto).ok()?;
    // SAFETY: `c` é uma string C válida durante a chamada; `Create` devolve +1.
    unsafe {
        let s = CFStringCreateWithCString(kCFAllocatorDefault, c.as_ptr(), kCFStringEncodingUTF8);
        Dono::de_posse(s.cast())
    }
}

/// O texto de uma CFString.
///
/// # Safety
/// `s` é nulo ou uma CFString válida.
pub(crate) unsafe fn texto_de(s: CFStringRef) -> Option<String> {
    if s.is_null() {
        return None;
    }
    // SAFETY: `s` é uma CFString válida (contrato desta função).
    let max = unsafe {
        CFStringGetMaximumSizeForEncoding(CFStringGetLength(s), kCFStringEncodingUTF8) + 1
    };
    if max <= 0 || max > LIMITE * 16 {
        return None;
    }
    let mut buf = vec![0u8; max as usize];
    // SAFETY: `buf` tem `max` bytes, que é o que se informa.
    let ok = unsafe { CFStringGetCString(s, buf.as_mut_ptr().cast(), max, kCFStringEncodingUTF8) };
    if ok == 0 {
        return None;
    }
    let n = buf.iter().position(|&b| b == 0)?;
    buf.truncate(n);
    String::from_utf8(buf).ok()
}

/// Converte um objeto CF (emprestado) em [`Valor`].
///
/// # Safety
/// `cf` é nulo ou um objeto CF válido durante a chamada.
pub(crate) unsafe fn valor(cf: CFTypeRef, profundidade: u8) -> Valor {
    if cf.is_null() {
        return Valor::Outro;
    }
    // SAFETY: `cf` é um objeto CF válido; os `*GetTypeID` não têm argumentos.
    unsafe {
        let id = CFGetTypeID(cf);
        if id == CFStringGetTypeID() {
            texto_de(cf.cast()).map_or(Valor::Outro, Valor::Texto)
        } else if id == CFBooleanGetTypeID() {
            Valor::Bool(CFBooleanGetValue(cf as CFBooleanRef))
        } else if id == CFNumberGetTypeID() {
            let mut v = 0f64;
            // Conversão com perda (inteiro de mais de 53 bits) ainda dá o valor mais próximo.
            let _ = CFNumberGetValue(
                cf as CFNumberRef,
                kCFNumberFloat64Type,
                (&raw mut v).cast::<c_void>(),
            );
            Valor::Num(v)
        } else if id == CFDataGetTypeID() {
            let d = cf as CFDataRef;
            let n = CFDataGetLength(d);
            let p = CFDataGetBytePtr(d);
            if p.is_null() || !(0..=LIMITE).contains(&n) {
                return Valor::Outro;
            }
            Valor::Dados(std::slice::from_raw_parts(p, n as usize).to_vec())
        } else if id == CFDictionaryGetTypeID() {
            dicionario(cf as CFDictionaryRef, profundidade).map_or(Valor::Outro, Valor::Dic)
        } else {
            Valor::Outro
        }
    }
}

/// Converte um CFDictionary (emprestado) em [`Dicionario`]; só entram as chaves de texto.
///
/// # Safety
/// `d` é nulo ou um CFDictionary válido durante a chamada.
pub(crate) unsafe fn dicionario(d: CFDictionaryRef, profundidade: u8) -> Option<Dicionario> {
    if d.is_null() || profundidade >= PROFUNDIDADE_MAXIMA {
        return None;
    }
    // SAFETY: `d` é um CFDictionary válido; os dois vetores têm `n` posições.
    unsafe {
        let n = CFDictionaryGetCount(d);
        if !(0..=LIMITE).contains(&n) {
            return None;
        }
        let mut chaves: Vec<*const c_void> = vec![std::ptr::null(); n as usize];
        let mut valores: Vec<*const c_void> = vec![std::ptr::null(); n as usize];
        CFDictionaryGetKeysAndValues(d, chaves.as_mut_ptr(), valores.as_mut_ptr());
        let mut r = Dicionario::new();
        for (k, v) in chaves.into_iter().zip(valores) {
            if k.is_null() || CFGetTypeID(k) != CFStringGetTypeID() {
                continue;
            }
            if let Some(nome) = texto_de(k.cast()) {
                r.insert(nome, valor(v, profundidade + 1));
            }
        }
        Some(r)
    }
}
