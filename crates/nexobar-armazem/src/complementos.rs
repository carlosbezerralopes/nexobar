//! `complementos/<nome>.json`: blocos de terceiros mesclados no `atual.json` (seção 7).

use crate::atomico::ler_limitado;
use nexobar_contrato::leitura::TAM_COMPLEMENTO;
use nexobar_contrato::regras::{ErroComplemento, admitir_complemento, complemento_velho};
use serde_json::Value;
use std::fs;
use std::io;
use std::path::Path;
use std::time::SystemTime;

/// Por que um complemento ficou fora da mescla.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Motivo {
    /// O `mtime` passa de `max(3 × maquina_s, 30)` segundos.
    Velho,
    /// Nome inválido, reservado, ou bytes fora das regras (BOM, 16 KiB, uma linha, JSON).
    Invalido(ErroComplemento),
    /// Não foi possível ler o arquivo.
    Leitura(String),
}

impl std::fmt::Display for Motivo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Velho => f.write_str("velho"),
            Self::Invalido(e) => write!(f, "inválido: {e}"),
            Self::Leitura(m) => write!(f, "ilegível: {m}"),
        }
    }
}

/// Complemento que ficou de fora. O motor o registra no `estado.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recusado {
    /// Nome do arquivo sem `.json`.
    pub nome: String,
    /// Razão.
    pub motivo: Motivo,
}

/// Resultado da leitura de `complementos/`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Complementos {
    /// Pares `(nome, objeto)` válidos e frescos, por nome.
    pub validos: Vec<(String, Value)>,
    /// Os que ficaram de fora, por nome.
    pub recusados: Vec<Recusado>,
}

/// Lê os `*.json` de `pasta`. `agora` entra como parâmetro. Pasta ausente = nenhum complemento.
/// Temporários (`.nome.<pid>.<n>.tmp`), pastas e links são ignorados. `mtime` no futuro conta
/// como idade zero. Arquivo maior que 16 KiB é recusado sem ser lido por inteiro.
pub fn ler(pasta: &Path, maquina_s: i64, agora: SystemTime) -> io::Result<Complementos> {
    let entradas = match fs::read_dir(pasta) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Complementos::default()),
        Err(e) => return Err(e),
    };
    let mut nomes = Vec::new();
    for entrada in entradas {
        let Ok(entrada) = entrada else { continue };
        let arquivo = entrada.file_name();
        let Some(nome) = arquivo.to_str().and_then(|n| n.strip_suffix(".json")) else {
            continue;
        };
        if nome.is_empty() || !entrada.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        nomes.push(nome.to_string());
    }
    nomes.sort();
    let mut saida = Complementos::default();
    for nome in nomes {
        let caminho = pasta.join(format!("{nome}.json"));
        let recusar = |motivo| Recusado {
            nome: nome.clone(),
            motivo,
        };
        let bytes = match ler_limitado(&caminho, TAM_COMPLEMENTO) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => {
                saida
                    .recusados
                    .push(recusar(Motivo::Leitura(e.kind().to_string())));
                continue;
            }
        };
        let valor = match admitir_complemento(&nome, &bytes) {
            Ok(v) => v,
            Err(e) => {
                saida.recusados.push(recusar(Motivo::Invalido(e)));
                continue;
            }
        };
        let idade_s = fs::metadata(&caminho)
            .and_then(|m| m.modified())
            .ok()
            .map_or(0.0, |m| {
                agora.duration_since(m).map_or(0.0, |d| d.as_secs_f64())
            });
        if complemento_velho(idade_s, maquina_s) {
            saida.recusados.push(recusar(Motivo::Velho));
        } else {
            saida.validos.push((nome, valor));
        }
    }
    Ok(saida)
}
