//! `rsync` falso dos testes do central. Não abre conexão.
//!
//! A pasta de controle é a da chave no `-e` (`-i <controle>/id`). Lê a origem `<usuario>@<host>:` e o destino (o
//! último argumento), copia os arquivos regulares de `<controle>/<host>/saida/` para o destino e
//! sai com o código de `<controle>/<host>/rsync-codigo` (padrão 0). Registra os argumentos em
//! `<controle>/rsync.txt` (separados por U+001F).

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let e = args
        .iter()
        .position(|a| a == "-e")
        .and_then(|p| args.get(p + 1))
        .cloned()
        .unwrap_or_default();
    let partes: Vec<&str> = e.split(' ').collect();
    let controle = partes
        .iter()
        .position(|p| *p == "-i")
        .and_then(|p| partes.get(p + 1))
        .and_then(|c| PathBuf::from(c).parent().map(PathBuf::from))
        .unwrap_or_default();
    if let Ok(mut f) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(controle.join("rsync.txt"))
    {
        let _ = writeln!(f, "{}", args.join("\u{1f}"));
    }
    let Some(origem) = args
        .iter()
        .find(|a| a.ends_with(':') && !a.starts_with('-'))
    else {
        eprintln!("rsync falso: sem origem");
        std::process::exit(1);
    };
    let host = origem
        .trim_end_matches(':')
        .rsplit('@')
        .next()
        .unwrap_or_default();
    let destino = PathBuf::from(args.last().cloned().unwrap_or_default());
    let pasta = controle.join(host);
    if pasta.join("falha").exists() {
        eprintln!("ssh: connect to host {host} port 22: Connection refused");
        eprintln!("rsync error: unexplained error (code 255)");
        std::process::exit(255);
    }
    if let Ok(entradas) = fs::read_dir(pasta.join("saida")) {
        for e in entradas.flatten() {
            if e.file_type().is_ok_and(|t| t.is_file()) {
                let _ = fs::copy(e.path(), destino.join(e.file_name()));
            } else if e.file_type().is_ok_and(|t| t.is_dir()) {
                let _ = fs::create_dir_all(destino.join(e.file_name()));
            }
        }
    }
    let codigo = fs::read_to_string(pasta.join("rsync-codigo"))
        .ok()
        .and_then(|t| t.trim().parse().ok())
        .unwrap_or(0);
    if codigo != 0 {
        eprintln!("rsync warning: código {codigo}");
    }
    std::process::exit(codigo);
}
