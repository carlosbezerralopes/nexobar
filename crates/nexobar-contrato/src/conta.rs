//! Identidade de conta: `chave`, máscara de e-mail e `id` de conta do Claude.
//!
//! Os vetores de `fixtures/telemetria/vetor-chave-mascara.json` valem para toda
//! implementação.

use sha2::{Digest, Sha256};

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

fn sha256_hex(entrada: &str) -> String {
    hex(&Sha256::digest(entrada.as_bytes()))
}

/// Texto vazio conta como ausente (o C# `Text()` e o `uso-conta.py` fazem o mesmo).
fn nao_vazio(o: Option<&str>) -> Option<&str> {
    o.filter(|s| !s.is_empty())
}

/// Texto que entra no SHA-256 da `chave`: `(accountUuid ou "email:" + e-mail em minúsculas)
/// + "|" + (organizationUuid ou "")`. Texto vazio vale como ausente.
pub fn entrada_chave(
    account_uuid: Option<&str>,
    organization_uuid: Option<&str>,
    email: Option<&str>,
) -> String {
    let org = nao_vazio(organization_uuid).unwrap_or("");
    match nao_vazio(account_uuid) {
        Some(uuid) => format!("{uuid}|{org}"),
        None => format!(
            "email:{}|{org}",
            nao_vazio(email).unwrap_or("").to_lowercase()
        ),
    }
}

/// `chave` da conta: 16 hexadecimais minúsculos, início do SHA-256 da [`entrada_chave`].
pub fn chave_conta(
    account_uuid: Option<&str>,
    organization_uuid: Option<&str>,
    email: Option<&str>,
) -> String {
    sha256_hex(&entrada_chave(account_uuid, organization_uuid, email))[..16].to_string()
}

/// E-mail mascarado: primeiro caractere, `***` e o texto a partir do `@`. Sem `@`, ou com
/// `@` na posição 0, dá `None`. O e-mail inteiro nunca vai a arquivo.
pub fn mascarar_email(email: &str) -> Option<String> {
    let arroba = email.find('@')?;
    if arroba == 0 {
        return None;
    }
    let primeiro = email.chars().next()?;
    Some(format!("{primeiro}***{}", &email[arroba..]))
}

fn e_letra_de_unidade(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')
}

/// Pasta como o `ClaudeSources.Normalize` do Windows: sem espaço nas pontas e sem separador
/// final. Só caminho completo (`D:\x`, `D:/x`, `\\servidor\x`; fora do Windows, também `/x`) é normalizado; outro texto, com
/// controle ou com mais de 260 caracteres fica como veio. No Windows, `std::path::absolute`
/// também resolve `.`, `..` e `/`; nos outros sistemas, só a barra de `D:/x` vira `\`.
fn normalizar_pasta(pasta: &str) -> String {
    let t = pasta.trim();
    // Como `Path.IsPathFullyQualified`: no Windows, `/x` e `\x` não são completos.
    let completo =
        e_letra_de_unidade(t) || t.starts_with("\\\\") || (!cfg!(windows) && t.starts_with('/'));
    if t.is_empty() || t.chars().count() > 260 || t.chars().any(char::is_control) || !completo {
        return pasta.to_string();
    }
    let mut p = t.to_string();
    #[cfg(windows)]
    if let Ok(a) = std::path::absolute(&p) {
        p = a.to_string_lossy().into_owned();
    }
    if e_letra_de_unidade(&p) {
        p = p.replace('/', "\\");
    }
    p.trim_end_matches(['\\', '/']).to_string()
}

/// `id` de conta do Claude por pasta: `claude:` mais 8 hexadecimais do SHA-256 da pasta
/// normalizada ([`normalizar_pasta`]) em minúsculas. Barra final, espaço nas pontas e
/// maiúsculas dão o mesmo `id`.
pub fn id_conta_claude(pasta: &str) -> String {
    format!(
        "claude:{}",
        &sha256_hex(&normalizar_pasta(pasta).to_lowercase())[..8]
    )
}
