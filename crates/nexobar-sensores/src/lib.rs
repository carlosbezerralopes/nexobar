//! Sensores de hardware do NexoBar (`docs/SERVICO-TELEMETRIA.md`, seção 2).
//!
//! Cada sistema implementa [`nexobar_motor::Sensores`] num módulo próprio. Este crate traz o
//! Windows sem elevação ([`SensoresWindows`]): `GetSystemTimes`, `GlobalMemoryStatusEx`, PDH,
//! D3DKMT, NVML por `libloading` e IOCTL de disco. A temperatura da CPU não vem daqui: ela
//! exige o serviço elevado (pipe `NexoBar.Sensors.v1`, lido por `windows::pipe` e interpretado por [`protocolo`])
//! e entra por [`SensoresWindows::com_servico_de_sensores`].
//!
//! No macOS, [`macos`] porta `HardwareSensors.swift`, `GPUEnergy.swift`, `MachineMonitor.swift`,
//! `SSDMonitor.swift` e `MacTelemetry.swift`: AppleSMC, IOReport, IOKit, `IOBlockStorageDriver`,
//! Metal e mach, com o `unsafe` isolado em `macos::sys` (`SensoresMacos`). A decodificação (chaves
//! do AppleSMC, canais do IOReport, estatísticas do registro) é código puro e roda em qualquer sistema.
//!
//! A lógica de montagem (ordem e descarte de GPU, formato do `pci`, deltas, nomes de
//! instância do PDH) é código puro e roda em qualquer sistema: [`gpu`], [`disco`], [`cpu_ram`] e [`processos`].
//! A carga média estimada do Windows (`cpu.load1`, sem load average nativo) também: [`carga`].
//! O `unsafe` fica só em `windows`, `linux`, `nvml` e `macos::sys`.
//!
//! Linux (`SensoresLinux`): `/proc`, `/sys` (hwmon, `block`, `bus/pci`), `statvfs` e NVML por
//! `libloading` (opcional). Os parsers são puros ([`procfs`], [`disco_linux`]) e rodam em qualquer
//! sistema; a leitura nativa só compila no Linux.

pub mod carga;
pub mod cpu_ram;
pub mod disco;
pub mod disco_linux;
pub mod gpu;
pub mod macos;
pub mod processos;
pub mod procfs;
pub mod protocolo;

#[cfg(any(windows, target_os = "linux"))]
#[allow(unsafe_code)]
mod nvml;

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows;

#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
mod linux;

#[cfg(target_os = "linux")]
pub use linux::SensoresLinux;
#[cfg(windows)]
pub use windows::{SensoresWindows, discos_fisicos};

#[cfg(target_os = "macos")]
pub use macos::SensoresMacos;
