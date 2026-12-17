//! `estado.json`, estado de remoto e pedidos. Seções 3 e 9 do contrato.

use crate::atual::Extra;
use crate::nulavel::Nulavel;
use serde::{Deserialize, Serialize};

/// `estado.json`: saúde do serviço.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Estado {
    /// Versão do esquema. Leitor exige 1.
    pub v: i64,
    /// Processo do serviço (inteiro positivo).
    pub pid: i64,
    /// `nexobar/<versão> (<so>)`.
    pub produtor: String,
    /// Epoch da partida.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inicio: Option<i64>,
    /// Epoch do último tique.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ultimo_tique: Option<i64>,
    /// `id` das contas com consulta em andamento. Ausente ou vazia = nenhuma.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consultando: Option<Vec<String>>,
    /// Cadências efetivas, `proximo` por conta, erros recentes e o resto.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Estado da conexão com uma máquina remota.
pub const ESTADOS_REMOTO: [&str; 3] = ["conectando", "conectado", "desconectado"];

/// `remotos/<nome>.estado.json`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct EstadoRemoto {
    /// Versão do esquema. Leitor exige 1.
    pub v: i64,
    /// Nome da entrada em `remotos`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nome: Option<String>,
    /// Rótulo para a tela.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub rotulo: Nulavel<String>,
    /// `conectando`, `conectado` ou `desconectado`.
    pub estado: String,
    /// Epoch em que o estado começou.
    pub desde: i64,
    /// Último erro curto.
    #[serde(default, skip_serializing_if = "Nulavel::e_ausente")]
    pub ultimo_erro: Nulavel<String>,
    /// Epoch da última leitura recebida.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recebido: Option<i64>,
    /// Campos que o tipo não conhece.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Clientes de IA que aceitam pedido.
pub const CLIENTES: [&str; 5] = ["claude", "codex", "kiro", "antigravity", "copilot"];

/// Pedido de consulta: um arquivo `ia-<cliente>.pedido` ou `ia-todos.pedido` em `pedidos/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pedido {
    /// Um cliente.
    Cliente(String),
    /// Todos os clientes.
    Todos,
}

impl Pedido {
    /// Nome do arquivo em `pedidos/`.
    pub fn nome_arquivo(&self) -> String {
        match self {
            Self::Cliente(c) => format!("ia-{c}.pedido"),
            Self::Todos => "ia-todos.pedido".to_string(),
        }
    }

    /// Lê o nome de um arquivo de `pedidos/`. Nome fora do contrato dá `None`.
    pub fn de_nome_arquivo(nome: &str) -> Option<Self> {
        let miolo = nome.strip_prefix("ia-")?.strip_suffix(".pedido")?;
        if miolo == "todos" {
            Some(Self::Todos)
        } else if CLIENTES.contains(&miolo) {
            Some(Self::Cliente(miolo.to_string()))
        } else {
            None
        }
    }
}
