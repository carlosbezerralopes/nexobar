//! Atividade das contas do Claude: liga o `id` da conta à pasta de sessões dela. O provedor real
//! do Claude (R2c e R2d) pode envolver-se por [`ClaudeComAtividade`] ou chamar
//! [`pasta_da_conta`] e [`atividade_da_conta`] por conta própria.

use crate::atividade::ler_claude;
use crate::contas::{descobrir, pasta_principal};
use crate::sessoes::Processos;
use nexobar_contrato::Servico;
use nexobar_motor::{Atividade, ContaAlvo, Falha, LeituraIa, Provedor};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A descoberta de contas extras relê vários arquivos; o mapa `id` -> pasta dura 60 s.
const VALIDADE_MAPA: Duration = Duration::from_secs(60);

type Mapa = Vec<(String, PathBuf)>;

/// Pasta de configuração da conta: `claude` é a principal (`<home>/.claude`); `claude:<hash8>` é
/// a conta extra que a descoberta acha com esse `id`.
pub fn pasta_da_conta(
    id: &str,
    home: &Path,
    dirs_ambiente: &[PathBuf],
    registradas: &[PathBuf],
) -> Option<PathBuf> {
    if id == "claude" {
        return Some(pasta_principal(home));
    }
    descobrir(home, dirs_ambiente, registradas, &[])
        .into_iter()
        .find(|c| c.id == id)
        .map(|c| c.pasta)
}

/// Atividade de uma conta pelos arquivos de sessão da pasta dela.
pub fn atividade_da_conta(
    pasta: &Path,
    processos: &dyn Processos,
    agora: i64,
) -> Option<Atividade> {
    ler_claude(pasta, &processos.listar(), agora)?.para_contrato()
}

/// Provedor do Claude com a atividade das sessões locais. Cotas, contas e consulta vêm do
/// provedor de baixo.
#[derive(Debug)]
pub struct ClaudeComAtividade {
    base: Arc<dyn Provedor>,
    home: PathBuf,
    dirs_ambiente: Vec<PathBuf>,
    registradas: Vec<PathBuf>,
    processos: Arc<dyn Processos>,
    mapa: Mutex<Option<(Instant, Mapa)>>,
}

impl ClaudeComAtividade {
    /// Envolve `base` (o provedor do cliente `claude`).
    pub fn novo(
        base: Arc<dyn Provedor>,
        home: PathBuf,
        dirs_ambiente: Vec<PathBuf>,
        registradas: Vec<PathBuf>,
        processos: Arc<dyn Processos>,
    ) -> Self {
        Self {
            base,
            home,
            dirs_ambiente,
            registradas,
            processos,
            mapa: Mutex::new(None),
        }
    }

    fn pasta(&self, id: &str) -> Option<PathBuf> {
        if id == "claude" {
            return Some(pasta_principal(&self.home));
        }
        let mut g = self.mapa.lock().ok()?;
        if g.as_ref().is_none_or(|(t, _)| t.elapsed() >= VALIDADE_MAPA) {
            let novo = descobrir(&self.home, &self.dirs_ambiente, &self.registradas, &[])
                .into_iter()
                .map(|c| (c.id, c.pasta))
                .collect();
            *g = Some((Instant::now(), novo));
        }
        g.as_ref()?
            .1
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, p)| p.clone())
    }
}

impl Provedor for ClaudeComAtividade {
    fn cliente(&self) -> &str {
        self.base.cliente()
    }

    fn contas(&self, cfg: &Servico) -> Vec<ContaAlvo> {
        self.base.contas(cfg)
    }

    fn consultar(&self, conta: &ContaAlvo, agora: i64) -> Result<LeituraIa, Falha> {
        self.base.consultar(conta, agora)
    }

    fn atividade(&self, conta: &ContaAlvo, agora: i64) -> Option<Atividade> {
        let pasta = self.pasta(&conta.id)?;
        atividade_da_conta(&pasta, self.processos.as_ref(), agora)
    }
}
