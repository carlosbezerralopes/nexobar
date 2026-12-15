//! Motor do serviço de telemetria do NexoBar (`docs/SERVICO-TELEMETRIA.md`, seção 5).
//!
//! Faz o que o contrato manda o serviço fazer, sem ligação com o sistema: o tique da máquina, a
//! agenda de IA por conta, a mescla de complementos, o `estado.json` e a recarga do
//! `servico.json`. O relógio, os sensores e os provedores de IA entram por trait, e toda a
//! E/S em disco passa pelo `nexobar-armazem`.
//!
//! - [`motor`]: o [`Motor`] e o laço de um passo por segundo.
//! - [`agenda`]: regras puras de quando consultar de novo.
//! - [`config`]: carga, padrões e recarga do `servico.json`.
//! - [`relogio`], [`sensores`], [`provedor`]: as três portas.
//! - [`sintetico`]: sensores e provedores fictícios, para `--sintetico` e para testes.
//!
//! # `estado.json`
//!
//! Além dos campos do contrato (`v`, `pid`, `produtor`, `inicio`, `ultimo_tique`,
//! `consultando`), o motor grava, sem acento nas chaves:
//!
//! | Chave | Conteúdo |
//! |---|---|
//! | `maquina_s`, `ia_s`, `historico_s`, `retencao_dias` | Cadências efetivas, já dentro da faixa |
//! | `publicar` | Valor do `servico.json`; falso grava `atual.json`, `ia.json` e `estado.json` na pasta privada |
//! | `ajustes` | `[{campo, de, para}]` dos valores que o serviço trouxe para a faixa |
//! | `proximo` | `{ "<id da conta>": epoch }` |
//! | `complementos_fora` | `[{nome, motivo}]` dos complementos deixados fora da mescla |
//! | `erros` | Até 20 `{ts, msg}`, os mais novos por último, sem saída de CLI |

#![forbid(unsafe_code)]

pub mod agenda;
pub mod config;
pub mod motor;
pub mod provedor;
pub mod relogio;
pub mod sensores;
pub mod sintetico;

pub use motor::{Dependencias, ErroAbrir, Execucao, Identidade, Motor, Passo};
pub use provedor::{Atividade, ContaAlvo, EstadoAtividade, Falha, LeituraIa, Provedor, TipoFalha};
pub use relogio::Relogio;
pub use sensores::{Leitura, Sensores};
