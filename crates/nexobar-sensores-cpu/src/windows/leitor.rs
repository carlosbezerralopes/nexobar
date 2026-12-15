//! Um ciclo de leitura: CPU pelo PawnIO e discos por IOCTL, serializados para o pipe.

use super::pawnio::{Falha, PawnIo};
use super::{agora_ms, cpu};
use crate::amostra::{Disco, serializar};
use crate::modulos;
use crate::registradores::{Bruto, Identificacao, STATUS_SEM_SUPORTE, temperatura};
use std::path::PathBuf;

/// Ciclos entre tentativas de abrir o driver depois de uma falha (2 s cada).
const CICLOS_ENTRE_TENTATIVAS: u32 = 15;

/// Estado entre ciclos: a identificação da CPU e o handle do PawnIO com o módulo carregado.
#[derive(Debug)]
pub struct Leitor {
    id: Identificacao,
    pasta_modulos: PathBuf,
    pawnio: Option<PawnIo>,
    falha: Option<Falha>,
    ciclos_desde_falha: u32,
}

/// Resultado de um ciclo da CPU.
#[derive(Debug, Clone, PartialEq)]
pub struct LeituraCpu {
    /// Temperatura, se lida e válida.
    pub temperatura: Option<f64>,
    /// `CpuStatus`: `None` com temperatura; senão o motivo.
    pub status: Option<&'static str>,
    /// Registradores lidos, se o módulo abriu.
    pub bruto: Option<Bruto>,
}

impl Leitor {
    /// Leitor com os módulos na pasta do executável.
    pub fn novo() -> Self {
        let pasta = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(PathBuf::from))
            .unwrap_or_default();
        Self::com_pasta(pasta)
    }

    /// Leitor com os módulos em `pasta`.
    pub fn com_pasta(pasta: PathBuf) -> Self {
        Self {
            id: cpu::identificar(),
            pasta_modulos: pasta,
            pawnio: None,
            falha: None,
            ciclos_desde_falha: 0,
        }
    }

    /// CPU em que o leitor roda.
    pub fn cpu(&self) -> Identificacao {
        self.id
    }

    /// Lê a CPU. Sem módulo para a CPU, nunca abre o driver.
    pub fn ler_cpu(&mut self) -> LeituraCpu {
        let Some(modulo) = self.id.modulo() else {
            return LeituraCpu {
                temperatura: None,
                status: Some(STATUS_SEM_SUPORTE),
                bruto: None,
            };
        };
        if self.pawnio.is_none()
            && (self.falha.is_none() || self.ciclos_desde_falha >= CICLOS_ENTRE_TENTATIVAS)
        {
            self.ciclos_desde_falha = 0;
            match PawnIo::abrir(&modulos::de(modulo), &self.pasta_modulos) {
                Ok(p) => {
                    self.pawnio = Some(p);
                    self.falha = None;
                }
                Err(f) => self.falha = Some(f),
            }
        }
        let Some(pawnio) = &self.pawnio else {
            self.ciclos_desde_falha += 1;
            return LeituraCpu {
                temperatura: None,
                status: self.falha.map(Falha::status),
                bruto: None,
            };
        };
        let bruto = cpu::ler(self.id, pawnio);
        let (temperatura, status) = match temperatura(&bruto) {
            Ok(t) => (Some(t), None),
            Err(motivo) => (None, Some(motivo)),
        };
        LeituraCpu {
            temperatura,
            status,
            bruto: Some(bruto),
        }
    }

    /// Um ciclo completo, já no formato do pipe.
    pub fn amostra(&mut self) -> String {
        let cpu = self.ler_cpu();
        let discos: Vec<Disco> = nexobar_sensores::discos_fisicos()
            .into_iter()
            .map(|d| Disco {
                numero: d.numero,
                nome: d.modelo,
                temperatura: d.temperatura,
            })
            .collect();
        serializar(agora_ms(), cpu.temperatura, &discos, cpu.status)
    }
}
