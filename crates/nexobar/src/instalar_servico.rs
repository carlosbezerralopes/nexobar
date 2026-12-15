//! `nexobar instalar-servico`: a unidade `systemd --user` `nexobar.service` (Linux).
//!
//! ```text
//! nexobar instalar-servico [--imprimir | --verificar] [--sem-ativar]
//!                          [--telemetria-dir <pasta>] [--config-dir <pasta>]
//! ```
//!
//! - Sem opção: grava `$XDG_CONFIG_HOME/systemd/user/nexobar.service` (padrão
//!   `~/.config/systemd/user`), roda `systemctl --user daemon-reload` e
//!   `systemctl --user enable --now nexobar.service`. Rodar de novo com o mesmo binário e as
//!   mesmas opções não muda nada (idempotente).
//! - `--imprimir`: escreve a unidade na saída e não toca no sistema (vale em qualquer sistema).
//! - `--verificar`: sai com 0 se o arquivo instalado é igual ao que esta chamada geraria; com 1
//!   se falta ou difere. Não escreve nada.
//! - `--sem-ativar`: grava e recarrega o systemd, sem `enable --now`.
//! - `--telemetria-dir` e `--config-dir`: pastas absolutas que viram `TELEMETRIA_DIR` e
//!   `NEXOBAR_CONFIG` da unidade (a sombra do `telemetria.sh` roda assim, fora da pasta real).
//!
//! A unidade nunca toca nos serviços do `~/.agents` (`worker-telemetria`): o nome é outro.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const NOME_DA_UNIDADE: &str = "nexobar.service";
const USO: &str = "uso: nexobar instalar-servico [--imprimir | --verificar] [--sem-ativar] [--telemetria-dir <pasta>] [--config-dir <pasta>]";

/// Opções da linha de comando.
#[derive(Debug, Default, PartialEq, Eq)]
struct Opcoes {
    imprimir: bool,
    verificar: bool,
    sem_ativar: bool,
    telemetria_dir: Option<PathBuf>,
    config_dir: Option<PathBuf>,
}

fn opcoes(args: &[String]) -> Result<Opcoes, String> {
    let mut o = Opcoes::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--imprimir" => o.imprimir = true,
            "--verificar" => o.verificar = true,
            "--sem-ativar" => o.sem_ativar = true,
            "--telemetria-dir" | "--config-dir" => {
                let v = it.next().ok_or_else(|| format!("{a} pede uma pasta"))?;
                let p = PathBuf::from(v);
                if !v.starts_with('/') {
                    return Err(format!("{a} pede um caminho absoluto"));
                }
                if a == "--config-dir" {
                    o.config_dir = Some(p);
                } else {
                    o.telemetria_dir = Some(p);
                }
            }
            _ => return Err(format!("opção desconhecida: {a}")),
        }
    }
    if o.imprimir && o.verificar {
        return Err("--imprimir e --verificar não combinam".into());
    }
    Ok(o)
}

/// Texto entre aspas duplas para o `systemd`: `%` (especificador) vira `%%`; em `ExecStart=`
/// (`exec`), `$` (variável) vira `$$`, o que `Environment=` não expande. Aspas, barra invertida e controles não têm escape seguro aqui: o chamador recusa o
/// caminho.
fn citar(valor: &str, exec: bool) -> Result<String, String> {
    if valor
        .chars()
        .any(|c| c.is_control() || c == '"' || c == '\\')
    {
        return Err("caminho com aspas, barra invertida ou caractere de controle".into());
    }
    let t = valor.replace('%', "%%");
    Ok(format!(
        "\"{}\"",
        if exec { t.replace('$', "$$") } else { t }
    ))
}

fn caminho_texto(p: &Path) -> Result<&str, String> {
    let t = p
        .to_str()
        .ok_or_else(|| "caminho que não é UTF-8".to_string())?;
    // A unidade é do Linux: absoluto é o que começa com `/`, em qualquer sistema que gere o texto.
    if !t.starts_with('/') {
        return Err(format!("caminho não absoluto: {t}"));
    }
    Ok(t)
}

/// Conteúdo da unidade. Função pura: o mesmo binário e as mesmas pastas dão sempre o mesmo texto.
fn unidade(
    executavel: &Path,
    telemetria_dir: Option<&Path>,
    config_dir: Option<&Path>,
) -> Result<String, String> {
    let mut u = String::new();
    u.push_str("[Unit]\nDescription=NexoBar: serviço de telemetria\n\n[Service]\nType=simple\n");
    u.push_str(&format!(
        "ExecStart={} servico\n",
        citar(caminho_texto(executavel)?, true)?
    ));
    // O PATH do `systemd --user` é mínimo. Este é o mesmo dos serviços do worker (`bootstrap.sh`),
    // sem o CUDA: as CLIs de IA instaladas em `~/.local/bin` e `~/.cargo/bin` continuam achadas.
    // `%h` é a home da unidade. CLI instalada por nvm ou npm-global fora desses caminhos não é
    // achada: o sintoma é o provedor `indisponível` só sob o systemd.
    u.push_str(
        "Environment=PATH=%h/.local/bin:%h/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\n",
    );
    for (chave, pasta) in [
        ("TELEMETRIA_DIR", telemetria_dir),
        ("NEXOBAR_CONFIG", config_dir),
    ] {
        if let Some(p) = pasta {
            u.push_str(&format!(
                "Environment={}\n",
                citar(&format!("{chave}={}", caminho_texto(p)?), false)?
            ));
        }
    }
    u.push_str(
        "Restart=always\nRestartSec=5\nRestartPreventExitStatus=2 3\nNoNewPrivileges=yes\n\n[Install]\nWantedBy=default.target\n",
    );
    Ok(u)
}

/// Passos do `systemctl --user`. `enable --now` não reinicia unidade já ativa: com a unidade
/// mudada, o `restart` faz o processo ler o `ExecStart` e o `Environment` novos.
fn passos(mudou: bool, sem_ativar: bool) -> Vec<Vec<&'static str>> {
    let mut v = vec![vec!["daemon-reload"]];
    if !sem_ativar {
        v.push(vec!["enable", "--now", NOME_DA_UNIDADE]);
        if mudou {
            v.push(vec!["restart", NOME_DA_UNIDADE]);
        }
    }
    v
}

fn pasta_das_unidades() -> Option<PathBuf> {
    let xdg = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.has_root());
    let base = match xdg {
        Some(b) => b,
        None => PathBuf::from(std::env::var_os("HOME").filter(|h| !h.is_empty())?).join(".config"),
    };
    Some(base.join("systemd").join("user"))
}

fn systemctl(args: &[&str]) -> Result<(), String> {
    let s = Command::new("systemctl")
        .arg("--user")
        .args(args)
        .status()
        .map_err(|e| format!("systemctl não executou ({})", e.kind()))?;
    s.success()
        .then_some(())
        .ok_or_else(|| format!("systemctl --user {} falhou ({s})", args.join(" ")))
}

/// Grava por temporário e troca atômica. Devolve `false` se o arquivo já tinha o conteúdo.
fn gravar(destino: &Path, conteudo: &str) -> std::io::Result<bool> {
    if std::fs::read_to_string(destino).is_ok_and(|a| a == conteudo) {
        return Ok(false);
    }
    let pasta = destino.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(pasta)?;
    let tmp = pasta.join(format!(".{NOME_DA_UNIDADE}.{}.tmp", std::process::id()));
    let r = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(conteudo.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, destino)
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r.map(|()| true)
}

pub(crate) fn executar(args: &[String]) -> ExitCode {
    let o = match opcoes(args) {
        Ok(o) => o,
        Err(m) => {
            eprintln!("nexobar instalar-servico: {m}\n{USO}");
            return ExitCode::from(2);
        }
    };
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            eprintln!(
                "nexobar instalar-servico: sem o caminho do executável ({})",
                e.kind()
            );
            return ExitCode::FAILURE;
        }
    };
    let texto = match unidade(&exe, o.telemetria_dir.as_deref(), o.config_dir.as_deref()) {
        Ok(t) => t,
        Err(m) => {
            eprintln!("nexobar instalar-servico: {m}");
            return ExitCode::from(2);
        }
    };
    if o.imprimir {
        print!("{texto}");
        return ExitCode::SUCCESS;
    }
    if !cfg!(target_os = "linux") {
        eprintln!("nexobar instalar-servico: o systemd --user só existe no Linux (use --imprimir)");
        return ExitCode::from(2);
    }
    let Some(pasta) = pasta_das_unidades() else {
        eprintln!("nexobar instalar-servico: sem pasta de configuração (defina HOME)");
        return ExitCode::FAILURE;
    };
    let destino = pasta.join(NOME_DA_UNIDADE);
    if o.verificar {
        return if std::fs::read_to_string(&destino).is_ok_and(|a| a == texto) {
            println!("{}: em dia", destino.display());
            ExitCode::SUCCESS
        } else {
            eprintln!("{}: ausente ou diferente", destino.display());
            ExitCode::FAILURE
        };
    }
    let mudou = match gravar(&destino, &texto) {
        Ok(m) => m,
        Err(e) => {
            eprintln!(
                "nexobar instalar-servico: não gravou a unidade ({})",
                e.kind()
            );
            return ExitCode::FAILURE;
        }
    };
    println!(
        "{}: {}",
        destino.display(),
        if mudou {
            "gravada"
        } else {
            "já estava em dia"
        }
    );
    let passos = passos(mudou, o.sem_ativar);
    for p in &passos {
        if let Err(m) = systemctl(p) {
            eprintln!("nexobar instalar-servico: {m}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod testes {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn unidade_basica() {
        let u = unidade(Path::new("/home/u/.local/bin/nexobar"), None, None).unwrap();
        assert_eq!(
            u,
            "[Unit]\nDescription=NexoBar: serviço de telemetria\n\n[Service]\nType=simple\nExecStart=\"/home/u/.local/bin/nexobar\" servico\nEnvironment=PATH=%h/.local/bin:%h/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\nRestart=always\nRestartSec=5\nRestartPreventExitStatus=2 3\nNoNewPrivileges=yes\n\n[Install]\nWantedBy=default.target\n"
        );
    }

    #[test]
    fn passos_conforme_mudanca_e_ativacao() {
        let u = NOME_DA_UNIDADE;
        let recarregar = vec!["daemon-reload"];
        let ativar = vec!["enable", "--now", u];
        let reiniciar = vec!["restart", u];
        assert_eq!(
            passos(false, false),
            vec![recarregar.clone(), ativar.clone()]
        );
        assert_eq!(
            passos(true, false),
            vec![recarregar.clone(), ativar, reiniciar]
        );
        assert_eq!(passos(true, true), vec![recarregar.clone()]);
        assert_eq!(passos(false, true), vec![recarregar]);
    }

    #[test]
    fn caminho_com_espaco_percentual_e_cifrao() {
        let u = unidade(Path::new("/opt/meu app/100%/n$x"), None, None).unwrap();
        assert!(u.contains("ExecStart=\"/opt/meu app/100%%/n$$x\" servico\n"));
        let e = unidade(Path::new("/b"), Some(Path::new("/t/a b%/c$d")), None).unwrap();
        assert!(e.contains("Environment=\"TELEMETRIA_DIR=/t/a b%%/c$d\"\n"));
    }

    #[test]
    fn caminho_ruim_e_recusado() {
        for p in ["relativo/nexobar", "/a\"b", "/a\\b", "/a\nb"] {
            assert!(unidade(Path::new(p), None, None).is_err(), "{p}");
        }
    }

    #[test]
    fn pastas_viram_ambiente_e_precisam_ser_absolutas() {
        let u = unidade(
            Path::new("/usr/bin/nexobar"),
            Some(Path::new("/tmp/sombra/telemetria")),
            Some(Path::new("/tmp/sombra/config")),
        )
        .unwrap();
        assert!(u.contains("Environment=\"TELEMETRIA_DIR=/tmp/sombra/telemetria\"\n"));
        assert!(u.contains("Environment=\"NEXOBAR_CONFIG=/tmp/sombra/config\"\n"));
        let o = opcoes(&s(&["--telemetria-dir", "/x", "--config-dir", "/y"])).unwrap();
        assert_eq!(o.telemetria_dir, Some(PathBuf::from("/x")));
        assert!(opcoes(&s(&["--telemetria-dir", "relativa"])).is_err());
        assert!(opcoes(&s(&["--config-dir"])).is_err());
    }

    #[test]
    fn opcoes_invalidas_e_combinacoes() {
        assert!(opcoes(&s(&["--nada"])).is_err());
        assert!(opcoes(&s(&["--imprimir", "--verificar"])).is_err());
        let o = opcoes(&s(&["--verificar", "--sem-ativar"])).unwrap();
        assert!(o.verificar && o.sem_ativar && !o.imprimir);
        assert_eq!(opcoes(&[]).unwrap(), Opcoes::default());
    }

    #[test]
    fn gravacao_idempotente_em_pasta_isolada() {
        let base = std::env::temp_dir().join(format!("nexobar-unidade-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let destino = base.join("systemd").join("user").join(NOME_DA_UNIDADE);
        assert!(gravar(&destino, "a\n").unwrap());
        assert!(!gravar(&destino, "a\n").unwrap());
        assert!(gravar(&destino, "b\n").unwrap());
        assert_eq!(std::fs::read_to_string(&destino).unwrap(), "b\n");
        let sobras = std::fs::read_dir(destino.parent().unwrap())
            .unwrap()
            .count();
        assert_eq!(sobras, 1);
        let _ = std::fs::remove_dir_all(&base);
    }
}
