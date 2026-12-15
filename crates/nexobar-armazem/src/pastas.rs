//! Pastas canônicas (seção 3 do contrato), resolvidas por função pura.
//!
//! A consulta ao ambiente entra como parâmetro: o código não lê nem altera variável do
//! processo, e os testes injetam os valores.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Sistema que decide a base das pastas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum So {
    /// Linux: `XDG_STATE_HOME` e `XDG_CONFIG_HOME` trocam a base.
    Linux,
    /// macOS: sempre `~/.local/state` e `~/.config`.
    Macos,
    /// Windows: `%USERPROFILE%`, sem junction.
    Windows,
}

impl So {
    /// Sistema desta compilação.
    pub const ATUAL: So = if cfg!(windows) {
        So::Windows
    } else if cfg!(target_os = "macos") {
        So::Macos
    } else {
        So::Linux
    };
}

/// Pasta do estado (`telemetria`) e pasta da configuração (`nexobar`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pastas {
    /// Pasta de `atual.json`, `ia.json`, `estado.json`, histórico, `pedidos/` e demais.
    pub telemetria: PathBuf,
    /// Pasta de `servico.json`.
    pub config: PathBuf,
}

impl Pastas {
    /// Resolve pelo ambiente do processo.
    pub fn do_ambiente() -> Option<Self> {
        Self::resolver(So::ATUAL, |nome| std::env::var_os(nome))
    }

    /// Resolve com a consulta `ambiente`. Variável vazia vale como ausente. Sem `TELEMETRIA_DIR`
    /// (ou `NEXOBAR_CONFIG`), sem base XDG e sem home, devolve `None`.
    ///
    /// `TELEMETRIA_DIR` e `NEXOBAR_CONFIG` são pastas, não arquivos. As pastas do XDG só
    /// valem se forem caminhos absolutos, como manda a especificação.
    pub fn resolver(so: So, ambiente: impl Fn(&str) -> Option<OsString>) -> Option<Self> {
        let valor = |nome: &str| ambiente(nome).filter(|v| !v.is_empty());
        let home = || -> Option<PathBuf> {
            let nome = if so == So::Windows {
                "USERPROFILE"
            } else {
                "HOME"
            };
            valor(nome).map(PathBuf::from)
        };
        let xdg = |nome: &str| -> Option<PathBuf> {
            if so != So::Linux {
                return None;
            }
            valor(nome).map(PathBuf::from).filter(|p| p.has_root())
        };
        let telemetria = match valor("TELEMETRIA_DIR") {
            Some(d) => PathBuf::from(d),
            None => match xdg("XDG_STATE_HOME") {
                Some(base) => base.join("telemetria"),
                None => home()?.join(".local").join("state").join("telemetria"),
            },
        };
        let config = match valor("NEXOBAR_CONFIG") {
            Some(d) => PathBuf::from(d),
            None => match xdg("XDG_CONFIG_HOME") {
                Some(base) => base.join("nexobar"),
                None => home()?.join(".config").join("nexobar"),
            },
        };
        Some(Self { telemetria, config })
    }

    /// `servico.json`.
    pub fn servico_json(&self) -> PathBuf {
        self.config.join("servico.json")
    }

    /// `atual.json`.
    pub fn atual(&self) -> PathBuf {
        self.telemetria.join("atual.json")
    }

    /// `ia.json`.
    pub fn ia(&self) -> PathBuf {
        self.telemetria.join("ia.json")
    }

    /// `estado.json`.
    pub fn estado(&self) -> PathBuf {
        self.telemetria.join("estado.json")
    }

    /// `servico.lock`.
    pub fn servico_lock(&self) -> PathBuf {
        self.telemetria.join("servico.lock")
    }

    /// `ia.<cliente>.lock`.
    pub fn ia_lock(&self, cliente: &str) -> PathBuf {
        self.telemetria.join(format!("ia.{cliente}.lock"))
    }

    /// `complementos/`.
    pub fn complementos(&self) -> PathBuf {
        self.telemetria.join("complementos")
    }

    /// `pedidos/`.
    pub fn pedidos(&self) -> PathBuf {
        self.telemetria.join("pedidos")
    }

    /// `logs/`.
    pub fn logs(&self) -> PathBuf {
        self.telemetria.join("logs")
    }

    /// `remotos/`.
    pub fn remotos(&self) -> PathBuf {
        self.telemetria.join("remotos")
    }

    /// Cria as pastas de estado (`telemetria`, `complementos`, `pedidos`, `logs`) com `0700` no
    /// POSIX. A pasta da configuração só é criada por quem grava o `servico.json`.
    pub fn criar(&self) -> std::io::Result<()> {
        for pasta in [
            self.telemetria.clone(),
            self.complementos(),
            self.pedidos(),
            self.logs(),
        ] {
            criar_pasta(&pasta)?;
        }
        Ok(())
    }
}

/// Cria a pasta e as ausentes acima dela. `0700` no POSIX; ACL do perfil no Windows.
pub fn criar_pasta(pasta: &Path) -> std::io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(pasta)
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::collections::HashMap;

    fn amb(pares: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let m: HashMap<String, OsString> = pares
            .iter()
            .map(|(k, v)| ((*k).to_string(), OsString::from(v)))
            .collect();
        move |k| m.get(k).cloned()
    }

    #[test]
    fn padrao_por_so() {
        let p = Pastas::resolver(So::Linux, amb(&[("HOME", "/h")])).unwrap();
        assert_eq!(p.telemetria, Path::new("/h/.local/state/telemetria"));
        assert_eq!(p.config, Path::new("/h/.config/nexobar"));
        let p = Pastas::resolver(So::Windows, amb(&[("USERPROFILE", "C:/u")])).unwrap();
        assert_eq!(p.telemetria, Path::new("C:/u/.local/state/telemetria"));
        assert_eq!(
            p.servico_json(),
            Path::new("C:/u/.config/nexobar/servico.json")
        );
    }

    #[test]
    fn xdg_so_no_linux_e_se_absoluto() {
        let e = [
            ("HOME", "/h"),
            ("XDG_STATE_HOME", "/x/s"),
            ("XDG_CONFIG_HOME", "/x/c"),
        ];
        let p = Pastas::resolver(So::Linux, amb(&e)).unwrap();
        assert_eq!(p.telemetria, Path::new("/x/s/telemetria"));
        assert_eq!(p.config, Path::new("/x/c/nexobar"));
        let p = Pastas::resolver(So::Macos, amb(&e)).unwrap();
        assert_eq!(p.telemetria, Path::new("/h/.local/state/telemetria"));
        let p = Pastas::resolver(
            So::Linux,
            amb(&[("HOME", "/h"), ("XDG_STATE_HOME", "relativo")]),
        )
        .unwrap();
        assert_eq!(p.telemetria, Path::new("/h/.local/state/telemetria"));
    }

    #[test]
    fn variaveis_de_teste_mandam() {
        let e = [
            ("TELEMETRIA_DIR", "/t"),
            ("NEXOBAR_CONFIG", "/c"),
            ("HOME", "/h"),
        ];
        let p = Pastas::resolver(So::Linux, amb(&e)).unwrap();
        assert_eq!(p.atual(), Path::new("/t/atual.json"));
        assert_eq!(p.servico_json(), Path::new("/c/servico.json"));
        assert_eq!(p.ia_lock("claude"), Path::new("/t/ia.claude.lock"));
        let vazia = [("TELEMETRIA_DIR", ""), ("HOME", "/h")];
        let p = Pastas::resolver(So::Linux, amb(&vazia)).unwrap();
        assert_eq!(p.telemetria, Path::new("/h/.local/state/telemetria"));
    }

    #[test]
    fn sem_base_nao_inventa_pasta() {
        assert!(Pastas::resolver(So::Linux, amb(&[])).is_none());
        assert!(Pastas::resolver(So::Windows, amb(&[("HOME", "/h")])).is_none());
    }
}
