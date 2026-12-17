#![forbid(unsafe_code)]

//! Portão local do NexoBar: `cargo xtask conferir`.
//!
//! Roda, nesta ordem e parando na primeira falha: `fmt --check`, `clippy -D warnings`,
//! `test`, `deny check` e a autoverificação do conferidor do contrato
//! (`scripts/conferir-telemetria.py --teste`).

use std::env;
use std::io;
use std::path::Path;
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some("conferir") if args.next().is_none() => conferir(),
        _ => {
            eprintln!("uso: cargo xtask conferir");
            ExitCode::from(2)
        }
    }
}

fn conferir() -> ExitCode {
    let passos: [&[&str]; 4] = [
        &["fmt", "--all", "--check"],
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--locked",
            "--",
            "-D",
            "warnings",
        ],
        &["test", "--workspace", "--locked"],
        &["deny", "check"],
    ];
    for passo in passos {
        eprintln!("==> cargo {}", passo.join(" "));
        match run_cargo(passo) {
            Ok(true) => {}
            Ok(false) => {
                eprintln!("falhou: cargo {}", passo.join(" "));
                return ExitCode::FAILURE;
            }
            Err(erro) => {
                eprintln!("não foi possível executar cargo: {erro}");
                return ExitCode::FAILURE;
            }
        }
    }
    if !conferir_contrato() {
        return ExitCode::FAILURE;
    }
    eprintln!("conferir: todos os passos passaram");
    ExitCode::SUCCESS
}

fn run_cargo(args: &[&str]) -> io::Result<bool> {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo).args(args).status()?;
    Ok(status.success())
}

/// Código com que o alias de Python da Microsoft Store (`WindowsApps\\python3.exe`) sai quando
/// o Python da Store não está instalado.
const SAIDA_ALIAS_DA_STORE: i32 = 9009;

/// Roda o conferidor Python com `python3` e, se ele não existir, com `python`. No Windows, o
/// alias da Store sem Python (saída 9009) vale como ausente.
fn conferir_contrato() -> bool {
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap_or_else(|| Path::new("."));
    let script = raiz.join("scripts").join("conferir-telemetria.py");
    eprintln!("==> python {} --teste", script.display());
    for interpretador in ["python3", "python"] {
        let resultado = Command::new(interpretador)
            .arg(&script)
            .arg("--teste")
            .status();
        match resultado {
            Ok(status) if status.success() => return true,
            Ok(status) if cfg!(windows) && status.code() == Some(SAIDA_ALIAS_DA_STORE) => continue,
            Ok(_) => {
                eprintln!("falhou: conferidor do contrato ({interpretador} --teste)");
                return false;
            }
            Err(erro) if erro.kind() == io::ErrorKind::NotFound => continue,
            Err(erro) => {
                eprintln!("não foi possível executar {interpretador}: {erro}");
                return false;
            }
        }
    }
    eprintln!("nenhum interpretador Python (python3 ou python) encontrado");
    false
}
