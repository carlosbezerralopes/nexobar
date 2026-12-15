//! Parte nativa. Único lugar do crate com `unsafe`.

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{Grupo, Trabalho, consultar};

#[cfg(not(windows))]
mod outro {
    use crate::{Cancelamento, Consulta, ErroPty, Observador, Pty};

    /// Sem terminal nesta plataforma até a unidade R2c.
    #[derive(Debug)]
    pub(crate) struct Trabalho;

    impl Trabalho {
        pub(crate) fn matar(&self, _codigo: u32) {}
    }

    /// Sem Job nesta plataforma: o `nexobar-ia` usa o grupo de processos do Unix.
    #[derive(Debug)]
    pub(crate) struct Grupo;

    impl Grupo {
        pub(crate) fn novo() -> Self {
            Self
        }

        pub(crate) fn flags_de_criacao(&self) -> u32 {
            0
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
#[cfg(not(windows))]
pub(crate) use outro::{Grupo, Trabalho, consultar};
