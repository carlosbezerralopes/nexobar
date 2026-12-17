//! CLI do NexoBar.
//!
//! ```text
//! nexobar servico [--uma-vez] [--sintetico]
//! nexobar --linha | --conky | --json
//! nexobar estado
//! nexobar config get [chave] | config set <chave> <valor>
//! nexobar pedir <claude|codex|kiro|antigravity|copilot|todos>
//! nexobar diagnosticar-claude [--espera <segundos>]
//! nexobar instalar-servico [--modo servico|completo] [--imprimir | --verificar] [--sem-ativar]
//!                          [--telemetria-dir <pasta>] [--config-dir <pasta>] [--bin-dir <pasta>]
//!                          [--app <NexoBar.app>] [--para linux|macos]
//! nexobar desinstalar-servico [--imprimir] [--bin-dir <pasta>] [--para linux|macos]
//! nexobar central [--config <arquivo>] [--uma-vez]
//! nexobar central --saude [--config <arquivo>] | central --versao
//! ```
//!
//! - `servico`: o serviço de telemetria. `--uma-vez` roda um passo e sai. `--sintetico` usa
//!   sensores e provedores fictícios e exige `TELEMETRIA_DIR` e `NEXOBAR_CONFIG`, para que dado
//!   falso nunca chegue à pasta que os visualizadores leem. Sem `--sintetico` o serviço usa os
//!   sensores e os clientes de IA reais, no Windows (R4a, R4b, R2a a R2e), no Linux (R2c, R3a) e
//!   no macOS (R2c, R5a, R5c); em outro sistema recusa. O `/usage` do Claude roda no ConPTY do
//!   Windows e no pty Unix do Linux e do macOS.
//! - `--linha`, `--conky`, `--json`: leitores do `atual.json` (ver `leitor.rs`).
//! - `estado`, `config`, `pedir`: visualizam e editam o que o contrato deixa para a CLI.
//! - `diagnosticar-claude`: consulta real do `/usage` por conta, sob a trava `ia.claude.lock`, sem
//!   gravar na pasta canônica (Windows, Linux e macOS).
//! - `instalar-servico`, `desinstalar-servico`: instalam o binário `nexobar-telemetria` e gravam
//!   e ativam, ou param e removem, o serviço da máquina: a unidade `systemd --user`
//!   `nexobar-telemetria.service` (Linux) ou o LaunchAgent `com.nexobar.telemetria` (macOS). Migram
//!   e removem o nome antigo. `--imprimir` vale em qualquer sistema; no Windows o instalador é o
//!   `NexoBar-Setup-x64.exe`.
//! - `central`: coleta central da telemetria por SSH e API HTTP só de leitura (crate
//!   `nexobar-central`; códigos de saída próprios, 70 = cão de guarda). Só em Unix: usa
//!   `ControlMaster` do OpenSSH, `rsync` e caminhos POSIX. No Windows o subcomando sai com 2.
//!
//! Códigos de saída: 0 ok, 1 falha de E/S ou dado inválido, 2 uso, 3 serviço já em execução.

#![forbid(unsafe_code)]

#[cfg_attr(
    not(any(windows, target_os = "linux", target_os = "macos")),
    allow(dead_code)
)]
mod claude;
mod config;
mod diagnostico;
mod estado;
mod instalar_servico;
mod leitor;
mod pedir;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod real;

use nexobar_armazem::pastas::{Pastas, So};
use nexobar_motor::relogio::Sistema;
use nexobar_motor::sintetico::{SensoresSinteticos, provedores_sinteticos};
use nexobar_motor::{Dependencias, Execucao, Identidade, Motor};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

const USO: &str = "uso: nexobar servico [--uma-vez] [--sintetico]
       nexobar --linha | --conky | --json
       nexobar estado
       nexobar config get [chave] | config set <chave> <valor>
       nexobar pedir <claude|codex|kiro|antigravity|copilot|todos>
       nexobar diagnosticar-claude [--espera <segundos>]
       nexobar instalar-servico [--modo servico|completo] [--imprimir | --verificar] [--sem-ativar] [--telemetria-dir <pasta>] [--config-dir <pasta>] [--bin-dir <pasta>] [--app <NexoBar.app>] [--para linux|macos]
       nexobar desinstalar-servico [--imprimir] [--bin-dir <pasta>] [--para linux|macos]
       nexobar central [--config <arquivo>] [--uma-vez]
       nexobar central --saude [--config <arquivo>] | central --versao";

fn nome_do_so(so: So) -> &'static str {
    match so {
        So::Linux => "linux",
        So::Macos => "macos",
        So::Windows => "windows",
    }
}

fn variavel_definida(nome: &str) -> bool {
    std::env::var_os(nome).is_some_and(|v| !v.is_empty())
}

fn servico(args: &[String]) -> ExitCode {
    let (mut uma_vez, mut sintetico) = (false, false);
    for a in args {
        match a.as_str() {
            "--uma-vez" => uma_vez = true,
            "--sintetico" => sintetico = true,
            _ => {
                eprintln!("{USO}");
                return ExitCode::from(2);
            }
        }
    }
    if sintetico && !(variavel_definida("TELEMETRIA_DIR") && variavel_definida("NEXOBAR_CONFIG")) {
        eprintln!(
            "nexobar servico --sintetico: defina TELEMETRIA_DIR e NEXOBAR_CONFIG com pastas de teste"
        );
        return ExitCode::from(2);
    }
    let Some(pastas) = Pastas::do_ambiente() else {
        eprintln!("nexobar servico: sem pasta de telemetria (defina HOME ou USERPROFILE)");
        return ExitCode::FAILURE;
    };
    let (host, deps) = if sintetico {
        let deps = Dependencias {
            relogio: Arc::new(Sistema),
            sensores: Box::new(SensoresSinteticos::novo()),
            provedores: provedores_sinteticos(),
        };
        ("host-sintetico".to_string(), deps)
    } else {
        match dependencias_reais(uma_vez) {
            Ok(r) => r,
            Err(motivo) => {
                eprintln!("nexobar servico: {motivo}");
                return ExitCode::from(2);
            }
        }
    };
    let ident = Identidade {
        host,
        produtor: nexobar_contrato::produtor(VERSAO, nome_do_so(So::ATUAL)),
        so: So::ATUAL,
    };
    let execucao = if uma_vez {
        Execucao::Sincrona
    } else {
        Execucao::Threads
    };
    let mut motor = match Motor::abrir(pastas, ident, deps, execucao) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(u8::try_from(e.codigo_de_saida()).unwrap_or(1));
        }
    };
    if uma_vez {
        let passo = motor.passo();
        if passo.atual_gravado {
            return ExitCode::SUCCESS;
        }
        eprintln!("nexobar servico: atual.json não foi gravado");
        return ExitCode::FAILURE;
    }
    motor.executar(&AtomicBool::new(false));
    ExitCode::SUCCESS
}

/// `nexobar diagnosticar-claude`: o provedor real do Claude, sob a trava, sem gravar na pasta
/// canônica.
fn diagnosticar_claude(args: &[String]) -> ExitCode {
    let Some(espera) = diagnostico::espera_dos_argumentos(args) else {
        eprintln!("{}", diagnostico::USO);
        return ExitCode::from(2);
    };
    let Ok(pastas) = pastas_ou_falha() else {
        return ExitCode::FAILURE;
    };
    let cfg = match std::fs::read(pastas.servico_json()) {
        Ok(b) => match serde_json::from_slice::<nexobar_contrato::Servico>(&b) {
            Ok(c) if c.v == 1 => c,
            _ => {
                eprintln!("nexobar diagnosticar-claude: servico.json fora do contrato");
                return ExitCode::FAILURE;
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => nexobar_contrato::Servico {
            v: 1,
            ..Default::default()
        },
        Err(e) => {
            eprintln!(
                "nexobar diagnosticar-claude: servico.json ilegível ({})",
                e.kind()
            );
            return ExitCode::FAILURE;
        }
    };
    let provedor = match provedor_claude_real() {
        Ok(p) => p,
        Err(motivo) => {
            eprintln!("nexobar diagnosticar-claude: {motivo}");
            return ExitCode::from(2);
        }
    };
    let agora = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    // A trava de consulta fica na pasta de saída que o `servico.json` indica.
    let saida = pastas.saida_conforme_servico().to_path_buf();
    if saida == pastas.vivo
        && let Err(e) = nexobar_armazem::pastas::criar_pasta_privada(&saida)
    {
        eprintln!(
            "nexobar diagnosticar-claude: pasta privada inacessível ({})",
            e.kind()
        );
        return ExitCode::FAILURE;
    }
    diagnostico::diagnosticar(
        provedor.as_ref(),
        &cfg,
        &saida.join("ia.claude.lock"),
        espera,
        agora,
        &mut std::io::stdout(),
    )
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn provedor_claude_real() -> Result<Arc<dyn nexobar_motor::Provedor>, &'static str> {
    real::provedor_claude()
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn provedor_claude_real() -> Result<Arc<dyn nexobar_motor::Provedor>, &'static str> {
    Err("ainda não há terminal do Claude para esta plataforma")
}

/// Host e dependências reais (Windows, Linux e macOS).
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn dependencias_reais(aquecer: bool) -> Result<(String, Dependencias), &'static str> {
    let deps = real::dependencias(aquecer)?;
    Ok((real::nome_do_host(), deps))
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn dependencias_reais(_aquecer: bool) -> Result<(String, Dependencias), &'static str> {
    Err("ainda não há sensores reais para esta plataforma; use --sintetico")
}

/// Pastas do ambiente, ou erro de uso para o chamador imprimir.
pub(crate) fn pastas_ou_falha() -> Result<Pastas, ExitCode> {
    Pastas::do_ambiente().ok_or_else(|| {
        eprintln!("nexobar: sem pasta de telemetria (defina HOME ou USERPROFILE)");
        ExitCode::FAILURE
    })
}

/// Versão do app no `produtor`. O build de release injeta `NEXOBAR_VERSAO`; sem ela, vale a do
/// crate (`0.0.0`, que marca um build de desenvolvimento).
const VERSAO: &str = match option_env!("NEXOBAR_VERSAO") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let resto = &args[1.min(args.len())..];
    match args.first().map(String::as_str) {
        Some("servico") => servico(resto),
        Some("--linha") if resto.is_empty() => leitor::executar(leitor::Modo::Linha),
        Some("--conky") if resto.is_empty() => leitor::executar(leitor::Modo::Conky),
        Some("--json") if resto.is_empty() => leitor::executar(leitor::Modo::Json),
        Some("estado") if resto.is_empty() => estado::executar(),
        Some("config") => config::executar(resto),
        Some("pedir") => pedir::executar(resto),
        Some("diagnosticar-claude") => diagnosticar_claude(resto),
        Some("instalar-servico") => instalar_servico::executar(resto),
        Some("desinstalar-servico") => instalar_servico::desinstalar(resto),
        #[cfg(unix)]
        Some("central") => nexobar_central::executar(resto),
        #[cfg(not(unix))]
        Some("central") => {
            eprintln!(
                "nexobar central: o modo central só roda em Unix (imagem do NAS, Linux); \
                 neste sistema ele não está disponível"
            );
            ExitCode::from(2)
        }
        _ => {
            eprintln!("{USO}");
            ExitCode::from(2)
        }
    }
}
