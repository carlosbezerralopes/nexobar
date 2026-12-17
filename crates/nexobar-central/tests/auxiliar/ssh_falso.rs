//! `ssh` falso dos testes do central: fala os verbos do script de entrega. Não abre conexão.
//!
//! A pasta de controle é a pasta da chave (`-i <controle>/id`): testes em paralelo no mesmo
//! processo não dividem variável de ambiente. Cada chamada acrescenta `<host>\u{1f}<comando>` a
//! `<controle>/registro.txt`. Na pasta `<controle>/<host>/`:
//! - `falha`: erro de conexão no stderr e saída 255 (máquina desligada);
//! - `lento-ms`: espera esse tanto antes de responder (máquina lenta ou travada);
//! - `atual`: os bytes devolvidos pelo verbo `atual` (o envelope);
//! - `saida/`: a caixa de saída. O verbo `lote` sem argumentos lista `<nome> <bytes>` dela, em ordem de nome. O
//!   `confirmar` lê o stdin até o EOF, compara o SHA-256 com ela, grava as linhas recebidas em `confirmados.txt` e,
//!   no `ok`, tira o arquivo da saída (como o script de entrega). `lote-lista`, se existir, é a lista que o `lote`
//!   imprime no lugar da real;
//! - `confirmar-falha`: o `confirmar` cai com 255 sem responder.
//!
//! `-O exit` (encerrar o master) sai 0. `lote --server --sender ...` roda o `rsync --server`
//! real dentro de `saida/` (teste com o `rsync` do sistema). Outro comando: saída 10.

use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::time::Duration;

/// Opções do `ssh` que levam valor.
const COM_VALOR: &str = "bcDEeFIiJLlmOopQRSWw";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut controle = PathBuf::new();
    let mut i = 0;
    let mut controle_master = false;
    while i < args.len() && args[i].starts_with('-') {
        let a = &args[i];
        let letra = a.chars().nth(1).unwrap_or(' ');
        if letra == 'O' {
            controle_master = true;
        }
        if a == "-i"
            && let Some(c) = args.get(i + 1)
        {
            controle = PathBuf::from(c)
                .parent()
                .map(PathBuf::from)
                .unwrap_or_default();
        }
        i += if a.len() == 2 && COM_VALOR.contains(letra) {
            2
        } else {
            1
        };
    }
    let host = args
        .get(i)
        .map(|d| d.rsplit('@').next().unwrap_or_default().to_string())
        .unwrap_or_default();
    let resto: Vec<String> = args
        .get(i + 1..)
        .map(<[String]>::to_vec)
        .unwrap_or_default();
    let comando = resto.join(" ");
    if let Ok(mut f) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(controle.join("registro.txt"))
    {
        let marca = if controle_master {
            "-O exit"
        } else {
            comando.as_str()
        };
        // Uma só escrita: duas máquinas no mesmo instante não misturam as linhas.
        let _ = f.write_all(format!("{host}\u{1f}{marca}\n").as_bytes());
    }
    if controle_master {
        std::process::exit(0);
    }
    let pasta = controle.join(&host);
    if pasta.join("falha").exists() {
        eprintln!("ssh: connect to host {host} port 22: Connection refused");
        std::process::exit(255);
    }
    if let Some(ms) = fs::read_to_string(pasta.join("lento-ms"))
        .ok()
        .and_then(|t| t.trim().parse::<u64>().ok())
    {
        std::thread::sleep(Duration::from_millis(ms));
    }
    match comando.as_str() {
        "atual" => {
            let b = fs::read(pasta.join("atual")).unwrap_or_default();
            let mut o = std::io::stdout();
            let _ = o.write_all(&b);
            let _ = o.flush();
        }
        "confirmar" => {
            if pasta.join("confirmar-falha").exists() {
                eprintln!("Connection reset by peer");
                std::process::exit(255);
            }
            let mut registro = OpenOptions::new()
                .create(true)
                .append(true)
                .open(pasta.join("confirmados.txt"))
                .unwrap();
            // Como o script de entrega: lê a entrada inteira (até o EOF) antes de responder.
            let linhas: Vec<String> = std::io::stdin()
                .lock()
                .lines()
                .map_while(Result::ok)
                .collect();
            for linha in linhas {
                let _ = writeln!(registro, "{linha}");
                let Some((sha, nome)) = linha.split_once("  ") else {
                    println!("invalido");
                    continue;
                };
                match fs::read(pasta.join("saida").join(nome)) {
                    Ok(b) => {
                        let h: String = Sha256::digest(&b)
                            .iter()
                            .map(|x| format!("{x:02x}"))
                            .collect();
                        if h == sha {
                            let _ = fs::remove_file(pasta.join("saida").join(nome));
                            println!("ok {nome}");
                        } else {
                            println!("diverge {nome}");
                        }
                    }
                    Err(_) => println!("ausente {nome}"),
                }
            }
        }
        "lote" if pasta.join("lote-lista").exists() => {
            // Lista fixa (a máquina "mente" sobre os tamanhos): prova a segunda guarda do `--max-size`.
            print!(
                "{}",
                fs::read_to_string(pasta.join("lote-lista")).unwrap_or_default()
            );
        }
        "lote" => {
            let mut v: Vec<(String, u64)> = fs::read_dir(pasta.join("saida"))
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .filter_map(|e| {
                    let n = e.file_name().into_string().ok()?;
                    Some((n, e.metadata().ok()?.len()))
                })
                .collect();
            v.sort();
            for (n, b) in v {
                println!("{n} {b}");
            }
        }
        c if c.starts_with("lote --server --sender ") => {
            let partes: Vec<&str> = c.split_whitespace().skip(1).collect();
            let s = std::process::Command::new("rsync")
                .args(&partes)
                .current_dir(pasta.join("saida"))
                .status();
            std::process::exit(s.ok().and_then(|s| s.code()).unwrap_or(1));
        }
        _ => {
            eprintln!("comando recusado");
            std::process::exit(10);
        }
    }
}
