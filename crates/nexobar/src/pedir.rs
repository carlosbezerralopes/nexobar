//! `nexobar pedir <cliente|todos>`: cria o pedido de consulta de IA em `pedidos/` (contrato,
//! seção 3). O serviço consome o arquivo no tique seguinte.

use nexobar_armazem::pedidos;
use nexobar_contrato::estado::{CLIENTES, Pedido};
use std::process::ExitCode;

const USO: &str = "uso: nexobar pedir <claude|codex|kiro|antigravity|copilot|todos>";

/// Ponto de entrada do subcomando.
pub(crate) fn executar(args: &[String]) -> ExitCode {
    let [alvo] = args else {
        eprintln!("{USO}");
        return ExitCode::from(2);
    };
    let pedido = if alvo == "todos" {
        Pedido::Todos
    } else if CLIENTES.contains(&alvo.as_str()) {
        Pedido::Cliente(alvo.clone())
    } else {
        eprintln!("nexobar pedir: cliente desconhecido: {alvo}\n{USO}");
        return ExitCode::from(2);
    };
    let Ok(pastas) = crate::pastas_ou_falha() else {
        return ExitCode::FAILURE;
    };
    match pedidos::pedir(&pastas.pedidos(), &pedido) {
        Ok(()) => {
            println!("pedido criado: {}", pedido.nome_arquivo());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("nexobar pedir: {e}");
            ExitCode::FAILURE
        }
    }
}
