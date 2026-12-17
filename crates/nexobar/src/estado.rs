//! `nexobar estado`: resumo de `estado.json` (contrato, seção 3). Lê o arquivo e confere se a
//! trava do serviço está tomada; não altera nada.

use crate::leitor::agora_epoch;
use nexobar_armazem::atomico::ler_limitado;
use nexobar_armazem::pastas::Pastas;
use nexobar_armazem::trava::{ErroTrava, Trava};
use nexobar_contrato::leitura::{TAM_ATUAL, ler_valor, versao_e_1};
use serde_json::Value;
use std::process::ExitCode;

/// Imprime a situação do serviço e o que `estado.json` diz sobre ele.
pub(crate) fn executar() -> ExitCode {
    let Ok(pastas) = crate::pastas_ou_falha() else {
        return ExitCode::FAILURE;
    };
    let bytes = match ler_limitado(
        &pastas.saida_conforme_servico().join("estado.json"),
        TAM_ATUAL,
    ) {
        Ok(b) => b,
        Err(_) => {
            eprintln!(
                "nexobar estado: estado.json ausente; o serviço ainda não gravou nesta pasta"
            );
            return ExitCode::FAILURE;
        }
    };
    let doc = match ler_valor(&bytes, true, Some(TAM_ATUAL)) {
        Ok(v) if versao_e_1(&v) => v,
        _ => {
            eprintln!("nexobar estado: estado.json fora do contrato (v == 1 e uma linha)");
            return ExitCode::FAILURE;
        }
    };
    print!("{}", resumo(&doc, situacao(&pastas), agora_epoch()));
    ExitCode::SUCCESS
}

/// `em execução` se a trava do serviço está tomada; `parado` sem trava ou com ela livre.
/// Risco: tomar a trava por um instante pode fazer um serviço que subir nesse momento sair com
/// código 3. A política de reinício cobre o caso; o resultado é só informativo.
fn situacao(pastas: &Pastas) -> &'static str {
    let lock = pastas.servico_lock();
    if !lock.exists() {
        return "parado";
    }
    match Trava::tentar(&lock) {
        Ok(_) => "parado",
        Err(ErroTrava::EmUso) => "em execução",
        Err(ErroTrava::Io(_)) => "indeterminado",
    }
}

/// Texto do resumo, uma informação por linha.
pub(crate) fn resumo(doc: &Value, situacao: &str, agora: i64) -> String {
    let mut s = format!("serviço: {situacao}\n");
    if let Some(pid) = doc.get("pid").and_then(Value::as_i64) {
        s += &format!("pid: {pid}\n");
    }
    if let Some(produtor) = doc.get("produtor").and_then(Value::as_str) {
        s += &format!("produtor: {produtor}\n");
    }
    if let Some(tique) = doc.get("ultimo_tique").and_then(Value::as_i64) {
        s += &format!("último tique: há {} s\n", (agora - tique).max(0));
    }
    let consultando: Vec<&str> = doc
        .get("consultando")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if consultando.is_empty() {
        s += "consultando: nenhuma\n";
    } else {
        s += &format!("consultando: {}\n", consultando.join(", "));
    }
    if let Some(erros) = doc.get("erros").and_then(Value::as_array) {
        s += &format!("erros recentes: {}\n", erros.len());
    }
    s
}
