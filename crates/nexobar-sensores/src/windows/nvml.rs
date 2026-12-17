//! Carga da NVML no Windows. A DLL só é procurada em `System32`
//! (`LOAD_LIBRARY_SEARCH_SYSTEM32`), nunca na pasta do programa nem no diretório atual.

use libloading::os::windows::{LOAD_LIBRARY_SEARCH_SYSTEM32, Library};

pub(crate) use crate::nvml::Nvml;

/// Carrega e inicializa a NVML. `None` sem `nvml.dll`, sem símbolo ou sem GPU NVIDIA.
pub(crate) fn abrir() -> Option<Nvml> {
    // SAFETY: `nvml.dll` é DLL de driver da NVIDIA em System32; a rotina de carga dela não roda
    // código nosso.
    let lib = unsafe { Library::load_with_flags("nvml.dll", LOAD_LIBRARY_SEARCH_SYSTEM32) }.ok()?;
    Nvml::de_biblioteca(lib.into())
}
