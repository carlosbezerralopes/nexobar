//! Relógio injetável: hora de parede, espera e data local.
//!
//! O motor nunca lê a hora do sistema nem dorme por conta própria. Os testes usam [`Falso`]:
//! o tempo só anda quando o teste manda, e `dormir` avança o relógio sem esperar.

use nexobar_armazem::data::Data;
use std::fmt::Debug;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Data e hora locais de um instante.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoraLocal {
    /// Dia local, que nomeia o histórico e o log.
    pub dia: Data,
    /// ISO 8601 com o deslocamento (`2026-12-14T16:00:00-03:00`), campo `hora` do `atual.json`.
    pub iso: String,
}

/// Fonte de tempo do motor.
pub trait Relogio: Send + Sync + Debug {
    /// Hora de parede.
    fn agora(&self) -> SystemTime;

    /// Espera `duracao`.
    fn dormir(&self, duracao: Duration);

    /// Dia e hora locais de um epoch em segundos.
    fn local(&self, epoch: i64) -> HoraLocal;

    /// Epoch atual em segundos inteiros.
    fn epoch(&self) -> i64 {
        epoch_de(self.agora())
    }
}

/// Epoch em segundos de um instante. Antes de 1970 dá 0.
pub fn epoch_de(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// Relógio do sistema, com o fuso local pelo `jiff`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sistema;

impl Relogio for Sistema {
    fn agora(&self) -> SystemTime {
        SystemTime::now()
    }

    fn dormir(&self, duracao: Duration) {
        std::thread::sleep(duracao);
    }

    fn local(&self, epoch: i64) -> HoraLocal {
        let zoned = jiff::Timestamp::from_second(epoch)
            .map(|t| t.to_zoned_datetime(jiff::tz::TimeZone::system()));
        if let Ok(z) = zoned
            && let (Some(mes), Some(dia)) =
                (u32::try_from(z.month()).ok(), u32::try_from(z.day()).ok())
            && let Some(dia) = Data::nova(i32::from(z.year()), mes, dia)
        {
            return HoraLocal {
                dia,
                iso: z.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string(),
            };
        }
        utc(epoch)
    }
}

fn utc(epoch: i64) -> HoraLocal {
    deslocado(epoch, 0)
}

/// Epoch visto com um deslocamento fixo, em segundos a leste de UTC.
fn deslocado(epoch: i64, deslocamento_s: i64) -> HoraLocal {
    let local = epoch + deslocamento_s;
    let dia = Data::de_epoch_utc(local);
    let s = local.rem_euclid(86_400);
    let sinal = if deslocamento_s < 0 { '-' } else { '+' };
    let d = deslocamento_s.abs();
    HoraLocal {
        iso: format!(
            "{dia}T{:02}:{:02}:{:02}{sinal}{:02}:{:02}",
            s / 3600,
            s % 3600 / 60,
            s % 60,
            d / 3600,
            d % 3600 / 60
        ),
        dia,
    }
}

/// Relógio de teste: parte de um epoch e só anda por `avancar`, `definir` ou `dormir`.
#[derive(Debug)]
pub struct Falso {
    epoch: Mutex<i64>,
    deslocamento_s: i64,
}

impl Falso {
    /// Relógio em `epoch`, com o fuso fixo de `-03:00`.
    pub fn novo(epoch: i64) -> Self {
        Self::com_deslocamento(epoch, -3 * 3600)
    }

    /// Relógio em `epoch`, com o fuso fixo de `deslocamento_s` segundos a leste de UTC.
    pub fn com_deslocamento(epoch: i64, deslocamento_s: i64) -> Self {
        Self {
            epoch: Mutex::new(epoch),
            deslocamento_s,
        }
    }

    fn travar(&self) -> std::sync::MutexGuard<'_, i64> {
        self.epoch.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Avança `segundos`.
    pub fn avancar(&self, segundos: i64) {
        *self.travar() += segundos;
    }

    /// Põe o relógio em `epoch`.
    pub fn definir(&self, epoch: i64) {
        *self.travar() = epoch;
    }
}

impl Relogio for Falso {
    fn agora(&self) -> SystemTime {
        let e = *self.travar();
        UNIX_EPOCH + Duration::from_secs(u64::try_from(e).unwrap_or(0))
    }

    /// Avança o relógio em `duracao`, arredondada para cima em segundos. Não espera.
    fn dormir(&self, duracao: Duration) {
        let mut s = i64::try_from(duracao.as_secs()).unwrap_or(i64::MAX);
        if duracao.subsec_nanos() > 0 {
            s += 1;
        }
        self.avancar(s);
    }

    fn local(&self, epoch: i64) -> HoraLocal {
        deslocado(epoch, self.deslocamento_s)
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn falso_formata_o_fuso_fixo() {
        let r = Falso::novo(1_797_274_800);
        assert_eq!(r.local(1_797_274_800).iso, "2026-12-14T16:00:00-03:00");
        assert_eq!(
            r.local(1_797_274_800).dia,
            Data::nova(2026, 12, 14).unwrap()
        );
        // Meia-noite UTC ainda é o dia anterior em -03:00.
        let meia_noite = Data::nova(2026, 12, 15).unwrap().dias() * 86_400;
        assert_eq!(r.local(meia_noite).dia, Data::nova(2026, 12, 14).unwrap());
        let leste = Falso::com_deslocamento(0, 5 * 3600 + 30 * 60);
        assert_eq!(leste.local(0).iso, "1970-01-01T05:30:00+05:30");
    }

    #[test]
    fn dormir_avanca_sem_esperar_e_arredonda_para_cima() {
        let r = Falso::novo(100);
        r.dormir(Duration::from_secs(1));
        assert_eq!(r.epoch(), 101);
        r.dormir(Duration::from_millis(1500));
        assert_eq!(r.epoch(), 103);
        r.definir(7);
        assert_eq!(r.epoch(), 7);
    }

    #[test]
    fn sistema_devolve_data_e_deslocamento_validos() {
        let h = Sistema.local(1_797_274_800);
        // 14/12/2026 16:00 UTC: em qualquer fuso real cai em 14 ou 15 de dezembro.
        assert!(
            h.dia == Data::nova(2026, 12, 14).unwrap()
                || h.dia == Data::nova(2026, 12, 15).unwrap()
        );
        assert_eq!(h.iso.len(), 25, "{}", h.iso);
        assert!(h.iso.starts_with(&h.dia.to_string()));
    }
}
