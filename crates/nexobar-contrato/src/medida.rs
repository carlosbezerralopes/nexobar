//! Medida numérica que se grava como inteiro quando o valor é inteiro.
//!
//! Os leitores tipam as medidas como `double` (Swift `Double`, C# `double`), que aceita `12`
//! e `12.0`. Um leitor que tipasse uma medida como `int` recusaria `12.0`. Gravar `12` é
//! seguro nos dois casos.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Limite em que todo inteiro cabe sem perda em `f64` (2^53).
const INTEIRO_EXATO: f64 = 9_007_199_254_740_992.0;

/// Número de medição (uso, temperatura, bytes por segundo, GB, MB).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Medida(pub f64);

impl From<f64> for Medida {
    fn from(v: f64) -> Self {
        Self(v)
    }
}

impl Serialize for Medida {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let v = self.0;
        if v.is_finite() && v.fract() == 0.0 && v.abs() < INTEIRO_EXATO {
            s.serialize_i64(v as i64)
        } else {
            s.serialize_f64(v)
        }
    }
}

impl<'de> Deserialize<'de> for Medida {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        f64::deserialize(d).map(Self)
    }
}
