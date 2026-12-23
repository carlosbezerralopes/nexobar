//! Processos do sistema e `claude_sessoes`: a contagem de processos `claude` do `telemetria.sh`,
//! sem `remote-control` e sem a coleta das contas. A lista de processos entra por [`Processos`],
//! então os testes usam processos sintéticos.
//!
//! Além do nome e do início, cada [`Proc`] pode dizer de quem é (`meu`) e com que argumentos
//! rodou (`argumentos`). O `meu` vem do uid do `ps` para todo processo (Unix) ou da linha de
//! comando legível (Windows, só candidatos). Os `argumentos` só vão para os candidatos a sessão
//! de cliente de IA, porque a linha de comando pode levar texto de prompt: o `Debug` do
//! [`Proc`] nunca os mostra.

use nexobar_contrato::nulavel::Nulavel;
use nexobar_motor::sensores::{Leitura, Sensores};
use std::collections::HashMap;
use std::fmt::{self, Debug};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Um processo como a lista do sistema o mostra.
#[derive(Clone, PartialEq, Eq)]
pub struct Proc {
    /// Identificador.
    pub pid: u32,
    /// Pai, quando o sistema o informa (`tasklist` não informa).
    pub pai: Option<u32>,
    /// Epoch do início, quando o sistema o informa (o Windows, por `tasklist`, não informa).
    pub inicio: Option<i64>,
    /// Linha de comando; no Windows, só o nome da imagem. A primeira palavra é o executável.
    pub linha: String,
    /// O ambiente leva `IA_CONTAS_COLETA=1`: é a coleta de contas do próprio serviço.
    pub coleta: bool,
    /// Caminho completo da imagem, quando o sistema o informa (Windows, por CIM). A `linha`
    /// não serve: um caminho com espaço quebraria a primeira palavra.
    pub imagem: Option<String>,
    /// É do usuário do serviço e não é de contêiner. `None`: não deu para saber (no Windows, o
    /// processo elevado do mesmo usuário aparece sem linha de comando).
    pub meu: Option<bool>,
    /// Argumentos exatos, sem o executável. Só os candidatos a sessão de cliente de IA os levam.
    pub argumentos: Option<Vec<String>>,
}

/// Sem `linha`, `argumentos` nem `imagem`: a linha de comando pode levar texto de prompt.
impl Debug for Proc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Proc")
            .field("nome", &self.nome())
            .field("pid", &self.pid)
            .field("pai", &self.pai)
            .field("inicio", &self.inicio)
            .field("coleta", &self.coleta)
            .field("meu", &self.meu)
            .finish()
    }
}

/// Executáveis dos clientes de IA que podem ser sessão (nome exato, sem `.exe`).
const CANDIDATOS: [&str; 5] = ["claude", "codex", "kiro-cli", "kiro-cli-chat", "agy"];

impl Proc {
    /// Processo sem início conhecido nem coleta (uso dos testes).
    pub fn simples(pid: u32, linha: &str) -> Self {
        Self {
            pid,
            pai: None,
            inicio: None,
            linha: linha.to_string(),
            coleta: false,
            imagem: None,
            meu: None,
            argumentos: None,
        }
    }

    /// O executável é de um cliente de IA que pode abrir sessão.
    pub fn e_candidato(&self) -> bool {
        let primeiro = self.linha.split_whitespace().next().unwrap_or("");
        CANDIDATOS.contains(&nome_base_exato(primeiro).as_str())
            || normalizar(primeiro).contains("/claude/versions/")
    }

    /// Argumentos sem o executável: os exatos, quando o sistema os deu; senão, as palavras da
    /// `linha` depois da primeira.
    pub fn palavras(&self) -> Vec<String> {
        match &self.argumentos {
            Some(a) => a.clone(),
            None => self
                .linha
                .split_whitespace()
                .skip(1)
                .map(str::to_string)
                .collect(),
        }
    }

    /// Executável sem pasta e sem `.exe`, em minúsculas.
    pub fn nome(&self) -> String {
        nome_base(self.linha.split_whitespace().next().unwrap_or(""))
    }

    /// Executável sem pasta e sem `.exe`, respeitando as maiúsculas: `claude` não é `Claude`
    /// (o aplicativo Claude Desktop e o `Claude Helper`), como no `telemetria.sh`.
    pub fn nome_exato(&self) -> String {
        nome_base_exato(self.linha.split_whitespace().next().unwrap_or(""))
    }
}

fn normalizar(caminho: &str) -> String {
    caminho.replace('\\', "/")
}

fn nome_base_exato(executavel: &str) -> String {
    let n = normalizar(executavel);
    let base = n.rsplit('/').next().unwrap_or("");
    let sem_exe = match base.len().checked_sub(4).and_then(|i| base.get(i..)) {
        Some(fim) if fim.eq_ignore_ascii_case(".exe") => &base[..base.len() - 4],
        _ => base,
    };
    sem_exe.to_string()
}

fn nome_base(executavel: &str) -> String {
    nome_base_exato(executavel).to_lowercase()
}

/// A imagem é do aplicativo Claude Desktop (MSIX em `WindowsApps` ou o instalador antigo em
/// `AnthropicClaude`), não do Claude Code.
fn imagem_do_claude_desktop(imagem: &str) -> bool {
    let n = normalizar(imagem).to_lowercase();
    n.contains("/windowsapps/claude_") || n.contains("/anthropicclaude/")
}

/// Fonte da lista de processos.
pub trait Processos: Send + Sync + Debug {
    /// Processos de agora. Falha do sistema dá lista vazia.
    fn listar(&self) -> Vec<Proc>;
}

/// Lista fixa, para teste.
#[derive(Debug, Clone, Default)]
pub struct ProcessosFixos(pub Vec<Proc>);

impl Processos for ProcessosFixos {
    fn listar(&self) -> Vec<Proc> {
        self.0.clone()
    }
}

/// Cache da lista: a lista do sistema é cara (`tasklist`, `ps`) e várias fontes a pedem.
/// Compartilhe um só `Arc` entre os sensores e os provedores. A coleta roda sem o `Mutex`: quem
/// chega durante ela recebe a última lista boa. Coleta que falha (lista vazia) mantém a última
/// lista boa até a validade seguinte.
#[derive(Debug)]
pub struct ProcessosEmCache {
    base: Arc<dyn Processos>,
    validade: Duration,
    guardada: Mutex<Option<(Instant, Vec<Proc>)>>,
    coletando: AtomicBool,
}

impl ProcessosEmCache {
    /// Guarda a lista de `base` por `validade`.
    pub fn novo(base: Arc<dyn Processos>, validade: Duration) -> Self {
        Self {
            base,
            validade,
            guardada: Mutex::new(None),
            coletando: AtomicBool::new(false),
        }
    }

    fn guardada(&self) -> MutexGuard<'_, Option<(Instant, Vec<Proc>)>> {
        self.guardada.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Processos for ProcessosEmCache {
    fn listar(&self) -> Vec<Proc> {
        let anterior = {
            let g = self.guardada();
            match g.as_ref() {
                Some((quando, lista)) if quando.elapsed() < self.validade => return lista.clone(),
                Some((_, lista)) => Some(lista.clone()),
                None => None,
            }
        };
        if self.coletando.swap(true, Ordering::Acquire) {
            // Outra thread já coleta: não abre um segundo processo.
            return anterior.unwrap_or_default();
        }
        struct Libera<'a>(&'a AtomicBool);
        impl Drop for Libera<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        let _libera = Libera(&self.coletando);
        let nova = self.base.listar();
        let lista = if nova.is_empty() {
            anterior.unwrap_or_default()
        } else {
            nova
        };
        *self.guardada() = Some((Instant::now(), lista.clone()));
        lista
    }
}

/// `remote-control` só vale como primeiro argumento (como no app do Mac): um prompt com a
/// palavra não descarta a sessão.
pub(crate) fn e_remote_control(p: &Proc) -> bool {
    match &p.argumentos {
        Some(a) => a.first().is_some_and(|w| w == "remote-control"),
        None => p.linha.split_whitespace().nth(1) == Some("remote-control"),
    }
}

/// A linha é de um processo `claude` que conta como sessão: o executável é `claude` (ou está em
/// `.../claude/versions/...`), com esse nome em minúsculas (o `telemetria.sh` compara assim, e
/// `Claude`/`Claude Helper` são o aplicativo), sem `remote-control` como primeiro argumento, sem
/// ser a coleta das contas, sem ser de outro usuário nem de contêiner (`meu` falso) e, onde a
/// imagem é conhecida, sem ser do Claude Desktop.
pub fn e_sessao_claude(p: &Proc) -> bool {
    let Some(primeiro) = p.linha.split_whitespace().next() else {
        return false;
    };
    let eh_claude =
        nome_base_exato(primeiro) == "claude" || normalizar(primeiro).contains("/claude/versions/");
    let desktop = p.imagem.as_deref().is_some_and(imagem_do_claude_desktop);
    eh_claude
        && !e_remote_control(p)
        && !desktop
        && !p.coleta
        && p.meu != Some(false)
        && nome_base(primeiro) != "ia-contas-claude"
}

/// Processos por pid, para subir a árvore.
pub fn mapa_de(procs: &[Proc]) -> HashMap<u32, &Proc> {
    procs.iter().map(|p| (p.pid, p)).collect()
}

/// Níveis que a subida pela árvore percorre no máximo.
const NIVEIS_MAXIMOS: usize = 32;

/// Ancestrais de `p`, do pai para cima, sem laço e sem passar de [`NIVEIS_MAXIMOS`]. A subida
/// para num pai que começou depois do filho: o pid foi reciclado.
pub fn ancestrais<'a>(p: &'a Proc, mapa: &HashMap<u32, &'a Proc>) -> Vec<&'a Proc> {
    let mut saida: Vec<&Proc> = Vec::new();
    let mut atual = p;
    while saida.len() < NIVEIS_MAXIMOS {
        let Some(pai) = atual.pai.and_then(|i| mapa.get(&i).copied()) else {
            break;
        };
        if pai.pid == p.pid
            || saida.iter().any(|a| a.pid == pai.pid)
            || matches!((pai.inicio, atual.inicio), (Some(a), Some(b)) if a > b)
        {
            break;
        }
        saida.push(pai);
        atual = pai;
    }
    saida
}

/// O processo é a coleta de contas: leva a marca (`coleta`) ou descende de um processo
/// `nexobar*` ou do próprio serviço (`servico` é o pid dele).
pub fn e_coleta(p: &Proc, mapa: &HashMap<u32, &Proc>, servico: u32) -> bool {
    if p.coleta {
        return true;
    }
    let mut atual = p;
    for _ in 0..NIVEIS_MAXIMOS {
        let Some(pai_pid) = atual.pai else {
            return false;
        };
        if pai_pid == servico {
            return true;
        }
        let Some(pai) = mapa.get(&pai_pid).copied() else {
            return false;
        };
        if pai.pid == p.pid || matches!((pai.inicio, atual.inicio), (Some(a), Some(b)) if a > b) {
            return false;
        }
        if pai.nome().starts_with("nexobar") || pai.coleta {
            return true;
        }
        atual = pai;
    }
    false
}

/// `claude_sessoes`: quantos processos contam como sessão.
pub fn contar_claude(procs: &[Proc]) -> i64 {
    procs.iter().filter(|p| e_sessao_claude(p)).count() as i64
}

/// Sensores que preenchem `claude_sessoes` quando o sensor de baixo não o informa.
pub struct SensoresComSessoes {
    base: Box<dyn Sensores>,
    processos: Arc<dyn Processos>,
}

impl std::fmt::Debug for SensoresComSessoes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SensoresComSessoes").finish_non_exhaustive()
    }
}

impl SensoresComSessoes {
    /// Envolve `base`.
    pub fn novo(base: Box<dyn Sensores>, processos: Arc<dyn Processos>) -> Self {
        Self { base, processos }
    }
}

impl Sensores for SensoresComSessoes {
    fn ler(&mut self) -> Leitura {
        let mut l = self.base.ler();
        if matches!(l.claude_sessoes, Nulavel::Ausente) {
            l.claude_sessoes = Nulavel::Valor(contar_claude(&self.processos.listar()));
        }
        l
    }
}

// ---- lista do sistema ----

/// Segundos de `[[dd-]hh:]mm:ss` (a coluna `etime` do `ps`).
pub fn segundos_de_etime(texto: &str) -> Option<i64> {
    let (dias, resto) = match texto.split_once('-') {
        Some((d, r)) => (d.parse::<i64>().ok()?, r),
        None => (0, texto),
    };
    let partes: Vec<i64> = resto
        .split(':')
        .map(|p| p.parse::<i64>().ok())
        .collect::<Option<_>>()?;
    let s = match partes.as_slice() {
        [m, s] => m * 60 + s,
        [h, m, s] => (h * 60 + m) * 60 + s,
        _ => return None,
    };
    (partes.iter().all(|p| *p >= 0)).then_some(dias * 86_400 + s)
}

/// As `n` primeiras palavras da linha e o resto (sem espaço nas pontas).
fn colunas(linha: &str, n: usize) -> Option<(Vec<&str>, &str)> {
    let mut resto = linha.trim_start();
    let mut palavras = Vec::with_capacity(n);
    for _ in 0..n {
        let fim = resto.find(char::is_whitespace).unwrap_or(resto.len());
        if fim == 0 {
            return None;
        }
        palavras.push(&resto[..fim]);
        resto = resto[fim..].trim_start();
    }
    Some((palavras, resto.trim_end()))
}

/// Saída de `ps -eo pid=,ppid=,uid=,etime=,args=` em processos. `agora` é o epoch da leitura e
/// `servico` o pid do serviço: o uid da linha dele diz quem é "meu". Sem a linha do serviço,
/// `meu` fica `None`. `argumentos` fica `None`: o `ps` junta os argumentos num texto só.
pub fn interpretar_ps(saida: &str, agora: i64, servico: u32) -> Vec<Proc> {
    let linhas: Vec<(u32, u32, u32, i64, &str)> = saida
        .lines()
        .filter_map(|linha| {
            let (c, resto) = colunas(linha, 4)?;
            Some((
                c[0].parse().ok()?,
                c[1].parse().ok()?,
                c[2].parse().ok()?,
                segundos_de_etime(c[3])?,
                resto,
            ))
        })
        .collect();
    let uid_servico = linhas
        .iter()
        .find(|(pid, ..)| *pid == servico)
        .map(|(_, _, uid, ..)| *uid);
    linhas
        .into_iter()
        .map(|(pid, ppid, uid, etime, args)| Proc {
            pid,
            pai: Some(ppid),
            inicio: Some(agora - etime),
            linha: args.to_string(),
            coleta: false,
            imagem: None,
            meu: uid_servico.map(|u| u == uid),
            argumentos: None,
        })
        .collect()
}

/// Saída de `tasklist /FO CSV /NH` em processos (nome da imagem e pid; sem início).
pub fn interpretar_tasklist(saida: &str) -> Vec<Proc> {
    saida
        .lines()
        .filter_map(|linha| {
            let campos: Vec<&str> = linha.trim().trim_matches('"').split("\",\"").collect();
            let nome = campos.first()?.trim();
            let pid = campos.get(1)?.trim().parse::<u32>().ok()?;
            (!nome.is_empty()).then(|| Proc::simples(pid, nome))
        })
        .collect()
}

/// Saída do script de [`SCRIPT_CIM`]: `pid<TAB>nome<TAB>início em ms<TAB>caminho<TAB>pai<TAB>linha
/// de comando` por linha. A última coluna só vem preenchida para os candidatos. A `linha` leva o
/// nome da imagem (sem o caminho, que pode ter espaço); o caminho vai em `imagem`. O nome é o do
/// arquivo em disco (`claude.exe` do Claude Code, `Claude.exe` do Desktop).
///
/// Com o token limitado do serviço, a linha de comando só é legível para processo do próprio
/// usuário: candidato com linha legível é `meu`; sem ela (outro usuário ou elevado), `meu` fica
/// `None`.
pub fn interpretar_cim(saida: &str) -> Vec<Proc> {
    interpretar_cim_do_servico(saida, None)
}

/// Como [`interpretar_cim`], e marca como coleta o processo cujo pai é `servico`: o Claude da
/// consulta `/usage` nasce do próprio serviço (ConPTY) e não é sessão do usuário. O `claude.exe`
/// da coleta não leva o ambiente à vista no Windows, então o pai é a marca.
pub fn interpretar_cim_do_servico(saida: &str, servico: Option<u32>) -> Vec<Proc> {
    saida
        .lines()
        .filter_map(|linha| {
            let mut c = linha.trim_end_matches('\r').split('\t');
            let pid = c.next()?.trim().parse::<u32>().ok()?;
            let nome = c.next()?.trim();
            let inicio = c.next()?.trim().parse::<i64>().ok().map(|ms| ms / 1000);
            let imagem = c.next().map(str::trim).filter(|s| !s.is_empty());
            let pai = c.next().and_then(|p| p.trim().parse::<u32>().ok());
            let comando = c.next().map(str::trim).filter(|s| !s.is_empty());
            if nome.is_empty() {
                return None;
            }
            let mut p = Proc {
                pid,
                pai,
                inicio,
                linha: nome.to_string(),
                coleta: servico.is_some() && pai == servico,
                imagem: imagem.map(str::to_string),
                meu: None,
                argumentos: None,
            };
            if let (true, Some(comando)) = (p.e_candidato(), comando) {
                let mut argv = dividir_linha_windows(comando);
                if !argv.is_empty() {
                    argv.remove(0);
                }
                p.argumentos = Some(argv);
                p.meu = Some(true);
            }
            Some(p)
        })
        .collect()
}

/// Separa uma linha de comando do Windows como o `CommandLineToArgvW`: o primeiro item (o
/// programa) vai até a aspa de fechamento ou o espaço, sem tratar barra invertida; nos demais,
/// `2n` barras antes de aspa dão `n` barras e a aspa abre ou fecha o trecho, `2n+1` barras dão
/// `n` barras e uma aspa literal, e barra sem aspa depois fica como está. Dentro de aspas, `""`
/// dá uma aspa literal.
pub fn dividir_linha_windows(linha: &str) -> Vec<String> {
    let c: Vec<char> = linha.chars().collect();
    let mut i = 0;
    let mut saida = Vec::new();
    while i < c.len() && c[i].is_whitespace() {
        i += 1;
    }
    if i >= c.len() {
        return saida;
    }
    let mut programa = String::new();
    if c[i] == '"' {
        i += 1;
        while i < c.len() && c[i] != '"' {
            programa.push(c[i]);
            i += 1;
        }
        i += 1;
    } else {
        while i < c.len() && !c[i].is_whitespace() {
            programa.push(c[i]);
            i += 1;
        }
    }
    saida.push(programa);
    loop {
        while i < c.len() && c[i].is_whitespace() {
            i += 1;
        }
        if i >= c.len() {
            return saida;
        }
        let mut arg = String::new();
        let mut aspas = false;
        while i < c.len() {
            let ch = c[i];
            if ch == '\\' {
                let mut barras = 0;
                while i < c.len() && c[i] == '\\' {
                    barras += 1;
                    i += 1;
                }
                if i < c.len() && c[i] == '"' {
                    arg.extend(std::iter::repeat_n('\\', barras / 2));
                    if barras % 2 == 1 {
                        arg.push('"');
                        i += 1;
                    }
                } else {
                    arg.extend(std::iter::repeat_n('\\', barras));
                }
            } else if ch == '"' {
                if aspas && c.get(i + 1) == Some(&'"') {
                    arg.push('"');
                    i += 2;
                } else {
                    aspas = !aspas;
                    i += 1;
                }
            } else if ch.is_whitespace() && !aspas {
                break;
            } else {
                arg.push(ch);
                i += 1;
            }
        }
        saida.push(arg);
    }
}

/// Lista os processos do Windows com início, caminho, pai e, só dos candidatos, a linha de
/// comando (TAB, CR e LF viram espaço; corte em 2048 caracteres). O script vai por `-Command`:
/// só aspas simples. O `-cmatch` respeita as maiúsculas: `Claude.exe` do Desktop não entra.
pub const SCRIPT_CIM: &str = "Get-CimInstance Win32_Process -Property ProcessId,Name,CreationDate,ExecutablePath,ParentProcessId,CommandLine | ForEach-Object { $c = ''; if ($_.CommandLine -and $_.Name -cmatch '^(claude|codex|kiro-cli|kiro-cli-chat|agy)(\\.exe)?$') { $c = ($_.CommandLine -replace '[\\t\\r\\n]', ' '); if ($c.Length -gt 2048) { $c = $c.Substring(0, 2048) } }; @($_.ProcessId, $_.Name, $(if ($_.CreationDate) { [DateTimeOffset]::new($_.CreationDate).ToUnixTimeMilliseconds() }), $_.ExecutablePath, $_.ParentProcessId, $c) -join [char]9 }";

/// Prazo do `pwsh`: WMI travado não pode prender o laço do motor.
#[cfg(windows)]
const PRAZO_LISTA: Duration = Duration::from_secs(5);

#[cfg(windows)]
fn processos_windows() -> Vec<Proc> {
    use crate::processo::{Chamada, Motivo, rodar_texto};
    let pasta = std::env::temp_dir();
    let rodar = |programa: &str, args: &[&str]| {
        rodar_texto(
            &Chamada {
                programa: programa.into(),
                args: args.iter().map(Into::into).collect(),
                pasta: pasta.clone(),
            },
            PRAZO_LISTA,
        )
    };
    for shell in ["pwsh", "powershell"] {
        match rodar(
            shell,
            &["-NoProfile", "-NonInteractive", "-Command", SCRIPT_CIM],
        ) {
            Ok(saida) => {
                let lista = interpretar_cim_do_servico(&saida, Some(std::process::id()));
                if !lista.is_empty() {
                    return lista;
                }
            }
            // WMI travado trava os dois shells: não gasta outro prazo no `powershell`.
            Err(Motivo::Tempo) => break,
            Err(_) => {}
        }
    }
    match rodar("tasklist", &["/FO", "CSV", "/NH"]) {
        Ok(saida) => interpretar_tasklist(&saida),
        Err(_) => Vec::new(),
    }
}

#[cfg(not(windows))]
fn processos_windows() -> Vec<Proc> {
    Vec::new()
}

/// Lê até `teto` bytes de um arquivo de `/proc`; erro ou arquivo ausente dá `None`.
fn ler_proc(caminho: &Path, teto: u64) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut dados = Vec::new();
    std::fs::File::open(caminho)
        .ok()?
        .take(teto)
        .read_to_end(&mut dados)
        .ok()?;
    Some(dados)
}

/// O `status` mostra mais de um número em `NSpid`: o processo vive num pid namespace filho
/// (contêiner), mesmo com o uid do serviço.
fn em_conteiner(status: &str) -> bool {
    status
        .lines()
        .find_map(|l| l.strip_prefix("NSpid:"))
        .is_some_and(|resto| resto.split_whitespace().count() > 1)
}

/// Completa um candidato do mesmo uid com o que `<raiz>/<pid>` mostra: os argumentos exatos
/// (`cmdline`, separado por NUL), o contêiner (`NSpid` com mais de um número vira `meu = false`)
/// e a marca `IA_CONTAS_COLETA=1` do ambiente. Arquivo que sumiu ou não abre deixa o campo
/// como estava. `raiz` entra por parâmetro: os testes usam uma pasta sintética.
pub fn completar_com_proc(raiz: &Path, p: &mut Proc) {
    let base = raiz.join(p.pid.to_string());
    if let Some(b) = ler_proc(&base.join("cmdline"), 64 * 1024) {
        let mut partes: Vec<&[u8]> = b.split(|c| *c == 0).collect();
        if partes.last().is_some_and(|u| u.is_empty()) {
            partes.pop();
        }
        if !partes.is_empty() {
            p.argumentos = Some(
                partes[1..]
                    .iter()
                    .map(|a| String::from_utf8_lossy(a).into_owned())
                    .collect(),
            );
        }
    }
    if let Some(b) = ler_proc(&base.join("status"), 16 * 1024)
        && em_conteiner(&String::from_utf8_lossy(&b))
    {
        p.meu = Some(false);
    }
    if let Some(b) = ler_proc(&base.join("environ"), 1024 * 1024)
        && b.split(|c| *c == 0).any(|v| v == b"IA_CONTAS_COLETA=1")
    {
        p.coleta = true;
    }
}

fn agora_epoch() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// A lista real: `tasklist` no Windows, `ps` no macOS e no Linux.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProcessosDoSistema;

impl Processos for ProcessosDoSistema {
    fn listar(&self) -> Vec<Proc> {
        let agora = agora_epoch();
        if cfg!(windows) {
            return processos_windows();
        }
        let saida = std::process::Command::new("ps")
            .args(["-eo", "pid=,ppid=,uid=,etime=,args="])
            .output();
        match saida {
            Ok(o) if o.status.success() => {
                let mut lista = interpretar_ps(
                    &String::from_utf8_lossy(&o.stdout),
                    agora,
                    std::process::id(),
                );
                if cfg!(target_os = "linux") {
                    for p in &mut lista {
                        if p.meu == Some(true) && p.e_candidato() {
                            completar_com_proc(Path::new("/proc"), p);
                        }
                    }
                }
                lista
            }
            _ => Vec::new(),
        }
    }
}
