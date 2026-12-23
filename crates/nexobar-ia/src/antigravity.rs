//! Saída de `agy --print /usage`: uma linha por limite,
//! `[<grupo>\t]<nome> Limit Remaining\t<n>%\t<reset ISO>`. A CLI informa o que resta; a
//! leitura guarda o que foi usado. A conta sai de `agy login --status` ([`conta_mascarada`]).

use crate::SAIDA_MAXIMA;
use crate::ansi::limpar;
use crate::erro::Erro;
use crate::modelo::{JanelaLida, Leitura};
use crate::tempo::{data_iso, iso_instante};
use crate::texto::{numero_em, pular_espacos};
use nexobar_contrato::conta::mascarar_email;
use nexobar_contrato::texto::e_mascarado;

const FONTE: &str = "Antigravity CLI · agy --print /usage · utilizado";

fn linha_de_limite(linha: &str) -> Option<JanelaLida> {
    let alvo = "Limit Remaining";
    let achado = linha.find(alvo)?;
    let prefixo = linha[..achado + 5].trim_start();
    let (grupo, nome) = match prefixo.split_once('\t') {
        None => ("", prefixo),
        Some((g, n)) => (g, n.trim_start_matches('\t')),
    };
    if nome.contains('\t') || (prefixo.contains('\t') && grupo.is_empty()) {
        return None;
    }
    let resto = &linha[achado + alvo.len()..];
    let i = pular_espacos(resto, 0);
    if i == 0 {
        return None;
    }
    let (restante, fim) = numero_em(resto, i)?;
    if resto.as_bytes().get(fim) != Some(&b'%') || !(0.0..=100.0).contains(&restante) {
        return None;
    }
    let apos = &resto[fim + 1..];
    let j = pular_espacos(apos, 0);
    if j == 0 {
        return None;
    }
    let token_fim = apos[j..]
        .find(char::is_whitespace)
        .map_or(apos.len(), |k| j + k);
    if apos[token_fim..].chars().any(|c| !c.is_whitespace()) || token_fim == j {
        return None;
    }
    let token = &apos[j..token_fim];
    let reset = iso_instante(token).or_else(|| data_iso(token))?;
    let semanal = nome.to_lowercase().contains("weekly");
    let cinco_horas = nome.to_lowercase().contains("five hour");
    Some(JanelaLida {
        id: format!("{grupo}|{nome}"),
        nome: if semanal {
            "Semana".to_string()
        } else if cinco_horas {
            "5h".to_string()
        } else {
            nome.to_string()
        },
        uso: Some(100.0 - restante),
        reset: Some(reset),
        duracao_min: if semanal {
            Some(10_080.0)
        } else if cinco_horas {
            Some(300.0)
        } else {
            None
        },
        da_conta: true,
        ..JanelaLida::default()
    })
}

/// Lê a saída. O cabeçalho `Quota:` é opcional; sem nenhuma linha reconhecida, a leitura falha.
pub fn interpretar(bruto: &str, agora: i64) -> Result<Leitura, Erro> {
    if bruto.len() > SAIDA_MAXIMA {
        return Err(Erro::Excesso);
    }
    let texto = limpar(bruto, true);
    let minusculo = texto.to_lowercase();
    if [
        "not logged in",
        "login required",
        "please log in",
        "sign in",
    ]
    .iter()
    .any(|t| minusculo.contains(t))
    {
        return Err(Erro::Autenticacao);
    }
    let janelas: Vec<JanelaLida> = texto
        .split('\n')
        .filter_map(|l| linha_de_limite(l.trim_end_matches('\r')))
        .collect();
    if janelas.is_empty() {
        return Err(Erro::Malformado(
            "Resposta do Antigravity sem cotas reconhecidas",
        ));
    }
    Ok(Leitura {
        cliente: "antigravity",
        titulo: janelas[0].uso,
        janelas,
        plano: None,
        fonte: FONTE.to_string(),
        amostrada: agora,
    })
}

/// Conta mascarada da saída de `agy login --status` (`Signed in as <e-mail>`). Devolve só o
/// e-mail já mascarado: o inteiro não sai daqui. Sem o texto exato, sem e-mail válido ou com
/// mais de um `@`, devolve `None`.
pub fn conta_mascarada(bruto: &str) -> Option<String> {
    const MARCA: &str = "Signed in as";
    let texto = limpar(bruto, true);
    let mut resto = texto.as_str();
    while let Some(i) = resto.find(MARCA) {
        let apos = &resto[i + MARCA.len()..];
        let sem_espaco = apos.trim_start_matches(char::is_whitespace);
        if sem_espaco.len() < apos.len() {
            let fim = sem_espaco
                .find(|c: char| c.is_whitespace() || c == '(' || c == ')')
                .unwrap_or(sem_espaco.len());
            let candidato = sem_espaco[..fim].trim_matches(|c| matches!(c, '.' | ',' | ';' | ':'));
            if let Some(mascarado) = mascarar_email(candidato).filter(|m| e_mascarado(m)) {
                return Some(mascarado);
            }
        }
        resto = apos;
    }
    None
}
