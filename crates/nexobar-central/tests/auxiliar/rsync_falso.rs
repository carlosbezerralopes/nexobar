//! `rsync` falso dos testes do central. Não abre conexão.
//!
//! A pasta de controle é a da chave no `-e` (`-i <controle>/id`). Lê a origem `<usuario>@<host>:` e o destino (o
//! último argumento), copia os arquivos regulares de `<controle>/<host>/saida/` para o destino e
//! sai com o código de `<controle>/<host>/rsync-codigo` (padrão 0). Registra os argumentos em
//! `<controle>/rsync.txt` (separados por U+001F).
//!
//! Respeita o filtro e o teto do central: com `--include-from=-`, lê do stdin os nomes (`/<nome>`)
//! e só copia esses (o `--exclude=*` do central exclui o resto); com `--max-size=<bytes>`, não
//! copia arquivo maior. Os nomes recebidos ficam em `<controle>/rsync-incluidos.txt`, uma linha
//! por chamada (separados por vírgula).

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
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
        let _ = f.write_all(format!("{}\n", args.join("\u{1f}")).as_bytes());
    }
    let max_size: Option<u64> = args
        .iter()
        .find_map(|a| a.strip_prefix("--max-size="))
        .and_then(|v| v.parse().ok());
    let incluidos: Option<Vec<String>> = args.iter().any(|a| a == "--include-from=-").then(|| {
        let mut t = String::new();
        let _ = std::io::stdin().read_to_string(&mut t);
        t.lines()
            .map(|l| l.strip_prefix('/').unwrap_or(l).to_string())
            .collect()
    });
    if let (Some(n), Ok(mut f)) = (
        &incluidos,
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(controle.join("rsync-incluidos.txt")),
    ) {
        let _ = f.write_all(format!("{}\n", n.join(",")).as_bytes());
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
            let nome = e.file_name().to_string_lossy().into_owned();
            let filtrado = incluidos.as_ref().is_some_and(|n| !n.contains(&nome));
            let grande = max_size.is_some_and(|m| e.metadata().is_ok_and(|x| x.len() > m));
            if filtrado || grande {
                continue;
            }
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
