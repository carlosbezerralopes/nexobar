//! CLI de IA sintética para os testes do R2b. Faz o papel de `codex`, `kiro-cli`, `agy` e `gh`.
//!
//! Uso: `cli_sintetica <opções> -- <argv real do cliente>`. As opções vêm antes do `--`, que o
//! localizador do teste injeta; o argv real vem depois e é o que o provedor monta.
//!
//! - `--papel codex|kiro|agy|gh`; `--casos <casos.json>`; `--caso <id>` (resposta do ACP, do
//!   RPC ou do texto) e `--caso-v2 <id>` (texto do `chat` do Kiro).
//! - `--resposta <texto>`: usa este texto no lugar do caso (só para casos que o `casos.json`
//!   não tem).
//! - `--registro <arquivo>`: acrescenta `ARGV ...` e `IN <linha do stdin>`.
//! - `--acao <normal|travar|morrer|excesso|falhar|neto|dormir|stderr>` e `--acao-v2` (a mesma
//!   coisa para o `chat` do Kiro); `--pid-arquivo <arquivo>` (usado por `neto`, `neto-preso`, `neto-solto` e `dormir`).
//! - `agy login --status` (a consulta da conta) responde pelo `--resposta-conta <texto>` ou pelo
//!   `--resposta-conta-arquivo <arquivo>` (o texto fica no arquivo, fora do argv). Sem nenhum dos
//!   dois, sai com 1 e escreve "Not logged in" no stderr. `--acao-conta` aplica as mesmas ações
//!   de `--acao`, só nessa consulta.
//!
//! As respostas saem de `fixtures/ia/casos.json`: nenhum dado real, nenhum acesso à rede.
//! Depois de responder ao `id` 2, o RPC fica vivo por 60 s, como o `app-server`: o provedor
//! precisa matá-lo.

use serde_json::Value;
use std::fs::OpenOptions;
use std::io::{BufRead, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

#[derive(Default)]
struct Opcoes {
    papel: String,
    casos: String,
    caso: String,
    caso_v2: String,
    resposta: String,
    registro: String,
    acao: String,
    acao_v2: String,
    pid_arquivo: String,
    resposta_conta: String,
    resposta_conta_arquivo: String,
    acao_conta: String,
}

fn registrar(o: &Opcoes, linha: &str) {
    if o.registro.is_empty() {
        return;
    }
    if let Ok(mut f) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&o.registro)
    {
        let _ = writeln!(f, "{linha}");
    }
}

fn entrada_do_caso(o: &Opcoes, id: &str) -> String {
    if !o.resposta.is_empty() {
        return o.resposta.clone();
    }
    let texto = std::fs::read_to_string(&o.casos).expect("casos.json");
    let raiz: Value = serde_json::from_str(&texto).expect("casos.json válido");
    raiz["casos"]
        .as_array()
        .and_then(|cs| cs.iter().find(|c| c["id"] == id))
        .and_then(|c| c["entrada"].as_str())
        .unwrap_or_else(|| panic!("caso {id} ausente"))
        .to_string()
}

fn dormir_muito() {
    std::thread::sleep(Duration::from_secs(60));
}

fn neto(o: &Opcoes) {
    let exe = std::env::current_exe().expect("exe");
    let _ = Command::new(exe)
        .args(["--acao", "dormir", "--pid-arquivo", &o.pid_arquivo, "--"])
        .stdin(Stdio::null())
        .spawn();
    for _ in 0..200 {
        if std::path::Path::new(&o.pid_arquivo).exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    dormir_muito();
}

/// Lança o neto `dormir` e espera o arquivo de pid. `preso`: o neto herda stdout e stderr (segura
/// o pipe depois que a raiz sai); senão, ele nasce com os fluxos nulos.
fn neto_e_sai(o: &Opcoes, preso: bool) {
    let exe = std::env::current_exe().expect("exe");
    let mut c = Command::new(exe);
    c.args(["--acao", "dormir", "--pid-arquivo", &o.pid_arquivo, "--"])
        .stdin(Stdio::null());
    if !preso {
        c.stdout(Stdio::null()).stderr(Stdio::null());
    }
    let _ = c.spawn();
    for _ in 0..200 {
        if std::path::Path::new(&o.pid_arquivo).exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Ações que valem antes de qualquer resposta. `true` quando o processo já terminou o que tinha.
fn acao_previa(o: &Opcoes, acao: &str) -> bool {
    match acao {
        "travar" => {
            dormir_muito();
            true
        }
        "neto" => {
            neto(o);
            true
        }
        "dormir" => {
            let _ = std::fs::write(&o.pid_arquivo, std::process::id().to_string());
            std::thread::sleep(Duration::from_secs(120));
            true
        }
        "stderr" => {
            let lixo = "x".repeat(1024);
            let mut e = std::io::stderr();
            for _ in 0..400 {
                let _ = writeln!(e, "{lixo}");
            }
            false
        }
        _ => false,
    }
}

fn texto(o: &Opcoes, acao: &str, caso: &str) {
    if acao_previa(o, acao) {
        return;
    }
    if acao == "excesso" {
        let linha = format!("{}\n", "y".repeat(1023));
        let mut out = std::io::stdout();
        for _ in 0..700 {
            let _ = out.write_all(linha.as_bytes());
        }
        return;
    }
    if acao == "neto-solto" || acao == "neto-preso" {
        neto_e_sai(o, acao == "neto-preso");
    }
    println!("{}", entrada_do_caso(o, caso));
    if acao == "falhar" {
        std::process::exit(1);
    }
}

/// `agy login --status`: a resposta de conta, ou saída 1 sem login. Usa só `acao_conta`, nunca
/// `--acao`, para uma ação de cota não disparar de novo aqui.
fn conta(o: &Opcoes) {
    let resposta = if o.resposta_conta_arquivo.is_empty() {
        o.resposta_conta.clone()
    } else {
        std::fs::read_to_string(&o.resposta_conta_arquivo).unwrap_or_default()
    };
    if resposta.is_empty() {
        eprintln!("Not logged in");
        std::process::exit(1);
    }
    let sub = Opcoes {
        resposta,
        acao: o.acao_conta.clone(),
        pid_arquivo: o.pid_arquivo.clone(),
        ..Opcoes::default()
    };
    let acao = sub.acao.clone();
    texto(&sub, &acao, "");
}

fn rpc(o: &Opcoes, acao: &str) {
    let kiro = o.papel == "kiro";
    let jsonrpc = if kiro { r#""jsonrpc":"2.0","# } else { "" };
    if acao_previa(o, acao) {
        return;
    }
    let stdin = std::io::stdin();
    for linha in stdin.lock().lines().map_while(Result::ok) {
        registrar(o, &format!("IN {linha}"));
        let Ok(v) = serde_json::from_str::<Value>(&linha) else {
            continue;
        };
        match (v["method"].as_str(), v["id"].as_i64()) {
            (Some("initialize"), Some(id)) => {
                if acao == "morrer" {
                    return;
                }
                println!(r#"{{"method":"ruido","params":{{}}}}"#);
                println!(r#"{{"id":99,"method":"pedido-do-servidor","params":{{}}}}"#);
                println!(r#"{{{jsonrpc}"id":{id},"result":{{}}}}"#);
            }
            (Some(_), Some(2)) => {
                println!("{}", entrada_do_caso(o, &o.caso));
                std::io::stdout().flush().ok();
                dormir_muito();
                return;
            }
            _ => {}
        }
        std::io::stdout().flush().ok();
    }
}

fn main() {
    let mut o = Opcoes::default();
    let mut args = std::env::args().skip(1);
    let mut real: Vec<String> = Vec::new();
    while let Some(a) = args.next() {
        let destino = match a.as_str() {
            "--" => {
                real = args.by_ref().collect();
                break;
            }
            "--papel" => &mut o.papel,
            "--casos" => &mut o.casos,
            "--caso" => &mut o.caso,
            "--caso-v2" => &mut o.caso_v2,
            "--resposta" => &mut o.resposta,
            "--registro" => &mut o.registro,
            "--acao" => &mut o.acao,
            "--acao-v2" => &mut o.acao_v2,
            "--pid-arquivo" => &mut o.pid_arquivo,
            "--resposta-conta" => &mut o.resposta_conta,
            "--resposta-conta-arquivo" => &mut o.resposta_conta_arquivo,
            "--acao-conta" => &mut o.acao_conta,
            outra => panic!("opção desconhecida: {outra}"),
        };
        *destino = args.next().expect("valor da opção");
    }
    if o.acao == "dormir" {
        acao_previa(&o, "dormir");
        return;
    }
    registrar(&o, &format!("ARGV {}", real.join(" ")));
    registrar(
        &o,
        &format!(
            "COLETA {}",
            std::env::var("IA_CONTAS_COLETA").unwrap_or_default()
        ),
    );
    let primeiro = real.first().map(String::as_str).unwrap_or("");
    match (o.papel.as_str(), primeiro) {
        ("codex", "app-server") | ("kiro", "acp") => {
            let acao = o.acao.clone();
            rpc(&o, &acao);
        }
        ("kiro", "chat") => {
            let (acao, caso) = (o.acao_v2.clone(), o.caso_v2.clone());
            texto(&o, &acao, &caso);
        }
        ("agy", "login") => conta(&o),
        ("agy" | "gh", _) => {
            let (acao, caso) = (o.acao.clone(), o.caso.clone());
            texto(&o, &acao, &caso);
        }
        _ => std::process::exit(64),
    }
}
