//! Metal: o limite de memória que o macOS dá à GPU (`recommendedMaxWorkingSetSize`).
//!
//! No Apple Silicon a memória é unificada, e este é o `vram_total_mb`. O Swift o lê com
//! `MTLCreateSystemDefaultDevice()`. Aqui o Metal é aberto por `dlopen` e a propriedade vem
//! por `objc_msgSend` com o tipo de função exato da chamada (variádica não serve no arm64).

use libloading::Library;
use std::ffi::{c_char, c_void};

const BIBLIOTECA: &str = "/System/Library/Frameworks/Metal.framework/Metal";

#[link(name = "objc", kind = "dylib")]
unsafe extern "C" {
    fn sel_registerName(nome: *const c_char) -> *const c_void;
    fn objc_msgSend();
}

/// `recommendedMaxWorkingSetSize` do dispositivo padrão, em MiB. `None` sem Metal ou sem
/// dispositivo.
pub(crate) fn limite_mib() -> Option<f64> {
    // SAFETY: `MTLCreateSystemDefaultDevice` não tem argumentos e devolve um `id<MTLDevice>` +1
    // ou nulo. O dispositivo é um singleton do Metal: o +1 não é devolvido de propósito, porque
    // esta função roda uma vez por processo. A biblioteca também fica carregada (`forget`).
    // `recommendedMaxWorkingSetSize` é `uint64_t` sem argumentos além de `self` e `_cmd`, então
    // `objc_msgSend` pode ser chamada como `fn(id, SEL) -> u64`.
    unsafe {
        let lib = Library::new(BIBLIOTECA).ok()?;
        let criar = *lib
            .get::<unsafe extern "C" fn() -> *mut c_void>(b"MTLCreateSystemDefaultDevice\0")
            .ok()?;
        std::mem::forget(lib);
        let dispositivo = criar();
        if dispositivo.is_null() {
            return None;
        }
        let seletor = sel_registerName(c"recommendedMaxWorkingSetSize".as_ptr());
        let enviar = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(*mut c_void, *const c_void) -> u64,
        >(objc_msgSend);
        let bytes = enviar(dispositivo, seletor);
        (bytes > 0).then(|| bytes as f64 / 1_048_576.0)
    }
}
