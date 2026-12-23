//! Porta dos sensores: o que o motor pede ao hardware a cada tique.
//!
//! Os sensores reais (Linux, Windows, macOS) implementam [`Sensores`] nas unidades R3a, R4a e
//! R5a. O motor só conhece este trait e a [`Leitura`], que usa os tipos do contrato.

use nexobar_contrato::atual::{Cpu, Disco, Gpu, GpuItem, Ram, Ssd, TopCpu, Volume};
use nexobar_contrato::medida::Medida;
use nexobar_contrato::nulavel::Nulavel;

/// Uma leitura do hardware: os blocos do `atual.json` que vêm dos sensores. O motor acrescenta
/// `v`, `rev`, `host`, `ts`, `hora`, `produtor`, `cadencia_s`, os complementos e o bloco `ia`.
///
/// Valor sem leitura fica ausente ou `null` (`Nulavel`), com `motivo` quando o contrato o prevê. Nunca é zero.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Leitura {
    /// Processador.
    pub cpu: Nulavel<Cpu>,
    /// Memória.
    pub ram: Nulavel<Ram>,
    /// Primeiro disco.
    pub ssd: Nulavel<Ssd>,
    /// GPU principal (`atual::gpu_principal`). Sem GPU, `Nulo`: o `telemetria.sh` grava `null`.
    pub gpu: Nulavel<Gpu>,
    /// Todas as GPUs: `id` `gpu:<n>` por endereço PCI crescente.
    pub gpus: Option<Vec<GpuItem>>,
    /// Todos os discos: `id` `disk:<n>`.
    pub discos: Option<Vec<Disco>>,
    /// Volumes com letra, de todos os discos (só o Windows grava).
    pub volumes: Option<Vec<Volume>>,
    /// Rotação das ventoinhas.
    pub ventoinhas_rpm: Nulavel<Vec<Medida>>,
    /// Processos que mais usam CPU.
    pub top_cpu: Nulavel<Vec<TopCpu>>,
    /// Segundos desde o boot.
    pub uptime_s: Nulavel<i64>,
    /// Sessões do Claude em andamento.
    pub claude_sessoes: Nulavel<i64>,
}

/// Fonte das leituras de hardware.
pub trait Sensores: Send {
    /// Lê o hardware. Mantém o estado entre chamadas (CPU e disco medem por diferença). Falha
    /// de um sensor vira campo ausente com `motivo`, não erro.
    fn ler(&mut self) -> Leitura;
}
