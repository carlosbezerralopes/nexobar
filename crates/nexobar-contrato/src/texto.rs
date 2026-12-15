//! Formatos de texto do contrato, sem expressão regular (o crate não depende de `regex`).
//! Cada função traz a expressão do conferidor Python que ela reproduz.

/// `^.\*\*\*@[^@]+$`: e-mail mascarado.
pub fn e_mascarado(s: &str) -> bool {
    let mut it = s.chars();
    let Some(primeiro) = it.next() else {
        return false;
    };
    let resto = it.as_str();
    primeiro != '\n'
        && resto
            .strip_prefix("***@")
            .is_some_and(|dominio| !dominio.is_empty() && !dominio.contains('@'))
}

/// `^(claude(:[0-9a-f]{8})?|codex|kiro|antigravity|copilot)$`.
pub fn e_id_conta(s: &str) -> bool {
    matches!(s, "claude" | "codex" | "kiro" | "antigravity" | "copilot") || e_id_claude(s)
}

/// `^claude(:[0-9a-f]{8})?$`.
pub fn e_id_claude(s: &str) -> bool {
    match s.strip_prefix("claude") {
        Some("") => true,
        Some(r) => r.strip_prefix(':').is_some_and(|h| {
            h.len() == 8 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        }),
        None => false,
    }
}

/// `^[0-9a-f]{4}:[0-9a-f]{4}@[0-9a-f]{2}:[0-9a-f]{2}\.[0-7]$`: `gpus[].pci`
/// (`<vendor>:<device>@<bus>:<dev>.<fn>`, minúsculas).
pub fn e_pci(s: &str) -> bool {
    let b = s.as_bytes();
    let hex = |c: &u8| matches!(c, b'0'..=b'9' | b'a'..=b'f');
    b.len() == 17
        && b[..4].iter().all(hex)
        && b[4] == b':'
        && b[5..9].iter().all(hex)
        && b[9] == b'@'
        && b[10..12].iter().all(hex)
        && b[12] == b':'
        && b[13..15].iter().all(hex)
        && b[15] == b'.'
        && matches!(b[16], b'0'..=b'7')
}

/// `^[0-9a-f]{16}$`.
pub fn e_chave(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `^<prefixo>:\d+$` (`gpu:0`, `disk:1`).
pub fn e_id_dispositivo(s: &str, prefixo: &str) -> bool {
    s.strip_prefix(prefixo)
        .and_then(|r| r.strip_prefix(':'))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// `^weekly_[a-z0-9][a-z0-9._-]{0,47}$`: janela por modelo.
pub fn e_janela_modelo(s: &str) -> bool {
    let Some(m) = s.strip_prefix("weekly_") else {
        return false;
    };
    let b = m.as_bytes();
    let base = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    !b.is_empty()
        && b.len() <= 48
        && base(b[0])
        && b[1..]
            .iter()
            .all(|&c| base(c) || matches!(c, b'.' | b'_' | b'-'))
}

/// `^[A-Za-z0-9][A-Za-z0-9._-]{0,62}$`: nome de remoto.
pub fn e_nome_remoto(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 63
        && b[0].is_ascii_alphanumeric()
        && b[1..]
            .iter()
            .all(|&c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

/// `^[a-z][a-z0-9_]{0,31}$`: nome de complemento.
pub fn e_nome_complemento(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 32
        && b[0].is_ascii_lowercase()
        && b[1..]
            .iter()
            .all(|&c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}
