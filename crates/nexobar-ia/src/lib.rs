//! Cotas de IA do serviço: parsers puros e identidade das contas do Claude (unidade R2a) e
//! os clientes sem terminal (unidade R2b).
//!
//! Cada parser recebe o texto que a CLI já produziu e devolve uma [`Leitura`] ou um [`Erro`],
//! sem processo e sem rede. O Claude só entra por terminal (`/usage` numa tela emulada, R2c);
//! Codex, Kiro, Antigravity e Copilot entram por JSON-RPC, texto ou `gh api`, executados por
//! [`clientes`] como provedores do motor.
//!
//! - [`tela`]: emulador da tela do terminal, só o quadro atual.
//! - [`claude_uso`]: `/usage` do Claude, plano, telas bloqueadas e protocolo da consulta.
//! - [`codex`], [`kiro`], [`antigravity`], [`copilot`]: respostas dos outros clientes.
//! - [`janelas`]: [`Leitura`] em janelas do `ia.json`, com os ids canônicos do contrato.
//! - [`contas`]: identidade e descoberta de contas do Claude, só pelo `.claude.json`.
//! - [`clientes`]: os quatro provedores sem terminal, com queda do Kiro ACP para o v2.
//! - [`atividade`]: atividade das sessões locais (`atividade` do `ia.json`); [`sessoes`]: processos
//!   e `claude_sessoes`; [`claude_atividade`]: a pasta de sessões de cada conta do Claude; [`outros`]: Cursor e Grok, sem ligação ao contrato.
//! - [`contagem`]: sessões abertas por conta (`sessoes` do `ia.json`) do Claude, Codex, Kiro e
//!   Antigravity, só por processos e arquivos pequenos.
//! - [`localizar`]: onde estão as CLIs (função pura sobre home e PATH, injetável).
//!
//! Onde o Swift (Mac) e o C# (Windows) divergem, a escolha vem de `fixtures/ia/casos.json`.

#![forbid(unsafe_code)]

mod ansi;
pub mod antigravity;
pub mod atividade;
pub mod claude_atividade;
pub mod claude_uso;
pub mod clientes;
pub mod codex;
pub mod contagem;
pub mod contas;
pub mod copilot;
pub mod erro;
pub mod janelas;
pub mod kiro;
pub mod localizar;
pub mod modelo;
pub mod outros;
mod processo;
pub mod sessoes;
pub mod tela;
mod tempo;
mod texto;

pub use erro::Erro;
pub use modelo::{JanelaLida, Leitura};

/// Teto da saída de uma CLI de IA: acima dele o parser recusa (`Erro::Excesso`).
pub const SAIDA_MAXIMA: usize = 512 * 1024;
/// Teto de um quadro de terminal do Claude.
pub const QUADRO_MAXIMO: usize = 256 * 1024;
