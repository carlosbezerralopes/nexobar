//! Porta dos provedores de IA: o que o motor pede a cada cliente (Claude, Codex, Kiro,
//! Antigravity, Copilot).
//!
//! Os clientes reais chegam nas unidades R2a a R2e. O motor decide quando consultar e o que
//! gravar; o provedor só descobre contas e consulta uma delas.

use nexobar_contrato::Servico;
use nexobar_contrato::ia::Janela;
use std::fmt::{self, Debug};

/// Conta que o provedor oferece para consulta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContaAlvo {
    /// `claude`, `claude:<hash8>`, `codex`, `kiro`, `antigravity` ou `copilot`.
    pub id: String,
    /// Rótulo para a tela.
    pub rotulo: Option<String>,
    /// Conta principal do cliente. Vai primeiro no `ia.json`.
    pub principal: bool,
}

/// O que uma consulta boa devolve. O motor acrescenta `lido`, `tentado`, `proximo` e `erro`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LeituraIa {
    /// `chave` da conta (16 hexadecimais minúsculos), ou `None` se o cliente não informa conta.
    pub chave: Option<String>,
    /// E-mail mascarado. O motor mascara de novo o que vier com e-mail inteiro.
    pub conta: Option<String>,
    /// Plano da conta.
    pub plano: Option<String>,
    /// De onde veio a leitura (`cli`).
    pub origem: Option<String>,
    /// Janelas de uso.
    pub janelas: Vec<Janela>,
}

/// Estado da sessão local de um cliente (`atividade` do `ia.json`). "Ocioso" e "não sei" não
/// existem aqui: a conta fica sem o campo, que o leitor mostra como "não informada".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EstadoAtividade {
    /// A sessão trabalha (`ativo`).
    Ativo,
    /// A sessão espera o usuário (`aguardando`).
    Aguardando,
}

impl EstadoAtividade {
    /// Valor no contrato.
    pub fn como_texto(self) -> &'static str {
        match self {
            EstadoAtividade::Ativo => "ativo",
            EstadoAtividade::Aguardando => "aguardando",
        }
    }
}

/// Atividade observada numa conta. Não leva prompt, caminho nem nome de arquivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Atividade {
    /// Estado.
    pub estado: EstadoAtividade,
    /// Epoch da última observação do estado (do evento, não da leitura).
    pub ts: i64,
    /// De onde veio (`sessao-local`), de 1 a 40 caracteres.
    pub fonte: String,
}

/// Natureza da falha, que decide a espera da próxima tentativa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoFalha {
    /// Cliente fora do ar, sem sessão, tela mudou, tempo esgotado.
    Indisponivel,
    /// O provedor recusou por excesso de consultas.
    LimiteDeTaxa,
}

/// Falha de consulta. A mensagem vai ao `ia.json` (`erro`) e ao `estado.json`: até 120
/// caracteres, sem saída de CLI, sem caminho, sem e-mail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Falha {
    /// Natureza.
    pub tipo: TipoFalha,
    /// Texto curto.
    pub mensagem: String,
}

impl Falha {
    /// Falha comum.
    pub fn indisponivel(mensagem: impl Into<String>) -> Self {
        Self {
            tipo: TipoFalha::Indisponivel,
            mensagem: mensagem.into(),
        }
    }

    /// Falha por limite de taxa.
    pub fn limite_de_taxa(mensagem: impl Into<String>) -> Self {
        Self {
            tipo: TipoFalha::LimiteDeTaxa,
            mensagem: mensagem.into(),
        }
    }
}

impl fmt::Display for Falha {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.mensagem)
    }
}

impl std::error::Error for Falha {}

/// Um cliente de IA.
pub trait Provedor: Send + Sync + Debug {
    /// Nome do cliente: `claude`, `codex`, `kiro`, `antigravity` ou `copilot`.
    fn cliente(&self) -> &str;

    /// Contas que o cliente tem hoje, a principal primeiro. O motor chama na partida, a cada
    /// recarga do `servico.json` e a cada minuto, então a descoberta precisa ser barata.
    fn contas(&self, cfg: &Servico) -> Vec<ContaAlvo>;

    /// Avisos para o log do serviço, desde a última chamada. O motor grava cada um uma vez e
    /// o provedor esquece o que entregou. Sem aviso por padrão.
    fn drenar_avisos(&self) -> Vec<String> {
        Vec::new()
    }

    /// Consulta uma conta. Roda numa thread própria: pode demorar, mas o provedor impõe o próprio
    /// tempo limite e encerra os processos que abriu. `agora` é o epoch do início da consulta.
    fn consultar(&self, conta: &ContaAlvo, agora: i64) -> Result<LeituraIa, Falha>;

    /// Atividade da sessão local da conta (R2e). O motor chama a cada 10 s, na thread dele: só
    /// leia arquivos pequenos e limitados, não pegue a trava `ia.<cliente>.lock` e peça a lista
    /// de processos por um cache compartilhado, nunca por um processo novo a cada chamada.
    /// `None` = a fonte não informa.
    fn atividade(&self, _conta: &ContaAlvo, _agora: i64) -> Option<Atividade> {
        None
    }

    /// Sessões abertas de cada conta do cliente (`sessoes` do `ia.json`): o `id` da conta e o
    /// número. Conta que a fonte não sabe contar fica de fora: ausente não é zero. O motor chama
    /// na mesma cadência da [`atividade`](Self::atividade), uma vez por provedor com conta
    /// ligada, na thread dele: as mesmas restrições valem (só arquivos pequenos, sem a trava
    /// `ia.<cliente>.lock`, lista de processos pelo cache compartilhado, nunca processo novo).
    /// O resultado não leva caminho, título nem texto de prompt: só números.
    fn sessoes(&self, _agora: i64) -> Vec<(String, i64)> {
        Vec::new()
    }
}
