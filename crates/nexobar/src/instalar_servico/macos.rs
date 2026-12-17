//! O LaunchAgent do usuário `com.nexobar.telemetria` (macOS).
//!
//! Como em `linux.rs`, este módulo só gera o texto do plist e monta os planos de instalação e de
//! remoção como listas de [`Passo`]; o executor de `instalar_servico.rs` roda os `launchctl`.
//! Nada aqui carrega um LaunchAgent: os testes conferem os planos, não o `launchd`.
//!
//! O LaunchAgent roda no domínio gráfico do usuário (`gui/<uid>`), sem administrador. O `launchd`
//! não tem equivalente do `RestartPreventExitStatus` do systemd: `KeepAlive` reinicia o serviço
//! depois de qualquer saída, inclusive a 2 (uso) e a 3 (outra instância já tem a trava), a cada
//! `ThrottleInterval`. O rótulo antigo (`com.nexobar.servico`) só existia no contrato, sem
//! instalador; a migração o remove se achar o plist.

use super::{Passo, comando};
use std::path::{Path, PathBuf};

/// O rótulo do LaunchAgent (decisão D1: o nome contém "telemetria").
pub(super) const ROTULO: &str = "com.nexobar.telemetria";
/// O rótulo que o contrato previa antes da D1.
pub(super) const ROTULO_ANTIGO: &str = "com.nexobar.servico";

/// Nome do plist de um rótulo.
pub(super) fn arquivo_do_plist(rotulo: &str) -> String {
    format!("{rotulo}.plist")
}

/// Texto de um nó XML: `&`, `<` e `>` viram entidades. Controles não têm escape no XML 1.0: o
/// chamador recusa o caminho.
fn xml(valor: &str) -> Result<String, String> {
    if valor.chars().any(char::is_control) {
        return Err("caminho com caractere de controle".into());
    }
    Ok(valor
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;"))
}

fn caminho_texto(p: &Path) -> Result<&str, String> {
    let t = p
        .to_str()
        .ok_or_else(|| "caminho que não é UTF-8".to_string())?;
    if !t.starts_with('/') {
        return Err(format!("caminho não absoluto: {t}"));
    }
    Ok(t)
}

/// Conteúdo do plist. Função pura: o mesmo binário, a mesma home e as mesmas pastas dão sempre o
/// mesmo texto. O `launchd` não expande `~` nem `$HOME`: o PATH leva a home por extenso.
pub(super) fn plist(
    executavel: &Path,
    home: &Path,
    telemetria_dir: Option<&Path>,
    config_dir: Option<&Path>,
) -> Result<String, String> {
    let home_t = caminho_texto(home)?;
    // Homebrew (Apple Silicon e Intel) primeiro, depois os mesmos caminhos do serviço no Linux:
    // as CLIs de IA em `~/.local/bin` e `~/.cargo/bin` continuam achadas pelo serviço.
    let path = format!(
        "{home_t}/.local/bin:{home_t}/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
    );
    let mut ambiente = vec![("PATH", path)];
    for (chave, pasta) in [
        ("TELEMETRIA_DIR", telemetria_dir),
        ("NEXOBAR_CONFIG", config_dir),
    ] {
        if let Some(p) = pasta {
            ambiente.push((chave, caminho_texto(p)?.to_string()));
        }
    }
    let mut t = String::new();
    t.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    t.push_str("<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n");
    t.push_str("<plist version=\"1.0\">\n<dict>\n");
    t.push_str(&format!(
        "\t<key>Label</key>\n\t<string>{ROTULO}</string>\n"
    ));
    t.push_str("\t<key>ProgramArguments</key>\n\t<array>\n");
    t.push_str(&format!(
        "\t\t<string>{}</string>\n\t\t<string>servico</string>\n\t</array>\n",
        xml(caminho_texto(executavel)?)?
    ));
    t.push_str("\t<key>EnvironmentVariables</key>\n\t<dict>\n");
    for (chave, valor) in &ambiente {
        t.push_str(&format!(
            "\t\t<key>{chave}</key>\n\t\t<string>{}</string>\n",
            xml(valor)?
        ));
    }
    t.push_str("\t</dict>\n");
    t.push_str("\t<key>RunAtLoad</key>\n\t<true/>\n");
    t.push_str("\t<key>KeepAlive</key>\n\t<true/>\n");
    t.push_str("\t<key>ThrottleInterval</key>\n\t<integer>10</integer>\n");
    t.push_str(&format!(
        "\t<key>StandardErrorPath</key>\n\t<string>{}/Library/Logs/nexobar-telemetria.log</string>\n",
        xml(home_t)?
    ));
    t.push_str("</dict>\n</plist>\n");
    Ok(t)
}

/// O `NexoBar.app` que o modo `completo` exige. O app continua instalado como hoje (extrair o zip
/// e abrir): este comando só confere que ele existe. `--app` manda; sem ele, valem
/// `~/Applications` e `/Applications`. `existe` diz se um caminho é um bundle do app.
pub(super) fn localizar_app(
    app: Option<&Path>,
    home: Option<&Path>,
    existe: &dyn Fn(&Path) -> bool,
) -> Result<PathBuf, String> {
    if let Some(a) = app {
        return if existe(a) {
            Ok(a.to_path_buf())
        } else {
            Err(format!(
                "{}: não é um NexoBar.app (falta Contents/Info.plist)",
                a.display()
            ))
        };
    }
    let candidatos = home
        .map(|h| h.join("Applications").join("NexoBar.app"))
        .into_iter()
        .chain([PathBuf::from("/Applications/NexoBar.app")]);
    candidatos.into_iter().find(|c| existe(c)).ok_or_else(|| {
        "o modo completo precisa do NexoBar.app em ~/Applications ou /Applications, ou em --app; \
         instale o app (extraia o zip e abra) ou use --modo servico"
            .to_string()
    })
}

/// As pastas `TELEMETRIA_DIR` e `NEXOBAR_CONFIG` de um plist já gravado por este instalador, na
/// ordem `(telemetria, config)`. Sem as opções na chamada, a reinstalação as herda.
pub(super) fn ambiente_do_plist(texto: &str) -> (Option<PathBuf>, Option<PathBuf>) {
    let valor = |chave: &str| {
        let marca = format!("<key>{chave}</key>");
        let mut linhas = texto.lines();
        while let Some(l) = linhas.next() {
            if l.trim() == marca {
                let dentro = linhas
                    .next()?
                    .trim()
                    .strip_prefix("<string>")?
                    .strip_suffix("</string>")?;
                let caminho = dentro
                    .replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&amp;", "&");
                return caminho.starts_with('/').then(|| PathBuf::from(caminho));
            }
        }
        None
    };
    (valor("TELEMETRIA_DIR"), valor("NEXOBAR_CONFIG"))
}

/// O binário do primeiro `ProgramArguments` de um plist já gravado por este instalador: a
/// primeira `<string>` do array. Só caminho absoluto vale.
pub(super) fn binario_do_plist(texto: &str) -> Option<PathBuf> {
    let mut linhas = texto.lines();
    while let Some(l) = linhas.next() {
        if l.trim() == "<key>ProgramArguments</key>" {
            // `<array>` e, na linha seguinte, o executável.
            if linhas.next()?.trim() != "<array>" {
                return None;
            }
            let dentro = linhas
                .next()?
                .trim()
                .strip_prefix("<string>")?
                .strip_suffix("</string>")?;
            let caminho = dentro
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&amp;", "&");
            return caminho.starts_with('/').then(|| PathBuf::from(caminho));
        }
    }
    None
}

/// `gui/<uid>`: o domínio do usuário.
pub(super) fn dominio(uid: &str) -> String {
    format!("gui/{uid}")
}

/// Um LaunchAgent que a desinstalação ou a migração trata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Existente {
    pub(super) rotulo: &'static str,
    pub(super) arquivo: PathBuf,
    /// `launchctl print gui/<uid>/<rótulo>` encontrou o serviço.
    pub(super) carregado: bool,
    /// O plist existe em `~/Library/LaunchAgents`.
    pub(super) no_disco: bool,
}

impl Existente {
    fn presente(&self) -> bool {
        self.carregado || self.no_disco
    }
}

fn passos_de_remocao(uid: &str, u: &Existente) -> Vec<Passo> {
    let mut v = Vec::new();
    if u.carregado {
        v.push(Passo::Launchctl(comando(&[
            "bootout",
            &format!("{}/{}", dominio(uid), u.rotulo),
        ])));
    }
    v.push(Passo::Remover(u.arquivo.clone()));
    v
}

/// Plano da desinstalação: `bootout` de cada rótulo carregado, os plists, e os binários
/// instalados (`super::binarios_a_remover`). Não toca na telemetria nem na configuração.
pub(super) fn plano_de_remocao(
    uid: &str,
    agentes: &[Existente],
    binarios: &[PathBuf],
) -> Vec<Passo> {
    let mut v: Vec<Passo> = agentes
        .iter()
        .flat_map(|a| passos_de_remocao(uid, a))
        .collect();
    v.extend(binarios.iter().cloned().map(Passo::Remover));
    v
}

/// Tudo que o plano de instalação precisa saber, já lido do sistema.
#[derive(Debug)]
pub(super) struct Instalacao<'a> {
    pub(super) uid: &'a str,
    pub(super) executavel: &'a Path,
    pub(super) bin_destino: &'a Path,
    pub(super) bin_em_dia: bool,
    pub(super) destino: &'a Path,
    pub(super) texto: &'a str,
    pub(super) plist_em_dia: bool,
    /// O rótulo novo está carregado no `launchd`.
    pub(super) carregado: bool,
    /// O LaunchAgent do rótulo antigo.
    pub(super) antigo: Existente,
    pub(super) sem_ativar: bool,
}

/// Passos da instalação: (1) copia o binário; (2) grava o plist; (3) `bootout` e remoção do rótulo
/// antigo, se houver; (4) `enable` e `bootstrap` se o serviço não está carregado, ou `bootout` e
/// `bootstrap` se binário ou plist mudaram (o `launchd` lê o plist só ao carregar). O rótulo antigo
/// só sai depois de o novo estar gravado: um disco cheio deixa o antigo intacto, e os dois nunca
/// ficam carregados juntos (o antigo sai antes do `bootstrap` do novo). Em dia e carregado, o
/// plano é vazio: reinstalar não mexe no serviço.
pub(super) fn plano_de_instalacao(i: &Instalacao<'_>) -> Vec<Passo> {
    let alvo = format!("{}/{ROTULO}", dominio(i.uid));
    let mut v = Vec::new();
    if !i.bin_em_dia {
        v.push(Passo::InstalarBinario {
            origem: i.executavel.to_path_buf(),
            destino: i.bin_destino.to_path_buf(),
        });
    }
    if !i.plist_em_dia {
        v.push(Passo::Gravar {
            destino: i.destino.to_path_buf(),
            conteudo: i.texto.to_string(),
        });
    }
    if i.antigo.presente() {
        v.extend(passos_de_remocao(i.uid, &i.antigo));
    }
    if i.sem_ativar {
        return v;
    }
    let mudou = !i.bin_em_dia || !i.plist_em_dia;
    if i.carregado && mudou {
        v.push(Passo::Launchctl(comando(&["bootout", &alvo])));
    }
    if !i.carregado || mudou {
        v.push(Passo::Launchctl(comando(&["enable", &alvo])));
        v.push(Passo::Launchctl(vec![
            "bootstrap".to_string(),
            dominio(i.uid),
            i.destino.to_string_lossy().into_owned(),
        ]));
    }
    v
}

#[cfg(test)]
mod testes {
    use super::*;

    fn lc(args: &[&str]) -> Passo {
        Passo::Launchctl(comando(args))
    }

    fn antigo(carregado: bool, no_disco: bool, arquivo: &Path) -> Existente {
        Existente {
            rotulo: ROTULO_ANTIGO,
            arquivo: arquivo.to_path_buf(),
            carregado,
            no_disco,
        }
    }

    #[test]
    fn plist_basico() {
        let p = plist(
            Path::new("/h/.local/bin/nexobar-telemetria"),
            Path::new("/h"),
            None,
            None,
        )
        .unwrap();
        assert_eq!(
            p,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n<dict>\n\
\t<key>Label</key>\n\t<string>com.nexobar.telemetria</string>\n\
\t<key>ProgramArguments</key>\n\t<array>\n\t\t<string>/h/.local/bin/nexobar-telemetria</string>\n\t\t<string>servico</string>\n\t</array>\n\
\t<key>EnvironmentVariables</key>\n\t<dict>\n\t\t<key>PATH</key>\n\t\t<string>/h/.local/bin:/h/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin</string>\n\t</dict>\n\
\t<key>RunAtLoad</key>\n\t<true/>\n\
\t<key>KeepAlive</key>\n\t<true/>\n\
\t<key>ThrottleInterval</key>\n\t<integer>10</integer>\n\
\t<key>StandardErrorPath</key>\n\t<string>/h/Library/Logs/nexobar-telemetria.log</string>\n\
</dict>\n</plist>\n"
        );
    }

    #[test]
    fn plist_escapa_xml_e_leva_as_pastas_de_teste() {
        let p = plist(
            Path::new("/x/a&b/<x>/nexobar-telemetria"),
            Path::new("/x/a&b"),
            Some(Path::new("/t/a&b/tel")),
            Some(Path::new("/t/cfg")),
        )
        .unwrap();
        assert!(p.contains("<string>/x/a&amp;b/&lt;x&gt;/nexobar-telemetria</string>"));
        assert!(p.contains("<key>TELEMETRIA_DIR</key>\n\t\t<string>/t/a&amp;b/tel</string>"));
        assert!(p.contains("<key>NEXOBAR_CONFIG</key>\n\t\t<string>/t/cfg</string>"));
        assert!(p.contains("/x/a&amp;b/.local/bin:"));
        assert!(!p.contains("a&b"), "o & cru não pode sobrar no XML");
    }

    #[test]
    fn plist_recusa_caminho_ruim() {
        let home = Path::new("/h");
        for ruim in ["relativo/nexobar", "/a\nb", "/a\u{0}b"] {
            assert!(plist(Path::new(ruim), home, None, None).is_err(), "{ruim}");
        }
        assert!(plist(Path::new("/b/x"), Path::new("home"), None, None).is_err());
        assert!(plist(Path::new("/b/x"), home, Some(Path::new("rel")), None).is_err());
    }

    fn base<'a>(
        texto: &'a str,
        bin: &'a Path,
        destino: &'a Path,
        ant: Existente,
    ) -> Instalacao<'a> {
        Instalacao {
            uid: "501",
            executavel: Path::new("/src/target/debug/nexobar"),
            bin_destino: bin,
            bin_em_dia: false,
            destino,
            texto,
            plist_em_dia: false,
            carregado: false,
            antigo: ant,
            sem_ativar: false,
        }
    }

    #[test]
    fn instalacao_nova_copia_grava_habilita_e_carrega() {
        let (bin, dest) = (
            Path::new("/b/nexobar-telemetria"),
            Path::new("/h/Library/LaunchAgents/com.nexobar.telemetria.plist"),
        );
        let i = base(
            "p\n",
            bin,
            dest,
            antigo(false, false, Path::new("/nao/existe/x.plist")),
        );
        assert_eq!(
            plano_de_instalacao(&i),
            vec![
                Passo::InstalarBinario {
                    origem: PathBuf::from("/src/target/debug/nexobar"),
                    destino: bin.to_path_buf()
                },
                Passo::Gravar {
                    destino: dest.to_path_buf(),
                    conteudo: "p\n".into()
                },
                lc(&["enable", "gui/501/com.nexobar.telemetria"]),
                lc(&[
                    "bootstrap",
                    "gui/501",
                    "/h/Library/LaunchAgents/com.nexobar.telemetria.plist"
                ]),
            ]
        );
    }

    #[test]
    fn reinstalacao_em_dia_e_carregada_nao_faz_nada() {
        let (bin, dest) = (Path::new("/b/x"), Path::new("/h/x.plist"));
        let mut i = base(
            "p\n",
            bin,
            dest,
            antigo(false, false, Path::new("/nao/existe/x.plist")),
        );
        i.bin_em_dia = true;
        i.plist_em_dia = true;
        i.carregado = true;
        assert_eq!(plano_de_instalacao(&i), vec![]);
        // Em dia mas descarregada (reiniciou o Mac com o agente desabilitado): só carrega.
        i.carregado = false;
        assert_eq!(
            plano_de_instalacao(&i),
            vec![
                lc(&["enable", "gui/501/com.nexobar.telemetria"]),
                lc(&["bootstrap", "gui/501", "/h/x.plist"]),
            ]
        );
    }

    #[test]
    fn mudanca_recarrega_com_bootout_antes_do_bootstrap() {
        let (bin, dest) = (Path::new("/b/x"), Path::new("/h/x.plist"));
        let mut i = base(
            "p\n",
            bin,
            dest,
            antigo(false, false, Path::new("/nao/existe/x.plist")),
        );
        i.carregado = true;
        i.plist_em_dia = true; // só o binário mudou
        let p = plano_de_instalacao(&i);
        let pos = |alvo: &Passo| p.iter().position(|x| x == alvo).unwrap();
        let sair = pos(&lc(&["bootout", "gui/501/com.nexobar.telemetria"]));
        let entrar = pos(&lc(&["bootstrap", "gui/501", "/h/x.plist"]));
        assert!(matches!(p[0], Passo::InstalarBinario { .. }));
        assert!(sair < entrar);
    }

    #[test]
    fn migracao_grava_o_novo_antes_de_remover_o_antigo_e_o_remove_antes_do_bootstrap() {
        let (bin, dest) = (Path::new("/b/x"), Path::new("/h/x.plist"));
        let velho = Path::new("/h/Library/LaunchAgents/com.nexobar.servico.plist");
        let i = base("p\n", bin, dest, antigo(true, true, velho));
        let p = plano_de_instalacao(&i);
        let pos = |alvo: &dyn Fn(&Passo) -> bool| p.iter().position(alvo).unwrap();
        let copiar = pos(&|x| matches!(x, Passo::InstalarBinario { .. }));
        let gravar = pos(&|x| matches!(x, Passo::Gravar { .. }));
        let sair = pos(&|x| *x == lc(&["bootout", "gui/501/com.nexobar.servico"]));
        let remover = pos(&|x| *x == Passo::Remover(velho.to_path_buf()));
        let entrar = pos(&|x| matches!(x, Passo::Launchctl(c) if c[0] == "bootstrap"));
        assert!(
            copiar < gravar && gravar < sair && sair + 1 == remover && remover < entrar,
            "{p:?}"
        );
        assert!(matches!(p.last().unwrap(), Passo::Launchctl(c) if c[0] == "bootstrap"));
        // Com `--sem-ativar` o antigo também sai, depois de gravar o novo.
        let mut i = base("p\n", bin, dest, antigo(true, true, velho));
        i.sem_ativar = true;
        let p = plano_de_instalacao(&i);
        assert!(matches!(p[0], Passo::InstalarBinario { .. }));
        assert!(matches!(p[1], Passo::Gravar { .. }));
        assert_eq!(p[2], lc(&["bootout", "gui/501/com.nexobar.servico"]));
        assert_eq!(p.len(), 4);
    }

    #[test]
    fn sem_ativar_so_grava() {
        let (bin, dest) = (Path::new("/b/x"), Path::new("/h/x.plist"));
        let mut i = base(
            "p\n",
            bin,
            dest,
            antigo(false, false, Path::new("/nao/existe/x.plist")),
        );
        i.sem_ativar = true;
        assert!(
            plano_de_instalacao(&i)
                .iter()
                .all(|x| !matches!(x, Passo::Launchctl(_)))
        );
    }

    #[test]
    fn remocao_trata_os_dois_rotulos_e_o_binario() {
        let bin = Path::new("/b/nexobar-telemetria");
        let novo = Existente {
            rotulo: ROTULO,
            arquivo: PathBuf::from("/h/n.plist"),
            carregado: true,
            no_disco: true,
        };
        let velho = Existente {
            rotulo: ROTULO_ANTIGO,
            arquivo: PathBuf::from("/h/v.plist"),
            carregado: false,
            no_disco: true,
        };
        assert_eq!(
            plano_de_remocao("501", &[novo, velho], &[bin.to_path_buf()]),
            vec![
                lc(&["bootout", "gui/501/com.nexobar.telemetria"]),
                Passo::Remover(PathBuf::from("/h/n.plist")),
                Passo::Remover(PathBuf::from("/h/v.plist")),
                Passo::Remover(bin.to_path_buf()),
            ]
        );
    }

    #[test]
    fn modo_completo_acha_o_app_na_ordem_certa() {
        // Os caminhos são comparados com `/`: no Windows o `join` usa `\`, e o teste roda lá também.
        let n = |p: &Path| p.to_string_lossy().replace('\\', "/");
        let home = Path::new("/h");
        let so = |ok: &'static [&'static str]| move |p: &Path| ok.contains(&n(p).as_str());
        let acha = |app: Option<&str>, existe: &dyn Fn(&Path) -> bool| {
            localizar_app(app.map(Path::new), Some(home), existe).map(|p| n(&p))
        };
        // --app manda, mesmo que exista outro.
        let existe = so(&["/x/NexoBar.app", "/Applications/NexoBar.app"]);
        assert_eq!(
            acha(Some("/x/NexoBar.app"), &existe),
            Ok("/x/NexoBar.app".to_string())
        );
        assert!(acha(Some("/y/NexoBar.app"), &existe).is_err());
        // Sem --app: ~/Applications antes de /Applications.
        let ambos = so(&["/h/Applications/NexoBar.app", "/Applications/NexoBar.app"]);
        assert_eq!(
            acha(None, &ambos),
            Ok("/h/Applications/NexoBar.app".to_string())
        );
        let so_sistema = so(&["/Applications/NexoBar.app"]);
        assert_eq!(
            acha(None, &so_sistema),
            Ok("/Applications/NexoBar.app".to_string())
        );
        // Sem app em lugar nenhum: erro de uso que aponta a saída.
        let nada = so(&[]);
        assert!(acha(None, &nada).unwrap_err().contains("--modo servico"));
        assert!(localizar_app(None, None, &nada).is_err());
    }

    #[test]
    fn ambiente_do_plist_volta_as_pastas_gravadas() {
        let home = Path::new("/h");
        let p = plist(
            Path::new("/b/x"),
            home,
            Some(Path::new("/t/a&b/<tel>")),
            Some(Path::new("/t/cfg")),
        )
        .unwrap();
        assert_eq!(
            ambiente_do_plist(&p),
            (
                Some(PathBuf::from("/t/a&b/<tel>")),
                Some(PathBuf::from("/t/cfg"))
            )
        );
        let sem = plist(Path::new("/b/x"), home, None, None).unwrap();
        assert_eq!(ambiente_do_plist(&sem), (None, None));
        // Caminho relativo ou plist de outro programa não é herdado.
        let estranho = "<key>TELEMETRIA_DIR</key>\n<string>rel</string>\n";
        assert_eq!(ambiente_do_plist(estranho), (None, None));
        assert_eq!(ambiente_do_plist("<key>TELEMETRIA_DIR</key>"), (None, None));
    }

    #[test]
    fn binario_do_plist_volta_o_programa_gravado() {
        let p = plist(
            Path::new("/opt/a&b/nexobar-telemetria"),
            Path::new("/h"),
            None,
            None,
        )
        .unwrap();
        assert_eq!(
            binario_do_plist(&p),
            Some(PathBuf::from("/opt/a&b/nexobar-telemetria"))
        );
        // Sem ProgramArguments, array vazio ou caminho relativo: nada.
        assert_eq!(binario_do_plist("<dict></dict>"), None);
        assert_eq!(
            binario_do_plist("<key>ProgramArguments</key>\n<array>\n</array>"),
            None
        );
        assert_eq!(
            binario_do_plist("<key>ProgramArguments</key>\n<array>\n<string>rel/x</string>"),
            None
        );
    }
}
