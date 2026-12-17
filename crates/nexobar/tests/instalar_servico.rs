//! Testes do binário `nexobar instalar-servico` e `desinstalar-servico`: processo real, `HOME` e
//! pastas de teste em `temp_dir`. Só `--imprimir`, `--verificar` e erros de uso: nada aqui chama
//! `systemctl` nem `launchctl`, grava na pasta real ou instala serviço.

#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU32, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_nexobar");

struct Casa(PathBuf);

impl Casa {
    fn nova() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "nexobar-instalar-teste-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn bin_dir(&self) -> PathBuf {
        self.0.join("bin")
    }

    /// Roda o binário com a home de teste e sem `XDG_CONFIG_HOME`.
    fn rodar(&self, args: &[&str]) -> Output {
        Command::new(BIN)
            .args(args)
            .env("HOME", &self.0)
            .env_remove("XDG_CONFIG_HOME")
            .output()
            .unwrap()
    }

    /// Onde o sistema deste teste guarda a unidade (Linux) ou o plist (macOS).
    fn arquivo_do_servico(&self, nome_linux: &str, rotulo_mac: &str) -> PathBuf {
        if cfg!(target_os = "macos") {
            self.0
                .join("Library/LaunchAgents")
                .join(format!("{rotulo_mac}.plist"))
        } else {
            self.0.join(".config/systemd/user").join(nome_linux)
        }
    }
}

impl Drop for Casa {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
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
    assert!(!c.0.join(".config").exists() && !c.0.join("Library").exists());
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
    let tel = c.0.join("tel");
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
    let app = c.0.join("NexoBar.app");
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
