//! Busca das CLIs: função pura sobre `(home, PATH)`, com pastas sintéticas. Nenhum PATH real.

use nexobar_ia::localizar::{EXTENSOES, localizar_em};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

struct Pasta(PathBuf);

impl Pasta {
    fn nova() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "nexobar-ia-loc-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn criar(&self, rel: &str) -> PathBuf {
        let c = self.0.join(rel);
        fs::create_dir_all(c.parent().unwrap()).unwrap();
        fs::write(&c, b"x").unwrap();
        c
    }
}

impl Drop for Pasta {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn path(dirs: &[&Path]) -> OsString {
    std::env::join_paths(dirs).unwrap()
}

#[test]
fn local_bin_vence_cargo_bin_e_o_path() {
    let p = Pasta::nova();
    let home = p.0.join("home");
    let a = p.criar("home/.local/bin/ferramenta.exe");
    p.criar("home/.cargo/bin/ferramenta.exe");
    p.criar("fora/ferramenta.exe");
    let fora = p.0.join("fora");
    let r = localizar_em("ferramenta", &home, Some(&path(&[&fora])), &[".exe"]);
    assert_eq!(r, Some(a));
}

#[test]
fn extensao_vale_na_ordem_e_exe_vence_cmd_em_qualquer_pasta() {
    let p = Pasta::nova();
    let home = p.0.join("home");
    p.criar("home/.local/bin/ferramenta.cmd");
    let exe = p.criar("fora/ferramenta.exe");
    let fora = p.0.join("fora");
    let r = localizar_em(
        "ferramenta",
        &home,
        Some(&path(&[&fora])),
        &[".exe", ".cmd"],
    );
    assert_eq!(r, Some(exe));
    let r = localizar_em("ferramenta", &home, Some(&path(&[&fora])), &[".cmd"]);
    assert_eq!(r, Some(p.0.join("home/.local/bin/ferramenta.cmd")));
}

#[test]
fn pasta_relativa_ou_vazia_do_path_nao_vale() {
    let p = Pasta::nova();
    let home = p.0.join("home");
    fs::create_dir_all(&home).unwrap();
    let relativo = OsString::from(format!(
        "{sep}relativo{sep}",
        sep = if cfg!(windows) { ';' } else { ':' }
    ));
    assert_eq!(
        localizar_em("ferramenta", &home, Some(&relativo), &[".exe"]),
        None
    );
    assert_eq!(localizar_em("ferramenta", &home, None, &[".exe"]), None);
}

#[test]
fn diretorio_com_o_nome_nao_e_programa() {
    let p = Pasta::nova();
    let home = p.0.join("home");
    fs::create_dir_all(home.join(".local/bin/ferramenta.exe")).unwrap();
    assert_eq!(localizar_em("ferramenta", &home, None, &[".exe"]), None);
}

#[test]
fn cmd_com_caractere_de_shell_no_caminho_e_recusado() {
    let p = Pasta::nova();
    let home = p.0.join("home");
    p.criar("home/.local/bin/a%b/ferramenta.cmd");
    let pasta = home.join(".local/bin/a%b");
    assert_eq!(
        localizar_em("ferramenta", &home, Some(&path(&[&pasta])), &[".cmd"]),
        None
    );
    // O mesmo caminho vale para um executável comum.
    p.criar("home/.local/bin/a%b/outra.exe");
    assert!(localizar_em("outra", &home, Some(&path(&[&pasta])), &[".exe"]).is_some());
}

#[test]
fn extensoes_do_sistema() {
    if cfg!(windows) {
        assert_eq!(EXTENSOES, [".exe", ".cmd"]);
    } else {
        assert_eq!(EXTENSOES, [""]);
    }
}
