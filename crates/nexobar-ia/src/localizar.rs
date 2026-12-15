//! Onde estão as CLIs de consulta. A busca é função pura sobre `(home, PATH)`: não abre o
//! processo e não toca no PATH do teste. Quem quiser outro programa injeta um [`Localizador`].

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fmt::Debug;
use std::path::{Path, PathBuf};

/// Programa a executar e os argumentos que vão antes dos fixos do cliente.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Executavel {
    /// Caminho absoluto do programa.
    pub programa: PathBuf,
    /// Argumentos iniciais (vazio no uso real).
    pub args_iniciais: Vec<OsString>,
}

/// Resolve o nome de uma CLI (`codex`, `kiro-cli`, `agy`, `gh`).
pub trait Localizador: Send + Sync + Debug {
    /// `None` quando a CLI não está instalada.
    fn localizar(&self, binario: &str) -> Option<Executavel>;
}

/// Extensões que a busca tenta, na ordem. No Windows, `.exe` antes de `.cmd` (o shim do npm).
pub const EXTENSOES: &[&str] = if cfg!(windows) {
    &[".exe", ".cmd"]
} else {
    &[""]
};

/// `<home>/.local/bin`, `<home>/.cargo/bin` e as pastas absolutas do PATH, nessa ordem. Entrada
/// relativa ou vazia do PATH (a pasta atual) fica de fora.
fn pastas_de_busca(home: &Path, path: Option<&OsStr>) -> Vec<PathBuf> {
    let mut pastas = vec![
        home.join(".local").join("bin"),
        home.join(".cargo").join("bin"),
    ];
    if cfg!(target_os = "macos") {
        pastas.push(PathBuf::from("/opt/homebrew/bin"));
        pastas.push(PathBuf::from("/usr/local/bin"));
    }
    if let Some(p) = path {
        pastas.extend(std::env::split_paths(p).filter(|d| d.is_absolute()));
    }
    pastas
}

/// Um `.cmd` passa por `cmd.exe`: caminho com aspas, `%`, `!` ou quebra de linha é recusado.
fn caminho_seguro_para_cmd(p: &Path) -> bool {
    let t = p.to_string_lossy();
    let e_cmd = t.to_ascii_lowercase().ends_with(".cmd");
    !e_cmd || !t.contains(['"', '%', '!', '\r', '\n'])
}

/// Primeiro arquivo `<pasta>/<binario><extensão>` que existe, extensão a extensão.
pub fn localizar_em(
    binario: &str,
    home: &Path,
    path: Option<&OsStr>,
    extensoes: &[&str],
) -> Option<PathBuf> {
    let pastas = pastas_de_busca(home, path);
    extensoes.iter().find_map(|ext| {
        pastas.iter().find_map(|d| {
            let candidato = d.join(format!("{binario}{ext}"));
            (candidato.is_file() && caminho_seguro_para_cmd(&candidato)).then_some(candidato)
        })
    })
}

/// A busca real: home do usuário e PATH do processo, lidos uma vez.
#[derive(Debug, Clone)]
pub struct LocalizadorSistema {
    home: PathBuf,
    path: Option<OsString>,
}

impl LocalizadorSistema {
    /// Localizador com `home` e `path` dados.
    pub fn novo(home: PathBuf, path: Option<OsString>) -> Self {
        Self { home, path }
    }

    /// Home e PATH do processo. `None` sem home.
    pub fn do_ambiente() -> Option<Self> {
        let home = std::env::home_dir().filter(|h| h.is_absolute())?;
        Some(Self::novo(home, std::env::var_os("PATH")))
    }
}

impl Localizador for LocalizadorSistema {
    fn localizar(&self, binario: &str) -> Option<Executavel> {
        localizar_em(binario, &self.home, self.path.as_deref(), EXTENSOES).map(|programa| {
            Executavel {
                programa,
                args_iniciais: Vec::new(),
            }
        })
    }
}

/// Mapa fixo de nome para programa. Serve aos testes, que nunca consultam o PATH.
#[derive(Debug, Clone, Default)]
pub struct LocalizadorFixo {
    mapa: HashMap<String, Executavel>,
}

impl LocalizadorFixo {
    /// Mapa vazio: nenhuma CLI está instalada.
    pub fn vazio() -> Self {
        Self::default()
    }

    /// Associa `binario` a `executavel`.
    #[must_use]
    pub fn com(mut self, binario: &str, executavel: Executavel) -> Self {
        self.mapa.insert(binario.to_string(), executavel);
        self
    }
}

impl Localizador for LocalizadorFixo {
    fn localizar(&self, binario: &str) -> Option<Executavel> {
        self.mapa.get(binario).cloned()
    }
}
