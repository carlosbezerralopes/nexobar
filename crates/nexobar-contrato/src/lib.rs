//! Contrato de arquivos do serviço de telemetria do NexoBar (`docs/SERVICO-TELEMETRIA.md`).
//!
//! O documento e as fixtures de `fixtures/telemetria/` são a fonte normativa; este crate é
//! uma implementação. O conferidor `scripts/conferir-telemetria.py` continua o oráculo
//! independente. Sem E/S: quem lê e grava arquivo é o `nexobar-armazem`.
//!
//! - [`atual`], [`ia`], [`servico`], [`estado`]: tipos `serde`. Campo desconhecido fica em
//!   `extra` e volta na gravação; [`Nulavel`] separa ausente de `null`; [`medida::Medida`]
//!   grava número inteiro sem `.0`.
//! - [`conta`]: `chave`, máscara de e-mail e `id` de conta.
//! - [`leitura`]: regras de bytes, `v == 1`, limites e codificação (UTF-8 ou ASCII com `\uXXXX`).
//! - [`leitor`]: frescor e ordem das contas.
//! - [`regras`]: admissão de complemento e regras da rev 2 que o escritor confere. Não é
//!   porta do conferidor Python.

#![forbid(unsafe_code)]

pub mod atual;
pub mod conta;
pub mod estado;
pub mod ia;
pub mod leitor;
pub mod leitura;
pub mod medida;
pub mod nulavel;
pub mod regras;
pub mod servico;
pub mod texto;

pub use atual::Atual;
pub use estado::{Estado, EstadoRemoto, Pedido};
pub use ia::{Conta, Ia, Janela};
pub use nulavel::Nulavel;
pub use servico::Servico;

/// `produtor` do contrato: `nexobar/<versão> (<so>)`.
pub fn produtor(versao: &str, so: &str) -> String {
    format!("nexobar/{versao} ({so})")
}
