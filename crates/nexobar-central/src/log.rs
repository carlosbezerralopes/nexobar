//! Log do central: uma linha por evento no stderr (o Docker guarda e gira). Sem segredo, sem
//! saída de comando além da última linha curta do stderr do `ssh`.

use nexobar_armazem::data::Data;
use std::time::{SystemTime, UNIX_EPOCH};

/// Epoch em segundos.
pub(crate) fn agora() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// `AAAA-MM-DDTHH:MM:SSZ` de um epoch.
pub(crate) fn iso(epoch: i64) -> String {
    let s = epoch.rem_euclid(86_400);
    format!(
        "{}T{:02}:{:02}:{:02}Z",
        Data::de_epoch_utc(epoch),
        s / 3600,
        (s / 60) % 60,
        s % 60
    )
}

/// Escreve `texto` no stderr com a hora UTC.
pub(crate) fn registrar(texto: &str) {
    eprintln!("{} central: {texto}", iso(agora()));
}

/// Texto curto, sem controles, com até 200 caracteres.
pub(crate) fn curto(texto: &str) -> String {
    texto
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect::<String>()
        .trim()
        .to_string()
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn formato() {
        assert_eq!(iso(1_797_206_400 + 3723), "2026-12-14T01:02:03Z");
        assert_eq!(curto(&format!("a\x1b\n{}", "b".repeat(300))).len(), 200);
    }
}
