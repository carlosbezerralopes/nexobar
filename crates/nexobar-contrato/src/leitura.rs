//! Leitura e gravação de bytes conforme o contrato, sem tocar em disco.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use serde_json::ser::Formatter;
use std::fmt;
use std::io;

/// Limite de `atual.json` e de `remotos/<nome>.json`.
pub const TAM_ATUAL: usize = 64 * 1024;
/// Limite de `ia.json`.
pub const TAM_IA: usize = 64 * 1024;
/// Limite de `servico.json` (a lista de `remotos` é a parte grande).
pub const TAM_SERVICO: usize = 1024 * 1024;
/// Limite de `complementos/<nome>.json`.
pub const TAM_COMPLEMENTO: usize = 16 * 1024;

/// Falha ao ler um arquivo do contrato. `codigo` repete o código do conferidor Python.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErroLeitura {
    /// O arquivo começa com BOM.
    Bom,
    /// O arquivo passa do limite.
    Tamanho {
        /// Tamanho lido.
        bytes: usize,
        /// Limite do arquivo.
        limite: usize,
    },
    /// Não é uma linha de JSON terminada em LF, sem CR.
    FormatoLinha,
    /// Não é JSON UTF-8 estrito (inclui `NaN`).
    JsonInvalido(String),
    /// A raiz não é um objeto.
    RaizNaoObjeto,
    /// `v` não é o inteiro 1.
    Versao,
    /// O JSON é válido, mas não casa com o tipo.
    Estrutura(String),
}

impl ErroLeitura {
    /// Código do conferidor Python para a mesma violação.
    pub fn codigo(&self) -> &'static str {
        match self {
            Self::Bom => "bom",
            Self::Tamanho { .. } => "tamanho",
            Self::FormatoLinha => "formato-linha",
            Self::JsonInvalido(_) | Self::RaizNaoObjeto => "json-invalido",
            Self::Versao => "v-invalido",
            Self::Estrutura(_) => "estrutura-invalida",
        }
    }
}

impl fmt::Display for ErroLeitura {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bom => f.write_str("arquivo com BOM; o contrato pede UTF-8 sem BOM"),
            Self::Tamanho { bytes, limite } => write!(f, "{bytes} bytes; o limite é {limite}"),
            Self::FormatoLinha => {
                f.write_str("precisa ser uma linha de JSON terminada em LF, sem CR")
            }
            Self::JsonInvalido(m) => write!(f, "não é JSON UTF-8 válido: {m}"),
            Self::RaizNaoObjeto => f.write_str("a raiz precisa ser um objeto"),
            Self::Versao => f.write_str("v precisa ser o inteiro 1"),
            Self::Estrutura(m) => write!(f, "estrutura fora do contrato: {m}"),
        }
    }
}

impl std::error::Error for ErroLeitura {}

/// Lê um objeto JSON com as regras de bytes do contrato.
///
/// `linha_unica`: uma linha, terminada em LF, sem CR (todo arquivo de dados). O
/// `servico.json` e os vetores aceitam várias linhas.
pub fn ler_valor(
    bytes: &[u8],
    linha_unica: bool,
    limite: Option<usize>,
) -> Result<Value, ErroLeitura> {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err(ErroLeitura::Bom);
    }
    if let Some(limite) = limite
        && bytes.len() > limite
    {
        return Err(ErroLeitura::Tamanho {
            bytes: bytes.len(),
            limite,
        });
    }
    if linha_unica
        && (!bytes.ends_with(b"\n")
            || bytes.iter().filter(|&&b| b == b'\n').count() != 1
            || bytes.contains(&b'\r'))
    {
        return Err(ErroLeitura::FormatoLinha);
    }
    let valor: Value =
        serde_json::from_slice(bytes).map_err(|e| ErroLeitura::JsonInvalido(e.to_string()))?;
    if valor.is_object() {
        Ok(valor)
    } else {
        Err(ErroLeitura::RaizNaoObjeto)
    }
}

/// `v == 1`, como inteiro (nem `true`, nem `1.0`).
pub fn versao_e_1(doc: &Value) -> bool {
    doc.get("v").and_then(Value::as_i64) == Some(1)
}

/// Lê um arquivo de dados em um tipo do contrato: regras de bytes, `v == 1` e estrutura.
pub fn ler<T: DeserializeOwned>(
    bytes: &[u8],
    linha_unica: bool,
    limite: Option<usize>,
) -> Result<T, ErroLeitura> {
    let valor = ler_valor(bytes, linha_unica, limite)?;
    if !versao_e_1(&valor) {
        return Err(ErroLeitura::Versao);
    }
    serde_json::from_value(valor).map_err(|e| ErroLeitura::Estrutura(e.to_string()))
}

/// Codificação de gravação (seção 2.2 do contrato).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codificacao {
    /// UTF-8 sem BOM (Linux e macOS).
    Utf8,
    /// ASCII com `\uXXXX` (Windows): o texto passa íntegro pelo SSH com `pwsh`.
    AsciiEscapado,
}

struct FormatoAscii;

impl Formatter for FormatoAscii {
    fn write_string_fragment<W: ?Sized + io::Write>(
        &mut self,
        w: &mut W,
        fragmento: &str,
    ) -> io::Result<()> {
        let mut buf = [0u16; 2];
        for c in fragmento.chars() {
            if c.is_ascii() {
                w.write_all(&[c as u8])?;
            } else {
                for unidade in c.encode_utf16(&mut buf) {
                    write!(w, "\\u{unidade:04x}")?;
                }
            }
        }
        Ok(())
    }
}

/// JSON indentado, terminado em `\n`, na codificação pedida: para o arquivo que gente edita
/// (`servico.json`). No ASCII escapado, todo caractere fora de ASCII vira `\uXXXX` (par
/// substituto fora do plano básico). Só texto de string tem esses caracteres.
pub fn para_texto_indentado<T: Serialize>(
    doc: &T,
    cod: Codificacao,
    limite: Option<usize>,
) -> Result<Vec<u8>, ErroEscrita> {
    let mut texto = serde_json::to_string_pretty(doc).map_err(ErroEscrita::Json)?;
    if cod == Codificacao::AsciiEscapado && !texto.is_ascii() {
        let mut buf = [0u16; 2];
        let mut ascii = String::with_capacity(texto.len());
        for c in texto.chars() {
            if c.is_ascii() {
                ascii.push(c);
            } else {
                for unidade in c.encode_utf16(&mut buf) {
                    ascii.push_str(&format!("\\u{unidade:04x}"));
                }
            }
        }
        texto = ascii;
    }
    texto.push('\n');
    match limite {
        Some(limite) if texto.len() > limite => Err(ErroEscrita::Tamanho {
            bytes: texto.len(),
            limite,
        }),
        _ => Ok(texto.into_bytes()),
    }
}

/// Falha ao gravar.
#[derive(Debug)]
pub enum ErroEscrita {
    /// Não serializa.
    Json(serde_json::Error),
    /// A linha passa do limite do arquivo.
    Tamanho {
        /// Tamanho da linha.
        bytes: usize,
        /// Limite do arquivo.
        limite: usize,
    },
}

impl fmt::Display for ErroEscrita {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(e) => write!(f, "não serializa: {e}"),
            Self::Tamanho { bytes, limite } => write!(f, "{bytes} bytes; o limite é {limite}"),
        }
    }
}

impl std::error::Error for ErroEscrita {}

/// Uma linha de JSON terminada em `\n`, sem BOM, na codificação pedida.
pub fn para_linha<T: Serialize>(
    doc: &T,
    cod: Codificacao,
    limite: Option<usize>,
) -> Result<Vec<u8>, ErroEscrita> {
    let mut saida = Vec::new();
    match cod {
        Codificacao::Utf8 => serde_json::to_writer(&mut saida, doc),
        Codificacao::AsciiEscapado => {
            let mut ser = serde_json::Serializer::with_formatter(&mut saida, FormatoAscii);
            doc.serialize(&mut ser)
        }
    }
    .map_err(ErroEscrita::Json)?;
    saida.push(b'\n');
    match limite {
        Some(limite) if saida.len() > limite => Err(ErroEscrita::Tamanho {
            bytes: saida.len(),
            limite,
        }),
        _ => Ok(saida),
    }
}
