//! Sensores de hardware do NexoBar (`docs/SERVICO-TELEMETRIA.md`, seção 2).
//!
//! Cada sistema implementa [`nexobar_motor::Sensores`] num módulo próprio. Este crate traz o
//! Windows sem elevação ([`SensoresWindows`]): `GetSystemTimes`, `GlobalMemoryStatusEx`, PDH,
//! D3DKMT, NVML por `libloading` e IOCTL de disco. A temperatura da CPU não vem daqui: ela
//! exige o serviço elevado (pipe `NexoBar.Sensors.v1`, lido por `windows::pipe` e interpretado por [`protocolo`])
//! e entra por [`SensoresWindows::com_servico_de_sensores`].
//!
//! A lógica de montagem (ordem e descarte de GPU, formato do `pci`, deltas, nomes de
//! instância do PDH) é código puro e roda em qualquer sistema: [`gpu`], [`disco`], [`cpu_ram`] e [`processos`].
//! O `unsafe` fica só em `windows`.

pub mod cpu_ram;
pub mod disco;
pub mod gpu;
pub mod processos;
pub mod protocolo;

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows;

#[cfg(windows)]
pub use windows::{SensoresWindows, discos_fisicos};
