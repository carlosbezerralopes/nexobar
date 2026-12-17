//! Linha de comando do `ssh` do central, igual para o `atual`, o `confirmar` e o `-e` do `rsync`.
//!
//! - `-F none`: nenhum `ssh_config` do sistema ou do usuário entra (nem `ProxyCommand`, nem
//!   gatilho de acordar); vale só o que a configuração do central diz.
//! - `BatchMode`, `IdentitiesOnly`, `IdentityAgent=none` e `StrictHostKeyChecking=yes` com o
//!   `known_hosts` da máquina: sem pergunta, sem agente, sem aceitar chave de host nova.
//! - `ControlMaster=auto` com `ControlPersist`: a primeira chamada abre a conexão e as seguintes
//!   (a cada 5 s) só abrem uma sessão nela. O script de entrega responde uma leitura por sessão.
//! - `ServerAliveInterval` derruba o master de uma máquina que sumiu.

use crate::config::{Config, Maquina};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

/// Quanto o master fica vivo sem sessão.
fn persistir_s(atual: Duration) -> u64 {
    (atual.as_secs() * 3).max(60)
}

/// Opções antes do destino (sem o programa).
pub(crate) fn opcoes(c: &Config, m: &Maquina, conexao: Duration, atual: Duration) -> Vec<String> {
    let caminho = |p: &Path| p.to_string_lossy().into_owned();
    let mut o: Vec<String> = vec!["-T".into(), "-F".into(), "none".into()];
    for (k, v) in [
        ("BatchMode", "yes".to_string()),
        ("IdentitiesOnly", "yes".to_string()),
        ("IdentityAgent", "none".to_string()),
        ("StrictHostKeyChecking", "yes".to_string()),
        ("UserKnownHostsFile", caminho(&m.known_hosts)),
        ("GlobalKnownHostsFile", "/dev/null".to_string()),
        ("ConnectTimeout", conexao.as_secs().max(1).to_string()),
        ("ServerAliveInterval", "5".to_string()),
        ("ServerAliveCountMax", "3".to_string()),
        ("ControlMaster", "auto".to_string()),
        (
            "ControlPath",
            format!("{}/%C", caminho(&c.sockets).trim_end_matches('/')),
        ),
        ("ControlPersist", persistir_s(atual).to_string()),
        ("LogLevel", "ERROR".to_string()),
    ] {
        o.push("-o".into());
        o.push(format!("{k}={v}"));
    }
    o.push("-i".into());
    o.push(caminho(&m.chave));
    o.push("-p".into());
    o.push(m.porta.to_string());
    o
}

/// `ssh <opções> <destino> <verbo>`.
pub(crate) fn comando(
    c: &Config,
    m: &Maquina,
    conexao: Duration,
    atual: Duration,
    verbo: &str,
) -> Command {
    let mut cmd = Command::new(&c.ssh);
    cmd.args(opcoes(c, m, conexao, atual))
        .arg(&m.destino)
        .arg(verbo)
        .env("WORKER_NAO_ACORDAR", "1");
    cmd
}

/// `ssh <opções> -O exit <destino>`: derruba o master (travado ou de uma máquina que caiu).
pub(crate) fn encerrar_master(
    c: &Config,
    m: &Maquina,
    conexao: Duration,
    atual: Duration,
) -> Command {
    let mut cmd = Command::new(&c.ssh);
    cmd.args(opcoes(c, m, conexao, atual))
        .arg("-O")
        .arg("exit")
        .arg(&m.destino);
    cmd
}

/// Valor do `-e` do `rsync`: o programa e as opções separados por espaço. A configuração recusa
/// caminho com espaço ou aspas, então a divisão do `rsync` não quebra nada.
pub(crate) fn texto_e(c: &Config, m: &Maquina, conexao: Duration, atual: Duration) -> String {
    let mut partes = vec![c.ssh.to_string_lossy().into_owned()];
    partes.extend(opcoes(c, m, conexao, atual));
    partes.join(" ")
}

// Fixtures POSIX (`/w`, `/c/id`): ver `config::testes`.
#[cfg(all(test, unix))]
mod testes {
    use super::*;

    fn cfg() -> Config {
        crate::config::ler(
            br#"{"v":1,"escuta":"127.0.0.1:0","clientes":["10.0.0.0/8"],"work":"/w","storage":"/s",
                "sockets":"/tmp/nbc","maquinas":[{"nome":"note","destino":"telemetria@192.0.2.1",
                "porta":2222,"chave":"/c/id","known_hosts":"/c/kh"}]}"#,
        )
        .unwrap()
    }

    #[test]
    fn opcoes_fixas() {
        let c = cfg();
        let o = opcoes(
            &c,
            &c.maquinas[0],
            Duration::from_secs(10),
            Duration::from_secs(5),
        );
        let t = o.join(" ");
        for esperado in [
            "-T -F none",
            "-o BatchMode=yes",
            "-o StrictHostKeyChecking=yes",
            "-o UserKnownHostsFile=/c/kh",
            "-o ConnectTimeout=10",
            "-o ControlMaster=auto",
            "-o ControlPath=/tmp/nbc/%C",
            "-o ControlPersist=60",
            "-i /c/id -p 2222",
        ] {
            assert!(t.contains(esperado), "{esperado} em {t}");
        }
        let e = texto_e(
            &c,
            &c.maquinas[0],
            Duration::from_secs(10),
            Duration::from_secs(5),
        );
        assert!(e.starts_with("ssh -T -F none "));
        assert!(!e.contains("telemetria@"));
    }
}
