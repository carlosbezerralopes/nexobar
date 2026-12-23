//! Sessões abertas por conta (`sessoes` do `ia.json`): quantos processos de cada cliente de IA
//! estão abertos agora, na conta dele.
//!
//! Tudo o que entra é a lista de processos de [`ProcessosEmCache`](crate::sessoes) e arquivos
//! pequenos, na cadência de 10 s da atividade. Nada daqui abre processo. Nenhum caminho, nome
//! de pasta, título ou texto de prompt sai no resultado: só números.
//!
//! "Não deu para saber" é `None` (campo ausente), nunca 0. Lista de processos vazia é falha da
//! lista e deixa todos os clientes ausentes.
//!
//! - **Claude**: os arquivos `<pasta>/sessions/<pid>.json` de cada conta, com a mesma checagem
//!   de identidade da atividade. As sessões do Claude Desktop vão para a conta dele quando a
//!   identidade do app é conhecida; sem ela, só uma conta recebe a soma.
//! - **Codex**: processos de terminal contam 1; as conversas abertas nos servidores locais
//!   (`app-server`) contam pelo arquivo `rollout-*.jsonl` que o servidor mantém aberto
//!   (Linux) ou pelo turno em andamento e pela janela de 10 min (Windows e macOS).
//! - **Kiro e Antigravity**: cada processo de sessão, sem os filhos do mesmo cliente.

use crate::atividade::{
    ContextoClaude, Identidade, JANELA_CONVERSA_CODEX_S, entradas, identidade_claude, mtime,
    pastas_do_codex, ultimo_evento_de_turno,
};
use crate::sessoes::{Proc, ancestrais, e_coleta, e_remote_control, e_sessao_claude};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

/// Arquivos de sessão do Claude lidos por pasta, depois do filtro por pid vivo.
const TETO_ARQUIVOS: usize = 100;
/// Tamanho máximo de um arquivo de sessão do Claude.
const TETO_SESSAO_CLAUDE: u64 = 64 * 1024;
/// Tamanho máximo da primeira linha (`session_meta`) de um `rollout-*.jsonl` do Codex.
const TETO_SESSION_META: u64 = 256 * 1024;
/// Arquivos do Codex que a leitura sem `/proc` olha, os mais novos.
const ARQUIVOS_CODEX: usize = 32;
/// Folga entre o início do processo e o primeiro arquivo que ele grava.
const FOLGA_INICIO_S: i64 = 2;
/// Entradas guardadas em cada mapa do [`CacheCodex`].
const TETO_CACHE: usize = 512;

// ---- argumentos ----

/// Primeiro argumento posicional, pulando as opções. `com_valor` lista as opções que levam um
/// valor em outra palavra; `--op=valor` é uma palavra só; `--` encerra as opções e o que vem
/// depois dele é posicional. Um `-` sozinho é posicional.
pub fn primeiro_posicional<'a>(args: &'a [String], com_valor: &[&str]) -> Option<&'a str> {
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--" {
            return args.get(i + 1).map(String::as_str);
        }
        if a.len() > 1 && a.starts_with('-') {
            i += if !a.contains('=') && com_valor.contains(&a) {
                2
            } else {
                1
            };
            continue;
        }
        return Some(a);
    }
    None
}

/// Algum argumento, antes do `--`, é uma das palavras.
fn tem_opcao(args: &[String], opcoes: &[&str]) -> bool {
    args.iter()
        .take_while(|a| a.as_str() != "--")
        .any(|a| opcoes.contains(&a.as_str()))
}

const AJUDA: [&str; 4] = ["-h", "--help", "-V", "--version"];

// ---- Codex ----

/// O que um processo `codex` é.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PapelCodex {
    /// Uma sessão de terminal: o processo conta 1.
    Terminal,
    /// Um servidor local: as conversas abertas nele contam.
    Servidor,
    /// Outro subcomando (login, ajuda, plugin...): não é sessão.
    Ignorado,
}

/// Opções globais do `codex` que levam valor em outra palavra.
const CODEX_COM_VALOR: [&str; 21] = [
    "-c",
    "--config",
    "--enable",
    "--disable",
    "--remote",
    "--remote-auth-token-env",
    "--env",
    "-i",
    "--image",
    "-m",
    "--model",
    "--local-provider",
    "-p",
    "--profile",
    "-s",
    "--sandbox",
    "-a",
    "--ask-for-approval",
    "-C",
    "--cd",
    "--add-dir",
];

/// Papel do processo `codex` pelos argumentos (sem o executável). Sem subcomando é o TUI e o
/// primeiro posicional é o prompt; posicional desconhecido também é prompt.
pub fn papel_codex(args: &[String]) -> PapelCodex {
    if tem_opcao(args, &AJUDA) {
        return PapelCodex::Ignorado;
    }
    match primeiro_posicional(args, &CODEX_COM_VALOR) {
        None => PapelCodex::Terminal,
        Some("agents" | "exec" | "e" | "review" | "resume" | "fork") => PapelCodex::Terminal,
        Some("app-server" | "exec-server" | "mcp-server" | "mcp" | "remote-control") => {
            PapelCodex::Servidor
        }
        Some(
            "login"
            | "logout"
            | "plugin"
            | "app"
            | "completion"
            | "update"
            | "doctor"
            | "sandbox"
            | "debug"
            | "execpolicy"
            | "queue"
            | "archive"
            | "delete"
            | "unarchive"
            | "migrate-rollouts"
            | "migrate-nfs-db"
            | "features"
            | "help"
            | "tcp-tunnel"
            | "git-credential"
            | "responses-api-proxy"
            | "apply"
            | "a"
            | "cloud"
            | "cloud-tasks"
            | "stdio-to-uds",
        ) => PapelCodex::Ignorado,
        Some(_) => PapelCodex::Terminal,
    }
}

/// De quem é uma conversa do Codex.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClasseConversa {
    /// Subagente de outra conversa: não conta.
    Subagente,
    /// Aberta por um terminal (TUI ou `codex exec`).
    Terminal,
    /// Aberta num servidor local (aplicativo, extensão) ou de origem desconhecida.
    Servidor,
}

/// Classe pela primeira linha (`session_meta`) do `rollout-*.jsonl`. Linha ilegível, ou que não
/// é `session_meta`, vale como conversa de servidor.
pub fn classe_da_session_meta(linha: &[u8]) -> ClasseConversa {
    let Ok(Value::Object(o)) = serde_json::from_slice::<Value>(linha) else {
        return ClasseConversa::Servidor;
    };
    if o.get("type").and_then(Value::as_str) != Some("session_meta") {
        return ClasseConversa::Servidor;
    }
    let Some(payload) = o.get("payload").and_then(Value::as_object) else {
        return ClasseConversa::Servidor;
    };
    let origem = payload.get("source");
    let subagente = origem.is_some_and(|s| {
        s.as_object().is_some_and(|o| o.contains_key("subagent")) || s.as_str() == Some("subagent")
    }) || payload.get("thread_source").and_then(Value::as_str) == Some("subagent");
    if subagente {
        return ClasseConversa::Subagente;
    }
    let originator = payload.get("originator").and_then(Value::as_str);
    if matches!(
        originator,
        Some("codex-tui" | "codex_exec" | "codex_cli_rs")
    ) || matches!(origem.and_then(Value::as_str), Some("cli" | "exec"))
    {
        return ClasseConversa::Terminal;
    }
    ClasseConversa::Servidor
}

/// A primeira linha do arquivo, até [`TETO_SESSION_META`]; mais longa que isso, nada. O segundo
/// valor diz se a linha terminou em `\n`: arquivo vazio ou linha ainda em gravação não terminou.
fn primeira_linha(arquivo: &Path) -> Option<(Vec<u8>, bool)> {
    let f = fs::File::open(arquivo).ok()?;
    if !f.metadata().ok()?.is_file() {
        return None;
    }
    let mut dados = Vec::new();
    f.take(TETO_SESSION_META + 1).read_to_end(&mut dados).ok()?;
    match dados.iter().position(|c| *c == b'\n') {
        Some(i) => {
            dados.truncate(i);
            Some((dados, true))
        }
        None if dados.len() as u64 > TETO_SESSION_META => None,
        None => Some((dados, false)),
    }
}

/// `(mtime, tamanho)` do arquivo e o último evento de turno que ele tinha.
type TurnoGuardado = ((i64, u64), Option<(i64, &'static str)>);

/// Classe e último turno por arquivo. A `session_meta` não muda; o último turno só é relido
/// quando o `mtime` ou o tamanho mudam. Sem isso, até 32 caudas de 1 MiB a cada 10 s.
#[derive(Debug, Default)]
pub struct CacheCodex {
    classes: HashMap<PathBuf, ClasseConversa>,
    turnos: HashMap<PathBuf, TurnoGuardado>,
}

impl CacheCodex {
    fn classe(&mut self, arquivo: &Path) -> ClasseConversa {
        if let Some(c) = self.classes.get(arquivo) {
            return *c;
        }
        let Some((linha, completa)) = primeira_linha(arquivo) else {
            // Ilegível agora: vale como servidor, sem guardar.
            return ClasseConversa::Servidor;
        };
        let c = classe_da_session_meta(&linha);
        if !completa {
            // Arquivo vazio ou `session_meta` ainda em gravação: a classe de agora não vale depois.
            return c;
        }
        if self.classes.len() >= TETO_CACHE {
            self.classes.clear();
        }
        self.classes.insert(arquivo.to_path_buf(), c);
        c
    }

    fn em_andamento(&mut self, arquivo: &Path) -> bool {
        let Ok(meta) = fs::metadata(arquivo) else {
            return false;
        };
        let chave = (mtime(arquivo), meta.len());
        let ultimo = match self.turnos.get(arquivo) {
            Some((k, u)) if *k == chave => *u,
            _ => {
                let u = ultimo_evento_de_turno(arquivo);
                if self.turnos.len() >= TETO_CACHE {
                    self.turnos.clear();
                }
                self.turnos.insert(arquivo.to_path_buf(), (chave, u));
                u
            }
        };
        matches!(ultimo, Some((_, "task_started")))
    }
}

/// O que a contagem do Codex lê.
#[derive(Debug)]
pub struct EntradaCodex<'a> {
    /// Pasta pessoal (de onde saem as pastas `.codex/sessions/AAAA/MM/DD`).
    pub home: &'a Path,
    /// Lista de processos de agora.
    pub procs: &'a [Proc],
    /// Raiz do `/proc` (Linux); `None` nos outros sistemas.
    pub raiz_proc: Option<&'a Path>,
    /// Epoch de agora.
    pub agora: i64,
    /// Pid do serviço.
    pub servico: u32,
}

enum Fd {
    Rollouts(Vec<PathBuf>),
    Sumiu,
    Falha,
}

/// `rollout-*.jsonl` distintos abertos em `<raiz>/<pid>/fd`.
fn rollouts_abertos(raiz: &Path, pid: u32) -> Fd {
    let base = raiz.join(pid.to_string());
    let sumiu = |base: &Path| !base.exists();
    let lista = match fs::read_dir(base.join("fd")) {
        Ok(l) => l,
        Err(e) if e.kind() == ErrorKind::NotFound || sumiu(&base) => return Fd::Sumiu,
        Err(_) => return Fd::Falha,
    };
    let mut achados: Vec<PathBuf> = Vec::new();
    for entrada in lista {
        let Ok(entrada) = entrada else {
            return if sumiu(&base) { Fd::Sumiu } else { Fd::Falha };
        };
        let alvo = match fs::read_link(entrada.path()) {
            Ok(a) => a,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(_) if sumiu(&base) => return Fd::Sumiu,
            Err(_) => return Fd::Falha,
        };
        let rollout = alvo.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
            n.starts_with("rollout-")
                && Path::new(n)
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("jsonl"))
        });
        if rollout && !achados.contains(&alvo) {
            achados.push(alvo);
        }
    }
    Fd::Rollouts(achados)
}

/// Conversas abertas no Codex. `None` = não deu para saber.
pub fn sessoes_codex(e: &EntradaCodex<'_>, cache: &mut CacheCodex) -> Option<i64> {
    if e.procs.is_empty() {
        return None;
    }
    let mapa = crate::sessoes::mapa_de(e.procs);
    let mut terminais: Vec<&Proc> = Vec::new();
    let mut servidores: Vec<&Proc> = Vec::new();
    let mut ilegiveis: Vec<&Proc> = Vec::new();
    for p in e.procs {
        if !p.e_candidato() || p.nome_exato() != "codex" || e_coleta(p, &mapa, e.servico) {
            continue;
        }
        match p.meu {
            Some(false) => {}
            None => ilegiveis.push(p),
            Some(true) => match papel_codex(&p.palavras()) {
                PapelCodex::Terminal => terminais.push(p),
                PapelCodex::Servidor => servidores.push(p),
                PapelCodex::Ignorado => {}
            },
        }
    }
    let t = terminais.len() as i64;
    match e.raiz_proc {
        Some(raiz) => {
            if !ilegiveis.is_empty() {
                return None;
            }
            sessoes_codex_com_proc(raiz, &terminais, &servidores, cache)
        }
        None => sessoes_codex_sem_proc(e, t, &servidores, &ilegiveis, cache),
    }
}

fn sessoes_codex_com_proc(
    raiz: &Path,
    terminais: &[&Proc],
    servidores: &[&Proc],
    cache: &mut CacheCodex,
) -> Option<i64> {
    let t = terminais.len() as i64;
    if servidores.is_empty() {
        return Some(t);
    }
    let mut abertos: Vec<PathBuf> = Vec::new();
    for s in servidores {
        match rollouts_abertos(raiz, s.pid) {
            Fd::Rollouts(v) => {
                for r in v {
                    if !abertos.contains(&r) {
                        abertos.push(r);
                    }
                }
            }
            Fd::Sumiu => {}
            Fd::Falha => return None,
        }
    }
    let t0 = terminais
        .iter()
        .filter(|p| !matches!(rollouts_abertos(raiz, p.pid), Fd::Rollouts(v) if !v.is_empty()))
        .count() as i64;
    let (mut s, mut ct) = (0_i64, 0_i64);
    for r in &abertos {
        match cache.classe(r) {
            ClasseConversa::Subagente => {}
            ClasseConversa::Servidor => s += 1,
            ClasseConversa::Terminal => ct += 1,
        }
    }
    Some(t + s + (ct - t0).max(0))
}

fn sessoes_codex_sem_proc(
    e: &EntradaCodex<'_>,
    t: i64,
    servidores: &[&Proc],
    ilegiveis: &[&Proc],
    cache: &mut CacheCodex,
) -> Option<i64> {
    if servidores.is_empty() && ilegiveis.is_empty() {
        return Some(t);
    }
    let mut inicios = Vec::new();
    for p in servidores.iter().chain(ilegiveis) {
        inicios.push(p.inicio?);
    }
    let limite = inicios.into_iter().min()? - FOLGA_INICIO_S;
    let mut arquivos: Vec<(i64, PathBuf)> = pastas_do_codex(e.home, e.agora)
        .iter()
        .flat_map(|d| entradas(d))
        .filter(|p| {
            p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                n.starts_with("rollout-")
                    && Path::new(n)
                        .extension()
                        .is_some_and(|x| x.eq_ignore_ascii_case("jsonl"))
            })
        })
        .map(|p| (mtime(&p), p))
        .filter(|(m, _)| *m >= limite)
        .collect();
    arquivos.sort_by_key(|(m, _)| std::cmp::Reverse(*m));
    arquivos.truncate(ARQUIVOS_CODEX);
    let (mut s, mut ct) = (0_i64, 0_i64);
    for (m, arquivo) in &arquivos {
        let idade = e.agora - m;
        match cache.classe(arquivo) {
            ClasseConversa::Subagente => {}
            ClasseConversa::Servidor => {
                if idade < JANELA_CONVERSA_CODEX_S || cache.em_andamento(arquivo) {
                    s += 1;
                }
            }
            ClasseConversa::Terminal => {
                if idade < JANELA_CONVERSA_CODEX_S && cache.em_andamento(arquivo) {
                    ct += 1;
                }
            }
        }
    }
    let extra = (ct - t).max(0);
    if !ilegiveis.is_empty() && s + extra == 0 {
        return None;
    }
    Some(t + s + extra)
}

// ---- Kiro e Antigravity ----

/// Cliente de CLI que a contagem simples cobre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClienteContado {
    /// `kiro-cli` e `kiro-cli-chat`.
    Kiro,
    /// `agy`.
    Antigravity,
}

impl ClienteContado {
    fn nomes(self) -> &'static [&'static str] {
        match self {
            ClienteContado::Kiro => &["kiro-cli", "kiro-cli-chat"],
            ClienteContado::Antigravity => &["agy"],
        }
    }

    fn e_sessao(self, args: &[String]) -> bool {
        if tem_opcao(args, &AJUDA) || args.iter().any(|a| a == "/usage" || a == "--worker") {
            return false;
        }
        match self {
            ClienteContado::Kiro => {
                match primeiro_posicional(args, &["--agent", "--resume-id", "--repo"]) {
                    None | Some("acp") => true,
                    Some("chat") => !tem_opcao(
                        args,
                        &[
                            "--list-models",
                            "-l",
                            "--list-sessions",
                            "-d",
                            "--delete-session",
                        ],
                    ),
                    Some(_) => false,
                }
            }
            // O subcomando do `agy` é sempre o primeiro argumento.
            ClienteContado::Antigravity => match args.first().map(String::as_str) {
                None | Some("acp" | "agentview") => true,
                Some(a) => a.starts_with('-'),
            },
        }
    }
}

/// Sessões de `cliente`: cada processo do usuário que é conversa ou sessão, sem a coleta, sem
/// os filhos do mesmo cliente e sem os subcomandos que não abrem sessão. Processo do cliente
/// de que não se sabe o dono (`meu` desconhecido) e sem ancestral do mesmo cliente deixa o
/// número ausente.
pub fn sessoes_cli(cliente: ClienteContado, procs: &[Proc], servico: u32) -> Option<i64> {
    if procs.is_empty() {
        return None;
    }
    let mapa = crate::sessoes::mapa_de(procs);
    let nomes = cliente.nomes();
    let do_cliente = |p: &Proc| p.e_candidato() && nomes.contains(&p.nome_exato().as_str());
    let mut total = 0;
    for p in procs.iter().filter(|p| do_cliente(p)) {
        if e_coleta(p, &mapa, servico) || ancestrais(p, &mapa).into_iter().any(do_cliente) {
            continue;
        }
        match p.meu {
            Some(false) => {}
            None => return None,
            Some(true) => {
                if cliente.e_sessao(&p.palavras()) {
                    total += 1;
                }
            }
        }
    }
    Some(total)
}

// ---- Claude ----

/// Conta do Claude que a contagem conhece.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContaClaude {
    /// `claude` ou `claude:<hash8>`.
    pub id: String,
    /// Pasta de configuração (a que tem `sessions/`).
    pub pasta: PathBuf,
    /// `chave` da identidade, quando o `.claude.json` a traz.
    pub chave: Option<String>,
}

/// O que a contagem do Claude usa. O provedor o guarda a cada descoberta de contas.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EstadoClaude {
    /// Contas visíveis, a principal primeiro.
    pub contas: Vec<ContaClaude>,
    /// Pastas de contas escondidas por identidade repetida, com o `id` da conta dona.
    pub escondidas: Vec<(String, PathBuf)>,
    /// `chave` da conta que o app Claude Desktop usa, quando se sabe.
    pub desktop: Option<String>,
}

enum Destino<'a> {
    Conta(&'a str),
    Nenhum,
    Ambiguo,
}

/// Para onde vão as sessões do Desktop (`entrypoint` `claude-desktop*`).
fn destino_do_desktop<'a>(e: &'a EstadoClaude) -> Destino<'a> {
    let unica = (e.contas.len() == 1).then(|| e.contas[0].id.as_str());
    if let Some(chave) = e.desktop.as_deref() {
        if let Some(c) = e.contas.iter().find(|c| c.chave.as_deref() == Some(chave)) {
            return Destino::Conta(&c.id);
        }
        if e.contas.iter().all(|c| c.chave.is_some()) {
            return Destino::Nenhum;
        }
    }
    unica.map_or(Destino::Ambiguo, Destino::Conta)
}

enum Arquivo {
    Bytes(Vec<u8>),
    Sumiu,
    Falha,
}

fn ler_sessao(arquivo: &Path) -> Arquivo {
    let f = match fs::File::open(arquivo) {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => return Arquivo::Sumiu,
        Err(_) => return Arquivo::Falha,
    };
    if !f.metadata().is_ok_and(|m| m.is_file()) {
        return Arquivo::Falha;
    }
    let mut dados = Vec::new();
    if f.take(TETO_SESSAO_CLAUDE + 1)
        .read_to_end(&mut dados)
        .is_err()
        || dados.len() as u64 > TETO_SESSAO_CLAUDE
    {
        return Arquivo::Falha;
    }
    Arquivo::Bytes(dados)
}

/// Sessões vivas de uma pasta: o pid de cada uma e se é do Desktop. `Err` = não deu para saber.
fn varrer_pasta(
    pasta: &Path,
    ctx: &ContextoClaude<'_>,
    vivos: &HashSet<u32>,
) -> Result<Option<Vec<(u32, bool)>>, ()> {
    let lista = match fs::read_dir(pasta.join("sessions")) {
        Ok(l) => l,
        // Sem a pasta: quem decide é `sessoes_claude`, depois de varrer as outras.
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(()),
    };
    // (caminho, o nome é um pid vivo)
    let mut arquivos: Vec<(PathBuf, bool)> = Vec::new();
    for entrada in lista {
        let caminho = entrada.map_err(|_| ())?.path();
        if caminho.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let pid = caminho
            .file_stem()
            .and_then(|n| n.to_str())
            .and_then(|n| n.parse::<u32>().ok());
        match pid {
            Some(pid) if !vivos.contains(&pid) => {}
            Some(_) => arquivos.push((caminho, true)),
            None => arquivos.push((caminho, false)),
        }
    }
    // Mais arquivos que o teto: a leitura ficaria pela metade, então não se sabe.
    if arquivos.len() > TETO_ARQUIVOS {
        return Err(());
    }
    let mut achadas = Vec::new();
    for (caminho, pid_vivo) in arquivos {
        let bytes = match ler_sessao(&caminho) {
            Arquivo::Bytes(b) => b,
            Arquivo::Sumiu => continue,
            Arquivo::Falha if pid_vivo => return Err(()),
            Arquivo::Falha => continue,
        };
        let Ok(Value::Object(o)) = serde_json::from_slice::<Value>(&bytes) else {
            if pid_vivo {
                return Err(());
            }
            continue;
        };
        match identidade_claude(&o, ctx, true) {
            // O `remote-control` é o servidor, não uma sessão.
            Identidade::Valida(p) if e_remote_control(p) => {}
            Identidade::Valida(p) => {
                let desktop = o
                    .get("entrypoint")
                    .and_then(Value::as_str)
                    .is_some_and(|s| s.starts_with("claude-desktop"));
                achadas.push((p.pid, desktop));
            }
            Identidade::Recusada => {}
            Identidade::SemProva => return Err(()),
        }
    }
    Ok(Some(achadas))
}

/// Sessões do Claude por conta. Conta ausente do resultado = não deu para saber.
pub fn sessoes_claude(e: &EstadoClaude, procs: &[Proc]) -> Vec<(String, i64)> {
    if procs.is_empty() || e.contas.is_empty() {
        return Vec::new();
    }
    let ctx = ContextoClaude::novo(procs);
    let vivos: HashSet<u32> = procs.iter().map(|p| p.pid).collect();
    let pastas = e
        .contas
        .iter()
        .map(|c| (c.id.as_str(), c.pasta.as_path()))
        .chain(e.escondidas.iter().map(|(i, p)| (i.as_str(), p.as_path())));
    let mut vistos: HashSet<u32> = HashSet::new();
    // Por dono: sessões que não são do Desktop e as do Desktop.
    let mut normais: HashMap<&str, i64> = HashMap::new();
    let mut desktop_total = 0_i64;
    let mut falhou: HashSet<&str> = HashSet::new();
    // Pastas sem `sessions`: valem 0, salvo se sobrar um `claude` vivo sem arquivo.
    let mut sem_pasta: Vec<&str> = Vec::new();
    for (dono, pasta) in pastas {
        match varrer_pasta(pasta, &ctx, &vivos) {
            Err(()) => {
                falhou.insert(dono);
            }
            Ok(None) => sem_pasta.push(dono),
            Ok(Some(achadas)) => {
                for (pid, desktop) in achadas {
                    if !vistos.insert(pid) {
                        continue;
                    }
                    if desktop {
                        desktop_total += 1;
                    } else {
                        *normais.entry(dono).or_default() += 1;
                    }
                }
            }
        }
    }
    let sobra = procs.iter().any(|p| {
        e_sessao_claude(p) && !e_coleta(p, ctx.mapa(), ctx.servico()) && !vistos.contains(&p.pid)
    });
    if sobra {
        falhou.extend(sem_pasta);
    }
    let destino = destino_do_desktop(e);
    // Com pasta ilegível pode haver sessão do Desktop que não se viu.
    let incerto = desktop_total > 0 || !falhou.is_empty();
    e.contas
        .iter()
        .filter_map(|c| {
            let id = c.id.as_str();
            if falhou.contains(id) {
                return None;
            }
            let do_desktop = match destino {
                Destino::Conta(alvo) if alvo == id => {
                    if !falhou.is_empty() {
                        return None;
                    }
                    desktop_total
                }
                Destino::Ambiguo if incerto => return None,
                _ => 0,
            };
            Some((
                c.id.clone(),
                normais.get(id).copied().unwrap_or(0) + do_desktop,
            ))
        })
        .collect()
}
