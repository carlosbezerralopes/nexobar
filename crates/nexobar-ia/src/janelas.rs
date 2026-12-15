//! Da [`Leitura`] de um cliente às janelas do `ia.json` (seção 6 do contrato), com os mesmos
//! ids canônicos do `MacTelemetry.windows`: 300 min é `session`, 10080 min é `weekly`.

use crate::modelo::{JanelaLida, Leitura};
use nexobar_contrato::ia::Janela;
use nexobar_contrato::medida::Medida;
use nexobar_contrato::nulavel::Nulavel;

/// Ids de janela que o conferidor aceita sem ser de modelo.
pub const IDS_DA_CONTA: [&str; 9] = [
    "session",
    "weekly",
    "credits",
    "bonus",
    "primary",
    "secondary",
    "premium",
    "chat",
    "completions",
];

fn uso(u: Option<f64>) -> Nulavel<Medida> {
    match u {
        Some(v) if v.is_finite() => Nulavel::Valor(Medida((v * 10.0).round() / 10.0)),
        _ => Nulavel::Nulo,
    }
}

fn janela(id: String, nome: &str, j: &JanelaLida, modelo: bool) -> Janela {
    Janela {
        id,
        nome: Nulavel::Valor(nome.to_string()),
        uso: uso(j.uso),
        reset: j.reset.map_or(Nulavel::Nulo, Nulavel::Valor),
        escopo: if modelo {
            Nulavel::Valor("modelo".to_string())
        } else {
            Nulavel::Ausente
        },
        ..Janela::default()
    }
}

/// `weekly_<modelo>`: minúsculas, dígitos, `.`, `_` e `-`, até 48 caracteres, começando por
/// letra ou dígito.
fn id_de_modelo(slug: &str) -> Option<String> {
    let s: String = slug
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .take(48)
        .collect();
    s.starts_with(|c: char| c.is_ascii_alphanumeric())
        .then(|| format!("weekly_{s}"))
}

fn por_duracao(j: &JanelaLida) -> Option<(&'static str, &'static str)> {
    match j.duracao_min {
        Some(300.0) => Some(("session", "Sessão")),
        Some(10_080.0) => Some(("weekly", "Semanal")),
        _ => None,
    }
}

/// Janelas do contrato. Sem `com_modelos`, ficam só as da conta, como na barra do Mac; com
/// ele, as janelas por modelo entram com `escopo: modelo`. Cada id sai uma vez, a primeira vence.
pub fn janelas_do_contrato(leitura: &Leitura, com_modelos: bool) -> Vec<Janela> {
    let mut saida: Vec<Janela> = Vec::new();
    let mut p = |j: Janela| {
        if saida.iter().all(|x| x.id != j.id) {
            saida.push(j);
        }
    };
    let mut livres = ["primary", "secondary"].into_iter();
    for j in &leitura.janelas {
        match (leitura.cliente, j.id.as_str()) {
            ("claude", "session") => p(janela("session".into(), "Sessão", j, false)),
            ("claude", "weekly_all") => p(janela("weekly".into(), "Semanal", j, false)),
            ("claude", id) if com_modelos && id.starts_with("weekly_model_") => {
                if let Some(novo) = id_de_modelo(&id["weekly_model_".len()..]) {
                    let nome = j.nome.strip_prefix("Semanal · ").unwrap_or(&j.nome);
                    p(janela(novo, nome, j, true));
                }
            }
            ("codex", _) if j.da_conta => {
                let (id, nome) = por_duracao(j).unwrap_or(match j.id.as_str() {
                    "primary" => ("primary", "Principal"),
                    _ => ("secondary", "Secundária"),
                });
                p(janela(id.into(), nome, j, false));
            }
            ("codex", _) if com_modelos && j.duracao_min == Some(10_080.0) => {
                let balde = j.id.rsplit_once('.').map_or(j.id.as_str(), |(b, _)| b);
                if let Some(novo) = id_de_modelo(balde) {
                    p(janela(novo, balde, j, true));
                }
            }
            ("kiro", "credits" | "bonus") | ("copilot", "premium" | "chat" | "completions") => {
                p(janela(j.id.clone(), &j.nome, j, false));
            }
            ("antigravity", _) => {
                let (id, nome) = match por_duracao(j) {
                    Some((i, _)) => (i, j.nome.as_str()),
                    None => match livres.next() {
                        Some(i) => (i, j.nome.as_str()),
                        None => continue,
                    },
                };
                p(janela(id.into(), nome, j, false));
            }
            _ => {}
        }
    }
    saida
}
