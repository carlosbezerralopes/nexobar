//! CLI do NexoBar.
//!
//! ```text
//! nexobar servico [--uma-vez] [--sintetico]
//! nexobar --linha | --conky | --json
//! nexobar estado
//! nexobar config get [chave] | config set <chave> <valor>
//! nexobar pedir <claude|codex|kiro|antigravity|copilot|todos>
//! ```
//!
//! - `servico`: o serviço de telemetria. `--uma-vez` roda um passo e sai. `--sintetico` usa
//!   sensores e provedores fictícios e exige `TELEMETRIA_DIR` e `NEXOBAR_CONFIG`, para que dado
//!   falso nunca chegue à pasta que os visualizadores leem. Sem `--sintetico` o serviço recusa:
//!   os sensores reais chegam nas unidades R3a, R4a e R5a.
//! - `--linha`, `--conky`, `--json`: leitores do `atual.json` (ver `leitor.rs`).
//! - `estado`, `config`, `pedir`: visualizam e editam o que o contrato deixa para a CLI.
//!
//! Códigos de saída: 0 ok, 1 falha de E/S ou dado inválido, 2 uso, 3 serviço já em execução.

#![forbid(unsafe_code)]

mod config;
mod estado;
mod leitor;
mod pedir;

use nexobar_armazem::pastas::{Pastas, So};
use nexobar_motor::relogio::Sistema;
use nexobar_motor::sensores::Sensores;
use nexobar_motor::sintetico::{SensoresSinteticos, provedores_sinteticos};
use nexobar_motor::{Dependencias, Execucao, Identidade, Motor};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

const USO: &str = "uso: nexobar servico [--uma-vez] [--sintetico]
       nexobar --linha | --conky | --json
       nexobar estado
       nexobar config get [chave] | config set <chave> <valor>
       nexobar pedir <claude|codex|kiro|antigravity|copilot|todos>";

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
    if !sintetico {
        eprintln!(
            "nexobar servico: ainda não há sensores reais para esta plataforma; use --sintetico"
        );
        return ExitCode::from(2);
    }
    if !(variavel_definida("TELEMETRIA_DIR") && variavel_definida("NEXOBAR_CONFIG")) {
        eprintln!(
            "nexobar servico --sintetico: defina TELEMETRIA_DIR e NEXOBAR_CONFIG com pastas de teste"
        );
        return ExitCode::from(2);
    }
    let Some(pastas) = Pastas::do_ambiente() else {
        eprintln!("nexobar servico: sem pasta de telemetria (defina HOME ou USERPROFILE)");
        return ExitCode::FAILURE;
    };
    let ident = Identidade {
        host: "host-sintetico".to_string(),
        produtor: nexobar_contrato::produtor(VERSAO, nome_do_so(So::ATUAL)),
        so: So::ATUAL,
    };
    let sensores: Box<dyn Sensores> = Box::new(SensoresSinteticos::novo());
    let deps = Dependencias {
        relogio: Arc::new(Sistema),
        sensores,
        provedores: provedores_sinteticos(),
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
        _ => {
            eprintln!("{USO}");
            ExitCode::from(2)
        }
    }
}
