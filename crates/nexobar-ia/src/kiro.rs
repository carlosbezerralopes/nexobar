//! Cotas do Kiro: texto do `/usage` (v2) e resposta ACP `_kiro/account/getUsage` (v3).

use crate::SAIDA_MAXIMA;
use crate::ansi::limpar;
use crate::codex::numero;
use crate::erro::Erro;
use crate::modelo::{JanelaLida, Leitura};
use crate::tempo::{ano_utc, data_iso, duracao_mensal, inicio_do_dia_utc, meia_noite_utc};
use crate::texto::{linhas, nome_plano, numero_em, pular_espacos, tira_prefixo_ci};
use serde_json::Value;

const BARRAS: &str = "█░▒▓▰▱━─";

fn busca_ci(texto: &str, termo: &str) -> Vec<usize> {
    let t = texto.to_ascii_lowercase();
    t.match_indices(termo).map(|(i, _)| i).collect()
}

/// `[barras]+ \s* N%`: o percentual logo depois de uma barra de progresso.
fn percentual_da_barra(texto: &str) -> Option<f64> {
    let mut i = 0;
    while i < texto.len() {
        let c = texto[i..].chars().next()?;
        if !BARRAS.contains(c) {
            i += c.len_utf8();
            continue;
        }
        let mut j = i;
        while let Some(c) = texto[j..].chars().next().filter(|c| BARRAS.contains(*c)) {
            j += c.len_utf8();
        }
        let k = pular_espacos(texto, j);
        if let Some((valor, fim)) = numero_em(texto, k)
            && texto.as_bytes().get(fim) == Some(&b'%')
        {
            return Some(valor);
        }
        i = j;
    }
    None
}

/// `(<usado> of <total> covered`.
fn par_coberto(texto: &str) -> Option<(f64, f64)> {
    for (i, _) in texto.match_indices('(') {
        let Some((usado, a)) = numero_em(texto, i + 1) else {
            continue;
        };
        let b = pular_espacos(texto, a);
        if b == a {
            continue;
        }
        let Some(resto) = tira_prefixo_ci(&texto[b..], "of") else {
            continue;
        };
        let c = pular_espacos(resto, 0);
        if c == 0 {
            continue;
        }
        let Some((total, d)) = numero_em(resto, c) else {
            continue;
        };
        let e = pular_espacos(resto, d);
        if e > d && tira_prefixo_ci(&resto[e..], "covered").is_some() {
            return Some((usado, total));
        }
    }
    None
}

/// Um ou dois dígitos em `s[i..]`: o valor e o índice seguinte.
fn inteiro_curto(s: &str, i: usize) -> Option<(i64, usize)> {
    let n = s.as_bytes()[i.min(s.len())..]
        .iter()
        .take(2)
        .take_while(|c| c.is_ascii_digit())
        .count();
    (n > 0)
        .then(|| (s[i..i + n].parse().ok(), i + n))
        .and_then(|(v, f)| Some((v?, f)))
}

/// `resets on AAAA-MM-DD` ou `resets on M/D` (ano de `agora`; data já passada vale no ano seguinte).
fn reset_do_texto(texto: &str, agora: i64) -> Option<i64> {
    for i in busca_ci(texto, "resets on ") {
        let depois = &texto[i + "resets on ".len()..];
        if let Some(iso) = depois.get(..10).and_then(data_iso) {
            return Some(iso);
        }
        let Some((m, a)) = inteiro_curto(depois, 0) else {
            continue;
        };
        if depois.as_bytes().get(a) != Some(&b'/') {
            continue;
        }
        let Some((d, _)) = inteiro_curto(depois, a + 1) else {
            continue;
        };
        let ano = ano_utc(agora)?;
        let civil = meia_noite_utc(ano, m, d)?;
        return if civil < inicio_do_dia_utc(agora) {
            meia_noite_utc(ano + 1, m, d)
        } else {
            Some(civil)
        };
    }
    None
}

fn plano_do_texto(texto: &str) -> Option<String> {
    for i in busca_ci(texto, "estimated usage") {
        let r = &texto[i + "estimated usage".len()..];
        let r = &r[pular_espacos(r, 0)..];
        let Some(r) = r.strip_prefix('|') else {
            continue;
        };
        let Some(fim) = r.find(['|', '\n']).filter(|k| r.as_bytes()[*k] == b'|') else {
            continue;
        };
        let r = &r[fim + 1..];
        let r = &r[pular_espacos(r, 0)..];
        let r = match tira_prefixo_ci(r, "kiro") {
            Some(s) if s.starts_with(char::is_whitespace) => &s[pular_espacos(s, 0)..],
            _ => r,
        };
        let grupo = r.split(['|', '\r', '\n']).next().unwrap_or("");
        if !grupo.is_empty() {
            return nome_plano(grupo);
        }
    }
    None
}

fn credito(
    uso: Option<f64>,
    reset: Option<i64>,
    usado: Option<f64>,
    limite: Option<f64>,
) -> JanelaLida {
    JanelaLida {
        id: "credits".into(),
        nome: "Créditos".into(),
        uso,
        reset,
        duracao_min: duracao_mensal(reset),
        usado,
        limite,
        unidade: Some("créditos".into()),
        da_conta: true,
        ..JanelaLida::default()
    }
}

/// Texto do `/usage`. Percentual explícito (com barra) ou `(<n> of <total> covered`; texto
/// qualquer com `%` não é cota.
pub fn interpretar_texto(bruto: &str, agora: i64) -> Result<Leitura, Erro> {
    if bruto.len() > SAIDA_MAXIMA {
        return Err(Erro::Excesso);
    }
    let texto = limpar(bruto, false);
    let minusculo = texto.to_lowercase();
    if [
        "not logged in",
        "login required",
        "oauth error",
        "kiro-cli login",
        "failed to initialize auth",
    ]
    .iter()
    .any(|t| minusculo.contains(t))
    {
        return Err(Erro::Autenticacao);
    }
    if minusculo.contains("rate limit") || minusculo.contains("too many requests") {
        return Err(Erro::LimiteConsultas);
    }
    let par = par_coberto(&texto).filter(|(_, total)| *total > 0.0);
    let uso = percentual_da_barra(&texto).or_else(|| par.map(|(u, t)| u / t * 100.0));
    let uso = uso
        .filter(|u| u.is_finite() && *u >= 0.0)
        .ok_or(Erro::Malformado(
            "Resposta do Kiro sem percentual explícito",
        ))?;
    let proximo = reset_do_texto(&texto, agora);
    let mut janelas = vec![credito(
        Some(uso),
        proximo,
        par.map(|p| p.0),
        par.map(|p| p.1),
    )];
    if let Some((usado, limite)) = bonus_do_texto(&texto).filter(|(_, l)| *l > 0.0) {
        let expira = dias_para_expirar(&texto).and_then(|d| agora.checked_add(d * 86_400));
        janelas.push(JanelaLida {
            id: "bonus".into(),
            nome: "Bônus".into(),
            uso: Some(usado / limite * 100.0),
            reset: expira,
            usado: Some(usado),
            limite: Some(limite),
            unidade: Some("créditos".into()),
            da_conta: true,
            ..JanelaLida::default()
        });
    }
    Ok(Leitura {
        cliente: "kiro",
        janelas,
        titulo: Some(uso),
        plano: plano_do_texto(&texto),
        fonte: "Kiro CLI · /usage · utilizado".into(),
        amostrada: agora,
    })
}

/// `Bonus credits: <usado>/<total>`.
fn bonus_do_texto(texto: &str) -> Option<(f64, f64)> {
    for (i, _) in texto.match_indices("Bonus credits:") {
        let r = &texto[i + "Bonus credits:".len()..];
        let a = pular_espacos(r, 0);
        let Some((usado, b)) = numero_em(r, a) else {
            continue;
        };
        if r.as_bytes().get(b) != Some(&b'/') {
            continue;
        }
        if let Some((total, _)) = numero_em(r, b + 1) {
            return Some((usado, total));
        }
    }
    None
}

/// `expires in <n> day[s]`.
fn dias_para_expirar(texto: &str) -> Option<i64> {
    for i in busca_ci(texto, "expires in ") {
        let r = &texto[i + "expires in ".len()..];
        let n = r.bytes().take_while(u8::is_ascii_digit).count();
        if n == 0 {
            continue;
        }
        if tira_prefixo_ci(&r[n..], " day").is_some() {
            return r[..n].parse().ok().filter(|d: &i64| *d <= 36_600);
        }
    }
    None
}

fn recusa(mensagem: &str) -> Option<Erro> {
    let m = mensagem.to_lowercase();
    if ["rate limit", "throttl", "too many"]
        .iter()
        .any(|t| m.contains(t))
    {
        return Some(Erro::LimiteConsultas);
    }
    if ["not logged", "login", "auth"]
        .iter()
        .any(|t| m.contains(t))
    {
        return Some(Erro::Autenticacao);
    }
    None
}

/// Resposta `id` 2 de `_kiro/account/getUsage` (`kiro-cli acp --agent-engine v3`). Linhas que
/// não são a resposta (notificações, pedidos, texto) são ignoradas. CLI sem o método (`-32601`)
/// fica malformada, e o chamador cai para o `/usage` do v2.
pub fn interpretar_acp(texto: &str, agora: i64) -> Result<Leitura, Erro> {
    if texto.len() > SAIDA_MAXIMA {
        return Err(Erro::Excesso);
    }
    for linha in linhas(texto) {
        let Ok(obj) = serde_json::from_str::<Value>(linha) else {
            continue;
        };
        if obj.get("method").is_some() || obj.get("id").and_then(Value::as_i64) != Some(2) {
            continue;
        }
        let mensagem = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or("").to_string();
        if let Some(erro) = obj.get("error").filter(|e| e.is_object()) {
            return Err(recusa(&mensagem(erro.get("message")))
                .unwrap_or(Erro::Malformado("Consulta ACP do Kiro recusada")));
        }
        let resultado = obj
            .get("result")
            .filter(|r| r.is_object())
            .ok_or(Erro::Malformado("Resposta ACP do Kiro inválida"))?;
        if resultado.get("success").and_then(Value::as_bool) != Some(true) {
            return Err(recusa(&mensagem(resultado.get("message")))
                .unwrap_or(Erro::Indisponivel("Kiro não informou cotas")));
        }
        // Plano administrado responde sucesso sem dados: sem cota, nunca zero.
        let dados = resultado
            .get("data")
            .filter(|d| d.is_object())
            .ok_or(Erro::Indisponivel("Kiro não informou cotas"))?;
        let lista: Vec<&Value> = dados
            .get("usageBreakdowns")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter(|x| x.is_object()).collect())
            .unwrap_or_default();
        let credito_bruto = lista
            .iter()
            .find(|x| x.get("resourceType").and_then(Value::as_str) == Some("CREDIT"))
            .or_else(|| (lista.len() == 1).then(|| &lista[0]))
            .copied();
        let usado = credito_bruto
            .and_then(|c| numero(c.get("used")))
            .ok_or(Erro::Malformado("Kiro não informou créditos utilizados"))?;
        let credito_bruto = credito_bruto.expect("existe: `usado` saiu dele");
        // A CLI trunca `percentage`; o cálculo é nosso e só vale com limite real.
        let limite = (credito_bruto.get("hasLimit").and_then(Value::as_bool) == Some(true))
            .then(|| numero(credito_bruto.get("limit")))
            .flatten()
            .filter(|l| *l > 0.0);
        let uso = limite.map(|l| usado / l * 100.0);
        let proximo = dados
            .get("billingCycleReset")
            .and_then(Value::as_str)
            .and_then(data_iso);
        let plano = dados
            .get("planName")
            .and_then(Value::as_str)
            .map(str::trim)
            .map(|p| {
                if p.len() >= 5
                    && p[..4].eq_ignore_ascii_case("kiro")
                    && p[4..].starts_with(char::is_whitespace)
                {
                    p[4..].trim_start()
                } else {
                    p
                }
            })
            .filter(|p| !p.is_empty() && !p.eq_ignore_ascii_case("unknown"))
            .and_then(nome_plano);
        let mut janelas = vec![credito(uso, proximo, Some(usado), limite)];
        if let Some(bonus) = dados.get("bonusCredits").and_then(Value::as_array) {
            for b in bonus {
                let (Some(gasto), Some(total)) = (numero(b.get("used")), numero(b.get("total")))
                else {
                    continue;
                };
                if total <= 0.0 {
                    continue;
                }
                let expira = numero(b.get("daysUntilExpiry"))
                    .filter(|d| *d <= 3660.0)
                    .map(|d| agora + d.trunc() as i64 * 86_400);
                janelas.push(JanelaLida {
                    id: "bonus".into(),
                    nome: "Bônus".into(),
                    uso: Some(gasto / total * 100.0),
                    reset: expira,
                    usado: Some(gasto),
                    limite: Some(total),
                    unidade: Some("créditos".into()),
                    da_conta: true,
                    ..JanelaLida::default()
                });
                break;
            }
        }
        let fonte = match &plano {
            Some(p) => format!("Kiro CLI v3 · {p} · utilizado"),
            None => "Kiro CLI v3 · utilizado".to_string(),
        };
        return Ok(Leitura {
            cliente: "kiro",
            janelas,
            titulo: uso,
            plano,
            fonte,
            amostrada: agora,
        });
    }
    Err(Erro::Malformado("Resposta ACP do Kiro sem id 2"))
}
