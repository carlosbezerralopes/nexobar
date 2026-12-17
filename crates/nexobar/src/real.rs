//! Sensores e provedores reais de `nexobar servico` (Windows, Linux e macOS).
//!
//! Liga os crates que não se conhecem: os sensores sem elevação (`nexobar-sensores`; no Windows,
//! com a temperatura da CPU pelo pipe do serviço de sensores), as sessões e os clientes de IA
//! (`nexobar-ia`) e o terminal do Claude (`nexobar-pty`, por `claude.rs`). O que difere por
//! sistema fica nas funções `cfg`: os sensores, o nome do host e a descoberta do Claude. O
//! terminal do Claude é o ConPTY no Windows e o pty Unix no Linux e no macOS.

use crate::claude::ProvedorClaude;
use nexobar_ia::clientes::provedores_sem_terminal_com_atividade;
#[cfg(windows)]
use nexobar_ia::localizar::Executavel;
use nexobar_ia::localizar::{Localizador, LocalizadorSistema};
use nexobar_ia::sessoes::{Processos, ProcessosDoSistema, ProcessosEmCache, SensoresComSessoes};
use nexobar_motor::relogio::Sistema;
use nexobar_motor::{Dependencias, Provedor, Sensores};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// A lista de processos vale por este tempo: a atividade a pede a cada 10 s e o `claude_sessoes`
/// a cada tique, mas o sistema só a entrega por um processo auxiliar.
const VALIDADE_PROCESSOS: Duration = Duration::from_secs(10);

/// Espera entre a leitura de aquecimento e a do passo único: CPU, disco, PDH e IOReport medem
/// por diferença, e a primeira leitura só fixa a referência.
const AQUECIMENTO: Duration = Duration::from_secs(2);

#[cfg(windows)]
const SEM_HOME: &str = "sem pasta pessoal (defina USERPROFILE)";
#[cfg(unix)]
const SEM_HOME: &str = "sem pasta pessoal (defina HOME)";

/// Só o `claude.exe` nativo vale (o shim `.cmd` e o `.ps1` do npm nunca rodam).
#[cfg(windows)]
#[derive(Debug)]
struct LocalizadorClaude {
    home: PathBuf,
    path: Option<String>,
    app_data: PathBuf,
}

#[cfg(windows)]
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

/// Nome do computador sem controles, ou `padrao` se o sistema não o informa.
pub(crate) fn nome_do_host() -> String {
    nome_do_sistema()
        .map(|n| n.chars().filter(|c| !c.is_control()).collect::<String>())
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| PADRAO_HOST.to_string())
}

#[cfg(windows)]
const PADRAO_HOST: &str = "windows";
#[cfg(target_os = "linux")]
const PADRAO_HOST: &str = "linux";
#[cfg(target_os = "macos")]
const PADRAO_HOST: &str = "macos";

/// `COMPUTERNAME` no Windows.
#[cfg(windows)]
fn nome_do_sistema() -> Option<String> {
    std::env::var("COMPUTERNAME").ok()
}

/// No Linux, o `hostname` do kernel.
#[cfg(target_os = "linux")]
fn nome_do_sistema() -> Option<String> {
    std::fs::read_to_string("/proc/sys/kernel/hostname").ok()
}

/// No macOS, o nome do computador que o Ajustes mostra (o mesmo do app Swift), com o nome de
/// rede local como reserva.
#[cfg(target_os = "macos")]
fn nome_do_sistema() -> Option<String> {
    ["ComputerName", "LocalHostName"]
        .into_iter()
        .find_map(scutil)
}

/// `scutil --get <chave>`, com prazo curto: o serviço não pode travar na partida.
#[cfg(target_os = "macos")]
fn scutil(chave: &str) -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::Instant;
    let mut filho = Command::new("/usr/sbin/scutil")
        .args(["--get", chave])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let limite = Instant::now() + Duration::from_secs(2);
    let status = loop {
        match filho.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() < limite => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = filho.kill();
                let _ = filho.wait();
                return None;
            }
        }
    };
    let mut saida = String::new();
    filho.stdout.take()?.read_to_string(&mut saida).ok()?;
    status.success().then_some(saida)
}

/// Sensores de hardware do sistema. Com `aquecer`, uma leitura de referência e a espera que a
/// CPU, o disco e a GPU precisam para medir por diferença.
fn hardware(aquecer: bool) -> Box<dyn Sensores> {
    #[cfg(windows)]
    let mut hardware = nexobar_sensores::SensoresWindows::novo().com_servico_de_sensores();
    #[cfg(target_os = "linux")]
    let mut hardware = nexobar_sensores::SensoresLinux::novo();
    #[cfg(target_os = "macos")]
    let mut hardware = nexobar_sensores::SensoresMacos::novo();
    if aquecer {
        let _referencia = hardware.ler();
        std::thread::sleep(AQUECIMENTO);
    }
    Box::new(hardware)
}

/// Localizador do Claude. Windows: só o `claude.exe` nativo. Linux e macOS: o `claude` de
/// `~/.local/bin`, do PATH e, no macOS, do Homebrew (o instalador nativo grava um link para o
/// binário versionado; o pacote npm vira um script com `#!`, que o terminal executa direto,
/// sem shell).
fn localizador_claude(home: &std::path::Path) -> Arc<dyn Localizador> {
    #[cfg(windows)]
    {
        let app_data = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join("AppData").join("Roaming"));
        Arc::new(LocalizadorClaude {
            home: home.to_path_buf(),
            path: std::env::var("PATH").ok(),
            app_data,
        })
    }
    #[cfg(not(windows))]
    {
        Arc::new(LocalizadorSistema::novo(
            home.to_path_buf(),
            std::env::var_os("PATH"),
        ))
    }
}

/// O Claude real: contas pelo `.claude.json` e terminal temporário.
fn claude_real(home: &std::path::Path, processos: &Arc<dyn Processos>) -> Arc<dyn Provedor> {
    let dirs_ambiente: Vec<PathBuf> = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .into_iter()
        .filter(|p| p.is_absolute())
        .collect();
    Arc::new(ProvedorClaude::novo(
        home.to_path_buf(),
        dirs_ambiente,
        localizador_claude(home),
        Arc::clone(processos),
    ))
}

/// O provedor do Claude sozinho, para `nexobar diagnosticar-claude`.
pub(crate) fn provedor_claude() -> Result<Arc<dyn Provedor>, &'static str> {
    let home = std::env::home_dir()
        .filter(|h| h.is_absolute())
        .ok_or(SEM_HOME)?;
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
        .ok_or(SEM_HOME)?;
    let processos: Arc<dyn Processos> = Arc::new(ProcessosEmCache::novo(
        Arc::new(ProcessosDoSistema),
        VALIDADE_PROCESSOS,
    ));
    let sensores = SensoresComSessoes::novo(hardware(aquecer), Arc::clone(&processos));
    let claude = claude_real(&home, &processos);
    let localizador: Arc<dyn Localizador> =
        Arc::new(LocalizadorSistema::do_ambiente().ok_or(SEM_HOME)?);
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

#[cfg(test)]
mod testes {
    use super::nome_do_host;

    #[test]
    fn o_host_nunca_vem_vazio_nem_com_controle() {
        let host = nome_do_host();
        assert!(!host.is_empty(), "host vazio");
        assert!(!host.chars().any(char::is_control), "controle no host");
        assert_eq!(host, host.trim());
    }
}
