//! Testes do binário `nexobar instalar-servico` e `desinstalar-servico`: processo real, `HOME` e
//! pastas de teste em `temp_dir`. O `systemctl`, o `launchctl` e o `id` do `PATH` são de mentira
//! (`shims`): o gerenciador real é um só por usuário, e a `HOME` de teste não o isola. Os de
//! mentira registram cada chamada, respondem "não conheço" e recusam (exit 99) o que um teste
//! não espera, como `bootstrap` ou `enable`. Nada aqui carrega, ativa nem para serviço real.

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_nexobar");

/// A pasta dos programas de mentira, criada uma vez por processo antes de qualquer `spawn` (um
/// `fork` concorrente com a gravação de um script daria `ETXTBSY`). Os scripts leem do ambiente
/// da chamada `SHIM_DADOS` (respostas e registro) e `SHIM_UID`.
fn shims() -> &'static Path {
    static PASTA: OnceLock<PathBuf> = OnceLock::new();
    PASTA.get_or_init(|| {
        let pasta = Path::new(env!("CARGO_TARGET_TMPDIR")).join("shims-instalar-servico");
        fs::create_dir_all(&pasta).unwrap();
        let systemctl = r#"#!/bin/sh
echo "systemctl $*" >> "$SHIM_DADOS/chamadas.log"
[ "$1" = "--user" ] && shift
case "$1" in
  show)
    for ultimo; do :; done
    if [ -f "$SHIM_DADOS/show-$ultimo" ]; then cat "$SHIM_DADOS/show-$ultimo"
    else printf 'Environment=\nLoadState=not-found\nFragmentPath=\nDropInPaths=\nUnitFileState=\n'; fi ;;
  stop|disable|daemon-reload) ;;
  *) echo "systemctl de mentira: $* não era esperado" >&2; exit 99 ;;
esac
"#;
        let launchctl = r#"#!/bin/sh
echo "launchctl $*" >> "$SHIM_DADOS/chamadas.log"
case "$1" in
  print) exit 1 ;;
  *) echo "launchctl de mentira: $* não era esperado" >&2; exit 99 ;;
esac
"#;
        let id = "#!/bin/sh
echo \"${SHIM_UID:-501}\"\n";
        for (nome, texto) in [("systemctl", systemctl), ("launchctl", launchctl), ("id", id)] {
            let tmp = pasta.join(format!("{nome}.novo"));
            fs::write(&tmp, texto).unwrap();
            fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755)).unwrap();
            fs::rename(&tmp, pasta.join(nome)).unwrap();
        }
        pasta
    })
}

struct Casa {
    /// A `HOME` de teste.
    raiz: PathBuf,
    /// Respostas (`show-<unidade>`) e registro (`chamadas.log`) dos programas de mentira.
    dados: PathBuf,
}

impl Casa {
    fn nova() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let base =
            std::env::temp_dir().join(format!("nexobar-instalar-teste-{}-{n}", std::process::id()));
        let (raiz, dados) = (base.join("home"), base.join("dados"));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&raiz).unwrap();
        fs::create_dir_all(&dados).unwrap();
        Self { raiz, dados }
    }

    fn bin_dir(&self) -> PathBuf {
        self.raiz.join("bin")
    }

    /// Roda o binário com a home de teste, sem `XDG_CONFIG_HOME` e com o `uid` 501.
    fn rodar(&self, args: &[&str]) -> Output {
        self.rodar_como("501", args)
    }

    fn rodar_como(&self, uid: &str, args: &[&str]) -> Output {
        let path = format!(
            "{}:{}",
            shims().display(),
            std::env::var("PATH").unwrap_or_default()
        );
        Command::new(BIN)
            .args(args)
            .env("HOME", &self.raiz)
            .env_remove("XDG_CONFIG_HOME")
            .env("PATH", path)
            .env("SHIM_DADOS", &self.dados)
            .env("SHIM_UID", uid)
            .output()
            .unwrap()
    }

    /// O que o `systemctl --user show <unidade>` de mentira responde.
    #[cfg(target_os = "linux")]
    fn gerenciador_conhece(&self, unidade: &str, resposta: &str) {
        fs::write(self.dados.join(format!("show-{unidade}")), resposta).unwrap();
    }

    /// As chamadas que os programas de mentira receberam, uma por linha.
    fn chamadas(&self) -> Vec<String> {
        fs::read_to_string(self.dados.join("chamadas.log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// Onde o sistema deste teste guarda a unidade (Linux) ou o plist (macOS).
    fn arquivo_do_servico(&self, nome_linux: &str, rotulo_mac: &str) -> PathBuf {
        if cfg!(target_os = "macos") {
            self.raiz
                .join("Library/LaunchAgents")
                .join(format!("{rotulo_mac}.plist"))
        } else {
            self.raiz.join(".config/systemd/user").join(nome_linux)
        }
    }
}

impl Drop for Casa {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.raiz.parent().unwrap());
    }
}

fn texto(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn erro(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn escrever(p: &Path, conteudo: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, conteudo).unwrap();
}

#[test]
fn imprimir_gera_a_unidade_e_o_plist_com_o_nome_novo_em_qualquer_sistema() {
    let c = Casa::nova();
    let bin = c.bin_dir();
    let bin_s = bin.to_str().unwrap();
    let u = c.rodar(&[
        "instalar-servico",
        "--imprimir",
        "--para",
        "linux",
        "--bin-dir",
        bin_s,
    ]);
    assert!(u.status.success(), "{}", erro(&u));
    let unidade = texto(&u);
    assert!(unidade.contains(&format!(
        "ExecStart=\"{bin_s}/nexobar-telemetria\" servico\n"
    )));
    assert!(unidade.contains("Description=NexoBar Telemetria"));
    assert!(!unidade.contains("nexobar.service"));

    let p = c.rodar(&[
        "instalar-servico",
        "--imprimir",
        "--para",
        "macos",
        "--bin-dir",
        bin_s,
        "--telemetria-dir",
        "/tmp/t&c",
    ]);
    assert!(p.status.success(), "{}", erro(&p));
    let plist = texto(&p);
    assert!(plist.contains("<string>com.nexobar.telemetria</string>"));
    assert!(plist.contains(&format!("<string>{bin_s}/nexobar-telemetria</string>")));
    assert!(plist.contains("<string>/tmp/t&amp;c</string>"));
    // Imprimir não grava nada.
    assert!(!bin.exists());
    assert!(!c.raiz.join(".config").exists() && !c.raiz.join("Library").exists());
}

#[test]
fn desinstalar_imprimir_trata_os_dois_nomes() {
    let c = Casa::nova();
    let bin = c.bin_dir();
    let linux = c.rodar(&[
        "desinstalar-servico",
        "--imprimir",
        "--para",
        "linux",
        "--bin-dir",
        bin.to_str().unwrap(),
    ]);
    assert!(linux.status.success(), "{}", erro(&linux));
    let t = texto(&linux);
    for esperado in [
        "systemctl --user stop nexobar-telemetria.service",
        "systemctl --user disable nexobar.service",
        "nexobar-telemetria.service",
        "nexobar.service",
        "systemctl --user daemon-reload",
    ] {
        assert!(t.contains(esperado), "falta {esperado:?} em:\n{t}");
    }
    assert!(t.contains(&format!("rm -f {}/nexobar-telemetria", bin.display())));
    let mac = c.rodar(&["desinstalar-servico", "--imprimir", "--para", "macos"]);
    assert!(mac.status.success(), "{}", erro(&mac));
    let t = texto(&mac);
    assert!(t.contains("launchctl bootout gui/$(id -u)/com.nexobar.telemetria"));
    assert!(t.contains("launchctl bootout gui/$(id -u)/com.nexobar.servico"));
    assert!(t.contains("com.nexobar.servico.plist"));
}

#[test]
fn verificar_confere_servico_binario_e_nome_antigo_sem_tocar_no_gerenciador() {
    let c = Casa::nova();
    let bin = c.bin_dir();
    let bin_s = bin.to_str().unwrap();
    let verificar = || c.rodar(&["instalar-servico", "--verificar", "--bin-dir", bin_s]);
    // Nada instalado.
    let v = verificar();
    assert_eq!(v.status.code(), Some(1), "{}", erro(&v));
    assert!(erro(&v).contains("ausente ou diferente"));

    // Instalado como a instalação deixaria: o texto de --imprimir e a cópia do executável.
    let impresso = c.rodar(&["instalar-servico", "--imprimir", "--bin-dir", bin_s]);
    assert!(impresso.status.success());
    let servico = c.arquivo_do_servico("nexobar-telemetria.service", "com.nexobar.telemetria");
    escrever(&servico, &texto(&impresso));
    fs::create_dir_all(&bin).unwrap();
    fs::copy(BIN, bin.join("nexobar-telemetria")).unwrap();
    let v = verificar();
    assert_eq!(v.status.code(), Some(0), "{}", erro(&v));
    assert!(texto(&v).contains("em dia"));

    // O nome antigo ainda instalado é migração pendente.
    let antigo = c.arquivo_do_servico("nexobar.service", "com.nexobar.servico");
    escrever(&antigo, "velho\n");
    let v = verificar();
    assert_eq!(v.status.code(), Some(1));
    assert!(erro(&v).contains("nome antigo"), "{}", erro(&v));
    fs::remove_file(&antigo).unwrap();
    assert_eq!(verificar().status.code(), Some(0));

    // Binário diferente do executável em uso.
    fs::write(bin.join("nexobar-telemetria"), b"outro binario").unwrap();
    let v = verificar();
    assert_eq!(v.status.code(), Some(1));
    assert!(erro(&v).contains("binário"), "{}", erro(&v));
}

#[test]
fn verificar_enxerga_as_pastas_de_ambiente() {
    let c = Casa::nova();
    let bin = c.bin_dir();
    let bin_s = bin.to_str().unwrap();
    let tel = c.raiz.join("tel");
    let args = [
        "--bin-dir",
        bin_s,
        "--telemetria-dir",
        tel.to_str().unwrap(),
    ];
    let mut imprimir = vec!["instalar-servico", "--imprimir"];
    imprimir.extend(args);
    let impresso = c.rodar(&imprimir);
    assert!(impresso.status.success());
    escrever(
        &c.arquivo_do_servico("nexobar-telemetria.service", "com.nexobar.telemetria"),
        &texto(&impresso),
    );
    fs::create_dir_all(&bin).unwrap();
    fs::copy(BIN, bin.join("nexobar-telemetria")).unwrap();
    let mut verificar = vec!["instalar-servico", "--verificar"];
    verificar.extend(args);
    assert_eq!(c.rodar(&verificar).status.code(), Some(0));
    // Sem a opção, a reinstalação herda a pasta do serviço instalado: não volta para a real.
    let sem = c.rodar(&["instalar-servico", "--verificar", "--bin-dir", bin_s]);
    assert_eq!(sem.status.code(), Some(0), "{}", erro(&sem));
    // Com outra pasta explícita, a unidade gerada seria outra.
    let outra = c.rodar(&[
        "instalar-servico",
        "--verificar",
        "--bin-dir",
        bin_s,
        "--telemetria-dir",
        "/tmp/outra-pasta",
    ]);
    assert_eq!(outra.status.code(), Some(1));
}

#[test]
fn modo_completo_respeita_a_plataforma() {
    let c = Casa::nova();
    let bin = c.bin_dir();
    let bin_s = bin.to_str().unwrap();
    let o = c.rodar(&[
        "instalar-servico",
        "--modo",
        "completo",
        "--app",
        "/nao/existe/NexoBar.app",
        "--bin-dir",
        bin_s,
        "--verificar",
    ]);
    // No Linux não há app; no macOS o app informado não existe. Os dois são erro de uso (2) e
    // nada é gravado.
    assert_eq!(o.status.code(), Some(2), "{}", erro(&o));
    assert!(!bin.exists());
    if cfg!(target_os = "linux") {
        assert!(erro(&o).contains("não há app"), "{}", erro(&o));
    } else {
        assert!(erro(&o).contains("não é um NexoBar.app"), "{}", erro(&o));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn modo_completo_no_macos_aceita_o_app_informado() {
    let c = Casa::nova();
    let bin = c.bin_dir();
    let bin_s = bin.to_str().unwrap();
    let app = c.raiz.join("NexoBar.app");
    escrever(&app.join("Contents/Info.plist"), "<plist/>");
    let args = [
        "--modo",
        "completo",
        "--app",
        app.to_str().unwrap(),
        "--bin-dir",
        bin_s,
    ];
    let mut imprimir = vec!["instalar-servico", "--imprimir"];
    imprimir.extend(args);
    let impresso = c.rodar(&imprimir);
    assert!(impresso.status.success(), "{}", erro(&impresso));
    escrever(
        &c.arquivo_do_servico("nexobar-telemetria.service", "com.nexobar.telemetria"),
        &texto(&impresso),
    );
    fs::create_dir_all(&bin).unwrap();
    fs::copy(BIN, bin.join("nexobar-telemetria")).unwrap();
    let mut verificar = vec!["instalar-servico", "--verificar"];
    verificar.extend(args);
    let v = c.rodar(&verificar);
    assert_eq!(v.status.code(), Some(0), "{}", erro(&v));
    assert!(texto(&v).contains("em dia"));
    assert!(texto(&v).contains("app encontrado"), "{}", texto(&v));
}

#[test]
fn erros_de_uso_saem_com_2() {
    let c = Casa::nova();
    for args in [
        &["instalar-servico", "--nada"][..],
        &["instalar-servico", "--imprimir", "--verificar"],
        &["instalar-servico", "--bin-dir", "relativa"],
        &["instalar-servico", "--modo", "outro"],
        &["instalar-servico", "--para", "linux"],
        &["desinstalar-servico", "--verificar"],
        &["desinstalar-servico", "--para", "macos"],
    ] {
        let o = c.rodar(args);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", erro(&o));
        assert!(erro(&o).contains("uso:"), "{args:?}: {}", erro(&o));
    }
}

// --- herança das pastas (Linux: o gerenciador; macOS: o plist) ----------------------------

#[cfg(target_os = "linux")]
/// O que o `systemctl --user show` imprime para a unidade nova quando o gerenciador a conhece:
/// o `Environment` efetivo, com a unidade vinculada de outra pasta e o drop-in já somados.
fn resposta_do_gerenciador(fragmento: &Path, ambiente: &str) -> String {
    format!(
        "Environment={ambiente}\nLoadState=loaded\nFragmentPath={}\nDropInPaths=/run/user/1000/systemd/user/nexobar-telemetria.service.d/o.conf\nUnitFileState=linked\n",
        fragmento.display()
    )
}

#[cfg(target_os = "linux")]
#[test]
fn imprimir_herda_as_pastas_do_gerenciador_como_a_instalacao_e_avisa_no_stderr() {
    let c = Casa::nova();
    let bin_s = c.bin_dir().to_str().unwrap().to_string();
    // Unidade vinculada de outra pasta de XDG, com drop-in: o arquivo da `HOME` de teste não a
    // mostra. O systemd imprime `%%` já resolvido e escapa o `$`.
    c.gerenciador_conhece(
        "nexobar-telemetria.service",
        &resposta_do_gerenciador(
            &c.raiz.join("outro-xdg/nexobar-telemetria.service"),
            "PATH=/usr/bin \"TELEMETRIA_DIR=/t/a b%c\\$d\" NEXOBAR_CONFIG=/t/cfg",
        ),
    );
    let imprimir = |extra: &[&str]| {
        let mut a = vec!["instalar-servico", "--imprimir", "--bin-dir", &bin_s];
        a.extend(extra);
        c.rodar(&a)
    };
    let o = imprimir(&[]);
    assert!(o.status.success(), "{}", erro(&o));
    let t = texto(&o);
    assert!(
        t.contains("Environment=\"TELEMETRIA_DIR=/t/a b%%c$d\"\n"),
        "{t}"
    );
    assert!(t.contains("Environment=\"NEXOBAR_CONFIG=/t/cfg\"\n"), "{t}");
    // O aviso vai ao stderr: o stdout é só o texto da unidade.
    assert!(!t.contains("herdado"), "{t}");
    assert!(erro(&o).contains("TELEMETRIA_DIR herdado"), "{}", erro(&o));
    // A opção da chamada vence a herança, pasta por pasta.
    let t = texto(&imprimir(&["--telemetria-dir", "/t/opcao"]));
    assert!(t.contains("TELEMETRIA_DIR=/t/opcao\"") && t.contains("NEXOBAR_CONFIG=/t/cfg"));
    // O texto de outra plataforma não herda nada do que está instalado aqui.
    let mac = texto(&imprimir(&["--para", "macos"]));
    assert!(!mac.contains("/t/cfg") && !mac.contains("/t/a b"), "{mac}");

    // A verificação aplica a mesma regra: o texto impresso é o que ela espera instalado.
    escrever(
        &c.arquivo_do_servico("nexobar-telemetria.service", "com.nexobar.telemetria"),
        &texto(&imprimir(&[])),
    );
    fs::create_dir_all(c.bin_dir()).unwrap();
    fs::copy(BIN, c.bin_dir().join("nexobar-telemetria")).unwrap();
    let v = c.rodar(&["instalar-servico", "--verificar", "--bin-dir", &bin_s]);
    assert_eq!(v.status.code(), Some(0), "{}", erro(&v));
    // O gerenciador manda: com outro ambiente efetivo (um drop-in novo), a unidade em disco diverge.
    c.gerenciador_conhece(
        "nexobar-telemetria.service",
        &resposta_do_gerenciador(&c.raiz.join("x.service"), "\"TELEMETRIA_DIR=/t/dropin\""),
    );
    let v = c.rodar(&["instalar-servico", "--verificar", "--bin-dir", &bin_s]);
    assert_eq!(v.status.code(), Some(1), "{}", erro(&v));
    // Só leitura: o gerenciador foi consultado por `show` e por mais nada.
    assert!(
        c.chamadas().iter().all(|l| l.contains(" show ")),
        "{:?}",
        c.chamadas()
    );
}

#[cfg(target_os = "linux")]
#[test]
fn heranca_cai_no_arquivo_sem_gerenciador_e_o_ambiente_zerado_do_gerenciador_manda() {
    let c = Casa::nova();
    let bin_s = c.bin_dir().to_str().unwrap().to_string();
    let servico = c.arquivo_do_servico("nexobar-telemetria.service", "com.nexobar.telemetria");
    let imprimir = || c.rodar(&["instalar-servico", "--imprimir", "--bin-dir", &bin_s]);
    // O gerenciador não conhece a unidade: vale o arquivo da pasta de `XDG_CONFIG_HOME`.
    escrever(
        &servico,
        "[Service]\nEnvironment=\"TELEMETRIA_DIR=/t/arquivo\"\n",
    );
    let t = texto(&imprimir());
    assert!(t.contains("TELEMETRIA_DIR=/t/arquivo\""), "{t}");
    // O gerenciador conhece a unidade e um drop-in zerou o `Environment`: nada é herdado, mesmo
    // com o texto antigo no arquivo.
    c.gerenciador_conhece(
        "nexobar-telemetria.service",
        &resposta_do_gerenciador(&servico, ""),
    );
    let o = imprimir();
    assert!(!texto(&o).contains("TELEMETRIA_DIR"), "{}", texto(&o));
    assert!(!erro(&o).contains("herdado"), "{}", erro(&o));
    // O nome antigo vale quando o novo não tem a pasta (migração).
    c.gerenciador_conhece(
        "nexobar.service",
        &resposta_do_gerenciador(&c.raiz.join("velho.service"), "\"NEXOBAR_CONFIG=/c/velho\""),
    );
    let t = texto(&imprimir());
    assert!(
        t.contains("NEXOBAR_CONFIG=/c/velho\"") && !t.contains("TELEMETRIA_DIR"),
        "{t}"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn imprimir_herda_as_pastas_do_plist_instalado_e_so_para_o_proprio_sistema() {
    let c = Casa::nova();
    let bin_s = c.bin_dir().to_str().unwrap().to_string();
    let com_pastas = c.rodar(&[
        "instalar-servico",
        "--imprimir",
        "--bin-dir",
        &bin_s,
        "--telemetria-dir",
        "/t/a&b",
        "--config-dir",
        "/t/cfg",
    ]);
    assert!(com_pastas.status.success(), "{}", erro(&com_pastas));
    escrever(
        &c.arquivo_do_servico("", "com.nexobar.telemetria"),
        &texto(&com_pastas),
    );
    let o = c.rodar(&["instalar-servico", "--imprimir", "--bin-dir", &bin_s]);
    assert!(o.status.success(), "{}", erro(&o));
    assert_eq!(texto(&o), texto(&com_pastas));
    assert!(erro(&o).contains("TELEMETRIA_DIR herdado"), "{}", erro(&o));
    assert!(!texto(&o).contains("herdado"));
    // --verificar aplica a mesma regra.
    fs::create_dir_all(c.bin_dir()).unwrap();
    fs::copy(BIN, c.bin_dir().join("nexobar-telemetria")).unwrap();
    let v = c.rodar(&["instalar-servico", "--verificar", "--bin-dir", &bin_s]);
    assert_eq!(v.status.code(), Some(0), "{}", erro(&v));
    // O texto de outra plataforma não herda do que está instalado aqui.
    let linux = c.rodar(&[
        "instalar-servico",
        "--imprimir",
        "--para",
        "linux",
        "--bin-dir",
        &bin_s,
    ]);
    assert!(!texto(&linux).contains("/t/cfg"), "{}", texto(&linux));
    assert!(!erro(&linux).contains("herdado"), "{}", erro(&linux));
}

// --- desinstalar: o binário vem do serviço instalado ---------------------------------------

/// Grava o serviço instalado como o instalador o deixaria, com o binário em `bin` (a saída de
/// `--imprimir` do próprio sistema), e cria o binário.
fn instalar_de_mentira(c: &Casa, bin: &Path) {
    let o = c.rodar(&[
        "instalar-servico",
        "--imprimir",
        "--bin-dir",
        bin.to_str().unwrap(),
    ]);
    assert!(o.status.success(), "{}", erro(&o));
    escrever(
        &c.arquivo_do_servico("nexobar-telemetria.service", "com.nexobar.telemetria"),
        &texto(&o),
    );
    escrever(&bin.join("nexobar-telemetria"), "binario\n");
}

#[test]
fn desinstalar_acha_o_binario_pelo_servico_instalado_e_so_remove_o_nome_do_instalador() {
    let c = Casa::nova();
    let outro = c.raiz.join("opt/nexobar");
    instalar_de_mentira(&c, &outro);
    // O nome antigo aponta para o CLI `nexobar` (ou um build): fica onde está.
    let antigo = c.arquivo_do_servico("nexobar.service", "com.nexobar.servico");
    escrever(&antigo, "velho\n");
    escrever(&outro.join("nexobar"), "cli\n");
    // O binário da pasta padrão também sai (instalação anterior).
    let padrao = c.raiz.join(".local/bin/nexobar-telemetria");
    escrever(&padrao, "binario\n");

    // `--imprimir` lê só o arquivo e mostra o que removeria.
    let p = c.rodar(&["desinstalar-servico", "--imprimir"]);
    assert!(p.status.success(), "{}", erro(&p));
    let t = texto(&p);
    assert!(
        t.contains(&format!("rm -f {}/nexobar-telemetria", outro.display())),
        "{t}"
    );
    assert!(t.contains(&format!("rm -f {}", padrao.display())), "{t}");
    assert!(outro.join("nexobar-telemetria").exists());

    let d = c.rodar(&["desinstalar-servico"]);
    assert!(d.status.success(), "{}", erro(&d));
    assert!(
        !outro.join("nexobar-telemetria").exists(),
        "binário do serviço ficou"
    );
    assert!(!padrao.exists());
    assert!(!antigo.exists());
    assert!(
        !c.arquivo_do_servico("nexobar-telemetria.service", "com.nexobar.telemetria")
            .exists()
    );
    assert!(outro.join("nexobar").exists(), "o CLI não é do instalador");
    // Rodar de novo, sem nada instalado, é sucesso.
    assert!(c.rodar(&["desinstalar-servico"]).status.success());
}

#[test]
fn desinstalar_com_bin_dir_explicito_remove_so_o_binario_dessa_pasta() {
    let c = Casa::nova();
    let outro = c.raiz.join("opt/nexobar");
    instalar_de_mentira(&c, &outro);
    let pedida = c.raiz.join("pedida");
    escrever(&pedida.join("nexobar-telemetria"), "binario\n");
    let d = c.rodar(&["desinstalar-servico", "--bin-dir", pedida.to_str().unwrap()]);
    assert!(d.status.success(), "{}", erro(&d));
    assert!(!pedida.join("nexobar-telemetria").exists());
    assert!(outro.join("nexobar-telemetria").exists(), "a opção manda");
}

#[cfg(target_os = "linux")]
#[test]
fn desinstalar_no_linux_segue_a_unidade_vinculada_de_outra_pasta_pelo_gerenciador() {
    let c = Casa::nova();
    let outro = c.raiz.join("opt/nexobar");
    // A unidade carregada vem de outra pasta de XDG: nada na pasta de teste.
    let vinculada = c.raiz.join("outro-xdg/nexobar-telemetria.service");
    escrever(
        &vinculada,
        &format!(
            "[Service]\nExecStart=\"{}/nexobar-telemetria\" servico\n",
            outro.display()
        ),
    );
    escrever(&outro.join("nexobar-telemetria"), "binario\n");
    c.gerenciador_conhece(
        "nexobar-telemetria.service",
        &resposta_do_gerenciador(&vinculada, ""),
    );
    let d = c.rodar(&["desinstalar-servico"]);
    assert!(d.status.success(), "{}", erro(&d));
    assert!(!outro.join("nexobar-telemetria").exists());
    let chamadas = c.chamadas();
    assert!(
        chamadas
            .iter()
            .any(|l| l.ends_with("stop nexobar-telemetria.service")),
        "{chamadas:?}"
    );
    assert!(
        chamadas
            .iter()
            .all(|l| !l.contains(" start ") && !l.contains(" enable "))
    );
}

// --- macOS: instalação em HOME de teste, sem `launchctl` real, e recusa de root ------------

#[cfg(target_os = "macos")]
#[test]
fn macos_instala_em_home_de_teste_sem_ativar_e_o_plist_passa_no_plutil() {
    let c = Casa::nova();
    let bin = c.bin_dir();
    let bin_s = bin.to_str().unwrap();
    let plist = c.arquivo_do_servico("", "com.nexobar.telemetria");
    // Migração junto: o plist do nome antigo vai embora, sem `bootout` (o agente não está
    // carregado para o `launchctl` de mentira).
    let antigo = c.arquivo_do_servico("", "com.nexobar.servico");
    escrever(&antigo, "velho\n");
    let args = [
        "instalar-servico",
        "--sem-ativar",
        "--bin-dir",
        bin_s,
        "--telemetria-dir",
        "/t/pasta de teste",
    ];
    let i = c.rodar(&args);
    assert!(i.status.success(), "{}", erro(&i));
    assert!(plist.is_file() && !antigo.exists());
    assert_eq!(
        fs::read(bin.join("nexobar-telemetria")).unwrap(),
        fs::read(BIN).unwrap()
    );
    let conteudo = fs::read_to_string(&plist).unwrap();
    assert!(
        conteudo.contains("<string>/t/pasta de teste</string>"),
        "{conteudo}"
    );
    // O plist é válido para o macOS (`plutil` é do sistema; sem ele, a checagem é pulada).
    let plutil = Path::new("/usr/bin/plutil");
    if plutil.exists() {
        let l = Command::new(plutil)
            .arg("-lint")
            .arg(&plist)
            .output()
            .unwrap();
        assert!(
            l.status.success(),
            "plutil -lint: {}{}",
            texto(&l),
            erro(&l)
        );
    }
    // Nada foi carregado: só consultas `print`, nunca `bootstrap`, `bootout` nem `enable`.
    let chamadas = c.chamadas();
    assert!(
        !chamadas.is_empty() && chamadas.iter().all(|l| l.starts_with("launchctl print ")),
        "{chamadas:?}"
    );
    // A segunda rodada herda a pasta do plist e acha tudo em dia; --verificar concorda.
    let outra = c.rodar(&["instalar-servico", "--sem-ativar", "--bin-dir", bin_s]);
    assert!(outra.status.success(), "{}", erro(&outra));
    assert!(
        texto(&outra).contains("já estava em dia"),
        "{}",
        texto(&outra)
    );
    assert_eq!(fs::read_to_string(&plist).unwrap(), conteudo);
    let v = c.rodar(&["instalar-servico", "--verificar", "--bin-dir", bin_s]);
    assert_eq!(v.status.code(), Some(0), "{}", erro(&v));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_recusa_root_antes_de_gravar_qualquer_arquivo() {
    let c = Casa::nova();
    let bin = c.bin_dir();
    let bin_s = bin.to_str().unwrap();
    for args in [
        &["instalar-servico", "--bin-dir", bin_s][..],
        &["instalar-servico", "--sem-ativar", "--bin-dir", bin_s],
    ] {
        let o = c.rodar_como("0", args);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", erro(&o));
        assert!(
            erro(&o).contains("root") && erro(&o).contains("sudo"),
            "{}",
            erro(&o)
        );
    }
    // Nem o binário nem a pasta do LaunchAgent nasceram, e o `launchctl` não foi chamado.
    assert!(!bin.exists() && !c.raiz.join("Library").exists());
    assert!(
        c.chamadas()
            .iter()
            .all(|l| !l.starts_with("launchctl bootstrap"))
    );

    // A desinstalação também recusa e deixa tudo como está.
    let outro = c.raiz.join("opt/nexobar");
    instalar_de_mentira(&c, &outro);
    let plist = c.arquivo_do_servico("", "com.nexobar.telemetria");
    let o = c.rodar_como("0", &["desinstalar-servico"]);
    assert_eq!(o.status.code(), Some(2), "{}", erro(&o));
    assert!(erro(&o).contains("root"), "{}", erro(&o));
    assert!(plist.exists() && outro.join("nexobar-telemetria").exists());

    // Só ler ou imprimir não grava nada e continua valendo como root.
    let p = c.rodar_como("0", &["instalar-servico", "--imprimir", "--bin-dir", bin_s]);
    assert!(p.status.success(), "{}", erro(&p));
    let v = c.rodar_como(
        "0",
        &["instalar-servico", "--verificar", "--bin-dir", bin_s],
    );
    assert_eq!(v.status.code(), Some(1), "{}", erro(&v));
    // O usuário comum passa da recusa.
    let ok = c.rodar_como(
        "501",
        &["instalar-servico", "--sem-ativar", "--bin-dir", bin_s],
    );
    assert!(ok.status.success(), "{}", erro(&ok));
}
