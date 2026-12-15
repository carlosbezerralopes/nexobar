//! Auxiliares de texto sem regex: números, planos e linhas.

/// Quebra de linha do Foundation (`CharacterSet.newlines`).
pub(crate) fn e_quebra(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r' | '\u{0b}' | '\u{0c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

pub(crate) fn linhas(texto: &str) -> impl Iterator<Item = &str> {
    texto.split(e_quebra)
}

/// Letras e dígitos no início de cada palavra em maiúscula, o resto em minúscula
/// (`capitalized` do Swift, `ToTitleCase` do C#).
fn titulo(texto: &str) -> String {
    let mut saida = String::with_capacity(texto.len());
    let mut inicio = true;
    for c in texto.chars() {
        if inicio {
            saida.extend(c.to_uppercase());
        } else {
            saida.extend(c.to_lowercase());
        }
        inicio = !c.is_alphanumeric();
    }
    saida
}

/// Nome de plano para a tela: de 1 a 40 caracteres, sem controle, em título. A fonte é a
/// mesma leitura da cota.
pub(crate) fn nome_plano(bruto: &str) -> Option<String> {
    let t = bruto.trim();
    let n = t.chars().count();
    (n > 0 && n <= 40 && !t.chars().any(char::is_control)).then(|| titulo(t))
}

/// `[0-9]+(\.[0-9]+)?` em `s[i..]`: o valor e o índice do byte seguinte.
pub(crate) fn numero_em(s: &str, i: usize) -> Option<(f64, usize)> {
    let b = s.as_bytes();
    let mut j = i;
    while b.get(j).is_some_and(u8::is_ascii_digit) {
        j += 1;
    }
    if j == i {
        return None;
    }
    if b.get(j) == Some(&b'.') && b.get(j + 1).is_some_and(u8::is_ascii_digit) {
        j += 1;
        while b.get(j).is_some_and(u8::is_ascii_digit) {
            j += 1;
        }
    }
    s[i..j].parse::<f64>().ok().map(|v| (v, j))
}

/// Índice depois dos espaços (`\s`) que começam em `i`.
pub(crate) fn pular_espacos(s: &str, i: usize) -> usize {
    i + s[i..]
        .char_indices()
        .find(|(_, c)| !c.is_whitespace())
        .map_or(s.len() - i, |(k, _)| k)
}

/// Texto sem a sequência `prefixo` insensível a maiúsculas, se ela abre `s`.
pub(crate) fn tira_prefixo_ci<'a>(s: &'a str, prefixo: &str) -> Option<&'a str> {
    let n = prefixo.len();
    (s.len() >= n && s.is_char_boundary(n) && s[..n].eq_ignore_ascii_case(prefixo)).then(|| &s[n..])
}
