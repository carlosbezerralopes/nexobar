//! Sensores do macOS: porta de `HardwareSensors.swift`, `GPUEnergy.swift`, `MachineMonitor.swift`,
//! `SSDMonitor.swift` e `MacTelemetry.swift` (R5a).
//!
//! A lógica vive em módulos puros, que compilam e testam em qualquer sistema:
//!
//! | Módulo | Conteúdo |
//! |---|---|
//! | [`smc`] | ABI de 80 bytes do AppleSMC, tipos `flt ` e `sp78`, leitor de chaves e varredura |
//! | [`chaves`] | Mapa de chaves por geração de chip, validade e resumo das temperaturas |
//! | [`ioreport`] | Unidade para joules e watts da GPU a partir dos canais do IOReport |
//! | [`registro`] | `PerformanceStatistics` do `IOAccelerator` e `IOBlockStorageDriver` |
//! | [`host`] | Ticks de CPU, fórmula da memória e leitura do `ps` |
//! | [`montagem`] | A [`Coleta`](montagem::Coleta) bruta vira a [`Leitura`](nexobar_motor::Leitura) |
//!
//! Só no macOS existem [`SensoresMacos`] e o módulo `sys`, onde fica todo o `unsafe`: IOKit,
//! CoreFoundation, IOReport (aberto por `dlopen`), Metal, mach e `sysctl`. O `sys` entrega
//! valores simples aos módulos puros e não decide nada.
//!
//! O IOReport e o AppleSMC são interfaces privadas da Apple, sem contrato de estabilidade: se o
//! macOS mudar, o campo fica ausente com `motivo`, nunca errado. Nenhum caminho abre rede,
//! pede senha ou escreve no AppleSMC. O `ps` é o único processo auxiliar, como no Swift.

pub mod chaves;
pub mod host;
pub mod ioreport;
pub mod montagem;
pub mod registro;
pub mod smc;

#[cfg(target_os = "macos")]
mod sistema;
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod sys;

#[cfg(target_os = "macos")]
pub use sistema::SensoresMacos;

/// O transporte real do AppleSMC, para gravar trocas com [`smc::Gravador`]
/// (`examples/gravar-smc.rs`). Só leitura: nenhum comando de escrita existe neste crate.
#[cfg(target_os = "macos")]
pub fn transporte_smc() -> impl smc::TransporteSmc {
    sys::iokit::TransporteReal::default()
}
