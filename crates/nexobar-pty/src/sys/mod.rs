//! Parte nativa. Único lugar do crate com `unsafe`.

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{Trabalho, consultar};

#[cfg(not(windows))]
mod outro {
    use crate::{Cancelamento, Consulta, ErroPty, Observador, Pty};

    /// Sem terminal nesta plataforma até a unidade R2c.
    #[derive(Debug)]
    pub(crate) struct Trabalho;

    impl Trabalho {
        pub(crate) fn matar(&self, _codigo: u32) {}
    }

    pub(crate) fn consultar<O: Observador>(
        _pty: &Pty,
        _consulta: &Consulta,
        _observador: &mut O,
        _cancelamento: &Cancelamento,
    ) -> Result<O::Saida, ErroPty> {
        Err(ErroPty::NaoSuportado)
    }
}
#[cfg(not(windows))]
pub(crate) use outro::{Trabalho, consultar};
