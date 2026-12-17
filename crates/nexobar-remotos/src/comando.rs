//! O que o `ssh` recebe: opções fixas, argumentos da tentativa e o comando remoto.

/// Opções que o NexoBar acrescenta antes dos argumentos da tentativa (seção 9 do contrato).
/// Vêm antes do destino: depois dele, o OpenSSH trata tudo como comando remoto.
pub(crate) const OPCOES_FIXAS: [&str; 12] = [
    "-o",
    "BatchMode=yes",
    "-o",
    "ConnectTimeout=10",
    "-o",
    "ServerAliveInterval=15",
    "-o",
    "ServerAliveCountMax=3",
    "-o",
    "ControlMaster=no",
    "-o",
    "ControlPath=none",
];

/// Comando remoto por `sistema`, com `maquina_s` como espera entre leituras.
///
/// O texto POSIX contém `telemetria/atual.json; while`: o `desligar-ocioso.sh` reconhece por
/// ele a conexão do Mac e não a conta como trabalho. Mudou o texto, mude lá. `sistema`
/// desconhecido dá `None`.
pub fn comando_remoto(sistema: &str, maquina_s: u64) -> Option<String> {
    match sistema {
        "linux" | "macos" => Some(format!(
            "f=~/.local/state/telemetria/atual.json; while :; do cat \"$f\" 2>/dev/null || echo; sleep {maquina_s}; done"
        )),
        "windows" => Some(format!(
            "pwsh -NoProfile -Command \"$f=\\\"$HOME/.local/state/telemetria/atual.json\\\"; while($true){{try{{[IO.File]::ReadAllText($f).TrimEnd()}}catch{{''}}; Start-Sleep {maquina_s}}}\""
        )),
        _ => None,
    }
}

/// Nomes de dispositivo do Windows: o arquivo `<nome>.json` não pode usar o radical deles.
fn reservado(nome: &str) -> bool {
    let radical = nome.split('.').next().unwrap_or(nome).to_ascii_uppercase();
    matches!(radical.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|p| {
            radical
                .strip_prefix(p)
                .is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9']))
        })
}

/// `^[A-Za-z0-9][A-Za-z0-9._-]{0,62}$`, e nome que vira caminho sem colidir: o conferidor
/// classifica `<nome>.estado.json` pelo sufixo, então `x.estado` é recusado (`x.estado.json`
/// seria lido como estado de `x`), `.json` final (`a.json` viraria a pasta de histórico, que o conferidor lê como arquivo), radicais de dispositivo do Windows e ponto final (o Windows o
/// tira do nome da pasta) também.
pub fn nome_valido(nome: &str) -> bool {
    let b = nome.as_bytes();
    !b.is_empty()
        && b.len() <= 63
        && b[0].is_ascii_alphanumeric()
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
        && !nome.ends_with('.')
        && !nome.to_ascii_lowercase().ends_with(".estado")
        && !nome.to_ascii_lowercase().ends_with(".json")
        && !reservado(nome)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn comando_posix_igual_ao_do_contrato() {
        let esperado = "f=~/.local/state/telemetria/atual.json; while :; do cat \"$f\" 2>/dev/null || echo; sleep 5; done";
        assert_eq!(comando_remoto("linux", 5).as_deref(), Some(esperado));
        assert_eq!(comando_remoto("macos", 5).as_deref(), Some(esperado));
        assert!(esperado.contains("telemetria/atual.json; while"));
    }

    #[test]
    fn comando_windows_igual_ao_do_contrato() {
        let esperado = r#"pwsh -NoProfile -Command "$f=\"$HOME/.local/state/telemetria/atual.json\"; while($true){try{[IO.File]::ReadAllText($f).TrimEnd()}catch{''}; Start-Sleep 7}""#;
        assert_eq!(comando_remoto("windows", 7).as_deref(), Some(esperado));
    }

    #[test]
    fn sistema_desconhecido_nao_tem_comando() {
        assert_eq!(comando_remoto("ubuntu", 5), None);
        assert_eq!(comando_remoto("", 5), None);
    }

    #[test]
    fn nomes() {
        for bom in ["note", "host-exemplo.linux_1", "a", &"a".repeat(63)] {
            assert!(nome_valido(bom), "{bom}");
        }
        for ruim in [
            "",
            "-x",
            ".x",
            "a b",
            "a/b",
            "a\\b",
            "..",
            "x.estado",
            "x.ESTADO",
            "a.json",
            "x.estado.json",
            "A.JSON",
            "note.",
            "con",
            "NUL.txt",
            "com1",
            "lpt9.x",
            "é",
            &"a".repeat(64),
        ] {
            assert!(!nome_valido(ruim), "{ruim}");
        }
        assert!(nome_valido("com10"));
    }
}
