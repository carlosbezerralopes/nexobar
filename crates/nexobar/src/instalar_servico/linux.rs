//! A unidade `systemd --user` `nexobar-telemetria.service` (Linux).
//!
//! Este módulo só gera o texto da unidade e monta os planos de instalação e de remoção como
//! listas de [`Passo`]. Quem toca o sistema é o executor de `instalar_servico.rs`; por isso os
//! planos se testam em qualquer sistema, sem `systemctl`.
//!
//! O `systemd --user` tem um espaço de nomes só por usuário: o nome antigo (`nexobar.service`)
//! e o novo valem para qualquer `XDG_CONFIG_HOME`. A migração para e desabilita o nome antigo
//! antes de ativar o novo, porque os dois rodariam `nexobar servico` com a mesma
//! `servico.lock`: o segundo sairia com 3, e `RestartPreventExitStatus=2 3` o deixaria morto.

use super::{Comando, Passo, comando};
use std::path::{Path, PathBuf};

/// O nome da unidade (decisão D1: o nome contém "telemetria").
pub(super) const UNIDADE: &str = "nexobar-telemetria.service";
/// O nome que o serviço tinha antes da D1.
pub(super) const UNIDADE_ANTIGA: &str = "nexobar.service";

/// Texto entre aspas duplas para o `systemd`: `%` (especificador) vira `%%`; em `ExecStart=`
/// (`exec`), `$` (variável) vira `$$`, o que `Environment=` não expande. Aspas, barra invertida
/// e controles não têm escape seguro aqui: o chamador recusa o caminho.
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
pub(super) fn unidade(
    executavel: &Path,
    telemetria_dir: Option<&Path>,
    config_dir: Option<&Path>,
) -> Result<String, String> {
    let mut u = String::new();
    u.push_str(
        "[Unit]\nDescription=NexoBar Telemetria: serviço de telemetria da máquina\n\n[Service]\nType=simple\n",
    );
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

/// As atribuições `CHAVE=valor` de uma linha `Environment=`: cada uma entre aspas duplas (a forma
/// que este instalador grava) ou solta, separada por espaço (a forma comum à mão). Os
/// especificadores (`%%`, `%h`) seguem crus: [`resolver_especificadores`] os resolve.
fn atribuicoes(resto: &str) -> Vec<String> {
    let mut v = Vec::new();
    let mut r = resto.trim();
    while !r.is_empty() {
        let (item, fim) = match r.strip_prefix('"') {
            Some(aberto) => match aberto.find('"') {
                Some(i) => (&aberto[..i], &aberto[i + 1..]),
                None => break,
            },
            None => match r.find(char::is_whitespace) {
                Some(i) => (&r[..i], &r[i..]),
                None => (r, ""),
            },
        };
        v.push(item.to_string());
        r = fim.trim_start();
    }
    v
}

/// Resolve os especificadores do `systemd` num valor de `Environment=` lido do arquivo: `%%` vira
/// `%` e `%h` vira a home do usuário (a unidade gravada por este instalador usa `%h` no `PATH`).
/// Qualquer outro especificador, ou `%h` sem home, não tem valor conhecido: `None`.
fn resolver_especificadores(valor: &str, home: Option<&Path>) -> Option<String> {
    let mut r = String::new();
    let mut cs = valor.chars();
    while let Some(c) = cs.next() {
        if c != '%' {
            r.push(c);
            continue;
        }
        match cs.next()? {
            '%' => r.push('%'),
            'h' => r.push_str(home?.to_str()?),
            _ => return None,
        }
    }
    Some(r)
}

/// As pastas `TELEMETRIA_DIR` e `NEXOBAR_CONFIG` de uma unidade já gravada, na ordem
/// `(telemetria, config)`. A reinstalação e a migração as herdam quando a chamada não traz as
/// opções: sem isso, uma unidade que roda numa pasta de teste passaria a gravar na pasta real.
/// `%%` e `%h` (home) são resolvidos; só caminho absoluto vale, e valor com outro especificador
/// não é herdado.
pub(super) fn ambiente_da_unidade(
    texto: &str,
    home: Option<&Path>,
) -> (Option<PathBuf>, Option<PathBuf>) {
    let todas: Vec<String> = texto
        .lines()
        .filter_map(|l| l.trim().strip_prefix("Environment="))
        .flat_map(atribuicoes)
        .collect();
    let valor = |chave: &str| {
        todas.iter().rev().find_map(|a| {
            let bruto = a.strip_prefix(chave)?.strip_prefix('=')?;
            let caminho = resolver_especificadores(bruto, home)?;
            caminho.starts_with('/').then(|| PathBuf::from(caminho))
        })
    };
    (valor("TELEMETRIA_DIR"), valor("NEXOBAR_CONFIG"))
}

/// As atribuições de `Environment=` como o `systemctl show` as imprime: cada uma solta ou entre
/// aspas duplas (o que ele faz com espaço, aspas, barra invertida, crase e `$`, escapados por
/// barra invertida). Os especificadores já vêm resolvidos: `%%` não existe mais.
fn atribuicoes_do_show(resto: &str) -> Vec<String> {
    let mut v = Vec::new();
    let mut atual = String::new();
    let mut aberto = false;
    let mut tem_item = false;
    let mut cs = resto.chars();
    while let Some(c) = cs.next() {
        match c {
            '"' => {
                aberto = !aberto;
                tem_item = true;
            }
            '\\' if aberto => {
                if let Some(proximo) = cs.next() {
                    atual.push(proximo);
                }
            }
            c if c.is_whitespace() && !aberto => {
                if tem_item {
                    v.push(std::mem::take(&mut atual));
                    tem_item = false;
                }
            }
            c => {
                atual.push(c);
                tem_item = true;
            }
        }
    }
    if tem_item {
        v.push(atual);
    }
    v
}

/// O que o gerenciador sabe da unidade que o arquivo da pasta atual não mostra: a unidade pode
/// vir de outra pasta (vinculada por `link`) e ter drop-ins.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Visao {
    /// `FragmentPath`: o arquivo que o gerenciador carregou (o link, se a unidade foi vinculada).
    pub(super) fragmento: Option<PathBuf>,
    /// `DropInPaths`, como o gerenciador o imprime (lista separada por espaço).
    pub(super) drop_ins: Option<String>,
    /// `(TELEMETRIA_DIR, NEXOBAR_CONFIG)` do `Environment` efetivo: a unidade e os drop-ins já
    /// somados, com a regra do gerenciador (a última atribuição vale; `Environment=` vazio zera).
    pub(super) ambiente: (Option<PathBuf>, Option<PathBuf>),
}

/// Lê a saída de `systemctl --user show` pedida por [`args_de_situacao`].
pub(super) fn visao(saida: &str) -> Visao {
    let valor = |chave: &str| {
        saida
            .lines()
            .find_map(|l| l.strip_prefix(chave).and_then(|r| r.strip_prefix('=')))
            .map(str::trim)
            .filter(|v| !v.is_empty())
    };
    let todas = valor("Environment")
        .map(atribuicoes_do_show)
        .unwrap_or_default();
    let pasta = |chave: &str| {
        todas.iter().rev().find_map(|a| {
            let caminho = a.strip_prefix(chave)?.strip_prefix('=')?;
            caminho.starts_with('/').then(|| PathBuf::from(caminho))
        })
    };
    Visao {
        fragmento: valor("FragmentPath").map(PathBuf::from),
        drop_ins: valor("DropInPaths").map(str::to_string),
        ambiente: (pasta("TELEMETRIA_DIR"), pasta("NEXOBAR_CONFIG")),
    }
}

/// O binário da primeira linha `ExecStart=` de uma unidade: o primeiro item, entre aspas duplas
/// (a forma que este instalador grava, com `%%` e `$$`) ou solto. Só caminho absoluto vale.
pub(super) fn binario_da_unidade(texto: &str) -> Option<PathBuf> {
    let resto = texto
        .lines()
        .find_map(|l| l.trim().strip_prefix("ExecStart="))?
        .trim_start_matches(['@', '-', ':', '+', '!'])
        .trim();
    let (caminho, escapes) = match resto.strip_prefix('"') {
        Some(aberto) => (&aberto[..aberto.find('"')?], true),
        None => (resto.split_whitespace().next()?, false),
    };
    let caminho = if escapes {
        caminho.replace("%%", "%").replace("$$", "$")
    } else {
        caminho.to_string()
    };
    caminho.starts_with('/').then(|| PathBuf::from(caminho))
}

/// A pasta consta na lista `UnitPath` do gerenciador (nomes separados por espaço, sem escape: a
/// busca é por texto, com espaço nas pontas, para que uma pasta com espaço no nome ainda case).
pub(super) fn no_caminho(unit_path: &str, pasta: &Path) -> bool {
    let Some(p) = pasta.to_str().map(|t| t.trim_end_matches('/')) else {
        return false;
    };
    !p.is_empty() && format!(" {} ", unit_path.trim()).contains(&format!(" {p} "))
}

/// O que o gerenciador sabe da unidade (`systemctl --user show`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Situacao {
    /// `LoadState` diferente de `not-found`: há unidade na memória do gerenciador (ativa ou não).
    pub(super) carregada: bool,
    /// `UnitFileState` não vazio: há arquivo de unidade no caminho de busca (ou vinculado).
    pub(super) com_arquivo: bool,
}

impl Situacao {
    pub(super) const TUDO: Self = Self {
        carregada: true,
        com_arquivo: true,
    };
}

/// Lê a saída de `systemctl --user show --property=LoadState --property=UnitFileState <unidade>`
/// (linhas `CHAVE=valor`, em qualquer ordem). Propriedade ausente vale "não há".
pub(super) fn situacao(saida: &str) -> Situacao {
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

/// Uma unidade que a desinstalação ou a migração trata: o arquivo e o que o gerenciador sabe dela.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Existente {
    pub(super) nome: &'static str,
    pub(super) arquivo: PathBuf,
    pub(super) situacao: Situacao,
    /// O arquivo existe na pasta das unidades (a pasta de `XDG_CONFIG_HOME`).
    pub(super) no_disco: bool,
}

impl Existente {
    /// Há algo a desfazer: a unidade está na memória, tem arquivo no caminho de busca ou no disco.
    fn presente(&self) -> bool {
        self.situacao.carregada || self.situacao.com_arquivo || self.no_disco
    }
}

/// Passos que desfazem uma unidade. `stop` e `disable` falham com unidade desconhecida ("not
/// loaded", "does not exist"); cada um roda só se o gerenciador conhece o que ele age (a unidade
/// na memória, o arquivo). Remover o arquivo segue sempre, o que torna o plano idempotente sem
/// engolir falha de verdade. O `disable` também desfaz o `link` da instalação.
fn passos_de_remocao(u: &Existente) -> Vec<Passo> {
    let mut v = Vec::new();
    if u.situacao.carregada {
        v.push(Passo::Systemctl(comando(&["stop", u.nome])));
    }
    if u.situacao.com_arquivo {
        v.push(Passo::Systemctl(comando(&["disable", u.nome])));
    }
    v.push(Passo::Remover(u.arquivo.clone()));
    v
}

/// Plano da desinstalação: as duas unidades (nova e antiga), depois os binários instalados
/// (`super::binarios_a_remover`), depois um só `daemon-reload`. Não toca na telemetria nem na
/// configuração.
pub(super) fn plano_de_remocao(unidades: &[Existente], binarios: &[PathBuf]) -> Vec<Passo> {
    let mut v: Vec<Passo> = unidades.iter().flat_map(passos_de_remocao).collect();
    v.extend(binarios.iter().cloned().map(Passo::Remover));
    v.push(Passo::Systemctl(comando(&["daemon-reload"])));
    v
}

/// Tudo que o plano de instalação precisa saber, já lido do sistema.
#[derive(Debug)]
pub(super) struct Instalacao<'a> {
    /// O executável em uso (origem da cópia).
    pub(super) executavel: &'a Path,
    pub(super) bin_destino: &'a Path,
    pub(super) bin_em_dia: bool,
    pub(super) destino: &'a Path,
    pub(super) texto: &'a str,
    pub(super) unidade_em_dia: bool,
    /// A unidade do nome antigo, se houver algo dela.
    pub(super) antiga: Existente,
    /// `Some(arquivo)` se o gerenciador não procura unidades na pasta: só o `link` a faz achar.
    pub(super) vincular: Option<&'a Path>,
    pub(super) sem_ativar: bool,
}

/// Passos da instalação, nesta ordem: (1) copia o binário; (2) grava a unidade; (3) `link`, se a
/// pasta está fora do caminho de busca; (4) desfaz o nome antigo, se existir (`stop`, `disable`,
/// remoção do arquivo); (5) `daemon-reload`; (6) sem binário nem unidade mudados, `enable --now`;
/// com algum deles mudado, `enable` (sem `--now`) seguido de `restart`. `enable --now` não
/// reinicia unidade já ativa, e só o `restart` faz o processo ler o `ExecStart` e o `Environment`
/// novos. O `restart` também inicia unidade parada, então o `--now` seria um início a mais, e o
/// log registraria "serviço iniciado" duas vezes. O nome antigo só sai depois de o novo estar
/// gravado e vinculado: um disco cheio ou um `link` recusado deixam o antigo intacto, e as duas
/// unidades nunca ficam ativas juntas (a antiga para antes do `enable` da nova). Sem nada mudado e
/// sem nome antigo, o plano só recarrega e ativa (idempotente).
pub(super) fn plano_de_instalacao(i: &Instalacao<'_>) -> Vec<Passo> {
    let mut v = Vec::new();
    if !i.bin_em_dia {
        v.push(Passo::InstalarBinario {
            origem: i.executavel.to_path_buf(),
            destino: i.bin_destino.to_path_buf(),
        });
    }
    if !i.unidade_em_dia {
        v.push(Passo::Gravar {
            destino: i.destino.to_path_buf(),
            conteudo: i.texto.to_string(),
        });
    }
    if let Some(arquivo) = i.vincular {
        v.push(Passo::Systemctl(vec![
            "link".to_string(),
            arquivo.to_string_lossy().into_owned(),
        ]));
    }
    if i.antiga.presente() {
        v.extend(passos_de_remocao(&i.antiga));
    }
    v.push(Passo::Systemctl(comando(&["daemon-reload"])));
    if !i.sem_ativar {
        if i.bin_em_dia && i.unidade_em_dia {
            v.push(Passo::Systemctl(comando(&["enable", "--now", UNIDADE])));
        } else {
            v.push(Passo::Systemctl(comando(&["enable", UNIDADE])));
            v.push(Passo::Systemctl(comando(&["restart", UNIDADE])));
        }
    }
    v
}

/// Argumentos de `systemctl --user show` que `situacao` e `visao` leem: uma só consulta responde
/// se o gerenciador conhece a unidade, de onde ela vem, se tem drop-in e com que ambiente roda.
pub(super) fn args_de_situacao(nome: &str) -> Comando {
    comando(&[
        "show",
        "--property=LoadState",
        "--property=UnitFileState",
        "--property=FragmentPath",
        "--property=DropInPaths",
        "--property=Environment",
        nome,
    ])
}

#[cfg(test)]
mod testes {
    use super::*;

    fn s(v: &[&str]) -> Comando {
        comando(v)
    }

    fn sc(args: &[&str]) -> Passo {
        Passo::Systemctl(comando(args))
    }

    const NOVO: &str = "nexobar-telemetria.service";
    const ANTIGO: &str = "nexobar.service";

    fn existente(
        nome: &'static str,
        carregada: bool,
        com_arquivo: bool,
        no_disco: bool,
    ) -> Existente {
        Existente {
            nome,
            arquivo: PathBuf::from("/tmp/xdg/systemd/user").join(nome),
            situacao: Situacao {
                carregada,
                com_arquivo,
            },
            no_disco,
        }
    }

    fn antiga_ausente() -> Existente {
        existente(ANTIGO, false, false, false)
    }

    fn instalacao<'a>(
        texto: &'a str,
        bin: &'a Path,
        destino: &'a Path,
        antiga: Existente,
    ) -> Instalacao<'a> {
        Instalacao {
            executavel: Path::new("/src/target/debug/nexobar"),
            bin_destino: bin,
            bin_em_dia: false,
            destino,
            texto,
            unidade_em_dia: false,
            antiga,
            vincular: None,
            sem_ativar: false,
        }
    }

    #[test]
    fn unidade_basica() {
        let u = unidade(
            Path::new("/srv/u/.local/bin/nexobar-telemetria"),
            None,
            None,
        )
        .unwrap();
        assert_eq!(
            u,
            "[Unit]\nDescription=NexoBar Telemetria: serviço de telemetria da máquina\n\n[Service]\nType=simple\nExecStart=\"/srv/u/.local/bin/nexobar-telemetria\" servico\nEnvironment=PATH=%h/.local/bin:%h/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\nRestart=always\nRestartSec=5\nRestartPreventExitStatus=2 3\nNoNewPrivileges=yes\n\n[Install]\nWantedBy=default.target\n"
        );
    }

    #[test]
    fn instalacao_nova_copia_grava_recarrega_ativa_e_reinicia() {
        let (bin, dest) = (
            Path::new("/b/nexobar-telemetria"),
            Path::new("/tmp/xdg/systemd/user/nexobar-telemetria.service"),
        );
        let i = instalacao("u\n", bin, dest, antiga_ausente());
        assert_eq!(
            plano_de_instalacao(&i),
            vec![
                Passo::InstalarBinario {
                    origem: PathBuf::from("/src/target/debug/nexobar"),
                    destino: bin.to_path_buf()
                },
                Passo::Gravar {
                    destino: dest.to_path_buf(),
                    conteudo: "u\n".into()
                },
                sc(&["daemon-reload"]),
                sc(&["enable", NOVO]),
                sc(&["restart", NOVO]),
            ]
        );
    }

    #[test]
    fn reinstalacao_em_dia_so_recarrega_e_ativa_sem_reiniciar() {
        let (bin, dest) = (
            Path::new("/b/nexobar-telemetria"),
            Path::new("/tmp/xdg/systemd/user/nexobar-telemetria.service"),
        );
        let mut i = instalacao("u\n", bin, dest, antiga_ausente());
        i.bin_em_dia = true;
        i.unidade_em_dia = true;
        assert_eq!(
            plano_de_instalacao(&i),
            vec![sc(&["daemon-reload"]), sc(&["enable", "--now", NOVO])]
        );
        // Binário novo com a unidade igual: precisa reiniciar para executar o binário novo, e o
        // `enable` não leva `--now`, que iniciaria a unidade antes do `restart`.
        i.bin_em_dia = false;
        let p = plano_de_instalacao(&i);
        assert!(matches!(p[0], Passo::InstalarBinario { .. }));
        assert!(p.contains(&sc(&["enable", NOVO])));
        assert!(!p.contains(&sc(&["enable", "--now", NOVO])));
        assert_eq!(p.last(), Some(&sc(&["restart", NOVO])));
        // Unidade nova com o binário igual: idem.
        i.bin_em_dia = true;
        i.unidade_em_dia = false;
        assert_eq!(
            plano_de_instalacao(&i).last(),
            Some(&sc(&["restart", NOVO]))
        );
    }

    #[test]
    fn sem_ativar_nao_ativa_nem_reinicia() {
        let (bin, dest) = (Path::new("/b/x"), Path::new("/d/x.service"));
        let mut i = instalacao("u\n", bin, dest, antiga_ausente());
        i.sem_ativar = true;
        let p = plano_de_instalacao(&i);
        assert_eq!(p.last(), Some(&sc(&["daemon-reload"])));
        assert!(
            !p.iter()
                .any(|x| matches!(x, Passo::Systemctl(c) if c[0] == "enable" || c[0] == "restart"))
        );
    }

    #[test]
    fn pasta_fora_do_caminho_vincula_antes_de_recarregar_e_ativar() {
        let arquivo = Path::new("/tmp/xdg/systemd/user/nexobar-telemetria.service");
        let bin = Path::new("/b/x");
        let mut i = instalacao("u\n", bin, arquivo, antiga_ausente());
        i.bin_em_dia = true;
        i.vincular = Some(arquivo);
        assert_eq!(
            plano_de_instalacao(&i),
            vec![
                Passo::Gravar {
                    destino: arquivo.to_path_buf(),
                    conteudo: "u\n".into()
                },
                sc(&["link", "/tmp/xdg/systemd/user/nexobar-telemetria.service"]),
                sc(&["daemon-reload"]),
                sc(&["enable", NOVO]),
                sc(&["restart", NOVO]),
            ]
        );
        // Sem ativar, a unidade ainda precisa ficar visível ao gerenciador.
        i.sem_ativar = true;
        let p = plano_de_instalacao(&i);
        assert_eq!(
            p[1],
            sc(&["link", "/tmp/xdg/systemd/user/nexobar-telemetria.service"])
        );
        assert_eq!(p.last(), Some(&sc(&["daemon-reload"])));
    }

    #[test]
    fn migracao_grava_o_novo_antes_de_desfazer_o_antigo_e_o_desfaz_antes_de_ativar() {
        let (bin, dest) = (
            Path::new("/b/nexobar-telemetria"),
            Path::new("/tmp/xdg/systemd/user/nexobar-telemetria.service"),
        );
        let antiga = existente(ANTIGO, true, true, true);
        let arquivo_antigo = antiga.arquivo.clone();
        let mut i = instalacao("u\n", bin, dest, antiga);
        let vinculo = Path::new("/tmp/xdg/systemd/user/nexobar-telemetria.service");
        i.vincular = Some(vinculo);
        let p = plano_de_instalacao(&i);
        let pos = |f: &dyn Fn(&Passo) -> bool| p.iter().position(f).unwrap();
        let copiar = pos(&|x| matches!(x, Passo::InstalarBinario { .. }));
        let gravar = pos(&|x| matches!(x, Passo::Gravar { .. }));
        let vincular = pos(&|x| matches!(x, Passo::Systemctl(c) if c[0] == "link"));
        let parar = pos(&|x| *x == sc(&["stop", ANTIGO]));
        let desabilitar = pos(&|x| *x == sc(&["disable", ANTIGO]));
        let remover = pos(&|x| *x == Passo::Remover(arquivo_antigo.clone()));
        let recarregar = pos(&|x| *x == sc(&["daemon-reload"]));
        let ativar = pos(&|x| *x == sc(&["enable", NOVO]));
        assert!(
            copiar < gravar
                && gravar < vincular
                && vincular < parar
                && parar < desabilitar
                && desabilitar < remover
                && remover < recarregar
                && recarregar < ativar,
            "{p:?}"
        );
        // Só o arquivo antigo no disco, sem o gerenciador conhecer: remove o arquivo e nada mais.
        let so_arquivo = instalacao("u\n", bin, dest, existente(ANTIGO, false, false, true));
        let p = plano_de_instalacao(&so_arquivo);
        assert!(
            matches!(&p[2], Passo::Remover(a) if a.ends_with(ANTIGO)),
            "{p:?}"
        );
        assert!(
            !p.iter()
                .any(|x| *x == sc(&["stop", ANTIGO]) || *x == sc(&["disable", ANTIGO]))
        );
    }

    #[test]
    fn nome_antigo_ausente_nao_gera_passo_de_migracao() {
        let (bin, dest) = (Path::new("/b/x"), Path::new("/d/x.service"));
        let i = instalacao("u\n", bin, dest, antiga_ausente());
        let p = plano_de_instalacao(&i);
        assert!(!p.iter().any(|x| matches!(x, Passo::Remover(_))), "{p:?}");
        assert!(
            !p.iter()
                .any(|x| matches!(x, Passo::Systemctl(c) if c.iter().any(|a| a == ANTIGO)))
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
        assert_eq!(linkada, Situacao::TUDO);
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
    fn remocao_trata_os_dois_nomes_e_so_age_sobre_o_que_o_gerenciador_conhece() {
        let bin = Path::new("/b/nexobar-telemetria");
        let nova = existente(NOVO, true, true, true);
        let antiga = existente(ANTIGO, true, true, true);
        let (a_nova, a_antiga) = (nova.arquivo.clone(), antiga.arquivo.clone());
        let bin = &[bin.to_path_buf()][..];
        assert_eq!(
            plano_de_remocao(&[nova, antiga], bin),
            vec![
                sc(&["stop", NOVO]),
                sc(&["disable", NOVO]),
                Passo::Remover(a_nova),
                sc(&["stop", ANTIGO]),
                sc(&["disable", ANTIGO]),
                Passo::Remover(a_antiga),
                Passo::Remover(bin[0].clone()),
                sc(&["daemon-reload"]),
            ]
        );
        // Nada conhecido pelo gerenciador: só remove os arquivos e o binário, e recarrega.
        let nada = |n| existente(n, false, false, false);
        let p = plano_de_remocao(&[nada(NOVO), nada(ANTIGO)], bin);
        assert_eq!(p.len(), 4, "{p:?}");
        assert!(
            !p.iter()
                .any(|x| matches!(x, Passo::Systemctl(c) if c[0] == "stop" || c[0] == "disable"))
        );
        // Carregada sem arquivo (apagado sem `daemon-reload`): para, mas não desabilita.
        let orfa = plano_de_remocao(&[existente(NOVO, true, false, false)], bin);
        assert_eq!(orfa.len(), 4);
        assert_eq!(orfa[0], sc(&["stop", NOVO]));
    }

    #[test]
    fn ambiente_da_unidade_antiga_vira_opcao_herdada() {
        let u = unidade(
            Path::new("/b/nexobar"),
            Some(Path::new("/t/a b%/c$d")),
            Some(Path::new("/t/cfg")),
        )
        .unwrap();
        let (tel, cfg) = ambiente_da_unidade(&u, None);
        assert_eq!(tel, Some(PathBuf::from("/t/a b%/c$d")));
        assert_eq!(cfg, Some(PathBuf::from("/t/cfg")));
        let sem = unidade(Path::new("/b/nexobar"), None, None).unwrap();
        assert_eq!(ambiente_da_unidade(&sem, None), (None, None));
        // Unidade escrita à mão: sem aspas, várias atribuições na mesma linha, a última vale.
        let a_mao = "[Service]\nEnvironment=TELEMETRIA_DIR=/t/a NEXOBAR_CONFIG=/t/c\nEnvironment=TELEMETRIA_DIR=/t/b\n";
        assert_eq!(
            ambiente_da_unidade(a_mao, None),
            (Some(PathBuf::from("/t/b")), Some(PathBuf::from("/t/c")))
        );
        // Ambiente com caminho relativo ou outra variável não é herdado.
        let estranha = "Environment=\"TELEMETRIA_DIR=rel\"\nEnvironment=\"OUTRA=/x\"\n";
        assert_eq!(ambiente_da_unidade(estranha, None), (None, None));
    }

    #[test]
    fn ambiente_da_unidade_resolve_h_e_percentual() {
        let h = Some(Path::new("/h/u"));
        let tel = |t: &str, home: Option<&Path>| ambiente_da_unidade(t, home).0;
        assert_eq!(
            tel("Environment=\"TELEMETRIA_DIR=%h/tel\"\n", h),
            Some(PathBuf::from("/h/u/tel"))
        );
        assert_eq!(
            tel("Environment=TELEMETRIA_DIR=%h/tel\n", h),
            Some(PathBuf::from("/h/u/tel"))
        );
        // `%%h` é o texto `%h`, não a home; o resultado não é absoluto.
        assert_eq!(tel("Environment=\"TELEMETRIA_DIR=%%h/x\"\n", h), None);
        assert_eq!(
            tel("Environment=\"TELEMETRIA_DIR=/t/100%%/tel\"\n", h),
            Some(PathBuf::from("/t/100%/tel"))
        );
        // Outro especificador, ou `%h` sem home, não tem valor conhecido.
        assert_eq!(tel("Environment=\"TELEMETRIA_DIR=%u/x\"\n", h), None);
        assert_eq!(tel("Environment=\"TELEMETRIA_DIR=%h/x\"\n", None), None);
        assert_eq!(tel("Environment=\"TELEMETRIA_DIR=/t/x%\"\n", h), None);
        // A unidade que este instalador grava volta inteira, com a home resolvida só onde há `%h`.
        let u = unidade(Path::new("/b/x"), Some(Path::new("/t/100%/tel")), None).unwrap();
        assert_eq!(
            ambiente_da_unidade(&u, h).0,
            Some(PathBuf::from("/t/100%/tel"))
        );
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
        assert_eq!(
            args_de_situacao(NOVO),
            s(&[
                "show",
                "--property=LoadState",
                "--property=UnitFileState",
                "--property=FragmentPath",
                "--property=DropInPaths",
                "--property=Environment",
                NOVO
            ])
        );
    }

    #[test]
    fn atribuicoes_do_show_le_solta_e_entre_aspas_com_escapes() {
        // Saída real do systemd 255: valor com espaço entre aspas, `$` escapado, `%%` já resolvido.
        let real = "PATH=/usr/local/bin:/usr/bin \"TELEMETRIA_DIR=/tmp/a b%c\\$d\" NEXOBAR_CONFIG=/tmp/cfg-x";
        assert_eq!(
            atribuicoes_do_show(real),
            [
                "PATH=/usr/local/bin:/usr/bin",
                "TELEMETRIA_DIR=/tmp/a b%c$d",
                "NEXOBAR_CONFIG=/tmp/cfg-x"
            ]
        );
        assert!(atribuicoes_do_show("").is_empty());
        assert!(atribuicoes_do_show("   ").is_empty());
        // Aspas e barra invertida escapadas dentro das aspas.
        assert_eq!(
            atribuicoes_do_show("\"A=x\\\"y\\\\z\" B=1"),
            ["A=x\"y\\z", "B=1"]
        );
        // Item vazio entre aspas conta como item.
        assert_eq!(atribuicoes_do_show("\"\" B=1"), ["", "B=1"]);
    }

    #[test]
    fn visao_junta_unidade_e_drop_ins_na_ordem_do_gerenciador() {
        let saida = "ExecStart={ path=/b ; argv[]=/b servico }\nEnvironment=PATH=/usr/bin TELEMETRIA_DIR=/t/base \"NEXOBAR_CONFIG=/c d\"\nLoadState=loaded\nFragmentPath=/srv/u/.config/systemd/user/nexobar-telemetria.service\nDropInPaths=/run/user/1000/systemd/user/nexobar-telemetria.service.d/o.conf\nUnitFileState=linked\n";
        let v = visao(saida);
        assert_eq!(
            v.fragmento,
            Some(PathBuf::from(
                "/srv/u/.config/systemd/user/nexobar-telemetria.service"
            ))
        );
        assert_eq!(
            v.drop_ins.as_deref(),
            Some("/run/user/1000/systemd/user/nexobar-telemetria.service.d/o.conf")
        );
        assert_eq!(
            v.ambiente,
            (Some(PathBuf::from("/t/base")), Some(PathBuf::from("/c d")))
        );
        // A última atribuição da lista vale (o gerenciador já somou unidade e drop-ins).
        let sobreposta = visao("Environment=TELEMETRIA_DIR=/t/a TELEMETRIA_DIR=/t/b\n");
        assert_eq!(sobreposta.ambiente.0, Some(PathBuf::from("/t/b")));
        // Unidade desconhecida, ambiente zerado por um drop-in ou caminho relativo: nada herdado.
        let ausente = visao("Environment=\nLoadState=not-found\nFragmentPath=\nDropInPaths=\n");
        assert_eq!(ausente, Visao::default());
        assert_eq!(visao(""), Visao::default());
        assert_eq!(
            visao("Environment=TELEMETRIA_DIR=rel OUTRA=/x\n").ambiente,
            (None, None)
        );
    }

    #[test]
    fn binario_da_unidade_le_o_execstart_como_o_instalador_o_grava() {
        let u = unidade(
            Path::new("/opt/meu app/100%/n$x/nexobar-telemetria"),
            None,
            None,
        )
        .unwrap();
        assert_eq!(
            binario_da_unidade(&u),
            Some(PathBuf::from("/opt/meu app/100%/n$x/nexobar-telemetria"))
        );
        // À mão: solto, com prefixo do systemd e argumentos.
        assert_eq!(
            binario_da_unidade("[Service]\nExecStart=-/usr/bin/nexobar servico\n"),
            Some(PathBuf::from("/usr/bin/nexobar"))
        );
        // Sem ExecStart, relativo ou aspas abertas: nada.
        assert_eq!(binario_da_unidade("[Service]\nType=simple\n"), None);
        assert_eq!(binario_da_unidade("ExecStart=nexobar servico\n"), None);
        assert_eq!(binario_da_unidade("ExecStart=\"/x/y servico\n"), None);
    }
}
