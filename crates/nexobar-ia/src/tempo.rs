//! Tempo: epoch em segundos, datas civis em UTC e leitura de datas das CLIs.

use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;

/// Epoch plausível: de 2001 a 2100.
pub(crate) fn epoch_plausivel(n: f64) -> Option<i64> {
    (n.is_finite() && (1_000_000_000.0..=4_102_444_800.0).contains(&n)).then_some(n as i64)
}

/// Meia-noite UTC de uma data do calendário. Data que não existe (30 de fevereiro) dá `None`.
pub(crate) fn meia_noite_utc(ano: i64, mes: i64, dia: i64) -> Option<i64> {
    let dt = DateTime::new(
        i16::try_from(ano).ok()?,
        i8::try_from(mes).ok()?,
        i8::try_from(dia).ok()?,
        0,
        0,
        0,
        0,
    )
    .ok()?;
    TimeZone::UTC
        .to_ambiguous_timestamp(dt)
        .unambiguous()
        .ok()
        .map(Timestamp::as_second)
}

/// Ano UTC de um epoch.
pub(crate) fn ano_utc(epoch: i64) -> Option<i64> {
    let ts = Timestamp::from_second(epoch).ok()?;
    Some(i64::from(TimeZone::UTC.to_datetime(ts).year()))
}

/// Epoch da meia-noite UTC do dia de `epoch`.
pub(crate) fn inicio_do_dia_utc(epoch: i64) -> i64 {
    epoch - epoch.rem_euclid(86_400)
}

/// Instante ISO 8601 com fuso (`Z` ou deslocamento), com ou sem fração.
pub(crate) fn iso_instante(texto: &str) -> Option<i64> {
    texto.parse::<Timestamp>().ok().map(Timestamp::as_second)
}

/// `AAAA-MM-DD`: meia-noite UTC.
pub(crate) fn data_iso(texto: &str) -> Option<i64> {
    let b = texto.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let parte = |a: usize, z: usize| -> Option<i64> {
        let p = texto.get(a..z)?;
        if p.bytes().all(|c| c.is_ascii_digit()) {
            p.parse().ok()
        } else {
            None
        }
    };
    meia_noite_utc(parte(0, 4)?, parte(5, 7)?, parte(8, 10)?)
}

/// Cota mensal: o ciclo termina à meia-noite UTC do dia 1, e a duração é a do mês anterior.
pub(crate) fn duracao_mensal(reset: Option<i64>) -> Option<f64> {
    let fim = reset?;
    let ts = Timestamp::from_second(fim).ok()?;
    let dt = TimeZone::UTC.to_datetime(ts);
    if dt.day() != 1 || dt.hour() != 0 || dt.minute() != 0 || dt.second() != 0 {
        return None;
    }
    let anterior = TimeZone::UTC.to_datetime(Timestamp::from_second(fim - 1).ok()?);
    Some(f64::from(anterior.date().days_in_month()) * 1440.0)
}
