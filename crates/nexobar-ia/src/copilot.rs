//! Resposta de `gh api copilot_internal/user`.

use crate::SAIDA_MAXIMA;
use crate::codex::data;
use crate::erro::Erro;
use crate::modelo::{JanelaLida, Leitura};
use crate::texto::nome_plano;
use serde_json::Value;

const FONTE: &str = "GitHub CLI · copilot_internal/user · utilizado";
const ORDEM: [&str; 3] = ["premium_interactions", "chat", "completions"];

/// Número finito; `Err(())` quando é número negativo (a cota inteira é descartada).
fn quantidade(v: Option<&Value>) -> Result<Option<f64>, ()> {
    match v.and_then(Value::as_f64).filter(|n| n.is_finite()) {
        Some(n) if n < 0.0 => Err(()),
        outro => Ok(outro),
    }
}

/// Instante do reset: epoch em segundos ou milissegundos, ISO 8601 ou `AAAA-MM-DD` (UTC).
fn reset(v: Option<&Value>) -> Option<i64> {
    if let Some(Value::Number(n)) = v {
        let n = n.as_f64()?;
        return data(Some(&Value::from(if n > 10_000_000_000.0 {
            n / 1000.0
        } else {
            n
        })));
    }
    data(v).or_else(|| crate::tempo::data_iso(v?.as_str()?))
}

fn janela(id: &str, quota: &Value, raiz: &Value) -> Option<JanelaLida> {
    if quota.get("unlimited").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let limite = quantidade(quota.get("entitlement")).ok()?;
    let restante = quantidade(quota.get("remaining")).ok()?;
    let usado = quantidade(quota.get("used")).ok()?;
    if limite == Some(0.0) {
        return None;
    }
    let usado = usado.or_else(|| match (limite, restante) {
        (Some(l), Some(r)) => Some((l - r).max(0.0)),
        _ => None,
    });
    let uso = match (limite, usado) {
        (Some(l), Some(u)) if l > 0.0 => Some(u / l * 100.0),
        _ => None,
    };
    if uso.is_none() && usado.is_none() && restante.is_none() {
        return None;
    }
    let proximo = reset(quota.get("reset_date"))
        .or_else(|| reset(quota.get("reset_at")))
        .or_else(|| reset(quota.get("resets_at")))
        .or_else(|| reset(raiz.get("quota_reset_date")));
    let (contrato, nome) = match id {
        "premium_interactions" => ("premium".to_string(), "Premium".to_string()),
        "chat" => ("chat".to_string(), "Chat".to_string()),
        "completions" => ("completions".to_string(), "Completamentos".to_string()),
        outro => (outro.to_string(), outro.replace('_', " ")),
    };
    Some(JanelaLida {
        id: contrato,
        nome,
        uso,
        reset: proximo,
        duracao_min: if uso.is_some() {
            crate::tempo::duracao_mensal(proximo)
        } else {
            None
        },
        usado,
        limite: limite.filter(|l| *l > 0.0),
        restante,
        unidade: Some("solicitações".to_string()),
        da_conta: true,
    })
}

/// Lê a resposta. Cota ilimitada ou sem medida é ignorada; sem nenhuma medida, a leitura falha.
pub fn interpretar(texto: &str, agora: i64) -> Result<Leitura, Erro> {
    if texto.len() > SAIDA_MAXIMA {
        return Err(Erro::Excesso);
    }
    let raiz: Value = serde_json::from_str(texto)
        .map_err(|_| Erro::Malformado("Resposta do Copilot inválida"))?;
    let cotas = raiz
        .get("quota_snapshots")
        .and_then(Value::as_object)
        .ok_or(Erro::Malformado("Cotas do Copilot ausentes"))?;
    let mut chaves: Vec<&str> = ORDEM
        .iter()
        .copied()
        .filter(|k| cotas.contains_key(*k))
        .collect();
    let mut outras: Vec<&str> = cotas
        .keys()
        .map(String::as_str)
        .filter(|k| !ORDEM.contains(k))
        .collect();
    outras.sort_unstable();
    chaves.extend(outras);
    let janelas: Vec<JanelaLida> = chaves
        .into_iter()
        .filter_map(|k| janela(k, &cotas[k], &raiz))
        .collect();
    if janelas.is_empty() {
        return Err(Erro::Indisponivel("Copilot não informou cotas mensuráveis"));
    }
    let plano = ["copilot_plan", "plan"]
        .iter()
        .find_map(|k| raiz.get(*k).and_then(Value::as_str))
        .and_then(nome_plano);
    Ok(Leitura {
        cliente: "copilot",
        titulo: janelas[0].uso,
        janelas,
        plano,
        fonte: FONTE.to_string(),
        amostrada: agora,
    })
}
