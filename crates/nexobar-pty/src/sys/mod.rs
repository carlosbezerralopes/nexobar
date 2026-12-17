//! Parte nativa. Único lugar do crate com `unsafe`.

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{Grupo, Trabalho, consultar};

#[cfg(unix)]
#[allow(unsafe_code)]
mod unix;
#[cfg(unix)]
pub(crate) use unix::{Grupo, Trabalho, consultar};

#[cfg(not(any(windows, unix)))]
mod outro {
    use crate::{Cancelamento, Consulta, ErroPty, Observador, Pty};

    /// Sem terminal nesta plataforma.
    #[derive(Debug)]
    pub(crate) struct Trabalho;

    impl Trabalho {
        pub(crate) fn matar(&self, _codigo: u32) {}
    }

    #[derive(Debug)]
    pub(crate) struct Grupo;

    impl Grupo {
        pub(crate) fn novo() -> Self {
            Self
        }

        pub(crate) fn adotar(&self, _filho: &std::process::Child) -> std::io::Result<()> {
            Ok(())
        }

        pub(crate) fn matar(&self) -> bool {
            false
        }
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
#[cfg(not(any(windows, unix)))]
pub(crate) use outro::{Grupo, Trabalho, consultar};
