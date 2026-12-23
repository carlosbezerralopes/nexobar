//! Regras que o serviço e os leitores aplicam em tempo de execução.
//!
//! Não é uma porta do conferidor: o `scripts/conferir-telemetria.py` continua o oráculo
//! independente do contrato (plano, seção 2.2). Aqui ficam só as regras que o escritor
//! precisa para não gravar arquivo inválido.

use crate::ia::Ia;
use crate::leitura::{ErroLeitura, TAM_COMPLEMENTO, ler_valor};
use crate::texto::{e_mascarado, e_nome_complemento};
use std::fmt;

/// Chaves de topo que complemento não pode usar (seção 7).
pub const RESERVADAS: [&str; 20] = [
    "v",
    "rev",
    "host",
    "ts",
    "hora",
    "produtor",
    "cadencia_s",
    "cpu",
    "ram",
    "ssd",
    "gpu",
    "gpus",
    "discos",
    "volumes",
    "ventoinhas_rpm",
    "top_cpu",
    "claude_sessoes",
    "uptime_s",
    "ia",
    "perfil",
];

/// Complemento que o serviço deixa de fora da mescla.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErroComplemento {
    /// O nome não casa `^[a-z][a-z0-9_]{0,31}$`.
    NomeInvalido,
    /// O nome é chave reservada do esquema.
    NomeReservado,
    /// Os bytes não passam nas regras do arquivo (BOM, 16 KiB, uma linha, JSON, objeto).
    Conteudo(ErroLeitura),
}

impl fmt::Display for ErroComplemento {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NomeInvalido => f.write_str("nome não casa ^[a-z][a-z0-9_]{0,31}$"),
            Self::NomeReservado => f.write_str("nome é chave reservada do esquema"),
            Self::Conteudo(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for ErroComplemento {}

/// Admite `complementos/<nome>.json`: nome, reserva e bytes (objeto, uma linha, até 16 KiB).
/// Devolve o objeto para a mescla.
pub fn admitir_complemento(nome: &str, bytes: &[u8]) -> Result<serde_json::Value, ErroComplemento> {
    if !e_nome_complemento(nome) {
        return Err(ErroComplemento::NomeInvalido);
    }
    if RESERVADAS.contains(&nome) {
        return Err(ErroComplemento::NomeReservado);
    }
    ler_valor(bytes, true, Some(TAM_COMPLEMENTO)).map_err(ErroComplemento::Conteudo)
}

/// Complemento com `mtime` acima de `max(3 × maquina_s, 30)` s fica de fora da mescla.
pub fn complemento_velho(idade_s: f64, maquina_s: i64) -> bool {
    idade_s > ((3 * maquina_s).max(30)) as f64
}

/// Violação de uma regra da rev 2 do `ia.json` que o escritor evita.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViolacaoIa {
    /// A conta principal do cliente não vem primeiro.
    PrincipalForaDeOrdem {
        /// Cliente com a ordem errada.
        cliente: String,
    },
    /// `conta` não é e-mail mascarado nem `null` (o e-mail inteiro nunca vai a arquivo).
    ContaNaoMascarada {
        /// Posição da conta em `contas`.
        indice: usize,
    },
    /// `sessoes` negativa: contagem é inteiro de 0 em diante.
    SessoesNegativas {
        /// Posição da conta em `contas`.
        indice: usize,
    },
}

impl Ia {
    /// Regras da rev 2 que o escritor confere antes de gravar. A rev 1 é formato legado e
    /// não tem regra aqui. Lista vazia = nada a corrigir.
    pub fn violacoes(&self) -> Vec<ViolacaoIa> {
        let mut v = Vec::new();
        if self.rev.unwrap_or(1) < 2 {
            return v;
        }
        let mut vistos: Vec<&str> = Vec::new();
        for c in &self.contas {
            if !vistos.contains(&c.cliente.as_str()) {
                vistos.push(&c.cliente);
            }
        }
        for cliente in vistos {
            let mut grupo = self.contas.iter().filter(|c| c.cliente == cliente);
            if grupo
                .position(|c| c.principal == Some(true))
                .is_some_and(|p| p != 0)
            {
                v.push(ViolacaoIa::PrincipalForaDeOrdem {
                    cliente: cliente.to_string(),
                });
            }
        }
        for (indice, c) in self.contas.iter().enumerate() {
            if c.conta.valor().is_some_and(|s| !e_mascarado(s)) {
                v.push(ViolacaoIa::ContaNaoMascarada { indice });
            }
            if c.sessoes.valor().is_some_and(|n| *n < 0) {
                v.push(ViolacaoIa::SessoesNegativas { indice });
            }
        }
        v
    }
}
