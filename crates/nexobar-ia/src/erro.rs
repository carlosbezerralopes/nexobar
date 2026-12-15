//! Erro dos parsers. A separação entre recusa e malformado decide a queda do Kiro ACP para o v2.

use serde::Serialize;
use std::fmt;

/// Falha de leitura. Nenhuma variante carrega saída de CLI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "erro", content = "motivo", rename_all = "snake_case")]
pub enum Erro {
    /// A CLI pede login. Nunca se tenta autenticar.
    Autenticacao,
    /// A CLI recusou por limite de consultas.
    LimiteConsultas,
    /// Tela de configuração inicial, confiança de pasta ou permissão: a pessoa resolve no terminal.
    ConfiguracaoPendente(&'static str),
    /// A resposta existe, mas ainda não traz cota (carregando, administrada, sem limite).
    Indisponivel(&'static str),
    /// Formato fora do esperado.
    Malformado(&'static str),
    /// Saída maior que o teto.
    Excesso,
}

impl Erro {
    /// Código curto e estável, usado nas fixtures.
    pub fn codigo(&self) -> &'static str {
        match self {
            Erro::Autenticacao => "autenticacao",
            Erro::LimiteConsultas => "limite_consultas",
            Erro::ConfiguracaoPendente(_) => "configuracao_pendente",
            Erro::Indisponivel(_) => "indisponivel",
            Erro::Malformado(_) => "malformado",
            Erro::Excesso => "excesso",
        }
    }

    /// Recusa da CLI: tentar outro caminho não adianta (`KiroQuery.AllowsFallback` do C#).
    pub fn e_recusa(&self) -> bool {
        matches!(
            self,
            Erro::Autenticacao | Erro::LimiteConsultas | Erro::ConfiguracaoPendente(_)
        )
    }

    /// O Kiro ACP cai para o v2 em resposta malformada ou sem cota, nunca em recusa nem excesso.
    pub fn permite_queda_v2(&self) -> bool {
        matches!(self, Erro::Malformado(_) | Erro::Indisponivel(_))
    }
}

impl fmt::Display for Erro {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Erro::Autenticacao => f.write_str("Sessão da CLI indisponível"),
            Erro::LimiteConsultas => f.write_str("Limite de consultas atingido"),
            Erro::ConfiguracaoPendente(m) | Erro::Indisponivel(m) | Erro::Malformado(m) => {
                f.write_str(m)
            }
            Erro::Excesso => f.write_str("Saída da CLI maior que o limite"),
        }
    }
}

impl std::error::Error for Erro {}
