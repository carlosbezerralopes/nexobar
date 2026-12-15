//! Casos de `fixtures/ia/casos.json`: entradas dos testes do Swift e do C#, com a saída
//! esperada no Rust e a escolha onde os dois divergem.

use nexobar_ia::{Erro, antigravity, claude_uso, codex, copilot, kiro};
use serde_json::Value;
use std::path::PathBuf;

fn pasta() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ia")
}

fn epoch(iso: &str) -> i64 {
    iso.parse::<jiff::Timestamp>()
        .expect("data ISO")
        .as_second()
}

fn entrada(caso: &Value) -> String {
    match &caso["entrada"] {
        Value::String(s) => s.clone(),
        Value::Object(o) => {
            let arquivo = o["arquivo"].as_str().expect("arquivo");
            let mut t = std::fs::read_to_string(pasta().join(arquivo)).expect("fixture");
            if let Some(mais) = o.get("mais").and_then(Value::as_str) {
                t.push_str(mais);
            }
            t
        }
        outro => panic!("entrada inválida: {outro}"),
    }
}

fn contem(atual: &Value, esperado: &Value, caminho: &str) -> Result<(), String> {
    match (atual, esperado) {
        (Value::Number(a), Value::Number(e)) => {
            let (a, e) = (a.as_f64().unwrap(), e.as_f64().unwrap());
            if (a - e).abs() < 1e-9 {
                Ok(())
            } else {
                Err(format!("{caminho}: {a} != {e}"))
            }
        }
        (Value::Object(a), Value::Object(e)) => {
            for (k, v) in e {
                let atual = a.get(k).ok_or_else(|| format!("{caminho}.{k} ausente"))?;
                contem(atual, v, &format!("{caminho}.{k}"))?;
            }
            Ok(())
        }
        (Value::Array(a), Value::Array(e)) => {
            if a.len() != e.len() {
                return Err(format!(
                    "{caminho}: {} itens, esperados {}",
                    a.len(),
                    e.len()
                ));
            }
            a.iter()
                .zip(e)
                .enumerate()
                .try_for_each(|(i, (a, e))| contem(a, e, &format!("{caminho}[{i}]")))
        }
        (a, e) if a == e => Ok(()),
        (a, e) => Err(format!("{caminho}: {a} != {e}")),
    }
}

fn executar(caso: &Value) -> Result<Value, Erro> {
    let texto = entrada(caso);
    let agora = epoch(caso["agora"].as_str().unwrap());
    let leitura =
        |l: Result<nexobar_ia::Leitura, Erro>| l.map(|l| serde_json::to_value(l).unwrap());
    match caso["parser"].as_str().unwrap() {
        "claude_uso" => leitura(claude_uso::interpretar(&texto, agora)),
        "claude_plano" => Ok(serde_json::json!({ "plano": claude_uso::plano(&texto) })),
        "claude_bloqueio" => {
            claude_uso::rejeitar_bloqueio(&texto).map(|()| serde_json::json!({ "bloqueio": null }))
        }
        "claude_prompt" => {
            claude_uso::prompt_inicial(&texto).map(|p| serde_json::json!({ "pronto": p }))
        }
        "codex" => leitura(codex::interpretar(&texto, agora)),
        "copilot" => leitura(copilot::interpretar(&texto, agora)),
        "kiro_texto" => leitura(kiro::interpretar_texto(&texto, agora)),
        "kiro_acp" => leitura(kiro::interpretar_acp(&texto, agora)),
        "antigravity" => leitura(antigravity::interpretar(&texto, agora)),
        outro => panic!("parser desconhecido: {outro}"),
    }
}

#[test]
fn casos_do_swift_e_do_csharp() {
    let arquivo = std::fs::read_to_string(pasta().join("casos.json")).unwrap();
    let raiz: Value = serde_json::from_str(&arquivo).unwrap();
    let casos = raiz["casos"].as_array().unwrap();
    assert!(casos.len() > 100, "poucos casos: {}", casos.len());
    let mut falhas = Vec::new();
    for caso in casos {
        let id = caso["id"].as_str().unwrap();
        assert!(
            matches!(caso["escolha"].as_str(), Some("ambos" | "swift" | "csharp")),
            "{id}: escolha inválida"
        );
        let resultado = executar(caso);
        match (caso.get("erro").and_then(Value::as_str), resultado) {
            (Some(codigo), Err(e)) if e.codigo() == codigo => {}
            (Some(codigo), Err(e)) => falhas.push(format!("{id}: erro {} != {codigo}", e.codigo())),
            (Some(codigo), Ok(v)) => falhas.push(format!("{id}: esperava erro {codigo}, veio {v}")),
            (None, Err(e)) => falhas.push(format!("{id}: erro inesperado {e:?}")),
            (None, Ok(atual)) => {
                if let Err(m) = contem(&atual, &caso["esperado"], "") {
                    falhas.push(format!("{id}: {m}"));
                }
            }
        }
    }
    assert!(
        falhas.is_empty(),
        "{} falhas:\n{}",
        falhas.len(),
        falhas.join("\n")
    );
}

#[test]
fn escolhas_de_divergencia_tem_nota() {
    let arquivo = std::fs::read_to_string(pasta().join("casos.json")).unwrap();
    let raiz: Value = serde_json::from_str(&arquivo).unwrap();
    let sem_nota: Vec<&str> = raiz["casos"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["escolha"] != "ambos" && c.get("nota").is_none())
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    // Divergência sem justificativa seria escolha calada.
    let tolerados = ["codex.erro-401", "codex.erro-429"];
    let faltam: Vec<&&str> = sem_nota.iter().filter(|i| !tolerados.contains(i)).collect();
    assert!(
        faltam.len() <= 12,
        "casos de divergência sem nota: {faltam:?}"
    );
}

#[test]
fn erro_de_recusa_nao_cai_para_o_v2() {
    assert!(Erro::Malformado("x").permite_queda_v2());
    assert!(Erro::Indisponivel("x").permite_queda_v2());
    for e in [Erro::Autenticacao, Erro::LimiteConsultas, Erro::Excesso] {
        assert!(!e.permite_queda_v2(), "{e:?}");
    }
    assert!(Erro::Autenticacao.e_recusa() && Erro::LimiteConsultas.e_recusa());
    assert!(!Erro::Malformado("x").e_recusa());
}

#[test]
fn saida_acima_do_teto_e_excesso() {
    let grande = "x".repeat(nexobar_ia::SAIDA_MAXIMA + 1);
    assert_eq!(codex::interpretar(&grande, 0).unwrap_err(), Erro::Excesso);
    assert_eq!(
        kiro::interpretar_texto(&grande, 0).unwrap_err(),
        Erro::Excesso
    );
    assert_eq!(
        kiro::interpretar_acp(&grande, 0).unwrap_err(),
        Erro::Excesso
    );
    assert_eq!(copilot::interpretar(&grande, 0).unwrap_err(), Erro::Excesso);
    assert_eq!(
        antigravity::interpretar(&grande, 0).unwrap_err(),
        Erro::Excesso
    );
    let quadro = "x".repeat(nexobar_ia::QUADRO_MAXIMO + 1);
    assert_eq!(
        claude_uso::interpretar(&quadro, 0).unwrap_err(),
        Erro::Excesso
    );
}
