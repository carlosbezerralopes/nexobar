//! `nexobar-sensores-cpu`: o serviço `NexoBarSensors` em Rust.
//!
//! ```text
//! nexobar-sensores-cpu            serviço (só pelo Gerenciador de Controle de Serviços)
//! nexobar-sensores-cpu --once     uma amostra do pipe no console, com os privilégios de quem chama
//! nexobar-sensores-cpu --bruto    registradores lidos e a temperatura calculada, em JSON
//! ```
//!
//! Saída: 0 com a temperatura da CPU; 3 sem ela (a amostra sai assim mesmo, com o `CpuStatus`);
//! 2 argumento inválido; 1 falha do serviço.

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use nexobar_sensores_cpu::registradores::temperatura;
    use nexobar_sensores_cpu::windows::{leitor::Leitor, servico};
    use std::process::ExitCode;

    const SEM_TEMPERATURA: u8 = 3;
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] => match servico::rodar() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!(
                    "nexobar-sensores-cpu: roda como o serviço NexoBarSensors ({e}). Para ler no console, use --once."
                );
                ExitCode::from(1)
            }
        },
        ["--once"] => {
            let mut leitor = Leitor::novo();
            let amostra = leitor.amostra();
            println!("{amostra}");
            let tem = serde_json::from_str::<serde_json::Value>(&amostra)
                .ok()
                .is_some_and(|v| v["CpuTemperature"].is_number());
            if tem {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(SEM_TEMPERATURA)
            }
        }
        ["--bruto"] => {
            let mut leitor = Leitor::novo();
            let cpu = leitor.ler_cpu();
            let saida = serde_json::json!({
                "cpu": leitor.cpu(),
                "bruto": cpu.bruto,
                "temperatura": cpu.bruto.as_ref().map(temperatura).and_then(Result::ok),
                "status": cpu.status,
            });
            println!("{saida}");
            if cpu.temperatura.is_some() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(SEM_TEMPERATURA)
            }
        }
        _ => {
            eprintln!("uso: nexobar-sensores-cpu [--once | --bruto]");
            ExitCode::from(2)
        }
    }
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("nexobar-sensores-cpu só roda no Windows.");
    std::process::ExitCode::from(2)
}
