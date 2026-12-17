//! Sensores e provedores reais de `nexobar servico` no Windows.
//!
//! Liga os crates que não se conhecem: os sensores sem elevação (`nexobar-sensores`, com a
//! temperatura da CPU pelo pipe do serviço de sensores), as sessões e os clientes de IA
//! (`nexobar-ia`) e o terminal do Claude (`nexobar-pty`, por `claude.rs`).

use crate::claude::ProvedorClaude;
use nexobar_ia::clientes::provedores_sem_terminal_com_atividade;
use nexobar_ia::localizar::{Executavel, Localizador, LocalizadorSistema};
use nexobar_ia::sessoes::{Processos, ProcessosDoSistema, ProcessosEmCache, SensoresComSessoes};
use nexobar_motor::relogio::Sistema;
use nexobar_motor::{Dependencias, Provedor, Sensores};
use nexobar_sensores::SensoresWindows;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// A lista de processos vale por este tempo: a atividade a pede a cada 10 s e o `claude_sessoes`
/// a cada tique, mas o sistema só a entrega por um processo auxiliar.
const VALIDADE_PROCESSOS: Duration = Duration::from_secs(10);

/// Espera entre a leitura de aquecimento e a do passo único: CPU, disco e PDH medem por
/// diferença, e a primeira leitura só fixa a referência.
const AQUECIMENTO: Duration = Duration::from_secs(2);

/// Só o `claude.exe` nativo vale (o shim `.cmd` e o `.ps1` do npm nunca rodam).
#[derive(Debug)]
struct LocalizadorClaude {
    home: PathBuf,
    path: Option<String>,
    app_data: PathBuf,
}

impl Localizador for LocalizadorClaude {
    fn localizar(&self, binario: &str) -> Option<Executavel> {
        if binario != "claude" {
            return None;
        }
        nexobar_pty::claude::localizar_nativo(&self.home, self.path.as_deref(), &self.app_data).map(
            |programa| Executavel {
                programa,
                args_iniciais: Vec::new(),
            },
        )
    }
}

/// Nome do computador, do ambiente do Windows.
pub(crate) fn nome_do_host() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "windows".to_string())
}

/// O Claude real: só o `claude.exe` nativo, contas pelo `.claude.json` e terminal temporário.
fn claude_real(home: &std::path::Path, processos: &Arc<dyn Processos>) -> Arc<dyn Provedor> {
    let app_data = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join("AppData").join("Roaming"));
    let localizador_claude = LocalizadorClaude {
        home: home.to_path_buf(),
        path: std::env::var("PATH").ok(),
        app_data,
    };
    let dirs_ambiente: Vec<PathBuf> = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .into_iter()
        .filter(|p| p.is_absolute())
        .collect();
    Arc::new(ProvedorClaude::novo(
        home.to_path_buf(),
        dirs_ambiente,
        Arc::new(localizador_claude),
        Arc::clone(processos),
    ))
}

/// O provedor do Claude sozinho, para `nexobar diagnosticar-claude`.
pub(crate) fn provedor_claude() -> Result<Arc<dyn Provedor>, &'static str> {
    let home = std::env::home_dir()
        .filter(|h| h.is_absolute())
        .ok_or("sem pasta pessoal (defina USERPROFILE)")?;
    let processos: Arc<dyn Processos> = Arc::new(ProcessosEmCache::novo(
        Arc::new(ProcessosDoSistema),
        VALIDADE_PROCESSOS,
    ));
    Ok(claude_real(&home, &processos))
}

/// Dependências reais, ou o motivo de não haver. Com `aquecer` (passo único), os sensores já
/// têm uma referência quando o motor lê: sem ela, `ssd.ativo` e a taxa de disco saem ausentes.
pub(crate) fn dependencias(aquecer: bool) -> Result<Dependencias, &'static str> {
    let home = std::env::home_dir()
        .filter(|h| h.is_absolute())
        .ok_or("sem pasta pessoal (defina USERPROFILE)")?;
    let processos: Arc<dyn Processos> = Arc::new(ProcessosEmCache::novo(
        Arc::new(ProcessosDoSistema),
        VALIDADE_PROCESSOS,
    ));
    let mut hardware = SensoresWindows::novo().com_servico_de_sensores();
    if aquecer {
        let _referencia = hardware.ler();
        std::thread::sleep(AQUECIMENTO);
    }
    let sensores = SensoresComSessoes::novo(Box::new(hardware), Arc::clone(&processos));
    let claude = claude_real(&home, &processos);
    let localizador: Arc<dyn Localizador> = Arc::new(
        LocalizadorSistema::do_ambiente().ok_or("sem pasta pessoal (defina USERPROFILE)")?,
    );
    let mut provedores = vec![claude];
    provedores.extend(provedores_sem_terminal_com_atividade(
        &localizador,
        &home,
        &processos,
    ));
    Ok(Dependencias {
        relogio: Arc::new(Sistema),
        sensores: Box::new(sensores),
        provedores,
    })
}
