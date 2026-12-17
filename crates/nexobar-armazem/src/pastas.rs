//! Pastas canônicas (seção 3 do contrato), resolvidas por função pura.
//!
//! A consulta ao ambiente entra como parâmetro: o código não lê nem altera variável do
//! processo, e os testes injetam os valores.

use nexobar_contrato::Servico;
use nexobar_contrato::leitura::{TAM_SERVICO, ler};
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

/// Pasta do estado (`telemetria`), pasta privada de saída (`vivo`) e pasta da configuração
/// (`nexobar`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pastas {
    /// Pasta de `atual.json`, `ia.json`, `estado.json`, histórico, `pedidos/` e demais.
    pub telemetria: PathBuf,
    /// Pasta privada de `atual.json`, `ia.json` e `estado.json` com `publicar` desligado (seção 4
    /// do contrato). Só o usuário acessa; sem histórico, complementos nem remotos.
    pub vivo: PathBuf,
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
        let vivo = match valor("NEXOBAR_VIVO") {
            Some(d) => PathBuf::from(d),
            // Pasta de teste: a privada fica ao lado, nunca na pasta real do usuário.
            None if valor("TELEMETRIA_DIR").is_some() => irma_privada(&telemetria),
            None => match so {
                So::Linux => match xdg("XDG_RUNTIME_DIR") {
                    Some(base) => base.join("nexobar"),
                    None => home()?.join(".local").join("state").join("nexobar-vivo"),
                },
                So::Macos => home()?
                    .join("Library")
                    .join("Caches")
                    .join("NexoBar")
                    .join("vivo"),
                So::Windows => match valor("LOCALAPPDATA") {
                    Some(base) => PathBuf::from(base),
                    None => home()?.join("AppData").join("Local"),
                }
                .join("NexoBar")
                .join("vivo"),
            },
        };
        Some(Self {
            telemetria,
            vivo,
            config,
        })
    }

    /// Pasta de saída que o serviço usa agora. É a pasta que os leitores do NexoBar abrem.
    ///
    /// `servico.json` legível manda: `vivo` com `publicar` falso, `telemetria` com `publicar`
    /// verdadeiro ou sem a chave. Ausente ou ilegível (o serviço no ar mantém a configuração
    /// anterior), vale o `estado.json` que o serviço grava na pasta ativa ([`Self::saida_pelo_estado`]).
    pub fn saida_conforme_servico(&self) -> &Path {
        match ler_publicar(&self.servico_json()) {
            Some(true) => &self.telemetria,
            Some(false) => &self.vivo,
            None => self.saida_pelo_estado(),
        }
    }

    /// Pasta ativa pelo marcador do serviço: o `estado.json` válido (`v` 1, `produtor`,
    /// `publicar` que condiz com a pasta). Com os dois (troca em curso ou remoção recusada),
    /// o de `ultimo_tique` maior; empatados, a privada. Sem nenhum, a canônica.
    pub fn saida_pelo_estado(&self) -> &Path {
        match (
            tique_do_estado(&self.telemetria, false),
            tique_do_estado(&self.vivo, true),
        ) {
            (Some(canonica), Some(privada)) if canonica > privada => &self.telemetria,
            (_, Some(_)) => &self.vivo,
            _ => &self.telemetria,
        }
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

    /// Força `0700` nas pastas que o serviço possui (a de telemetria, com tudo que há abaixo, e
    /// a da configuração) e `0600` nos arquivos que ele grava, mesmo se já existiam com outro
    /// modo. No Windows não faz nada (ACL do perfil). Segue até o fim e devolve o primeiro erro.
    ///
    /// Ficam de fora `complementos/` e `pedidos/` (os arquivos são de outros programas; a pasta
    /// em si recebe `0700`), links simbólicos e o que não é arquivo nem pasta.
    pub fn restringir(&self) -> std::io::Result<()> {
        let mut erro = None;
        restringir_arvore(&self.telemetria, &mut erro);
        restringir_arvore(&self.vivo, &mut erro);
        restringir_arvore(&self.config, &mut erro);
        erro.map_or(Ok(()), Err)
    }
}

/// Sufixo da pasta privada ao lado de `TELEMETRIA_DIR` (contrato, seção 4).
pub const SUFIXO_PRIVADA: &str = "-vivo";

/// A privada de `TELEMETRIA_DIR`: `<TELEMETRIA_DIR>-vivo`, irmã dela. Nunca a raiz do disco: com
/// `TELEMETRIA_DIR=/t`, a pasta é `/t-vivo`. Uma pasta sem nome (raiz) leva a privada dentro dela
/// (`<raiz>/vivo`). A barra final não conta.
pub fn irma_privada(telemetria: &Path) -> PathBuf {
    match telemetria.file_name() {
        Some(nome) => {
            let mut novo = nome.to_os_string();
            novo.push(SUFIXO_PRIVADA);
            telemetria.with_file_name(novo)
        }
        None => telemetria.join("vivo"),
    }
}

/// Maior `estado.json` que o leitor aceita.
const LIMITE_ESTADO: usize = 256 * 1024;

/// `publicar` do `servico.json`, lido como o serviço lê (`ler::<Servico>`). `None`: o arquivo não é
/// legível (ausente, acima de 1 MiB, com BOM, fora do JSON, sem ser objeto, `v` diferente de 1 ou
/// qualquer chave conhecida com valor de tipo errado); com ele, o serviço fica nos padrões ou na
/// configuração anterior. Sem a chave, vale o padrão (`true`).
fn ler_publicar(servico: &Path) -> Option<bool> {
    let bytes = crate::atomico::ler_limitado(servico, TAM_SERVICO).ok()?;
    let servico = ler::<Servico>(&bytes, false, Some(TAM_SERVICO)).ok()?;
    Some(servico.publicar.unwrap_or(true))
}

/// `ultimo_tique` do `estado.json` de `pasta`, se ele vale como marcador da pasta ativa: JSON
/// de `v` 1 com `produtor` e o `publicar` que condiz com a pasta (a canônica aceita a chave
/// ausente, dos produtores antigos; a privada exige `false`).
fn tique_do_estado(pasta: &Path, privada: bool) -> Option<i64> {
    let bytes = crate::atomico::ler_limitado(&pasta.join("estado.json"), LIMITE_ESTADO).ok()?;
    if bytes.len() > LIMITE_ESTADO {
        return None;
    }
    let doc: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let objeto = doc.as_object()?;
    if objeto.get("v").and_then(serde_json::Value::as_i64) != Some(1)
        || !objeto
            .get("produtor")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|p| !p.is_empty())
    {
        return None;
    }
    let condiz = match objeto.get("publicar") {
        None => !privada,
        Some(serde_json::Value::Bool(publicar)) => *publicar != privada,
        Some(_) => false,
    };
    condiz.then(|| {
        objeto
            .get("ultimo_tique")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(0)
    })
}

/// Cria a pasta privada: `0700` no POSIX; no Windows, ACL só do usuário, sem herança. Numa pasta
/// que já existe, refaz o acesso, para que uma ACL alterada não passe.
pub fn criar_pasta_privada(pasta: &Path) -> std::io::Result<()> {
    criar_pasta(pasta)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(pasta, std::fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(windows)]
    restringir_ao_usuario(pasta)?;
    Ok(())
}

/// `icacls <pasta> /inheritance:r /grant:r *<SID>:(OI)(CI)F`: remove a herança e deixa só o
/// usuário atual. Sem `unsafe`, o armazém chama os utilitários do sistema.
#[cfg(windows)]
fn restringir_ao_usuario(pasta: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const SEM_JANELA: u32 = 0x0800_0000;
    let falha = |m: &str| std::io::Error::other(m.to_string());
    // Caminho absoluto: um PATH adulterado não troca o utilitário que fixa a ACL.
    let sistema = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("System32");
    let quem = Command::new(sistema.join("whoami.exe"))
        .args(["/user", "/fo", "csv", "/nh"])
        .creation_flags(SEM_JANELA)
        .output()?;
    let texto = String::from_utf8_lossy(&quem.stdout).into_owned();
    let sid = texto
        .split(',')
        .nth(1)
        .map(|s| s.trim().trim_matches('"').to_string())
        .filter(|s| {
            s.starts_with("S-1-") && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
        .ok_or_else(|| falha("SID do usuário não identificado"))?;
    let saida = Command::new(sistema.join("icacls.exe"))
        .arg(pasta)
        .args(["/inheritance:r", "/grant:r"])
        .arg(format!("*{sid}:(OI)(CI)F"))
        .arg("/q")
        .creation_flags(SEM_JANELA)
        .output()?;
    if saida.status.success() {
        Ok(())
    } else {
        Err(falha("icacls recusou a ACL da pasta privada"))
    }
}

#[cfg(unix)]
fn ajustar_modo(caminho: &Path, modo: u32, erro: &mut Option<std::io::Error>) {
    use std::os::unix::fs::PermissionsExt;
    let atual = std::fs::symlink_metadata(caminho).map(|m| m.permissions().mode() & 0o7777);
    let r = match atual {
        Ok(a) if a == modo => Ok(()),
        Ok(_) => std::fs::set_permissions(caminho, std::fs::Permissions::from_mode(modo)),
        Err(e) => Err(e),
    };
    if let Err(e) = r {
        erro.get_or_insert(e);
    }
}

#[cfg(unix)]
fn restringir_arvore(pasta: &Path, erro: &mut Option<std::io::Error>) {
    // Só o último componente: ancestrais (`/var` é link no macOS) não são do serviço.
    match std::fs::symlink_metadata(pasta) {
        Ok(m) if m.is_dir() => ajustar_modo(pasta, 0o700, erro),
        _ => return,
    }
    let Ok(lista) = std::fs::read_dir(pasta) else {
        return;
    };
    for entrada in lista.flatten() {
        let caminho = entrada.path();
        let Ok(tipo) = entrada.file_type() else {
            continue;
        };
        if tipo.is_dir() {
            let de_terceiros = matches!(
                entrada.file_name().to_str(),
                Some("complementos" | "pedidos")
            );
            if de_terceiros {
                ajustar_modo(&caminho, 0o700, erro);
            } else {
                restringir_arvore(&caminho, erro);
            }
        } else if tipo.is_file() {
            ajustar_modo(&caminho, 0o600, erro);
        }
    }
}

#[cfg(not(unix))]
fn restringir_arvore(_: &Path, _: &mut Option<std::io::Error>) {}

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
    fn pasta_privada_por_so() {
        let e = [("USERPROFILE", "C:/u"), ("LOCALAPPDATA", "C:/u/L")];
        let p = Pastas::resolver(So::Windows, amb(&e)).unwrap();
        assert_eq!(p.vivo, Path::new("C:/u/L/NexoBar/vivo"));
        let p = Pastas::resolver(So::Windows, amb(&[("USERPROFILE", "C:/u")])).unwrap();
        assert_eq!(p.vivo, Path::new("C:/u/AppData/Local/NexoBar/vivo"));
        let p = Pastas::resolver(So::Macos, amb(&[("HOME", "/h")])).unwrap();
        assert_eq!(p.vivo, Path::new("/h/Library/Caches/NexoBar/vivo"));
        let e = [("HOME", "/h"), ("XDG_RUNTIME_DIR", "/run/user/1")];
        let p = Pastas::resolver(So::Linux, amb(&e)).unwrap();
        assert_eq!(p.vivo, Path::new("/run/user/1/nexobar"));
        let p = Pastas::resolver(So::Linux, amb(&[("HOME", "/h")])).unwrap();
        assert_eq!(p.vivo, Path::new("/h/.local/state/nexobar-vivo"));
        let e = [("HOME", "/h"), ("NEXOBAR_VIVO", "/v")];
        let p = Pastas::resolver(So::Linux, amb(&e)).unwrap();
        assert_eq!(p.vivo, Path::new("/v"));
    }

    /// Casos espelhados em `windows/tests/ServiceTests.cs` (`Folders`): a mesma regra nos dois lados.
    #[test]
    fn pasta_privada_com_telemetria_dir_fica_ao_lado() {
        let vivo = |e: &[(&str, &str)]| Pastas::resolver(So::Windows, amb(e)).unwrap().vivo;
        let base = [("USERPROFILE", "C:/u"), ("LOCALAPPDATA", "C:/u/L")];
        let com = |extra: &[(&'static str, &'static str)]| {
            let mut e = base.to_vec();
            e.extend_from_slice(extra);
            e
        };
        // 3 e 4: `<TELEMETRIA_DIR>-vivo`, com ou sem a barra final.
        assert_eq!(
            vivo(&com(&[("TELEMETRIA_DIR", "/t")])),
            Path::new("/t-vivo")
        );
        assert_eq!(
            vivo(&com(&[("TELEMETRIA_DIR", "/t/")])),
            Path::new("/t-vivo")
        );
        assert_eq!(
            vivo(&com(&[("TELEMETRIA_DIR", "/a/b/tel")])),
            Path::new("/a/b/tel-vivo")
        );
        // 5: NEXOBAR_VIVO vence TELEMETRIA_DIR.
        assert_eq!(
            vivo(&com(&[("TELEMETRIA_DIR", "/t"), ("NEXOBAR_VIVO", "/v")])),
            Path::new("/v")
        );
        // 6: NEXOBAR_VIVO sozinho vence o padrão.
        assert_eq!(vivo(&com(&[("NEXOBAR_VIVO", "/v")])), Path::new("/v"));
        // 7: variável vazia vale como ausente.
        assert_eq!(
            vivo(&com(&[("TELEMETRIA_DIR", ""), ("NEXOBAR_VIVO", "")])),
            Path::new("C:/u/L/NexoBar/vivo")
        );
        // Nunca a raiz do disco: pasta sem nome leva a privada dentro dela.
        assert_eq!(vivo(&com(&[("TELEMETRIA_DIR", "/")])), Path::new("/vivo"));
        // A privada de TELEMETRIA_DIR não depende do SO.
        let linux = Pastas::resolver(So::Linux, amb(&[("TELEMETRIA_DIR", "/t"), ("HOME", "/h")]));
        assert_eq!(linux.unwrap().vivo, Path::new("/t-vivo"));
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
        assert_eq!(p.vivo, Path::new("/t-vivo"));
        assert_eq!(p.servico_json(), Path::new("/c/servico.json"));
        assert_eq!(p.ia_lock("claude"), Path::new("/t/ia.claude.lock"));
        let vazia = [("TELEMETRIA_DIR", ""), ("HOME", "/h")];
        let p = Pastas::resolver(So::Linux, amb(&vazia)).unwrap();
        assert_eq!(p.telemetria, Path::new("/h/.local/state/telemetria"));
    }

    #[cfg(unix)]
    #[test]
    fn restringir_corrige_modos_dos_donos_e_respeita_terceiros() {
        use std::os::unix::fs::PermissionsExt;
        let raiz = std::env::temp_dir().join(format!("nexobar-pastas-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&raiz);
        let p = Pastas {
            telemetria: raiz.join("tel"),
            vivo: raiz.join("vivo"),
            config: raiz.join("cfg"),
        };
        for d in [
            p.complementos(),
            p.pedidos(),
            p.logs(),
            p.config.clone(),
            p.vivo.clone(),
        ] {
            std::fs::create_dir_all(d).unwrap();
        }
        let modo = |c: &Path| std::fs::metadata(c).unwrap().permissions().mode() & 0o7777;
        let por = |c: &Path, m: u32| {
            std::fs::set_permissions(c, std::fs::Permissions::from_mode(m)).unwrap();
        };
        let atual = p.atual();
        let log = p.logs().join("servico-2026-12-14.log");
        let comp = p.complementos().join("x.json");
        let cfg = p.servico_json();
        let privado = p.vivo.join("atual.json");
        for f in [&atual, &log, &comp, &cfg, &privado] {
            std::fs::write(f, b"{}").unwrap();
            por(f, 0o644);
        }
        for d in [
            &p.telemetria,
            &p.logs(),
            &p.complementos(),
            &p.pedidos(),
            &p.config,
            &p.vivo,
        ] {
            por(d, 0o755);
        }
        p.restringir().unwrap();
        for d in [
            &p.telemetria,
            &p.logs(),
            &p.complementos(),
            &p.pedidos(),
            &p.config,
            &p.vivo,
        ] {
            assert_eq!(modo(d), 0o700, "{d:?}");
        }
        for f in [&atual, &log, &cfg, &privado] {
            assert_eq!(modo(f), 0o600, "{f:?}");
        }
        assert_eq!(modo(&comp), 0o644, "arquivo de terceiros fica como está");
        // Sem pasta, não cria nem falha.
        let vazio = Pastas {
            telemetria: raiz.join("nada"),
            vivo: raiz.join("nada3"),
            config: raiz.join("nada2"),
        };
        vazio.restringir().unwrap();
        assert!(!raiz.join("nada").exists());
        let _ = std::fs::remove_dir_all(&raiz);
    }

    #[test]
    fn sem_base_nao_inventa_pasta() {
        assert!(Pastas::resolver(So::Linux, amb(&[])).is_none());
        assert!(Pastas::resolver(So::Windows, amb(&[("HOME", "/h")])).is_none());
    }
}
