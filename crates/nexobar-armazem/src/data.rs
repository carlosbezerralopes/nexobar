//! Data civil `AAAA-MM-DD` dos nomes de histórico e de log. Sem fuso: quem chama passa a data
//! que usa para nomear os arquivos.

use std::fmt;

/// Dia do calendário gregoriano.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Data {
    /// Ano.
    pub ano: i32,
    /// Mês, de 1 a 12.
    pub mes: u32,
    /// Dia, de 1 ao último do mês.
    pub dia: u32,
}

impl Data {
    /// Data válida, ou `None`.
    pub fn nova(ano: i32, mes: u32, dia: u32) -> Option<Self> {
        let valida = (1..=12).contains(&mes) && dia >= 1 && dia <= dias_no_mes(ano, mes);
        valida.then_some(Self { ano, mes, dia })
    }

    /// Lê `AAAA-MM-DD` exato (4 dígitos, 2 e 2).
    pub fn de_texto(s: &str) -> Option<Self> {
        let b = s.as_bytes();
        if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
            return None;
        }
        let digitos = |r: std::ops::Range<usize>| -> Option<u32> {
            let parte = &b[r];
            parte
                .iter()
                .all(u8::is_ascii_digit)
                .then(|| parte.iter().fold(0, |a, d| a * 10 + u32::from(d - b'0')))
        };
        Self::nova(
            i32::try_from(digitos(0..4)?).ok()?,
            digitos(5..7)?,
            digitos(8..10)?,
        )
    }

    /// Dia da data de Unix `1970-01-01` = 0 (algoritmo `days_from_civil`).
    pub fn dias(&self) -> i64 {
        let ano = i64::from(self.ano) - i64::from(self.mes <= 2);
        let era = ano.div_euclid(400);
        let ano_da_era = ano.rem_euclid(400);
        let mes = i64::from(self.mes);
        let doa =
            (153 * (if mes > 2 { mes - 3 } else { mes + 9 }) + 2) / 5 + i64::from(self.dia) - 1;
        let dia_da_era = ano_da_era * 365 + ano_da_era / 4 - ano_da_era / 100 + doa;
        era * 146_097 + dia_da_era - 719_468
    }

    /// Data de um dia contado desde `1970-01-01` (algoritmo `civil_from_days`).
    pub fn de_dias(dias: i64) -> Self {
        let z = dias + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let dia = doy - (153 * mp + 2) / 5 + 1;
        let mes = if mp < 10 { mp + 3 } else { mp - 9 };
        let ano = yoe + era * 400 + i64::from(mes <= 2);
        Self {
            ano: i32::try_from(ano).unwrap_or(i32::MAX),
            mes: u32::try_from(mes).unwrap_or(1),
            dia: u32::try_from(dia).unwrap_or(1),
        }
    }

    /// Data UTC de um epoch em segundos. O motor usa a data local quando nomeia arquivos.
    pub fn de_epoch_utc(segundos: i64) -> Self {
        Self::de_dias(segundos.div_euclid(86_400))
    }
}

impl fmt::Display for Data {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.ano, self.mes, self.dia)
    }
}

fn dias_no_mes(ano: i32, mes: u32) -> u32 {
    match mes {
        2 if (ano % 4 == 0 && ano % 100 != 0) || ano % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn dias_e_volta() {
        assert_eq!(Data::nova(1970, 1, 1).unwrap().dias(), 0);
        assert_eq!(Data::nova(2000, 3, 1).unwrap().dias(), 11_017);
        for d in [-800, -1, 0, 1, 59, 60, 11_016, 20_800, 100_000] {
            assert_eq!(Data::de_dias(d).dias(), d);
        }
        assert_eq!(
            Data::de_epoch_utc(1_797_206_400),
            Data::nova(2026, 12, 14).unwrap()
        );
    }

    #[test]
    fn texto_exato() {
        assert_eq!(
            Data::de_texto("2026-12-14").unwrap().to_string(),
            "2026-12-14"
        );
        for ruim in [
            "2026-2-14",
            "2026-12-1",
            "26-12-14",
            "2026-13-01",
            "2026-02-30",
            "2026/12/14",
            "2026-12-14x",
            "+026-12-14",
            "",
        ] {
            assert!(Data::de_texto(ruim).is_none(), "{ruim}");
        }
        assert!(Data::de_texto("2024-02-29").is_some());
        assert!(Data::de_texto("2026-02-29").is_none());
    }
}
