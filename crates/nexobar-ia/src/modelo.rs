//! Resultado comum dos parsers. Tempo em epoch (segundos); percentual em pontos (0 a 100).

use serde::Serialize;

/// Uma janela de cota como a CLI a informou.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct JanelaLida {
    /// `session`, `weekly_all`, `weekly_model_<modelo>`, `primary`, `secondary`, `credits`,
    /// `bonus`, `premium`, `chat`, `completions` ou o id do grupo.
    pub id: String,
    /// Rótulo para a tela.
    pub nome: String,
    /// Uso em pontos percentuais. `None` quando a CLI não informa o total: nunca vira zero.
    pub uso: Option<f64>,
    /// Epoch do reset, só quando a CLI o informou de forma verificável.
    pub reset: Option<i64>,
    /// Duração da janela em minutos, só quando a CLI a informou.
    pub duracao_min: Option<f64>,
    /// Quantidade usada, quando a CLI a informa.
    pub usado: Option<f64>,
    /// Limite total, quando a CLI o informa.
    pub limite: Option<f64>,
    /// Quantidade restante, quando a CLI informa só ela.
    pub restante: Option<f64>,
    /// Unidade de `usado`, `limite` e `restante`.
    pub unidade: Option<String>,
    /// A janela é da conta, não de um modelo ou bucket auxiliar.
    pub da_conta: bool,
}

/// Leitura de um cliente.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Leitura {
    /// `claude`, `codex`, `kiro`, `antigravity` ou `copilot`.
    pub cliente: &'static str,
    /// Janelas, na ordem de apresentação.
    pub janelas: Vec<JanelaLida>,
    /// Percentual de destaque, quando existe uma janela da conta que o defina.
    pub titulo: Option<f64>,
    /// Plano, como o cliente o informou na mesma leitura.
    pub plano: Option<String>,
    /// De onde veio a leitura.
    pub fonte: String,
    /// Epoch da leitura.
    pub amostrada: i64,
}
