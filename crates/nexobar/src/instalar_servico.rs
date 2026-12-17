//! `nexobar instalar-servico` e `nexobar desinstalar-servico`: a unidade `systemd --user`
//! `nexobar.service` (Linux).
//!
//! ```text
//! nexobar instalar-servico [--imprimir | --verificar] [--sem-ativar]
//!                          [--telemetria-dir <pasta>] [--config-dir <pasta>]
//! nexobar desinstalar-servico [--imprimir]
//! ```
//!
//! `instalar-servico`:
//!
//! - Sem opção: grava `$XDG_CONFIG_HOME/systemd/user/nexobar.service` (padrão
//!   `~/.config/systemd/user`), roda `systemctl --user daemon-reload` e
//!   `systemctl --user enable --now nexobar.service`. Rodar de novo com o mesmo binário e as
//!   mesmas opções não muda nada (idempotente).
//! - Pasta fora do caminho de busca: o `systemd --user` só procura nas pastas do ambiente que
//!   ele próprio leu ao subir, que pode não ter o `XDG_CONFIG_HOME` desta chamada. A instalação
//!   pergunta ao gerenciador (`systemctl --user show --property=UnitPath`); se a pasta não está
//!   lá, roda `systemctl --user link <arquivo>` antes do `enable`. O `link` cria um
//!   symlink para o arquivo na pasta real do gerenciador, e o `disable` o desfaz. Se a pasta
//!   real já tem um arquivo comum com esse nome, o `systemctl` recusa e a instalação para com o
//!   erro dele: nada é sobrescrito.
//! - `--imprimir`: escreve a unidade na saída e não toca no sistema (vale em qualquer sistema).
//! - `--verificar`: sai com 0 se o arquivo instalado é igual ao que esta chamada geraria; com 1
//!   se falta ou difere. Não escreve nada.
//! - `--sem-ativar`: grava, vincula (se preciso) e recarrega o systemd, sem `enable --now`.
//! - `--telemetria-dir` e `--config-dir`: pastas absolutas que viram `TELEMETRIA_DIR` e
//!   `NEXOBAR_CONFIG` da unidade (a sombra do `telemetria.sh` roda assim, fora da pasta real).
//!
//! `desinstalar-servico`: se o gerenciador conhece a unidade, roda `systemctl --user stop` e
//! `disable` (que também desfaz o `link`); depois remove o arquivo da unidade e roda
//! `daemon-reload`. Rodar de novo, ou sem nada instalado, sai com 0. Não apaga a telemetria nem a
//! configuração. `--imprimir` mostra os passos e não toca no sistema.
//!
//! A unidade nunca toca nos serviços do `~/.agents` (`worker-telemetria`): o nome é outro.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

const NOME_DA_UNIDADE: &str = "nexobar.service";
const USO: &str = "uso: nexobar instalar-servico [--imprimir | --verificar] [--sem-ativar] [--telemetria-dir <pasta>] [--config-dir <pasta>]";
const USO_DESINSTALAR: &str = "uso: nexobar desinstalar-servico [--imprimir]";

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

/// Um comando `systemctl --user` com os argumentos já montados.
type Comando = Vec<String>;

fn comando(args: &[&str]) -> Comando {
    args.iter().map(ToString::to_string).collect()
}

/// Passos do `systemctl --user` da instalação. Com `vincular` (pasta fora do caminho de busca do
/// gerenciador), o `link` vem primeiro: sem ele o `enable` não acha a unidade. `enable --now` não
/// reinicia unidade já ativa: com a unidade mudada, o `restart` faz o processo ler o `ExecStart` e
/// o `Environment` novos.
fn passos(mudou: bool, sem_ativar: bool, vincular: Option<&Path>) -> Vec<Comando> {
    let mut v = Vec::new();
    if let Some(arquivo) = vincular {
        v.push(vec![
            "link".to_string(),
            arquivo.to_string_lossy().into_owned(),
        ]);
    }
    v.push(comando(&["daemon-reload"]));
    if !sem_ativar {
        v.push(comando(&["enable", "--now", NOME_DA_UNIDADE]));
        if mudou {
            v.push(comando(&["restart", NOME_DA_UNIDADE]));
        }
    }
    v
}

/// A pasta consta na lista `UnitPath` do gerenciador (nomes separados por espaço, sem escape: a
/// busca é por texto, com espaço nas pontas, para que uma pasta com espaço no nome ainda case).
fn no_caminho(unit_path: &str, pasta: &Path) -> bool {
    let Some(p) = pasta.to_str().map(|t| t.trim_end_matches('/')) else {
        return false;
    };
    !p.is_empty() && format!(" {} ", unit_path.trim()).contains(&format!(" {p} "))
}

/// O que o gerenciador sabe da unidade (`systemctl --user show`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Situacao {
    /// `LoadState` diferente de `not-found`: há unidade na memória do gerenciador (ativa ou não).
    carregada: bool,
    /// `UnitFileState` não vazio: há arquivo de unidade no caminho de busca (ou vinculado).
    com_arquivo: bool,
}

/// Lê a saída de `systemctl --user show --property=LoadState --property=UnitFileState <unidade>`
/// (linhas `CHAVE=valor`, em qualquer ordem). Propriedade ausente vale "não há".
fn situacao(saida: &str) -> Situacao {
    let valor = |chave: &str| {
        saida
            .lines()
            .find_map(|l| l.strip_prefix(chave).and_then(|r| r.strip_prefix('=')))
            .map_or("", str::trim)
    };
    Situacao {
        carregada: !matches!(valor("LoadState"), "" | "not-found"),
        com_arquivo: !valor("UnitFileState").is_empty(),
    }
}

/// O passo do sistema de arquivos da desinstalação ou um comando `systemctl --user`.
#[derive(Debug, PartialEq, Eq)]
enum PassoDeRemocao {
    Systemctl(Comando),
    RemoverArquivo(PathBuf),
}

/// Passos da desinstalação. `stop` e `disable` falham com unidade desconhecida ("not loaded",
/// "does not exist"); cada um roda só se o gerenciador conhece o que ele age (a unidade na
/// memória, o arquivo). O resto segue sempre, o que torna a desinstalação idempotente sem engolir
/// falha de verdade. O `disable` também desfaz o `link` da instalação.
fn plano_de_remocao(destino: &Path, s: Situacao) -> Vec<PassoDeRemocao> {
    let mut v = Vec::new();
    if s.carregada {
        v.push(PassoDeRemocao::Systemctl(comando(&[
            "stop",
            NOME_DA_UNIDADE,
        ])));
    }
    if s.com_arquivo {
        v.push(PassoDeRemocao::Systemctl(comando(&[
            "disable",
            NOME_DA_UNIDADE,
        ])));
    }
    v.push(PassoDeRemocao::RemoverArquivo(destino.to_path_buf()));
    v.push(PassoDeRemocao::Systemctl(comando(&["daemon-reload"])));
    v
}

/// Texto do `--imprimir` da desinstalação: todos os passos, sem consultar o sistema.
fn texto_do_plano(destino: &Path) -> String {
    let tudo = Situacao {
        carregada: true,
        com_arquivo: true,
    };
    let mut t = String::from(
        "# stop e disable só rodam se o systemd --user conhece a unidade (carregada, com arquivo).\n",
    );
    for p in plano_de_remocao(destino, tudo) {
        match p {
            PassoDeRemocao::Systemctl(c) => {
                t.push_str(&format!("systemctl --user {}\n", c.join(" ")));
            }
            PassoDeRemocao::RemoverArquivo(a) => {
                t.push_str(&format!("rm -f {}\n", a.display()));
            }
        }
    }
    t
}

fn pasta_das_unidades() -> Option<PathBuf> {
    let absoluta = |v: std::ffi::OsString| Some(PathBuf::from(v)).filter(|p| p.has_root());
    let base = match std::env::var_os("XDG_CONFIG_HOME").and_then(absoluta) {
        Some(b) => b,
        None => std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .and_then(absoluta)?
            .join(".config"),
    };
    Some(base.join("systemd").join("user"))
}

fn systemctl(args: &[String]) -> Result<(), String> {
    let s = Command::new("systemctl")
        .arg("--user")
        .args(args)
        .status()
        .map_err(|e| format!("systemctl não executou ({})", e.kind()))?;
    s.success()
        .then_some(())
        .ok_or_else(|| format!("systemctl --user {} falhou ({s})", args.join(" ")))
}

/// Saída de uma consulta `systemctl --user` (o erro do `systemctl` vai ao `stderr` do chamador).
fn systemctl_saida(args: &[&str]) -> Result<String, String> {
    let o = Command::new("systemctl")
        .arg("--user")
        .args(args)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("systemctl não executou ({})", e.kind()))?;
    if !o.status.success() {
        return Err(format!(
            "systemctl --user {} falhou ({}); o systemd --user precisa estar ativo na sessão",
            args.join(" "),
            o.status
        ));
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// `Some(arquivo)` se o gerenciador não procura unidades em `pasta`: só o `systemctl link` a faz
/// achar. A pergunta vai ao gerenciador vivo, não ao `XDG_CONFIG_HOME` desta chamada, porque o
/// problema é justamente os dois ambientes diferirem.
fn arquivo_a_vincular(pasta: &Path, destino: &Path) -> Result<Option<PathBuf>, String> {
    let caminho = systemctl_saida(&["show", "--property=UnitPath", "--value"])?;
    let achada = no_caminho(&caminho, pasta)
        || pasta
            .canonicalize()
            .is_ok_and(|real| no_caminho(&caminho, &real));
    Ok((!achada).then(|| destino.to_path_buf()))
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
    // Antes de gravar: sem gerenciador respondendo, nada fica pela metade.
    let vincular = match arquivo_a_vincular(&pasta, &destino) {
        Ok(v) => v,
        Err(m) => {
            eprintln!("nexobar instalar-servico: {m}");
            return ExitCode::FAILURE;
        }
    };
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
    if vincular.is_some() {
        println!(
            "{}: fora do caminho de busca do systemd --user; usando systemctl --user link",
            pasta.display()
        );
    }
    for p in &passos(mudou, o.sem_ativar, vincular.as_deref()) {
        if let Err(m) = systemctl(p) {
            eprintln!("nexobar instalar-servico: {m}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

/// Opções de `desinstalar-servico`: só `--imprimir`. Devolve se é para imprimir.
fn opcoes_de_remocao(args: &[String]) -> Result<bool, String> {
    let mut imprimir = false;
    for a in args {
        match a.as_str() {
            "--imprimir" => imprimir = true,
            _ => return Err(format!("opção desconhecida: {a}")),
        }
    }
    Ok(imprimir)
}

/// Remove o arquivo da unidade. Devolve `false` se ele já não existia.
fn remover(destino: &Path) -> std::io::Result<bool> {
    match std::fs::remove_file(destino) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

pub(crate) fn desinstalar(args: &[String]) -> ExitCode {
    let imprimir = match opcoes_de_remocao(args) {
        Ok(i) => i,
        Err(m) => {
            eprintln!("nexobar desinstalar-servico: {m}\n{USO_DESINSTALAR}");
            return ExitCode::from(2);
        }
    };
    if !imprimir && !cfg!(target_os = "linux") {
        eprintln!(
            "nexobar desinstalar-servico: o systemd --user só existe no Linux (use --imprimir)"
        );
        return ExitCode::from(2);
    }
    let Some(pasta) = pasta_das_unidades() else {
        eprintln!("nexobar desinstalar-servico: sem pasta de configuração (defina HOME)");
        return ExitCode::FAILURE;
    };
    let destino = pasta.join(NOME_DA_UNIDADE);
    if imprimir {
        print!("{}", texto_do_plano(&destino));
        return ExitCode::SUCCESS;
    }
    let sit = match systemctl_saida(&[
        "show",
        "--property=LoadState",
        "--property=UnitFileState",
        NOME_DA_UNIDADE,
    ]) {
        Ok(saida) => situacao(&saida),
        Err(m) => {
            eprintln!("nexobar desinstalar-servico: {m}");
            return ExitCode::FAILURE;
        }
    };
    if !sit.carregada && !sit.com_arquivo {
        println!("{NOME_DA_UNIDADE}: o systemd --user não conhece a unidade");
    }
    for passo in plano_de_remocao(&destino, sit) {
        match passo {
            PassoDeRemocao::Systemctl(c) => {
                if let Err(m) = systemctl(&c) {
                    eprintln!("nexobar desinstalar-servico: {m}");
                    return ExitCode::FAILURE;
                }
            }
            PassoDeRemocao::RemoverArquivo(a) => match remover(&a) {
                Ok(removido) => println!(
                    "{}: {}",
                    a.display(),
                    if removido {
                        "removida"
                    } else {
                        "já não existia"
                    }
                ),
                Err(e) => {
                    eprintln!(
                        "nexobar desinstalar-servico: não removeu a unidade ({})",
                        e.kind()
                    );
                    return ExitCode::FAILURE;
                }
            },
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
        let u = unidade(Path::new("/srv/u/.local/bin/nexobar"), None, None).unwrap();
        assert_eq!(
            u,
            "[Unit]\nDescription=NexoBar: serviço de telemetria\n\n[Service]\nType=simple\nExecStart=\"/srv/u/.local/bin/nexobar\" servico\nEnvironment=PATH=%h/.local/bin:%h/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\nRestart=always\nRestartSec=5\nRestartPreventExitStatus=2 3\nNoNewPrivileges=yes\n\n[Install]\nWantedBy=default.target\n"
        );
    }

    #[test]
    fn passos_conforme_mudanca_e_ativacao() {
        let u = NOME_DA_UNIDADE;
        let recarregar = comando(&["daemon-reload"]);
        let ativar = comando(&["enable", "--now", u]);
        let reiniciar = comando(&["restart", u]);
        assert_eq!(
            passos(false, false, None),
            vec![recarregar.clone(), ativar.clone()]
        );
        assert_eq!(
            passos(true, false, None),
            vec![recarregar.clone(), ativar, reiniciar]
        );
        assert_eq!(passos(true, true, None), vec![recarregar.clone()]);
        assert_eq!(passos(false, true, None), vec![recarregar]);
    }

    #[test]
    fn pasta_fora_do_caminho_vincula_antes_de_recarregar_e_ativar() {
        let arquivo = Path::new("/tmp/xdg/systemd/user/nexobar.service");
        let u = NOME_DA_UNIDADE;
        let vincular = comando(&["link", "/tmp/xdg/systemd/user/nexobar.service"]);
        assert_eq!(
            passos(true, false, Some(arquivo)),
            vec![
                vincular.clone(),
                comando(&["daemon-reload"]),
                comando(&["enable", "--now", u]),
                comando(&["restart", u]),
            ]
        );
        // Sem ativar, a unidade ainda precisa ficar visível ao gerenciador.
        assert_eq!(
            passos(false, true, Some(arquivo)),
            vec![vincular, comando(&["daemon-reload"])]
        );
    }

    #[test]
    fn no_caminho_compara_pastas_inteiras() {
        let lista = "/srv/u/.config/systemd/user.control /run/user/1000/systemd/transient \
                     /srv/u/.config/systemd/user /etc/systemd/user /usr/lib/systemd/user\n";
        assert!(no_caminho(lista, Path::new("/srv/u/.config/systemd/user")));
        assert!(no_caminho(lista, Path::new("/srv/u/.config/systemd/user/")));
        assert!(no_caminho(lista, Path::new("/etc/systemd/user")));
        // Prefixo e sufixo de outra pasta não casam.
        assert!(!no_caminho(lista, Path::new("/srv/u/.config/systemd")));
        assert!(!no_caminho(
            lista,
            Path::new("/tmp/srv/u/.config/systemd/user")
        ));
        assert!(!no_caminho(lista, Path::new("/tmp/xdg/systemd/user")));
        assert!(!no_caminho("", Path::new("/etc/systemd/user")));
        assert!(!no_caminho(lista, Path::new("")));
        assert!(!no_caminho(lista, Path::new("/")));
        // Nome com espaço (o gerenciador não faz escape).
        let com_espaco = "/srv/a b/.config/systemd/user /etc/systemd/user";
        assert!(no_caminho(
            com_espaco,
            Path::new("/srv/a b/.config/systemd/user")
        ));
    }

    #[test]
    fn situacao_le_as_duas_propriedades_em_qualquer_ordem() {
        let linkada = situacao("UnitFileState=linked\nLoadState=loaded\n");
        assert_eq!(
            linkada,
            Situacao {
                carregada: true,
                com_arquivo: true
            }
        );
        let ausente = situacao("LoadState=not-found\nUnitFileState=\n");
        assert_eq!(
            ausente,
            Situacao {
                carregada: false,
                com_arquivo: false
            }
        );
        // Carregada na memória, sem arquivo (apagado sem `daemon-reload`).
        let orfa = situacao("LoadState=loaded\nUnitFileState=\n");
        assert_eq!(
            orfa,
            Situacao {
                carregada: true,
                com_arquivo: false
            }
        );
        assert_eq!(situacao(""), ausente);
    }

    #[test]
    fn remocao_so_age_sobre_o_que_o_gerenciador_conhece() {
        let destino = Path::new("/tmp/xdg/systemd/user/nexobar.service");
        let u = NOME_DA_UNIDADE;
        let remover = PassoDeRemocao::RemoverArquivo(destino.to_path_buf());
        let recarregar = PassoDeRemocao::Systemctl(comando(&["daemon-reload"]));
        let tudo = Situacao {
            carregada: true,
            com_arquivo: true,
        };
        assert_eq!(
            plano_de_remocao(destino, tudo),
            vec![
                PassoDeRemocao::Systemctl(comando(&["stop", u])),
                PassoDeRemocao::Systemctl(comando(&["disable", u])),
                remover,
                recarregar,
            ]
        );
        let nada = Situacao {
            carregada: false,
            com_arquivo: false,
        };
        let sem_nada = plano_de_remocao(destino, nada);
        assert_eq!(sem_nada.len(), 2, "só remover e recarregar: {sem_nada:?}");
        let orfa = Situacao {
            carregada: true,
            com_arquivo: false,
        };
        assert_eq!(plano_de_remocao(destino, orfa).len(), 3);
    }

    #[test]
    fn imprimir_a_remocao_mostra_todos_os_passos_sem_tocar_em_nada() {
        let t = texto_do_plano(Path::new("/tmp/xdg/systemd/user/nexobar.service"));
        let comandos: Vec<&str> = t.lines().filter(|l| !l.starts_with('#')).collect();
        assert_eq!(
            comandos,
            [
                "systemctl --user stop nexobar.service",
                "systemctl --user disable nexobar.service",
                "rm -f /tmp/xdg/systemd/user/nexobar.service",
                "systemctl --user daemon-reload",
            ]
        );
    }

    #[test]
    fn opcoes_da_remocao() {
        assert_eq!(opcoes_de_remocao(&[]), Ok(false));
        assert_eq!(opcoes_de_remocao(&s(&["--imprimir"])), Ok(true));
        assert!(opcoes_de_remocao(&s(&["--verificar"])).is_err());
        assert!(opcoes_de_remocao(&s(&["--imprimir", "x"])).is_err());
    }

    #[test]
    fn remover_a_unidade_e_idempotente() {
        let base = std::env::temp_dir().join(format!("nexobar-remover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let destino = base.join("systemd").join("user").join(NOME_DA_UNIDADE);
        assert!(!remover(&destino).unwrap(), "pasta inexistente");
        assert!(gravar(&destino, "a\n").unwrap());
        assert!(remover(&destino).unwrap());
        assert!(!destino.exists());
        assert!(!remover(&destino).unwrap(), "segunda vez");
        let _ = std::fs::remove_dir_all(&base);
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
