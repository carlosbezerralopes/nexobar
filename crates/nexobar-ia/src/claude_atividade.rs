//! Atividade das contas do Claude: liga o `id` da conta à pasta de sessões dela. O provedor real
//! do Claude (R2c e R2d) pode envolver-se por [`ClaudeComAtividade`] ou chamar
//! [`pasta_da_conta`] e [`atividade_da_conta`] por conta própria. [`ClaudeComAtividade`] também
//! conta as sessões abertas de cada conta (`sessoes`, em [`crate::contagem`]); ele não vê as contas
//! escondidas por identidade repetida, que só o provedor real conhece.

use crate::atividade::ler_claude;
use crate::contagem::{ContaClaude, EstadoClaude, sessoes_claude};
use crate::contas::{
    AmbienteDesktop, candidatos_do_desktop, descobrir, identidade_de, identidade_do_desktop,
    pasta_principal,
};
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
    /// O que a contagem de sessões usa, renovado a cada `contas()`.
    estado: Mutex<EstadoClaude>,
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
            estado: Mutex::new(EstadoClaude::default()),
        }
    }

    /// Contas que `contas()` ofereceu, com a pasta e a `chave` de cada uma. Sem contas
    /// escondidas: o provedor de baixo não as informa.
    fn estado_das_contas(&self, alvos: &[ContaAlvo]) -> EstadoClaude {
        let contas = alvos
            .iter()
            .filter_map(|a| {
                let pasta = self.pasta(&a.id)?;
                let principal = pasta == pasta_principal(&self.home);
                let chave = identidade_de(if principal { None } else { Some(&pasta) }, &self.home)
                    .map(|i| i.chave);
                Some(ContaClaude {
                    id: a.id.clone(),
                    pasta,
                    chave,
                })
            })
            .collect();
        EstadoClaude {
            contas,
            escondidas: Vec::new(),
            desktop: identidade_do_desktop(&candidatos_do_desktop(&AmbienteDesktop::do_sistema(
                &self.home,
            ))),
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
        let alvos = self.base.contas(cfg);
        let novo = self.estado_das_contas(&alvos);
        if let Ok(mut g) = self.estado.lock() {
            *g = novo;
        }
        alvos
    }

    fn consultar(&self, conta: &ContaAlvo, agora: i64) -> Result<LeituraIa, Falha> {
        self.base.consultar(conta, agora)
    }

    fn atividade(&self, conta: &ContaAlvo, agora: i64) -> Option<Atividade> {
        let pasta = self.pasta(&conta.id)?;
        atividade_da_conta(&pasta, self.processos.as_ref(), agora)
    }

    fn sessoes(&self, _agora: i64) -> Vec<(String, i64)> {
        let estado = self.estado.lock().map(|g| g.clone()).unwrap_or_default();
        sessoes_claude(&estado, &self.processos.listar())
    }
}
