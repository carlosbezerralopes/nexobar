//! Parte do Windows. Todo o `unsafe` do crate fica nesta pasta.

pub mod canal;
mod cpu;
mod hash;
pub mod leitor;
mod pawnio;
pub mod servico;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};

fn largo(texto: &str) -> Vec<u16> {
    texto.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Handle do kernel fechado uma vez, no `drop`.
#[derive(Debug)]
pub(crate) struct Alca(pub(crate) HANDLE);

impl Alca {
    pub(crate) fn valida(h: HANDLE) -> Option<Self> {
        (!h.is_null() && h != INVALID_HANDLE_VALUE).then_some(Self(h))
    }
}

impl Drop for Alca {
    fn drop(&mut self) {
        // SAFETY: handle válido, aberto por quem criou a `Alca`, fechado uma vez.
        unsafe { CloseHandle(self.0) };
    }
}

// SAFETY: um HANDLE do kernel pode ser usado de qualquer thread.
unsafe impl Send for Alca {}
// SAFETY: as operações usadas (esperar, sinalizar) são seguras entre threads.
unsafe impl Sync for Alca {}

/// Evento de reinício manual: o sinal de parada do serviço.
#[derive(Debug)]
pub struct Evento(Alca);

impl Evento {
    /// Cria o evento, não sinalizado.
    pub fn novo() -> std::io::Result<Self> {
        // SAFETY: sem atributos nem nome.
        let h = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        Alca::valida(h)
            .map(Self)
            .ok_or_else(std::io::Error::last_os_error)
    }

    /// Sinaliza.
    pub fn sinalizar(&self) {
        // SAFETY: handle de evento válido.
        unsafe { SetEvent(self.0.0) };
    }

    /// Espera até `ms`; `true` se sinalizado.
    pub fn esperar(&self, ms: u32) -> bool {
        // SAFETY: handle de evento válido.
        unsafe { WaitForSingleObject(self.0.0, ms) == WAIT_OBJECT_0 }
    }

    pub(crate) fn handle(&self) -> HANDLE {
        self.0.0
    }
}

fn agora_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}
