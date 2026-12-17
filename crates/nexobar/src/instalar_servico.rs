//! `nexobar instalar-servico` e `nexobar desinstalar-servico`: o serviço de telemetria como
//! unidade `systemd --user` `nexobar-telemetria.service` (Linux) ou LaunchAgent
//! `com.nexobar.telemetria` (macOS). No Windows o instalador é o `NexoBar-Setup-x64.exe`.
//!
//! ```text
//! nexobar instalar-servico [--modo servico|completo] [--imprimir | --verificar] [--sem-ativar]
//!                          [--telemetria-dir <pasta>] [--config-dir <pasta>] [--bin-dir <pasta>]
//!                          [--app <NexoBar.app>] [--para linux|macos]
//! nexobar desinstalar-servico [--imprimir] [--bin-dir <pasta>] [--para linux|macos]
//! ```
//!
//! Nome (decisão D1 do plano da telemetria): o serviço de cada máquina é o "NexoBar Telemetria",
//! `nexobar-telemetria`. O `[[bin]]` do crate continua `nexobar` (é a CLI inteira: `estado`,
//! `config`, `pedir`, os leitores e `central`); só o artefato instalado muda de nome.
//!
//! `instalar-servico`:
//!
//! - Copia o executável em uso para `<bin-dir>/nexobar-telemetria` (padrão `~/.local/bin`), por
//!   arquivo temporário e troca atômica; o serviço aponta para essa cópia, não para a pasta de
//!   build. Se o executável já é o destino, ou tem os mesmos bytes, não copia.
//! - Linux: grava `$XDG_CONFIG_HOME/systemd/user/nexobar-telemetria.service` (padrão
//!   `~/.config/systemd/user`), roda `systemctl --user daemon-reload` e `enable --now`. Com
//!   binário ou unidade mudados, também `restart`. Pasta fora do caminho de busca: roda
//!   `systemctl --user link` antes do `enable` (veja `linux.rs`).
//! - macOS: grava `~/Library/LaunchAgents/com.nexobar.telemetria.plist` e carrega o serviço com
//!   `launchctl enable` e `bootstrap gui/<uid>`; com binário ou plist mudados, `bootout` antes.
//! - Migração: se existir o nome antigo (`nexobar.service`; no macOS `com.nexobar.servico`), o
//!   serviço antigo é parado, desabilitado e removido ANTES de o novo ser ativado: os dois
//!   brigariam pela `servico.lock`. A telemetria e o `servico.json` nunca são tocados.
//! - Pastas: sem `--telemetria-dir` e `--config-dir`, o serviço herda `TELEMETRIA_DIR` e
//!   `NEXOBAR_CONFIG` do que já está instalado (o nome novo; na migração, o antigo). Assim um
//!   serviço que roda numa pasta de teste (a sombra do `telemetria.sh`) não volta para a pasta
//!   real ao ser reinstalado ou migrado. Para trocar as pastas, passe as opções.
//! - Rodar de novo com o mesmo binário e as mesmas opções não muda nada (idempotente).
//! - `--imprimir`: escreve a unidade (ou o plist) na saída e não toca no sistema; `--para` escolhe
//!   a plataforma do texto e vale em qualquer sistema.
//! - `--verificar`: sai com 0 se a unidade (ou o plist) e o binário instalados são iguais ao que
//!   esta chamada geraria e o nome antigo não existe; com 1 caso contrário. Não escreve nada e
//!   não consulta o gerenciador.
//! - `--sem-ativar`: grava e vincula, sem ativar.
//! - `--telemetria-dir` e `--config-dir`: pastas absolutas que viram `TELEMETRIA_DIR` e
//!   `NEXOBAR_CONFIG` do serviço.
//! - `--modo servico` (padrão): só o serviço, sem app nem barra. `--modo completo` (macOS):
//!   o mesmo serviço, com o `NexoBar.app` exigido no `~/Applications`, no `/Applications` ou em
//!   `--app`; o app continua instalado como hoje (extrair o zip e abrir). No Linux não há app, e
//!   `completo` é recusado.
//!
//! `desinstalar-servico`: para, desabilita e remove os dois nomes (o novo e o antigo) e o binário
//! instalado. Rodar de novo, ou sem nada instalado, sai com 0. Não apaga a telemetria nem a
//! configuração. `--imprimir` mostra os passos e não toca no sistema.
//!
//! A unidade nunca toca nos serviços do `~/.agents` (`worker-telemetria`): o nome é outro.

mod linux;
mod macos;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

/// O binário instalado do serviço.
const BINARIO: &str = "nexobar-telemetria";
const USO: &str = "uso: nexobar instalar-servico [--modo servico|completo] [--imprimir | --verificar] [--sem-ativar] [--telemetria-dir <pasta>] [--config-dir <pasta>] [--bin-dir <pasta>] [--app <NexoBar.app>] [--para linux|macos]";
const USO_DESINSTALAR: &str =
    "uso: nexobar desinstalar-servico [--imprimir] [--bin-dir <pasta>] [--para linux|macos]";
const SO_NO_UNIX: &str = "nexobar instalar-servico: o serviço do Windows é instalado pelo NexoBar-Setup-x64.exe (`/so-servico` instala só o serviço); aqui só vale --imprimir";

/// Um comando do gerenciador (`systemctl --user` ou `launchctl`) com os argumentos já montados.
type Comando = Vec<String>;

fn comando(args: &[&str]) -> Comando {
    args.iter().map(ToString::to_string).collect()
}

/// Um passo da instalação ou da remoção. Os planos são listas de passos, montadas por funções
/// puras: os testes conferem a lista sem tocar o sistema, e um só executor ([`aplicar`]) a roda.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Passo {
    /// Copia o executável em uso para o destino (troca atômica).
    InstalarBinario { origem: PathBuf, destino: PathBuf },
    /// Grava o arquivo (troca atômica).
    Gravar { destino: PathBuf, conteudo: String },
    /// Remove o arquivo; um arquivo ausente não é erro.
    Remover(PathBuf),
    /// `systemctl --user <argumentos>`.
    Systemctl(Comando),
    /// `launchctl <argumentos>`.
    Launchctl(Comando),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plataforma {
    Linux,
    Macos,
}

/// O sistema em que o instalador age de verdade; `None` fora do Linux e do macOS.
fn plataforma_atual() -> Option<Plataforma> {
    if cfg!(target_os = "linux") {
        Some(Plataforma::Linux)
    } else if cfg!(target_os = "macos") {
        Some(Plataforma::Macos)
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Modo {
    /// Só a telemetria rodando, sem app nem barra.
    #[default]
    Servico,
    /// O serviço mais o app (macOS).
    Completo,
}

/// Opções de `instalar-servico`.
#[derive(Debug, Default, PartialEq, Eq)]
struct Opcoes {
    modo: Modo,
    imprimir: bool,
    verificar: bool,
    sem_ativar: bool,
    telemetria_dir: Option<PathBuf>,
    config_dir: Option<PathBuf>,
    bin_dir: Option<PathBuf>,
    app: Option<PathBuf>,
    para: Option<Plataforma>,
}

fn pasta_absoluta(opcao: &str, valor: Option<&String>) -> Result<PathBuf, String> {
    let v = valor.ok_or_else(|| format!("{opcao} pede uma pasta"))?;
    if !v.starts_with('/') {
        return Err(format!("{opcao} pede um caminho absoluto"));
    }
    Ok(PathBuf::from(v))
}

fn plataforma_da_opcao(valor: Option<&String>) -> Result<Plataforma, String> {
    match valor.map(String::as_str) {
        Some("linux") => Ok(Plataforma::Linux),
        Some("macos") => Ok(Plataforma::Macos),
        _ => Err("--para pede linux ou macos".into()),
    }
}

fn opcoes(args: &[String]) -> Result<Opcoes, String> {
    let mut o = Opcoes::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--imprimir" => o.imprimir = true,
            "--verificar" => o.verificar = true,
            "--sem-ativar" => o.sem_ativar = true,
            "--telemetria-dir" => o.telemetria_dir = Some(pasta_absoluta(a, it.next())?),
            "--config-dir" => o.config_dir = Some(pasta_absoluta(a, it.next())?),
            "--bin-dir" => o.bin_dir = Some(pasta_absoluta(a, it.next())?),
            "--app" => o.app = Some(pasta_absoluta(a, it.next())?),
            "--para" => o.para = Some(plataforma_da_opcao(it.next())?),
            "--modo" => {
                o.modo = match it.next().map(String::as_str) {
                    Some("servico") => Modo::Servico,
                    Some("completo") => Modo::Completo,
                    _ => return Err("--modo pede servico ou completo".into()),
                };
            }
            _ => return Err(format!("opção desconhecida: {a}")),
        }
    }
    if o.imprimir && o.verificar {
        return Err("--imprimir e --verificar não combinam".into());
    }
    if o.para.is_some() && !o.imprimir {
        return Err("--para só vale com --imprimir".into());
    }
    if o.app.is_some() && o.modo != Modo::Completo {
        return Err("--app só vale com --modo completo".into());
    }
    Ok(o)
}

/// Em que plataforma o texto é gerado. `--imprimir` vale em qualquer sistema (padrão: o do
/// sistema, ou Linux onde o instalador não age); sem ele, só o Linux e o macOS agem.
fn escolher_plataforma(
    para: Option<Plataforma>,
    imprimir: bool,
    atual: Option<Plataforma>,
) -> Option<Plataforma> {
    if imprimir {
        Some(para.or(atual).unwrap_or(Plataforma::Linux))
    } else {
        atual
    }
}

/// A home do usuário: `$HOME`, absoluta e não vazia.
fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.has_root())
}

/// `$XDG_CONFIG_HOME/systemd/user` (padrão `~/.config/systemd/user`).
fn pasta_das_unidades() -> Option<PathBuf> {
    let absoluta = |v: std::ffi::OsString| Some(PathBuf::from(v)).filter(|p| p.has_root());
    let base = match std::env::var_os("XDG_CONFIG_HOME").and_then(absoluta) {
        Some(b) => b,
        None => home()?.join(".config"),
    };
    Some(base.join("systemd").join("user"))
}

/// As pastas `TELEMETRIA_DIR` e `NEXOBAR_CONFIG` do serviço: a opção da chamada manda; sem ela,
/// vale a da unidade (ou do plist) já instalada, a nova primeiro e, na migração, a antiga. Sem
/// isso, reinstalar sem opções devolveria à pasta real um serviço que roda numa pasta de teste.
/// `ler` extrai `(telemetria, config)` do texto de um arquivo instalado.
fn pastas_do_ambiente(
    o: &Opcoes,
    instalados: &[&Path],
    ler: fn(&str) -> (Option<PathBuf>, Option<PathBuf>),
) -> (Option<PathBuf>, Option<PathBuf>) {
    let herdadas: Vec<_> = instalados
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .map(|t| ler(&t))
        .collect();
    let tel = o
        .telemetria_dir
        .clone()
        .or_else(|| herdadas.iter().find_map(|(t, _)| t.clone()));
    let cfg = o
        .config_dir
        .clone()
        .or_else(|| herdadas.iter().find_map(|(_, c)| c.clone()));
    (tel, cfg)
}

/// Conta as pastas que a chamada herdou em vez de receber por opção.
fn avisar_heranca(o: &Opcoes, tel: Option<&Path>, cfg: Option<&Path>) {
    if o.telemetria_dir.is_none()
        && let Some(p) = tel
    {
        println!(
            "TELEMETRIA_DIR herdado do serviço já instalado: {}",
            p.display()
        );
    }
    if o.config_dir.is_none()
        && let Some(p) = cfg
    {
        println!(
            "NEXOBAR_CONFIG herdado do serviço já instalado: {}",
            p.display()
        );
    }
}

fn texto_do_servico(
    plataforma: Plataforma,
    bin_destino: &Path,
    home: Option<&Path>,
    telemetria_dir: Option<&Path>,
    config_dir: Option<&Path>,
) -> Result<String, String> {
    match plataforma {
        Plataforma::Linux => linux::unidade(bin_destino, telemetria_dir, config_dir),
        Plataforma::Macos => {
            let home = home.ok_or("sem pasta pessoal (defina HOME)")?;
            macos::plist(bin_destino, home, telemetria_dir, config_dir)
        }
    }
}

// --- Arquivos ---------------------------------------------------------------------------

/// Grava por temporário e troca atômica. Devolve `false` se o arquivo já tinha o conteúdo.
fn gravar(destino: &Path, conteudo: &str) -> std::io::Result<bool> {
    if std::fs::read_to_string(destino).is_ok_and(|a| a == conteudo) {
        return Ok(false);
    }
    let pasta = destino.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(pasta)?;
    let nome = destino
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let tmp = pasta.join(format!(".{nome}.{}.tmp", std::process::id()));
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

/// Remove o arquivo. Devolve `false` se ele já não existia.
fn remover(destino: &Path) -> std::io::Result<bool> {
    match std::fs::remove_file(destino) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// Os dois caminhos são o mesmo arquivo, ou têm os mesmos bytes.
fn mesmo_conteudo(a: &Path, b: &Path) -> bool {
    if let (Ok(x), Ok(y)) = (a.canonicalize(), b.canonicalize())
        && x == y
    {
        return true;
    }
    let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b)) else {
        return false;
    };
    if ma.len() != mb.len() {
        return false;
    }
    let (Ok(mut fa), Ok(mut fb)) = (std::fs::File::open(a), std::fs::File::open(b)) else {
        return false;
    };
    let (mut ba, mut bb) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
    loop {
        let Ok(na) = fa.read(&mut ba) else {
            return false;
        };
        if na == 0 {
            return true;
        }
        if fb.read_exact(&mut bb[..na]).is_err() || ba[..na] != bb[..na] {
            return false;
        }
    }
}

/// Copia o executável para o destino por temporário e troca atômica: o serviço que roda o
/// binário antigo continua com o arquivo velho aberto até o `restart`.
fn instalar_binario(origem: &Path, destino: &Path) -> std::io::Result<()> {
    let pasta = destino.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(pasta)?;
    let nome = destino
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let tmp = pasta.join(format!(".{nome}.{}.tmp", std::process::id()));
    let r = std::fs::copy(origem, &tmp).and_then(|_| std::fs::rename(&tmp, destino));
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

// --- Executor ---------------------------------------------------------------------------

fn gerenciador(programa: &str, prefixo: &[&str], args: &[String]) -> Result<(), String> {
    let s = Command::new(programa)
        .args(prefixo)
        .args(args)
        .status()
        .map_err(|e| format!("{programa} não executou ({})", e.kind()))?;
    s.success().then_some(()).ok_or_else(|| {
        format!(
            "{programa} {}{} falhou ({s})",
            prefixo.iter().map(|p| format!("{p} ")).collect::<String>(),
            args.join(" ")
        )
    })
}

/// Saída de uma consulta ao gerenciador (o erro do programa vai ao `stderr` do chamador).
fn saida_do_gerenciador(
    programa: &str,
    prefixo: &[&str],
    args: &[String],
) -> Result<String, String> {
    let o = Command::new(programa)
        .args(prefixo)
        .args(args)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("{programa} não executou ({})", e.kind()))?;
    if !o.status.success() {
        return Err(format!(
            "{programa} {}{} falhou ({}){}",
            prefixo.iter().map(|p| format!("{p} ")).collect::<String>(),
            args.join(" "),
            o.status,
            if programa == "systemctl" {
                "; o systemd --user precisa estar ativo na sessão"
            } else {
                ""
            }
        ));
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn systemctl_saida(args: &[&str]) -> Result<String, String> {
    saida_do_gerenciador("systemctl", &["--user"], &comando(args))
}

/// Roda um passo e conta o que fez.
fn aplicar(passo: &Passo) -> Result<(), String> {
    match passo {
        Passo::InstalarBinario { origem, destino } => {
            instalar_binario(origem, destino).map_err(|e| {
                format!(
                    "não instalou o binário em {} ({})",
                    destino.display(),
                    e.kind()
                )
            })?;
            println!("{}: binário instalado", destino.display());
        }
        Passo::Gravar { destino, conteudo } => {
            gravar(destino, conteudo)
                .map_err(|e| format!("não gravou {} ({})", destino.display(), e.kind()))?;
            println!("{}: gravada", destino.display());
        }
        Passo::Remover(arquivo) => {
            let removido = remover(arquivo)
                .map_err(|e| format!("não removeu {} ({})", arquivo.display(), e.kind()))?;
            println!(
                "{}: {}",
                arquivo.display(),
                if removido {
                    "removido"
                } else {
                    "já não existia"
                }
            );
        }
        Passo::Systemctl(c) => gerenciador("systemctl", &["--user"], c)?,
        Passo::Launchctl(c) => gerenciador("launchctl", &[], c)?,
    }
    Ok(())
}

/// Roda os passos em ordem; o primeiro erro para tudo.
fn rodar(passos: &[Passo]) -> Result<(), String> {
    passos.iter().try_for_each(aplicar)
}

/// O passo como linha de shell, para o `--imprimir` da desinstalação.
fn descrever(passo: &Passo) -> String {
    match passo {
        Passo::InstalarBinario { origem, destino } => {
            format!("cp {} {}", origem.display(), destino.display())
        }
        Passo::Gravar { destino, .. } => format!("# grava {}", destino.display()),
        Passo::Remover(a) => format!("rm -f {}", a.display()),
        Passo::Systemctl(c) => format!("systemctl --user {}", c.join(" ")),
        Passo::Launchctl(c) => format!("launchctl {}", c.join(" ")),
    }
}

/// Texto do `--imprimir` da desinstalação: todos os passos, sem consultar o sistema.
fn texto_do_plano(passos: &[Passo]) -> String {
    let mut t = String::from(
        "# stop, disable e bootout só rodam se o gerenciador conhece o serviço; os dois nomes (o novo e o antigo) são tratados.\n",
    );
    for p in passos {
        t.push_str(&descrever(p));
        t.push('\n');
    }
    t
}

// --- instalar-servico -------------------------------------------------------------------

/// `Some(arquivo)` se o gerenciador não procura unidades em `pasta`: só o `systemctl link` a faz
/// achar. A pergunta vai ao gerenciador vivo, não ao `XDG_CONFIG_HOME` desta chamada, porque o
/// problema é justamente os dois ambientes diferirem.
fn arquivo_a_vincular(pasta: &Path, destino: &Path) -> Result<Option<PathBuf>, String> {
    let caminho = systemctl_saida(&["show", "--property=UnitPath", "--value"])?;
    let achada = linux::no_caminho(&caminho, pasta)
        || pasta
            .canonicalize()
            .is_ok_and(|real| linux::no_caminho(&caminho, &real));
    Ok((!achada).then(|| destino.to_path_buf()))
}

fn falha(msg: &str) -> ExitCode {
    eprintln!("nexobar instalar-servico: {msg}");
    ExitCode::FAILURE
}

fn uso_invalido(msg: &str) -> ExitCode {
    eprintln!("nexobar instalar-servico: {msg}");
    ExitCode::from(2)
}

/// O `--verificar`: o que difere do que esta chamada instalaria.
fn divergencias(
    destino: &Path,
    texto: &str,
    exe: &Path,
    bin_destino: &Path,
    antigo: &Path,
) -> Vec<String> {
    let mut v = Vec::new();
    if !std::fs::read_to_string(destino).is_ok_and(|a| a == texto) {
        v.push(format!("{}: ausente ou diferente", destino.display()));
    }
    if !mesmo_conteudo(exe, bin_destino) {
        v.push(format!(
            "{}: binário ausente ou diferente do executável em uso",
            bin_destino.display()
        ));
    }
    if antigo.symlink_metadata().is_ok() {
        v.push(format!(
            "{}: nome antigo ainda instalado (rode instalar-servico para migrar)",
            antigo.display()
        ));
    }
    v
}

fn relatar(destino: &Path, v: &[String]) -> ExitCode {
    if v.is_empty() {
        println!("{}: em dia", destino.display());
        ExitCode::SUCCESS
    } else {
        for l in v {
            eprintln!("{l}");
        }
        ExitCode::FAILURE
    }
}

/// O app do modo `completo` (macOS), ou o erro de uso.
fn app_do_modo(o: &Opcoes, home: Option<&Path>) -> Result<Option<PathBuf>, String> {
    if o.modo != Modo::Completo {
        return Ok(None);
    }
    let existe = |p: &Path| p.join("Contents").join("Info.plist").is_file();
    macos::localizar_app(o.app.as_deref(), home, &existe).map(Some)
}

fn instalar_linux(o: &Opcoes, exe: &Path, bin_destino: &Path) -> ExitCode {
    let Some(pasta) = pasta_das_unidades() else {
        return falha("sem pasta de configuração (defina HOME)");
    };
    let destino = pasta.join(linux::UNIDADE);
    let antigo = pasta.join(linux::UNIDADE_ANTIGA);
    let (tel, cfg) = pastas_do_ambiente(o, &[&destino, &antigo], linux::ambiente_da_unidade);
    let texto = match linux::unidade(bin_destino, tel.as_deref(), cfg.as_deref()) {
        Ok(t) => t,
        Err(m) => return uso_invalido(&m),
    };
    if o.verificar {
        return relatar(
            &destino,
            &divergencias(&destino, &texto, exe, bin_destino, &antigo),
        );
    }
    avisar_heranca(o, tel.as_deref(), cfg.as_deref());
    // Antes de gravar qualquer coisa: sem gerenciador respondendo, nada fica pela metade.
    let vincular = match arquivo_a_vincular(&pasta, &destino) {
        Ok(v) => v,
        Err(m) => return falha(&m),
    };
    let situacao = match systemctl_saida(
        &linux::args_de_situacao(linux::UNIDADE_ANTIGA)
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
    ) {
        Ok(s) => linux::situacao(&s),
        Err(m) => return falha(&m),
    };
    let bin_em_dia = mesmo_conteudo(exe, bin_destino);
    let unidade_em_dia = std::fs::read_to_string(&destino).is_ok_and(|a| a == texto);
    let plano = linux::plano_de_instalacao(&linux::Instalacao {
        executavel: exe,
        bin_destino,
        bin_em_dia,
        destino: &destino,
        texto: &texto,
        unidade_em_dia,
        antiga: linux::Existente {
            nome: linux::UNIDADE_ANTIGA,
            arquivo: antigo.clone(),
            situacao,
            no_disco: antigo.symlink_metadata().is_ok(),
        },
        vincular: vincular.as_deref(),
        sem_ativar: o.sem_ativar,
    });
    if bin_em_dia {
        println!("{}: binário já estava em dia", bin_destino.display());
    }
    if unidade_em_dia {
        println!("{}: já estava em dia", destino.display());
    }
    if vincular.is_some() {
        println!(
            "{}: fora do caminho de busca do systemd --user; usando systemctl --user link",
            pasta.display()
        );
    }
    match rodar(&plano) {
        Ok(()) => ExitCode::SUCCESS,
        Err(m) => falha(&m),
    }
}

/// O uid do usuário (`id -u`): o crate proíbe `unsafe`, então não há `getuid`.
fn uid() -> Result<String, String> {
    let s = saida_do_gerenciador("id", &[], &comando(&["-u"]))?;
    if s.is_empty() || !s.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("uid inesperado: {s}"));
    }
    Ok(s)
}

/// O `launchd` conhece o serviço (`launchctl print gui/<uid>/<rótulo>`).
fn carregado(uid: &str, rotulo: &str) -> bool {
    Command::new("launchctl")
        .args(["print", &format!("{}/{rotulo}", macos::dominio(uid))])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn instalar_macos(o: &Opcoes, exe: &Path, bin_destino: &Path, home: &Path) -> ExitCode {
    let agentes = home.join("Library").join("LaunchAgents");
    let destino = agentes.join(macos::arquivo_do_plist(macos::ROTULO));
    let antigo = agentes.join(macos::arquivo_do_plist(macos::ROTULO_ANTIGO));
    let (tel, cfg) = pastas_do_ambiente(o, &[&destino, &antigo], macos::ambiente_do_plist);
    let texto = match macos::plist(bin_destino, home, tel.as_deref(), cfg.as_deref()) {
        Ok(t) => t,
        Err(m) => return uso_invalido(&m),
    };
    match app_do_modo(o, Some(home)) {
        Ok(Some(app)) => println!("{}: app encontrado (modo completo)", app.display()),
        Ok(None) => {}
        Err(m) => return uso_invalido(&m),
    }
    if o.verificar {
        return relatar(
            &destino,
            &divergencias(&destino, &texto, exe, bin_destino, &antigo),
        );
    }
    avisar_heranca(o, tel.as_deref(), cfg.as_deref());
    let uid = match uid() {
        Ok(u) => u,
        Err(m) => return falha(&m),
    };
    let bin_em_dia = mesmo_conteudo(exe, bin_destino);
    let plist_em_dia = std::fs::read_to_string(&destino).is_ok_and(|a| a == texto);
    let plano = macos::plano_de_instalacao(&macos::Instalacao {
        uid: &uid,
        executavel: exe,
        bin_destino,
        bin_em_dia,
        destino: &destino,
        texto: &texto,
        plist_em_dia,
        carregado: carregado(&uid, macos::ROTULO),
        antigo: macos::Existente {
            rotulo: macos::ROTULO_ANTIGO,
            arquivo: antigo.clone(),
            carregado: carregado(&uid, macos::ROTULO_ANTIGO),
            no_disco: antigo.symlink_metadata().is_ok(),
        },
        sem_ativar: o.sem_ativar,
    });
    if bin_em_dia {
        println!("{}: binário já estava em dia", bin_destino.display());
    }
    if plist_em_dia {
        println!("{}: já estava em dia", destino.display());
    }
    match rodar(&plano) {
        Ok(()) => ExitCode::SUCCESS,
        Err(m) => falha(&m),
    }
}

pub(crate) fn executar(args: &[String]) -> ExitCode {
    let o = match opcoes(args) {
        Ok(o) => o,
        Err(m) => {
            eprintln!("nexobar instalar-servico: {m}\n{USO}");
            return ExitCode::from(2);
        }
    };
    let Some(plataforma) = escolher_plataforma(o.para, o.imprimir, plataforma_atual()) else {
        eprintln!("{SO_NO_UNIX}");
        return ExitCode::from(2);
    };
    if plataforma == Plataforma::Linux && o.modo == Modo::Completo && !o.imprimir {
        return uso_invalido(
            "no Linux não há app: o modo completo não existe (use --modo servico)",
        );
    }
    let home = home();
    let Some(bin_dir) = o
        .bin_dir
        .clone()
        .or_else(|| home.as_ref().map(|h| h.join(".local").join("bin")))
    else {
        return falha("sem pasta para o binário (defina HOME ou use --bin-dir)");
    };
    let bin_destino = bin_dir.join(BINARIO);
    if o.imprimir {
        return match texto_do_servico(
            plataforma,
            &bin_destino,
            home.as_deref(),
            o.telemetria_dir.as_deref(),
            o.config_dir.as_deref(),
        ) {
            Ok(t) => {
                print!("{t}");
                ExitCode::SUCCESS
            }
            Err(m) => uso_invalido(&m),
        };
    }
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            return falha(&format!("sem o caminho do executável ({})", e.kind()));
        }
    };
    match plataforma {
        Plataforma::Linux => instalar_linux(&o, &exe, &bin_destino),
        Plataforma::Macos => match home {
            Some(h) => instalar_macos(&o, &exe, &bin_destino, &h),
            None => falha("sem pasta pessoal (defina HOME)"),
        },
    }
}

// --- desinstalar-servico ----------------------------------------------------------------

/// Opções de `desinstalar-servico`.
#[derive(Debug, Default, PartialEq, Eq)]
struct OpcoesDeRemocao {
    imprimir: bool,
    bin_dir: Option<PathBuf>,
    para: Option<Plataforma>,
}

fn opcoes_de_remocao(args: &[String]) -> Result<OpcoesDeRemocao, String> {
    let mut o = OpcoesDeRemocao::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--imprimir" => o.imprimir = true,
            "--bin-dir" => o.bin_dir = Some(pasta_absoluta(a, it.next())?),
            "--para" => o.para = Some(plataforma_da_opcao(it.next())?),
            _ => return Err(format!("opção desconhecida: {a}")),
        }
    }
    if o.para.is_some() && !o.imprimir {
        return Err("--para só vale com --imprimir".into());
    }
    Ok(o)
}

fn desinstalar_linux(o: &OpcoesDeRemocao, bin_destino: &Path) -> ExitCode {
    let Some(pasta) = pasta_das_unidades() else {
        eprintln!("nexobar desinstalar-servico: sem pasta de configuração (defina HOME)");
        return ExitCode::FAILURE;
    };
    let mut unidades = Vec::new();
    for nome in [linux::UNIDADE, linux::UNIDADE_ANTIGA] {
        let arquivo = pasta.join(nome);
        let situacao = if o.imprimir {
            linux::Situacao::TUDO
        } else {
            match systemctl_saida(
                &linux::args_de_situacao(nome)
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>(),
            ) {
                Ok(saida) => linux::situacao(&saida),
                Err(m) => {
                    eprintln!("nexobar desinstalar-servico: {m}");
                    return ExitCode::FAILURE;
                }
            }
        };
        if !o.imprimir && !situacao.carregada && !situacao.com_arquivo {
            println!("{nome}: o systemd --user não conhece a unidade");
        }
        unidades.push(linux::Existente {
            nome,
            arquivo,
            situacao,
            no_disco: true,
        });
    }
    finalizar_remocao(o.imprimir, &linux::plano_de_remocao(&unidades, bin_destino))
}

fn desinstalar_macos(o: &OpcoesDeRemocao, bin_destino: &Path, home: &Path) -> ExitCode {
    let agentes = home.join("Library").join("LaunchAgents");
    let uid = if o.imprimir {
        "$(id -u)".to_string()
    } else {
        match uid() {
            Ok(u) => u,
            Err(m) => {
                eprintln!("nexobar desinstalar-servico: {m}");
                return ExitCode::FAILURE;
            }
        }
    };
    let agente = |rotulo: &'static str| macos::Existente {
        rotulo,
        arquivo: agentes.join(macos::arquivo_do_plist(rotulo)),
        carregado: o.imprimir || carregado(&uid, rotulo),
        no_disco: true,
    };
    let plano = macos::plano_de_remocao(
        &uid,
        &[agente(macos::ROTULO), agente(macos::ROTULO_ANTIGO)],
        bin_destino,
    );
    finalizar_remocao(o.imprimir, &plano)
}

fn finalizar_remocao(imprimir: bool, plano: &[Passo]) -> ExitCode {
    if imprimir {
        print!("{}", texto_do_plano(plano));
        return ExitCode::SUCCESS;
    }
    match rodar(plano) {
        Ok(()) => ExitCode::SUCCESS,
        Err(m) => {
            eprintln!("nexobar desinstalar-servico: {m}");
            ExitCode::FAILURE
        }
    }
}

pub(crate) fn desinstalar(args: &[String]) -> ExitCode {
    let o = match opcoes_de_remocao(args) {
        Ok(o) => o,
        Err(m) => {
            eprintln!("nexobar desinstalar-servico: {m}\n{USO_DESINSTALAR}");
            return ExitCode::from(2);
        }
    };
    let Some(plataforma) = escolher_plataforma(o.para, o.imprimir, plataforma_atual()) else {
        eprintln!(
            "{}",
            SO_NO_UNIX.replace("instalar-servico", "desinstalar-servico")
        );
        return ExitCode::from(2);
    };
    let home = home();
    let Some(bin_dir) = o
        .bin_dir
        .clone()
        .or_else(|| home.as_ref().map(|h| h.join(".local").join("bin")))
    else {
        eprintln!(
            "nexobar desinstalar-servico: sem pasta para o binário (defina HOME ou use --bin-dir)"
        );
        return ExitCode::FAILURE;
    };
    let bin_destino = bin_dir.join(BINARIO);
    match plataforma {
        Plataforma::Linux => desinstalar_linux(&o, &bin_destino),
        Plataforma::Macos => match home {
            Some(h) => desinstalar_macos(&o, &bin_destino, &h),
            None => {
                eprintln!("nexobar desinstalar-servico: sem pasta pessoal (defina HOME)");
                ExitCode::FAILURE
            }
        },
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(ToString::to_string).collect()
    }

    fn temporaria(nome: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!("nexobar-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        base
    }

    #[test]
    fn opcoes_validas_e_padrao() {
        assert_eq!(opcoes(&[]).unwrap(), Opcoes::default());
        let o = opcoes(&s(&[
            "--modo",
            "completo",
            "--app",
            "/x/NexoBar.app",
            "--bin-dir",
            "/b",
            "--telemetria-dir",
            "/t",
            "--config-dir",
            "/c",
            "--sem-ativar",
        ]))
        .unwrap();
        assert_eq!(o.modo, Modo::Completo);
        assert_eq!(o.app, Some(PathBuf::from("/x/NexoBar.app")));
        assert_eq!(o.bin_dir, Some(PathBuf::from("/b")));
        assert_eq!(o.telemetria_dir, Some(PathBuf::from("/t")));
        assert_eq!(o.config_dir, Some(PathBuf::from("/c")));
        assert!(o.sem_ativar && !o.imprimir && !o.verificar);
        let o = opcoes(&s(&["--imprimir", "--para", "macos"])).unwrap();
        assert_eq!(o.para, Some(Plataforma::Macos));
        let o = opcoes(&s(&["--verificar", "--sem-ativar"])).unwrap();
        assert!(o.verificar && o.sem_ativar && !o.imprimir);
    }

    #[test]
    fn opcoes_invalidas_e_combinacoes() {
        for ruim in [
            &["--nada"][..],
            &["--imprimir", "--verificar"],
            &["--telemetria-dir", "relativa"],
            &["--config-dir"],
            &["--bin-dir", "relativa"],
            &["--modo"],
            &["--modo", "outro"],
            &["--para", "linux"],
            &["--para", "windows", "--imprimir"],
            &["--app", "/x/NexoBar.app"],
            &["--app", "relativo", "--modo", "completo"],
        ] {
            assert!(opcoes(&s(ruim)).is_err(), "{ruim:?}");
        }
    }

    #[test]
    fn plataforma_do_texto() {
        use Plataforma::{Linux, Macos};
        // --imprimir vale em qualquer sistema; sem --para, o do sistema, ou Linux fora do Unix.
        assert_eq!(escolher_plataforma(None, true, Some(Macos)), Some(Macos));
        assert_eq!(escolher_plataforma(None, true, None), Some(Linux));
        assert_eq!(
            escolher_plataforma(Some(Macos), true, Some(Linux)),
            Some(Macos)
        );
        // Sem --imprimir, só o sistema do instalador age.
        assert_eq!(escolher_plataforma(None, false, Some(Linux)), Some(Linux));
        assert_eq!(escolher_plataforma(None, false, None), None);
    }

    #[test]
    fn textos_das_duas_plataformas_levam_o_nome_novo() {
        let bin = Path::new("/h/.local/bin/nexobar-telemetria");
        let home = Path::new("/h");
        let unit = texto_do_servico(Plataforma::Linux, bin, None, None, None).unwrap();
        assert!(unit.contains("ExecStart=\"/h/.local/bin/nexobar-telemetria\" servico\n"));
        assert!(unit.contains("Description=NexoBar Telemetria"));
        let plist = texto_do_servico(Plataforma::Macos, bin, Some(home), None, None).unwrap();
        assert!(plist.contains("<string>com.nexobar.telemetria</string>"));
        assert!(plist.contains("<string>/h/.local/bin/nexobar-telemetria</string>"));
        assert!(texto_do_servico(Plataforma::Macos, bin, None, None, None).is_err());
    }

    #[test]
    fn modo_completo_so_procura_app_no_completo() {
        let o = |m, app: Option<&str>| Opcoes {
            modo: m,
            app: app.map(PathBuf::from),
            ..Opcoes::default()
        };
        assert_eq!(app_do_modo(&o(Modo::Servico, None), None), Ok(None));
        // `--app` que não é um bundle: erro de uso, sem procurar em outro lugar.
        let r = app_do_modo(&o(Modo::Completo, Some("/nao/existe/NexoBar.app")), None);
        assert!(r.is_err());
    }

    #[test]
    fn gravar_e_idempotente_em_pasta_isolada() {
        let base = temporaria("unidade");
        let destino = base.join("systemd").join("user").join(linux::UNIDADE);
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

    #[test]
    fn remover_e_idempotente() {
        let base = temporaria("remover");
        let destino = base.join("systemd").join("user").join(linux::UNIDADE);
        assert!(!remover(&destino).unwrap(), "pasta inexistente");
        assert!(gravar(&destino, "a\n").unwrap());
        assert!(remover(&destino).unwrap());
        assert!(!destino.exists());
        assert!(!remover(&destino).unwrap(), "segunda vez");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn binario_instalado_por_copia_idempotente_e_atomica() {
        let base = temporaria("binario");
        let origem = base.join("nexobar");
        let destino = base.join("bin").join(BINARIO);
        std::fs::write(&origem, b"binario v1").unwrap();
        assert!(!mesmo_conteudo(&origem, &destino), "destino ausente");
        instalar_binario(&origem, &destino).unwrap();
        assert!(mesmo_conteudo(&origem, &destino));
        // A cópia em dia não pede nova cópia, e o plano a omite (veja `reinstalacao_em_dia...`).
        std::fs::write(&origem, b"binario v2").unwrap();
        assert!(!mesmo_conteudo(&origem, &destino), "binário novo");
        instalar_binario(&origem, &destino).unwrap();
        assert_eq!(std::fs::read(&destino).unwrap(), b"binario v2");
        // O próprio destino conta como em dia, e não sobra temporário.
        assert!(mesmo_conteudo(&destino, &destino));
        assert_eq!(
            std::fs::read_dir(destino.parent().unwrap())
                .unwrap()
                .count(),
            1
        );
        // Mesmo tamanho, bytes diferentes.
        std::fs::write(&origem, b"binario v3").unwrap();
        assert!(!mesmo_conteudo(&origem, &destino));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn remocao_imprime_os_passos_dos_dois_nomes_e_do_binario() {
        let opcoes = |a: &[&str]| opcoes_de_remocao(&s(a));
        assert_eq!(opcoes(&[]).unwrap(), OpcoesDeRemocao::default());
        assert!(opcoes(&["--verificar"]).is_err());
        assert!(opcoes(&["--para", "linux"]).is_err());
        assert!(opcoes(&["--bin-dir", "rel"]).is_err());
        let r = opcoes(&["--imprimir", "--bin-dir", "/b", "--para", "macos"]).unwrap();
        assert!(
            r.imprimir
                && r.bin_dir == Some(PathBuf::from("/b"))
                && r.para == Some(Plataforma::Macos)
        );

        let bin = Path::new("/b/nexobar-telemetria");
        let tudo = |nome| linux::Existente {
            nome,
            arquivo: PathBuf::from("/x/systemd/user").join(nome),
            situacao: linux::Situacao::TUDO,
            no_disco: true,
        };
        // `/` no texto: no Windows o `join` e o `display` usam `\`, e o teste roda lá também.
        let t = texto_do_plano(&linux::plano_de_remocao(
            &[tudo(linux::UNIDADE), tudo(linux::UNIDADE_ANTIGA)],
            bin,
        ))
        .replace('\\', "/");
        let linhas: Vec<&str> = t.lines().filter(|l| !l.starts_with('#')).collect();
        assert_eq!(
            linhas,
            [
                "systemctl --user stop nexobar-telemetria.service",
                "systemctl --user disable nexobar-telemetria.service",
                "rm -f /x/systemd/user/nexobar-telemetria.service",
                "systemctl --user stop nexobar.service",
                "systemctl --user disable nexobar.service",
                "rm -f /x/systemd/user/nexobar.service",
                "rm -f /b/nexobar-telemetria",
                "systemctl --user daemon-reload",
            ]
        );
    }

    #[test]
    fn divergencias_inclui_o_nome_antigo_e_o_binario() {
        let base = temporaria("verificar");
        let (unit, antigo, exe, bin) = (
            base.join("novo.service"),
            base.join("antigo.service"),
            base.join("nexobar"),
            base.join("bin").join(BINARIO),
        );
        std::fs::write(&exe, b"x").unwrap();
        // Nada instalado: unidade e binário.
        assert_eq!(divergencias(&unit, "u\n", &exe, &bin, &antigo).len(), 2);
        std::fs::write(&unit, "u\n").unwrap();
        instalar_binario(&exe, &bin).unwrap();
        assert!(divergencias(&unit, "u\n", &exe, &bin, &antigo).is_empty());
        // Nome antigo presente: migração pendente.
        std::fs::write(&antigo, "velho\n").unwrap();
        let d = divergencias(&unit, "u\n", &exe, &bin, &antigo);
        assert_eq!(d.len(), 1);
        assert!(d[0].contains("nome antigo"));
        // Unidade diferente.
        let d = divergencias(&unit, "outra\n", &exe, &bin, &base.join("nada"));
        assert_eq!(d.len(), 1);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn pastas_do_ambiente_opcao_manda_depois_a_unidade_nova_depois_a_antiga() {
        let base = temporaria("heranca");
        let (nova, antiga) = (base.join("nova.service"), base.join("antiga.service"));
        let unidade =
            |tel: &str| linux::unidade(Path::new("/b/x"), Some(Path::new(tel)), None).unwrap();
        let sem_opcoes = Opcoes::default();
        let ler = linux::ambiente_da_unidade;
        // Nada instalado: sem pastas.
        assert_eq!(
            pastas_do_ambiente(&sem_opcoes, &[&nova, &antiga], ler),
            (None, None)
        );
        // Só a antiga (migração): herda dela.
        std::fs::write(&antiga, unidade("/t/antiga")).unwrap();
        let (tel, cfg) = pastas_do_ambiente(&sem_opcoes, &[&nova, &antiga], ler);
        assert_eq!((tel, cfg), (Some(PathBuf::from("/t/antiga")), None));
        // A nova tem prioridade sobre a antiga.
        std::fs::write(&nova, unidade("/t/nova")).unwrap();
        let (tel, _) = pastas_do_ambiente(&sem_opcoes, &[&nova, &antiga], ler);
        assert_eq!(tel, Some(PathBuf::from("/t/nova")));
        // A opção da chamada vence as duas, e cada pasta é independente.
        let com = Opcoes {
            telemetria_dir: Some(PathBuf::from("/t/opcao")),
            config_dir: Some(PathBuf::from("/c/opcao")),
            ..Opcoes::default()
        };
        let (tel, cfg) = pastas_do_ambiente(&com, &[&nova, &antiga], ler);
        assert_eq!(
            (tel, cfg),
            (
                Some(PathBuf::from("/t/opcao")),
                Some(PathBuf::from("/c/opcao"))
            )
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
