//! Processos do sistema e `claude_sessoes`: a contagem de processos `claude` do `telemetria.sh`,
//! sem `remote-control` e sem a coleta das contas. A lista de processos entra por [`Processos`],
//! então os testes usam processos sintéticos.

use nexobar_contrato::nulavel::Nulavel;
use nexobar_motor::sensores::{Leitura, Sensores};
use std::fmt::Debug;
use std::sync::{Arc, Mutex};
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
}

impl Proc {
    /// Processo sem início conhecido nem coleta (uso dos testes).
    pub fn simples(pid: u32, linha: &str) -> Self {
        Self {
            pid,
            inicio: None,
            linha: linha.to_string(),
            coleta: false,
        }
    }

    /// Executável sem pasta e sem `.exe`, em minúsculas.
    pub fn nome(&self) -> String {
        nome_base(self.linha.split_whitespace().next().unwrap_or(""))
    }
}

fn normalizar(caminho: &str) -> String {
    caminho.replace('\\', "/")
}

fn nome_base(executavel: &str) -> String {
    let n = normalizar(executavel);
    let base = n.rsplit('/').next().unwrap_or("").to_lowercase();
    base.strip_suffix(".exe")
        .map(str::to_string)
        .unwrap_or(base)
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
/// Compartilhe um só `Arc` entre os sensores e os provedores.
#[derive(Debug)]
pub struct ProcessosEmCache {
    base: Arc<dyn Processos>,
    validade: Duration,
    guardada: Mutex<Option<(Instant, Vec<Proc>)>>,
}

impl ProcessosEmCache {
    /// Guarda a lista de `base` por `validade`.
    pub fn novo(base: Arc<dyn Processos>, validade: Duration) -> Self {
        Self {
            base,
            validade,
            guardada: Mutex::new(None),
        }
    }
}

impl Processos for ProcessosEmCache {
    fn listar(&self) -> Vec<Proc> {
        let Ok(mut g) = self.guardada.lock() else {
            return self.base.listar();
        };
        if let Some((quando, lista)) = g.as_ref()
            && quando.elapsed() < self.validade
        {
            return lista.clone();
        }
        let lista = self.base.listar();
        *g = Some((Instant::now(), lista.clone()));
        lista
    }
}

/// A linha é de um processo `claude` que conta como sessão: o executável é `claude` (ou está em
/// `.../claude/versions/...`), sem `remote-control` e sem ser a coleta das contas.
pub fn e_sessao_claude(p: &Proc) -> bool {
    let mut palavras = p.linha.split_whitespace();
    let Some(primeiro) = palavras.next() else {
        return false;
    };
    let eh_claude =
        nome_base(primeiro) == "claude" || normalizar(primeiro).contains("/claude/versions/");
    let remoto = palavras.any(|w| w == "remote-control");
    eh_claude && !remoto && !p.coleta && nome_base(primeiro) != "ia-contas-claude"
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
            let mut c = std::process::Command::new("tasklist");
            c.args(["/FO", "CSV", "/NH"]);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                c.creation_flags(0x0800_0000);
            }
            return match c.output() {
                Ok(o) if o.status.success() => {
                    interpretar_tasklist(&String::from_utf8_lossy(&o.stdout))
                }
                _ => Vec::new(),
            };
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
