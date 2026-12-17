//! `nexobar-sensores-cpu`: serviço elevado mínimo do Windows que substitui o `NexoBar.Sensors`
//! .NET e o LibreHardwareMonitor.
//!
//! - Lê a temperatura da CPU pelo driver PawnIO, só por IOCTL (`\Device\PawnIO`), com os módulos
//!   `IntelMSR.bin` ou `AMDFamily17.bin` conferidos por SHA-256 fixado ([`modulos`]).
//! - Lê a temperatura dos discos por `IOCTL_STORAGE_QUERY_PROPERTY` (o mesmo código do núcleo).
//! - Publica a amostra no pipe `NexoBar.Sensors.v1`, no formato do `SensorProtocol` do C#
//!   ([`amostra`]), com a mesma ACL do serviço .NET: leitura para usuários autenticados e
//!   controle total só para SYSTEM e Administradores. O pipe só sai do serviço; não há entrada.
//! - Não usa rede.
//!
//! [`registradores`], [`amostra`] e [`modulos`] são código puro e rodam em qualquer sistema.
//! O `unsafe` fica só em `windows`.

pub mod amostra;
pub mod modulos;
pub mod registradores;

#[cfg(windows)]
#[allow(unsafe_code)]
pub mod windows;
