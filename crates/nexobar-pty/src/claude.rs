//! Descoberta do executável nativo do Claude Code no Windows. Porta de
//! `OwnedCommand.LocateClaudeNative` (`windows/app/OwnedCommand.cs`).
//!
//! Só `claude.exe` nativo é aceito. O shim `.cmd` e o `.ps1` do npm nunca rodam: do pacote npm
//! oficial vale só a entrada fixa `bin/claude.exe`, sem ponto de reparse no caminho.

use std::fs;
use std::io::Read;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

const PACOTE: &str = "@anthropic-ai/claude-code";
const ENTRADA: &str = "bin/claude.exe";
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const MANIFESTO_MAXIMO: u64 = 1024 * 1024;

/// Procura o `claude.exe` nativo, nesta ordem: `~/.local/bin`, `~/.cargo/bin`, cada pasta do
/// `PATH`, e depois o pacote npm oficial em cada pasta do `PATH` e em `%APPDATA%\npm`.
pub fn localizar_nativo(home: &Path, path: Option<&str>, app_data: &Path) -> Option<PathBuf> {
    let prefixos: Vec<&str> = path
        .unwrap_or("")
        .split(';')
        .filter(|p| !p.is_empty())
        .collect();
    let pastas = [
        home.join(".local").join("bin"),
        home.join(".cargo").join("bin"),
    ]
    .into_iter()
    .chain(prefixos.iter().map(|p| PathBuf::from(p.trim_matches('"'))));
    for pasta in pastas {
        if let Ok(caminho) = std::path::absolute(pasta.join("claude.exe"))
            && caminho.is_file()
        {
            return Some(caminho);
        }
    }
    prefixos
        .iter()
        .map(|p| PathBuf::from(p.trim_matches('"')))
        .chain(std::iter::once(app_data.join("npm")))
        .find_map(|prefixo| pacote_npm(&prefixo))
}

fn pacote_npm(prefixo: &Path) -> Option<PathBuf> {
    let pacote = std::path::absolute(
        prefixo
            .join("node_modules")
            .join("@anthropic-ai")
            .join("claude-code"),
    )
    .ok()?;
    let bin = pacote.join("bin");
    let executavel = bin.join("claude.exe");
    let manifesto = pacote.join("package.json");
    if !executavel.is_file() {
        return None;
    }
    let escopo = pacote.parent()?;
    let node_modules = escopo.parent()?;
    // Um componente redirecionado tiraria a entrada fixa de dentro do pacote.
    for caminho in [node_modules, escopo, &pacote, &bin, &executavel, &manifesto] {
        let atributos = fs::symlink_metadata(caminho).ok()?.file_attributes();
        if atributos & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return None;
        }
    }
    let mut texto = String::new();
    fs::File::open(&manifesto)
        .ok()?
        .take(MANIFESTO_MAXIMO)
        .read_to_string(&mut texto)
        .ok()?;
    let raiz: serde_json::Value = serde_json::from_str(&texto).ok()?;
    let nome = raiz.as_object()?.get("name")?.as_str()?;
    let entrada = raiz.get("bin")?.as_object()?.get("claude")?.as_str()?;
    (nome == PACOTE && entrada == ENTRADA).then_some(executavel)
}
