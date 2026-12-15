//! `servico.json` (`v: 1`): configuração do serviço. Seção 4 do contrato.

use crate::atual::Extra;
use crate::nulavel::Nulavel;
use serde::{Deserialize, Serialize};

/// Faixa aceita de `maquina_s`.
pub const FAIXA_MAQUINA_S: (i64, i64) = (2, 15);
/// Faixa aceita de `ia_s`.
pub const FAIXA_IA_S: (i64, i64) = (120, 3600);
/// Faixa aceita de `retencao_dias`.
pub const FAIXA_RETENCAO_DIAS: (i64, i64) = (1, 365);
/// Teto de `historico_s`; o piso é o `maquina_s` ajustado.
pub const TETO_HISTORICO_S: i64 = 300;
/// Padrão de `maquina_s`.
pub const PADRAO_MAQUINA_S: i64 = 5;
/// Padrão de `ia_s`.
pub const PADRAO_IA_S: i64 = 300;
/// Padrão de `retencao_dias`.
pub const PADRAO_RETENCAO_DIAS: i64 = 14;
/// Padrão de `historico_s`.
pub const PADRAO_HISTORICO_S: i64 = 30;

/// Provedores ligados ou desligados.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Provedores {
    /// Claude.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude: Option<bool>,
    /// Codex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex: Option<bool>,
    /// Kiro.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kiro: Option<bool>,
    /// Antigravity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub antigravity: Option<bool>,
    /// Copilot (desligado por padrão).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copilot: Option<bool>,
    /// Provedores que o tipo não conhece.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Conta do Claude declarada na configuração.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ContaClaudeCfg {
    /// `claude` ou `claude:<hash8>`.
    pub id: String,
    /// Pasta de configuração da conta.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub pasta: Nulavel<String>,
    /// Rótulo para a tela.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub rotulo: Nulavel<String>,
    /// Conta principal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub principal: Option<bool>,
    /// Campos que o tipo não conhece.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Bloco `claude`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ClaudeCfg {
    /// Pasta de trabalho da consulta.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub pasta_trabalho: Nulavel<String>,
    /// Detecta contas `~/.claude-<nome>` sozinho.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detectar_contas: Option<bool>,
    /// Contas declaradas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contas: Option<Vec<ContaClaudeCfg>>,
    /// Contas que o serviço ignora.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ignoradas: Option<Vec<String>>,
    /// Campos que o tipo não conhece.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Bloco `codex`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CodexCfg {
    /// Pasta de trabalho da consulta.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub pasta_trabalho: Nulavel<String>,
    /// Campos que o tipo não conhece.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Entrada de `remotos[]` (seção 9). Só o `~/.agents` grava.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Remoto {
    /// Casa `^[A-Za-z0-9][A-Za-z0-9._-]{0,62}$`.
    pub nome: String,
    /// Rótulo para a tela.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub rotulo: Nulavel<String>,
    /// `linux`, `windows` ou `macos`.
    pub sistema: String,
    /// `false` tira o bloco `ia` da cópia.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ia: Option<bool>,
    /// Cada tentativa é a lista de argumentos do `ssh` antes do comando.
    pub tentativas: Vec<Vec<String>>,
    /// Comando que acorda a máquina. Vem só da configuração.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub acordar: Nulavel<Vec<String>>,
    /// Campos que o tipo não conhece.
    #[serde(flatten)]
    pub extra: Extra,
}

/// `servico.json`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Servico {
    /// Versão do esquema. Leitor exige 1.
    pub v: i64,
    /// Publica a telemetria em arquivo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publicar: Option<bool>,
    /// Leitura do hardware, em segundos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maquina_s: Option<i64>,
    /// Linha de histórico, em segundos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub historico_s: Option<i64>,
    /// Cadência das cotas por conta, em segundos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ia_s: Option<i64>,
    /// Retenção do histórico, dos remotos e dos logs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retencao_dias: Option<i64>,
    /// Provedores.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provedores: Option<Provedores>,
    /// Bloco do Claude.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude: Option<ClaudeCfg>,
    /// Bloco do Codex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex: Option<CodexCfg>,
    /// Máquinas remotas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remotos: Option<Vec<Remoto>>,
    /// Campos que o tipo não conhece.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Um valor que o serviço trouxe para dentro da faixa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ajuste {
    /// Nome da chave do `servico.json`.
    pub campo: &'static str,
    /// Valor do arquivo.
    pub de: i64,
    /// Valor aplicado.
    pub para: i64,
}

/// Valores aplicados depois do ajuste de faixa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Faixas {
    /// `maquina_s` aplicado.
    pub maquina_s: i64,
    /// `ia_s` aplicado.
    pub ia_s: i64,
    /// `retencao_dias` aplicado.
    pub retencao_dias: i64,
    /// `historico_s` aplicado.
    pub historico_s: i64,
}

fn limitar(
    campo: &'static str,
    v: Option<i64>,
    padrao: i64,
    (lo, hi): (i64, i64),
    ajustes: &mut Vec<Ajuste>,
) -> i64 {
    let Some(v) = v else { return padrao };
    let ajustado = v.clamp(lo, hi);
    if ajustado != v {
        ajustes.push(Ajuste {
            campo,
            de: v,
            para: ajustado,
        });
    }
    ajustado
}

/// Aplica as faixas do contrato. Valor ausente usa o padrão. `historico_s` tem o
/// `maquina_s` já ajustado como piso. A lista de ajustes segue a ordem `maquina_s`, `ia_s`,
/// `retencao_dias`, `historico_s`.
pub fn ajustar_faixas(
    maquina_s: Option<i64>,
    ia_s: Option<i64>,
    retencao_dias: Option<i64>,
    historico_s: Option<i64>,
) -> (Faixas, Vec<Ajuste>) {
    let mut ajustes = Vec::new();
    let maquina = limitar(
        "maquina_s",
        maquina_s,
        PADRAO_MAQUINA_S,
        FAIXA_MAQUINA_S,
        &mut ajustes,
    );
    let ia = limitar("ia_s", ia_s, PADRAO_IA_S, FAIXA_IA_S, &mut ajustes);
    let retencao = limitar(
        "retencao_dias",
        retencao_dias,
        PADRAO_RETENCAO_DIAS,
        FAIXA_RETENCAO_DIAS,
        &mut ajustes,
    );
    let historico = limitar(
        "historico_s",
        historico_s,
        PADRAO_HISTORICO_S,
        (maquina, TETO_HISTORICO_S),
        &mut ajustes,
    );
    (
        Faixas {
            maquina_s: maquina,
            ia_s: ia,
            retencao_dias: retencao,
            historico_s: historico,
        },
        ajustes,
    )
}

/// Configuração efetiva: padrões aplicados e valores dentro da faixa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Efetivo {
    /// Faixas aplicadas.
    pub faixas: Faixas,
    /// Grava os arquivos na pasta canônica.
    pub publicar: bool,
    /// Claude ligado.
    pub claude: bool,
    /// Codex ligado.
    pub codex: bool,
    /// Kiro ligado.
    pub kiro: bool,
    /// Antigravity ligado.
    pub antigravity: bool,
    /// Copilot ligado.
    pub copilot: bool,
}

impl Servico {
    /// A configuração que o serviço usa sem arquivo: só `v`.
    pub fn padrao() -> Self {
        Self {
            v: 1,
            ..Self::default()
        }
    }

    /// Padrões e faixas aplicados, mais a lista de ajustes para o `estado.json`.
    pub fn efetivo(&self) -> (Efetivo, Vec<Ajuste>) {
        let (faixas, ajustes) = ajustar_faixas(
            self.maquina_s,
            self.ia_s,
            self.retencao_dias,
            self.historico_s,
        );
        let p = self.provedores.clone().unwrap_or_default();
        let efetivo = Efetivo {
            faixas,
            publicar: self.publicar.unwrap_or(true),
            claude: p.claude.unwrap_or(true),
            codex: p.codex.unwrap_or(true),
            kiro: p.kiro.unwrap_or(true),
            antigravity: p.antigravity.unwrap_or(true),
            copilot: p.copilot.unwrap_or(false),
        };
        (efetivo, ajustes)
    }
}
