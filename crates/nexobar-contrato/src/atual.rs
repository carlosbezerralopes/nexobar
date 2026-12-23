//! `atual.json` (`v: 1`, `rev: 2`): leitura da máquina. Seção 5 do contrato.
//!
//! Campo desconhecido, inclusive os complementos mesclados (`fila`, `zscaler`...), fica em
//! `extra` e volta na gravação.

use crate::ia::Ia;
use crate::medida::Medida;
use crate::nulavel::Nulavel;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Resto do objeto que o tipo não conhece.
pub type Extra = Map<String, Value>;

/// Processador.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Cpu {
    /// Modelo do processador (G01a).
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub nome: Nulavel<String>,
    /// Uso em pontos percentuais.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub uso: Nulavel<Medida>,
    /// Temperatura máxima em °C.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub temp: Nulavel<Medida>,
    /// Média dos sensores em °C (só o macOS grava).
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub temp_media: Nulavel<Medida>,
    /// Carga média de 1 minuto.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub load1: Nulavel<Medida>,
    /// Causa de um valor ausente.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub motivo: Nulavel<String>,
    /// Campos que o tipo não conhece.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Memória.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Ram {
    /// GB em uso.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub usada_gb: Nulavel<Medida>,
    /// GB visíveis ao sistema.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub total_gb: Nulavel<Medida>,
    /// GB instalados.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub instalada_gb: Nulavel<Medida>,
    /// GB de swap em uso.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub swap_gb: Nulavel<Medida>,
    /// Causa de um valor ausente.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub motivo: Nulavel<String>,
    /// Campos que o tipo não conhece.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Primeiro disco.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Ssd {
    /// Uso em pontos percentuais (Linux).
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub uso: Nulavel<Medida>,
    /// Tempo ativo em pontos percentuais.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub ativo: Nulavel<Medida>,
    /// Bytes lidos por segundo.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub leitura_bs: Nulavel<Medida>,
    /// Bytes escritos por segundo.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub escrita_bs: Nulavel<Medida>,
    /// GB livres.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub livre_gb: Nulavel<Medida>,
    /// Temperatura em °C.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub temp: Nulavel<Medida>,
    /// Causa de um valor ausente.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub motivo: Nulavel<String>,
    /// Campos que o tipo não conhece.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Processo que usa a GPU.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct GpuProcesso {
    /// Identificador do processo.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub pid: Nulavel<i64>,
    /// VRAM em MB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vram_mb: Option<Medida>,
    /// Nome base do executável, nunca o caminho.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nome: Option<String>,
    /// Campos que o tipo não conhece.
    #[serde(flatten)]
    pub extra: Extra,
}

/// GPU principal: a dedicada de maior `vram_total_mb`; sem dedicada, a primeira de `gpus[]`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Gpu {
    /// Modelo.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub nome: Nulavel<String>,
    /// Uso em pontos percentuais.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub uso: Nulavel<Medida>,
    /// Temperatura máxima em °C.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub temp: Nulavel<Medida>,
    /// Média dos sensores em °C.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub temp_media: Nulavel<Medida>,
    /// VRAM em uso, MB.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub vram_mb: Nulavel<Medida>,
    /// VRAM total, MB.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub vram_total_mb: Nulavel<Medida>,
    /// Potência em watts.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub watts: Nulavel<Medida>,
    /// Processos que usam a GPU.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub processos: Option<Vec<GpuProcesso>>,
    /// Causa de um valor ausente.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub motivo: Nulavel<String>,
    /// Campos que o tipo não conhece.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Item de `gpus[]`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct GpuItem {
    /// `gpu:<n>`, por endereço PCI crescente.
    pub id: String,
    /// Chave estável `<vendor>:<device>@<bus>:<dev>.<fn>` (D-R4).
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub pci: Nulavel<String>,
    /// Modelo.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub nome: Nulavel<String>,
    /// Uso em pontos percentuais.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub uso: Nulavel<Medida>,
    /// Temperatura máxima em °C.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub temp: Nulavel<Medida>,
    /// Média dos sensores em °C.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub temp_media: Nulavel<Medida>,
    /// VRAM em uso, MB.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub vram_mb: Nulavel<Medida>,
    /// VRAM total, MB.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub vram_total_mb: Nulavel<Medida>,
    /// Causa de um valor ausente.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub motivo: Nulavel<String>,
    /// Campos que o tipo não conhece.
    #[serde(flatten)]
    pub extra: Extra,
}

impl Gpu {
    /// O bloco `gpu` que corresponde a um item de `gpus[]`.
    pub fn de_item(i: &GpuItem) -> Self {
        Self {
            nome: i.nome.clone(),
            uso: i.uso.clone(),
            temp: i.temp.clone(),
            temp_media: i.temp_media.clone(),
            vram_mb: i.vram_mb.clone(),
            vram_total_mb: i.vram_total_mb.clone(),
            motivo: i.motivo.clone(),
            ..Self::default()
        }
    }
}

/// GPU principal de `gpus[]`: a de maior `vram_total_mb`. Sem nenhuma VRAM informada, ou em
/// empate, vale a primeira (menor endereço PCI). `gpu` do `atual.json` descreve esta.
pub fn gpu_principal(gpus: &[GpuItem]) -> Option<&GpuItem> {
    let mut melhor: Option<(&GpuItem, f64)> = None;
    for g in gpus {
        let v = g.vram_total_mb.valor().map_or(f64::NEG_INFINITY, |m| m.0);
        if melhor.is_none_or(|(_, mv)| v > mv) {
            melhor = Some((g, v));
        }
    }
    melhor.map(|(g, _)| g)
}

/// Item de `discos[]`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Disco {
    /// `disk:<n>`.
    pub id: String,
    /// Modelo ou letra do volume (`C:` no Windows).
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub nome: Nulavel<String>,
    /// `ssd`, `hdd`, `nvme`...
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub tipo: Nulavel<String>,
    /// Tempo ativo em pontos percentuais.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub ativo: Nulavel<Medida>,
    /// Bytes lidos por segundo.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub leitura_bs: Nulavel<Medida>,
    /// Bytes escritos por segundo.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub escrita_bs: Nulavel<Medida>,
    /// GB livres.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub livre_gb: Nulavel<Medida>,
    /// Temperatura em °C.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub temp: Nulavel<Medida>,
    /// Causa de um valor ausente.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub motivo: Nulavel<String>,
    /// Campos que o tipo não conhece.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Volume com letra, em `volumes` (só o Windows grava). Ordem de letra, cruzando os discos.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Volume {
    /// Letra com dois-pontos (`C:`).
    pub nome: String,
    /// GB do volume, base 1024³, uma casa decimal.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub total_gb: Nulavel<Medida>,
    /// GB livres para o usuário, base 1024³, uma casa decimal.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub livre_gb: Nulavel<Medida>,
    /// % ocupado, inteiro de 0 a 100: `round((total - livre) / total * 100)`.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub uso: Nulavel<Medida>,
    /// `true` só no volume da pasta do Windows; nos demais o campo fica ausente.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sistema: Option<bool>,
    /// `id` do item de `discos[]` que contém o volume (`disk:<n>`).
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub disco: Nulavel<String>,
    /// Tempo ativo do volume em pontos percentuais (não do disco inteiro).
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub ativo: Nulavel<Medida>,
    /// Bytes lidos por segundo pelo volume.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub leitura_bs: Nulavel<Medida>,
    /// Bytes escritos por segundo pelo volume.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub escrita_bs: Nulavel<Medida>,
    /// Campos que o tipo não conhece.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Item de `top_cpu[]`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TopCpu {
    /// Identificador do processo.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub pid: Nulavel<i64>,
    /// Uso de CPU em pontos percentuais.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu: Option<Medida>,
    /// RAM em MB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ram_mb: Option<Medida>,
    /// Nome base do executável.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nome: Option<String>,
    /// Linha de comando, sem caminho pessoal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cmd: Option<String>,
    /// Campos que o tipo não conhece.
    #[serde(flatten)]
    pub extra: Extra,
}

/// `atual.json`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Atual {
    /// Versão do esquema. Leitor exige 1.
    pub v: i64,
    /// Revisão menor (1 quando ausente).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<i64>,
    /// Nome da máquina.
    pub host: String,
    /// Epoch da leitura.
    pub ts: i64,
    /// Hora local em ISO 8601.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hora: Option<String>,
    /// `nexobar/<versão> (<so>)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub produtor: Option<String>,
    /// `maquina_s` efetivo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cadencia_s: Option<i64>,
    /// Processador.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub cpu: Nulavel<Cpu>,
    /// Memória.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub ram: Nulavel<Ram>,
    /// Primeiro disco.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub ssd: Nulavel<Ssd>,
    /// GPU principal (`gpus[]` item com maior `vram_total_mb`; sem VRAM informada, `gpus[0]`).
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub gpu: Nulavel<Gpu>,
    /// Todas as GPUs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpus: Option<Vec<GpuItem>>,
    /// Todos os discos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discos: Option<Vec<Disco>>,
    /// Volumes com letra, de todos os discos. Ausente sem volume válido.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volumes: Option<Vec<Volume>>,
    /// Rotação das ventoinhas.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub ventoinhas_rpm: Nulavel<Vec<Medida>>,
    /// Processos que mais usam CPU.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub top_cpu: Nulavel<Vec<TopCpu>>,
    /// Sessões do Claude em andamento.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub claude_sessoes: Nulavel<i64>,
    /// Segundos desde o boot.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub uptime_s: Nulavel<i64>,
    /// Cópia do `ia.json`.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub ia: Nulavel<Ia>,
    /// Campos que o tipo não conhece, inclusive os complementos mesclados.
    #[serde(flatten)]
    pub extra: Extra,
}
