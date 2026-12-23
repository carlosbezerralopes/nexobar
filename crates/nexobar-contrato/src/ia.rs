//! `ia.json` (`v: 1`, `rev: 2`): cotas e contas. Seção 6 do contrato.

use crate::atual::Extra;
use crate::medida::Medida;
use crate::nulavel::Nulavel;
use serde::{Deserialize, Serialize};

/// Janela de uso de uma conta.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Janela {
    /// `session`, `weekly`, `credits`, `bonus`, `primary`, `secondary`, `premium`, `chat`,
    /// `completions` ou `weekly_<modelo>`.
    pub id: String,
    /// Rótulo para a tela.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub nome: Nulavel<String>,
    /// Uso em pontos percentuais.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub uso: Nulavel<Medida>,
    /// Epoch do reset.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub reset: Nulavel<i64>,
    /// `modelo` nas janelas por modelo, e só nelas.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub escopo: Nulavel<String>,
    /// Campos que o tipo não conhece.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Conta de um cliente de IA.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Conta {
    /// `claude`, `codex`, `kiro`, `antigravity` ou `copilot`.
    pub cliente: String,
    /// `claude`, `claude:<hash8>`, `codex`... Ausente na rev 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Conta principal do cliente.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub principal: Option<bool>,
    /// 16 hexadecimais minúsculos, ou `null` quando o cliente não informa conta.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub chave: Nulavel<String>,
    /// E-mail mascarado, ou `null`.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub conta: Nulavel<String>,
    /// Rótulo para a tela.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub rotulo: Nulavel<String>,
    /// Plano da conta.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub plano: Nulavel<String>,
    /// Epoch da última leitura boa.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub lido: Nulavel<i64>,
    /// Epoch da última tentativa.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub tentado: Nulavel<i64>,
    /// Epoch da próxima consulta.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub proximo: Nulavel<i64>,
    /// Erro curto, sem saída de CLI.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub erro: Nulavel<String>,
    /// De onde veio a leitura (`cli`).
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub origem: Nulavel<String>,
    /// Janelas de uso.
    pub janelas: Vec<Janela>,
    /// `ativo` ou `aguardando` (G01a). Ausente = a fonte não informa.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub atividade: Nulavel<String>,
    /// Epoch da última observação da atividade.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub atividade_ts: Nulavel<i64>,
    /// De onde veio a atividade (`sessao-local`).
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub fonte: Nulavel<String>,
    /// Sessões abertas na conta (inteiro de 0 em diante). Ausente = a fonte não sabe contar;
    /// ausente nunca é zero.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub sessoes: Nulavel<i64>,
    /// Campos que o tipo não conhece.
    #[serde(flatten)]
    pub extra: Extra,
}

impl Conta {
    /// A conta tem `erro` com valor.
    pub fn tem_erro(&self) -> bool {
        self.erro.valor().is_some()
    }
}

/// `ia.json`, e o bloco `ia` do `atual.json`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Ia {
    /// Versão do esquema. Leitor exige 1.
    pub v: i64,
    /// Revisão menor (1 quando ausente).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<i64>,
    /// Nome da máquina.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// Epoch da gravação.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escrito: Option<i64>,
    /// `nexobar/<versão> (<so>)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub produtor: Option<String>,
    /// `ia_s` efetivo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cadencia_s: Option<i64>,
    /// Contas, com a principal de cada cliente primeiro.
    pub contas: Vec<Conta>,
    /// Campos que o tipo não conhece.
    #[serde(flatten)]
    pub extra: Extra,
}

impl Ia {
    /// Primeira conta do cliente. Com a ordem do contrato, é a principal.
    pub fn principal_de(&self, cliente: &str) -> Option<&Conta> {
        self.contas.iter().find(|c| c.cliente == cliente)
    }

    /// Cada cliente tem a conta principal na frente das outras dele (regra do leitor antigo,
    /// que guarda a primeira conta por cliente).
    pub fn principal_primeiro(&self) -> bool {
        let mut clientes: Vec<&str> = Vec::new();
        for c in &self.contas {
            if !clientes.contains(&c.cliente.as_str()) {
                clientes.push(&c.cliente);
            }
        }
        clientes.iter().all(|cli| {
            let mut grupo = self.contas.iter().filter(|c| c.cliente == *cli);
            grupo
                .position(|c| c.principal == Some(true))
                .is_none_or(|p| p == 0)
        })
    }

    /// Põe a conta principal de cada cliente na frente das outras dele. A ordem dos clientes
    /// e a das demais contas ficam como estão.
    pub fn ordenar_principal_primeiro(&mut self) {
        let mut clientes: Vec<String> = Vec::new();
        for c in &self.contas {
            if !clientes.contains(&c.cliente) {
                clientes.push(c.cliente.clone());
            }
        }
        let mut resto = std::mem::take(&mut self.contas);
        for cliente in clientes {
            let (mut do_cliente, outras): (Vec<Conta>, Vec<Conta>) =
                resto.into_iter().partition(|c| c.cliente == cliente);
            resto = outras;
            do_cliente.sort_by_key(|c| c.principal != Some(true));
            self.contas.extend(do_cliente);
        }
    }
}
