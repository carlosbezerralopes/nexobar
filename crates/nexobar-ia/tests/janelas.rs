//! Mapeamento da leitura para as janelas do `ia.json` (casos do `MacAIAccountsTests`).

use nexobar_contrato::ia::Janela;
use nexobar_ia::janelas::{IDS_DA_CONTA, janelas_do_contrato};
use nexobar_ia::{Leitura, antigravity, claude_uso, codex, copilot, kiro};
use std::path::PathBuf;

const AGORA: i64 = 1_792_767_600; // 2026-10-23T15:00:00Z

fn painel() -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ia/claude-painel.txt");
    std::fs::read_to_string(p).unwrap()
}

fn ids(js: &[Janela]) -> Vec<&str> {
    js.iter().map(|j| j.id.as_str()).collect()
}

/// A mesma regra de id do conferidor (`JANELAS` e `weekly_<modelo>`).
fn id_valido(j: &Janela) -> bool {
    let modelo = j.id.strip_prefix("weekly_").is_some_and(|m| {
        (1..=48).contains(&m.len())
            && m.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
            && m.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c))
    });
    let por_modelo = j.escopo.valor().is_some_and(|e| e == "modelo");
    if modelo {
        por_modelo
    } else {
        IDS_DA_CONTA.contains(&j.id.as_str()) && !por_modelo
    }
}

fn claude() -> Leitura {
    claude_uso::interpretar(&painel(), AGORA).unwrap()
}

#[test]
fn claude_tem_sessao_e_semanal_e_modelo_so_quando_pedido() {
    let l = claude();
    let sem = janelas_do_contrato(&l, false);
    assert_eq!(ids(&sem), ["session", "weekly"]);
    assert_eq!(sem[0].uso.valor().map(|m| m.0), Some(40.0));
    let com = janelas_do_contrato(&l, true);
    assert_eq!(ids(&com), ["session", "weekly", "weekly_fable"]);
    assert_eq!(com[2].escopo.valor().map(String::as_str), Some("modelo"));
    assert_eq!(com[2].nome.valor().map(String::as_str), Some("Fable"));
    assert!(com.iter().all(id_valido));
}

#[test]
fn uso_arredonda_para_uma_casa() {
    let l = claude_uso::interpretar("Current session\n37.04% used", AGORA).unwrap();
    let j = janelas_do_contrato(&l, false);
    assert_eq!(j[0].uso.valor().map(|m| m.0), Some(37.0));
    let l = claude_uso::interpretar("Current session\n37.06% used", AGORA).unwrap();
    assert_eq!(
        janelas_do_contrato(&l, false)[0].uso.valor().map(|m| m.0),
        Some(37.1)
    );
}

#[test]
fn kiro_so_creditos_e_bonus() {
    let l =
        kiro::interpretar_texto("██ 40% resets on 2026-11-01\nBonus credits: 2/20", AGORA).unwrap();
    let j = janelas_do_contrato(&l, false);
    assert_eq!(ids(&j), ["credits", "bonus"]);
    assert!(j.iter().all(id_valido));
}

#[test]
fn codex_so_semanal_e_sem_duracao_inventada() {
    let so_semanal = r#"{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":17,"windowDurationMins":10080,"resetsAt":1796500000}}}}"#;
    let j = janelas_do_contrato(&codex::interpretar(so_semanal, AGORA).unwrap(), false);
    assert_eq!(ids(&j), ["weekly"]);
    let sem_duracao = r#"{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":9},"secondary":{"usedPercent":4,"windowDurationMins":10080}}}}"#;
    let j = janelas_do_contrato(&codex::interpretar(sem_duracao, AGORA).unwrap(), false);
    assert_eq!(ids(&j), ["primary", "weekly"]);
    let cinco_h = r#"{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":20,"windowDurationMins":300}}}}"#;
    let j = janelas_do_contrato(&codex::interpretar(cinco_h, AGORA).unwrap(), false);
    assert_eq!(ids(&j), ["session"]);
}

#[test]
fn codex_balde_de_modelo_so_com_modelos_e_semanal() {
    let t = r#"{"id":2,"result":{"rateLimitsByLimitId":{"codex":{"limitId":"codex","secondary":{"usedPercent":23,"windowDurationMins":10080}},"gpt-5.1-codex":{"secondary":{"usedPercent":9.5,"windowDurationMins":10080}},"spark":{"primary":{"usedPercent":99}}}}}"#;
    let l = codex::interpretar(t, AGORA).unwrap();
    assert_eq!(ids(&janelas_do_contrato(&l, false)), ["weekly"]);
    let com = janelas_do_contrato(&l, true);
    assert_eq!(ids(&com), ["weekly", "weekly_gpt-5.1-codex"]);
    assert!(com.iter().all(id_valido));
}

#[test]
fn antigravity_usa_a_duracao_para_o_id() {
    let t = "Quota:\nGemini Models\tFive Hour Limit Remaining\t75%\t2026-12-14T20:00:00Z\nGemini Models\tWeekly Limit Remaining\t40%\t2026-12-19T17:00:00Z\nOther\tDaily Limit Remaining\t10%\t2026-12-14T20:00:00Z\n";
    let j = janelas_do_contrato(&antigravity::interpretar(t, AGORA).unwrap(), false);
    assert_eq!(ids(&j), ["session", "weekly", "primary"]);
    assert!(j.iter().all(id_valido));
}

#[test]
fn copilot_mantem_os_ids_do_contrato() {
    let t = r#"{"quota_snapshots":{"premium_interactions":{"entitlement":10,"used":3},"chat":{"entitlement":10,"used":1},"completions":{"entitlement":10,"used":0}}}"#;
    let j = janelas_do_contrato(&copilot::interpretar(t, AGORA).unwrap(), false);
    assert_eq!(ids(&j), ["premium", "chat", "completions"]);
    assert!(j.iter().all(id_valido));
}

#[test]
fn copilot_com_chave_extra_nao_vaza_id_fora_do_contrato() {
    let t = r#"{"quota_snapshots":{"premium_interactions":{"entitlement":10,"used":3},"zzz":{"entitlement":10,"used":1}}}"#;
    let leitura = copilot::interpretar(t, AGORA).unwrap();
    assert!(leitura.janelas.iter().any(|j| j.id == "zzz"));
    let j = janelas_do_contrato(&leitura, false);
    assert_eq!(ids(&j), ["premium"]);
    assert!(j.iter().all(id_valido));
}
