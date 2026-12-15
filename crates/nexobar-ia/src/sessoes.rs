//! Processos do sistema e `claude_sessoes`: a contagem de processos `claude` do `telemetria.sh`,
//! sem `remote-control` e sem a coleta das contas. A lista de processos entra por [`Processos`],
//! então os testes usam processos sintéticos.

use nexobar_contrato::nulavel::Nulavel;
use nexobar_motor::sensores::{Leitura, Sensores};
use std::fmt::Debug;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Um processo como a lista do sistema o mostra.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proc {
    /// Identificador.
    pub pid: u32,
    /// Epoch do início, quando o sistema o informa (o Windows, por `tasklist`, não informa).
    pub inicio: Option<i64>,
    /// Linha de comando; no Windows, só o nome da imagem. A primeira palavra é o executável.
    pub linha: String,
    /// O ambiente leva `IA_CONTAS_COLETA=1`: é a coleta de contas do próprio serviço.
    pub coleta: bool,
    /// Caminho completo da imagem, quando o sistema o informa (Windows, por CIM). A `linha`
    /// não serve: um caminho com espaço quebraria a primeira palavra.
    pub imagem: Option<String>,
}

impl Proc {
    /// Processo sem início conhecido nem coleta (uso dos testes).
    pub fn simples(pid: u32, linha: &str) -> Self {
        Self {
            pid,
            inicio: None,
            linha: linha.to_string(),
            coleta: false,
            imagem: None,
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

/// A linha é de um processo `claude` que conta como sessão: o executável é `claude` (ou está em
/// `.../claude/versions/...`), com esse nome em minúsculas (o `telemetria.sh` compara assim, e
/// `Claude`/`Claude Helper` são o aplicativo), sem `remote-control`, sem ser a coleta das contas
/// e, onde a imagem é conhecida, sem ser do Claude Desktop.
pub fn e_sessao_claude(p: &Proc) -> bool {
    let mut palavras = p.linha.split_whitespace();
    let Some(primeiro) = palavras.next() else {
        return false;
    };
    let eh_claude =
        nome_base_exato(primeiro) == "claude" || normalizar(primeiro).contains("/claude/versions/");
    let remoto = palavras.any(|w| w == "remote-control");
    let desktop = p.imagem.as_deref().is_some_and(imagem_do_claude_desktop);
    eh_claude && !remoto && !desktop && !p.coleta && nome_base(primeiro) != "ia-contas-claude"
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

/// Saída de `ps -eo pid=,etime=,args=` em processos. `agora` é o epoch da leitura.
pub fn interpretar_ps(saida: &str, agora: i64) -> Vec<Proc> {
    saida
        .lines()
        .filter_map(|linha| {
            let mut it = linha.split_whitespace();
            let pid = it.next()?.parse::<u32>().ok()?;
            let etime = segundos_de_etime(it.next()?)?;
            let args = linha.trim_start();
            // A linha de comando é o que sobra depois das duas primeiras colunas.
            let resto = args
                .split_once(char::is_whitespace)?
                .1
                .trim_start()
                .split_once(char::is_whitespace)
                .map_or("", |(_, r)| r.trim());
            Some(Proc {
                pid,
                inicio: Some(agora - etime),
                linha: resto.to_string(),
                coleta: false,
                imagem: None,
            })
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

/// Saída do script de [`SCRIPT_CIM`]: `pid<TAB>nome<TAB>início em ms<TAB>caminho<TAB>pai` por
/// linha. A `linha` leva o nome da imagem (sem o caminho, que pode ter espaço); o caminho vai em
/// `imagem`. O nome é o do arquivo em disco (`claude.exe` do Claude Code, `Claude.exe` do Desktop).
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
            (!nome.is_empty()).then(|| Proc {
                pid,
                inicio,
                linha: nome.to_string(),
                coleta: servico.is_some() && pai == servico,
                imagem: imagem.map(str::to_string),
            })
        })
        .collect()
}

/// Lista os processos do Windows com início, caminho e pai (o `tasklist` não os traz).
#[cfg(windows)]
const SCRIPT_CIM: &str = "Get-CimInstance Win32_Process -Property ProcessId,Name,CreationDate,ExecutablePath,ParentProcessId | ForEach-Object { @($_.ProcessId, $_.Name, $(if ($_.CreationDate) { [DateTimeOffset]::new($_.CreationDate).ToUnixTimeMilliseconds() }), $_.ExecutablePath, $_.ParentProcessId) -join [char]9 }";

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

/// `IA_CONTAS_COLETA=1` no ambiente do processo (só onde o sistema deixa ler: Linux).
fn tem_marca_de_coleta(pid: u32) -> bool {
    std::fs::read(format!("/proc/{pid}/environ"))
        .map(|b| b.split(|c| *c == 0).any(|v| v == b"IA_CONTAS_COLETA=1"))
        .unwrap_or(false)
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
            .args(["-eo", "pid=,etime=,args="])
            .output();
        match saida {
            Ok(o) if o.status.success() => {
                let mut lista = interpretar_ps(&String::from_utf8_lossy(&o.stdout), agora);
                for p in &mut lista {
                    if p.linha.contains("claude") {
                        p.coleta = tem_marca_de_coleta(p.pid);
                    }
                }
                lista
            }
            _ => Vec::new(),
        }
    }
}
