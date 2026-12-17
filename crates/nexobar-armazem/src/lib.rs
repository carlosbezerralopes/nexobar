//! Armazém de arquivos do serviço de telemetria (`docs/SERVICO-TELEMETRIA.md`, seções 2, 3, 5 e 7).
//!
//! Faz toda a E/S em disco do contrato. Quem decide o que gravar e quando é o motor.
//! Só usa a biblioteca padrão: sem `unsafe` e sem dependência nova.
//!
//! - [`pastas`]: pastas canônicas (`TELEMETRIA_DIR`, `NEXOBAR_CONFIG`, XDG), resolvidas por
//!   função pura.
//! - [`atomico`]: arquivo novo por temporário e troca atômica; JSONL e log por acréscimo.
//! - [`trava`]: `servico.lock` e `ia.<cliente>.lock`.
//! - [`complementos`] e [`pedidos`]: entrada de ferramentas externas e dos visualizadores.
//! - [`retencao`]: apaga só o histórico e o log vencidos.

#![forbid(unsafe_code)]

pub mod atomico;
pub mod complementos;
pub mod data;
pub mod pastas;
pub mod pedidos;
pub mod retencao;
pub mod trava;

/// Código de saída da segunda instância do serviço.
pub const CODIGO_JA_EM_EXECUCAO: i32 = 3;
