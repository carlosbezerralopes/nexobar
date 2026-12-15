//! Parsers puros das cotas de IA e identidade das contas do Claude (unidade R2a).
//!
//! Sem processo e sem rede: cada parser recebe o texto que a CLI já produziu e devolve uma
//! [`Leitura`] ou um [`Erro`]. O Claude só entra por terminal (`/usage` numa tela
//! emulada); os outros clientes entram por JSON-RPC, texto ou `gh api`, e quem os executa é o
//! `nexobar-ia` do R2b.
//!
//! - [`tela`]: emulador da tela do terminal, só o quadro atual.
//! - [`claude_uso`]: `/usage` do Claude, plano, telas bloqueadas e protocolo da consulta.
//! - [`codex`], [`kiro`], [`antigravity`], [`copilot`]: respostas dos outros clientes.
//! - [`janelas`]: [`Leitura`] em janelas do `ia.json`, com os ids canônicos do contrato.
//! - [`contas`]: identidade e descoberta de contas do Claude, só pelo `.claude.json`.
//!
//! Onde o Swift (Mac) e o C# (Windows) divergem, a escolha vem de `fixtures/ia/casos.json`.

#![forbid(unsafe_code)]

mod ansi;
pub mod antigravity;
pub mod claude_uso;
pub mod codex;
pub mod contas;
pub mod copilot;
pub mod erro;
pub mod janelas;
pub mod kiro;
pub mod modelo;
pub mod tela;
mod tempo;
mod texto;

pub use erro::Erro;
pub use modelo::{JanelaLida, Leitura};

/// Teto da saída de uma CLI de IA: acima dele o parser recusa (`Erro::Excesso`).
pub const SAIDA_MAXIMA: usize = 512 * 1024;
/// Teto de um quadro de terminal do Claude.
pub const QUADRO_MAXIMO: usize = 256 * 1024;
