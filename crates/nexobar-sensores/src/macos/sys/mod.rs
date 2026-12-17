//! Todo o `unsafe` do macOS fica nesta pasta: IOKit, CoreFoundation, IOReport (por `dlopen`),
//! Metal, mach e `sysctl`. Cada função entrega valores simples dos módulos puros de `macos`
//! (`Valor`, `Bloco`, `TicksCpu`, `Canal`...) e não decide nada.
//!
//! Compilação cruzada checa tipos, não símbolos nem ligação: o que está aqui só se prova rodando
//! num Mac (`tests/nativo_macos.rs`).

pub(crate) mod cf;
pub(crate) mod iokit;
pub(crate) mod ioreport;
pub(crate) mod mach;
pub(crate) mod metal;
pub(crate) mod volume;
