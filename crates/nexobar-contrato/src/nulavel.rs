//! Campo opcional que distingue ausente de `null`.
//!
//! O contrato trata "dado ausente" e `null` como valores diferentes na gravação: o
//! `atual-rev2-windows.json` grava `"load1": null`, e outros arquivos omitem o campo.
//! `Nulavel` preserva a distinção na ida e na volta.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Valor de um campo opcional do contrato.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Nulavel<T> {
    /// A chave não existe no JSON.
    #[default]
    Ausente,
    /// A chave existe com o valor `null`.
    Nulo,
    /// A chave existe com um valor.
    Valor(T),
}

impl<T> Nulavel<T> {
    /// Usado por `skip_serializing_if`: só o ausente some do JSON.
    pub fn e_ausente(&self) -> bool {
        matches!(self, Self::Ausente)
    }

    /// O valor, quando existe. `null` e ausente dão `None`.
    pub fn valor(&self) -> Option<&T> {
        match self {
            Self::Valor(v) => Some(v),
            _ => None,
        }
    }

    /// A chave existe no JSON (inclusive com `null`).
    pub fn presente(&self) -> bool {
        !self.e_ausente()
    }
}

impl<T> From<T> for Nulavel<T> {
    fn from(v: T) -> Self {
        Self::Valor(v)
    }
}

impl<T: Serialize> Serialize for Nulavel<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Valor(v) => v.serialize(s),
            Self::Ausente | Self::Nulo => s.serialize_none(),
        }
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Nulavel<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match Option::<T>::deserialize(d)? {
            Some(v) => Self::Valor(v),
            None => Self::Nulo,
        })
    }
}
