//! Resposta do `codex app-server` a `account/rateLimits/read` (linha JSON-RPC de `id` 2).

use crate::SAIDA_MAXIMA;
use crate::erro::Erro;
use crate::modelo::{JanelaLida, Leitura};
use crate::tempo::{epoch_plausivel, iso_instante};
use crate::texto::linhas;
use serde_json::Value;

const FONTE: &str = "Codex CLI · limite utilizado da conta";

/// Número finito e não negativo; booleano não é número.
pub(crate) fn numero(v: Option<&Value>) -> Option<f64> {
    v?.as_f64().filter(|n| n.is_finite() && *n >= 0.0)
}

/// Epoch em segundos (de 2001 a 2100) ou instante ISO 8601 com fuso.
pub(crate) fn data(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => epoch_plausivel(n.as_f64()?),
        Value::String(s) => iso_instante(s),
        _ => None,
    }
}

fn plano_codex(bruto: &str) -> Option<String> {
    let v = bruto.trim();
    if v.is_empty() || v.chars().count() > 30 || v.eq_ignore_ascii_case("unknown") {
        return None;
    }
    let mut cs = v.chars();
    cs.next().map(|p| p.to_uppercase().chain(cs).collect())
}

fn janelas_do_balde(balde: &Value, grupo: Option<&str>, saida: &mut Vec<JanelaLida>) {
    for (chave, nome) in [("primary", "Principal"), ("secondary", "Secundária")] {
        let Some(linha) = balde.get(chave) else {
            continue;
        };
        let Some(uso) = numero(linha.get("usedPercent")) else {
            continue;
        };
        let duracao = numero(linha.get("windowDurationMins"));
        let semanal = duracao == Some(10_080.0);
        let (id, rotulo) = match grupo {
            None => (
                chave.to_string(),
                if semanal { "Semanal" } else { nome }.to_string(),
            ),
            Some(g) => (format!("{g}.{chave}"), format!("{g} · {nome}")),
        };
        saida.push(JanelaLida {
            id,
            nome: rotulo,
            uso: Some(uso),
            reset: data(linha.get("resetsAt")),
            duracao_min: duracao,
            da_conta: grupo.is_none(),
            ..JanelaLida::default()
        });
    }
}

/// Lê a resposta (uma ou mais linhas JSON-RPC; vale a de `id` 2). Só os limites da conta
/// entram no destaque; os baldes por modelo seguem em ordem alfabética, fora da conta.
pub fn interpretar(texto: &str, agora: i64) -> Result<Leitura, Erro> {
    if texto.len() > SAIDA_MAXIMA {
        return Err(Erro::Excesso);
    }
    for linha in linhas(texto) {
        let Ok(obj) = serde_json::from_str::<Value>(linha) else {
            continue;
        };
        if obj.get("id").and_then(Value::as_i64) != Some(2) {
            continue;
        }
        if let Some(erro) = obj.get("error").filter(|e| e.is_object()) {
            let codigo = erro.get("code").and_then(Value::as_i64);
            let msg = erro
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            if codigo == Some(429) || msg.contains("rate limit") || msg.contains("too many") {
                return Err(Erro::LimiteConsultas);
            }
            if msg.contains("auth") || msg.contains("login") || codigo == Some(401) {
                return Err(Erro::Autenticacao);
            }
            return Err(Erro::Malformado("Consulta do Codex recusada"));
        }
        let resultado = obj
            .get("result")
            .filter(|r| r.is_object())
            .ok_or(Erro::Malformado("Resposta RPC inválida"))?;
        let mapa = resultado
            .get("rateLimitsByLimitId")
            .filter(|m| m.is_object());
        let limites = mapa
            .and_then(|m| m.get("codex"))
            .filter(|l| l.is_object())
            .or_else(|| resultado.get("rateLimits").filter(|l| l.is_object()))
            .ok_or(Erro::Malformado("Limites da conta ausentes"))?;
        if limites
            .get("limitId")
            .and_then(Value::as_str)
            .is_some_and(|id| id != "codex")
        {
            return Err(Erro::Malformado("Limites de outra conta"));
        }
        let mut janelas = Vec::new();
        janelas_do_balde(limites, None, &mut janelas);
        if let Some(m) = mapa.and_then(Value::as_object) {
            let mut nomes: Vec<&String> = m.keys().filter(|k| *k != "codex").collect();
            nomes.sort();
            for nome in nomes {
                janelas_do_balde(&m[nome], Some(nome), &mut janelas);
            }
        }
        if !janelas.iter().any(|j| j.da_conta) {
            return Err(Erro::Malformado("Nenhuma janela de conta"));
        }
        let titulo = janelas.iter().find(|j| j.da_conta).and_then(|j| j.uso);
        let plano = limites
            .get("planType")
            .and_then(Value::as_str)
            .and_then(plano_codex);
        return Ok(Leitura {
            cliente: "codex",
            janelas,
            titulo,
            plano,
            fonte: FONTE.to_string(),
            amostrada: agora,
        });
    }
    Err(Erro::Malformado("Resposta do Codex sem id 2"))
}
