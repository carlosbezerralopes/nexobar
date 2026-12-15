//! `ssh` falso para os testes do R5b. Não abre conexão.
//!
//! Ambiente: `SSH_FALSO_REGISTRO` (arquivo que recebe uma linha por lançamento: pid, o valor de
//! `WORKER_NAO_ACORDAR` e os argumentos, separados por U+001F), `SSH_FALSO_CONTROLE` (pasta) e
//! `SSH_FALSO_REPETIR_MS` (opcional: repete o conteúdo de `linhas.txt` a cada N ms).
//!
//! Na pasta de controle:
//! - `falha-<arg>`: se algum argumento for `<arg>`, escreve um erro no stderr e sai com 255
//!   (máquina desligada).
//! - `linhas.txt`: bytes que vão ao stdout, sem mudança, assim que a conexão abre.
//! - `derrubar`: com o arquivo presente, a conexão aberta cai com 255 e um erro no stderr.
//! - `vivo-<pid>`: um byte a cada 50 ms enquanto o processo vive (o teste confere que parou).

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pid = std::process::id();
    let controle = PathBuf::from(std::env::var_os("SSH_FALSO_CONTROLE").unwrap_or_default());
    if let Some(reg) = std::env::var_os("SSH_FALSO_REGISTRO") {
        let nao_acordar = std::env::var("WORKER_NAO_ACORDAR").unwrap_or_else(|_| "-".to_string());
        let linha = format!("{pid}\u{1f}{nao_acordar}\u{1f}{}\n", args.join("\u{1f}"));
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(reg) {
            let _ = f.write_all(linha.as_bytes());
        }
    }
    for a in &args {
        if controle.join(format!("falha-{a}")).exists() {
            eprintln!("ssh: connect to host {a} port 22: Connection timed out");
            std::process::exit(255);
        }
    }
    let linhas = fs::read(controle.join("linhas.txt")).unwrap_or_default();
    let repetir = std::env::var("SSH_FALSO_REPETIR_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map(Duration::from_millis);
    let mut saida = std::io::stdout();
    let _ = saida.write_all(&linhas);
    let _ = saida.flush();
    let vivo = controle.join(format!("vivo-{pid}"));
    let mut ultimo = Instant::now();
    loop {
        if controle.join("derrubar").exists() {
            eprintln!("Connection reset by peer");
            std::process::exit(255);
        }
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&vivo) {
            let _ = f.write_all(b".");
        }
        if let Some(r) = repetir
            && ultimo.elapsed() >= r
        {
            let _ = saida.write_all(&linhas);
            let _ = saida.flush();
            ultimo = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
