//! Sensores do Linux sem privilégio. Porta campo a campo do `telemetria.sh`: `/proc`,
//! `/sys` (hwmon, `block`, `bus/pci`), `statvfs` e NVML por `libloading`. Todo o `unsafe` do
//! crate para o Linux fica aqui e em `nvml`; a interpretação dos textos é de [`crate::procfs`].
//!
//! Falha de uma fonte vira campo ausente (com `motivo` quando o contrato o prevê), nunca erro
//! nem zero.

use crate::cpu_ram::{MOTIVO_SEM_TEMPERATURA_CPU_LINUX, TemposCpu, gb, uma_casa, uso_cpu};
use crate::disco_linux::{DiscoLinux, montar as montar_discos, uso_df};
use crate::gpu::{Adaptador, DadosGpu, EnderecoPci, filtrar_e_ordenar};
use crate::nvml::Nvml;
use crate::processos::{Medido, TOP, item, mais_ocupados};
use crate::procfs::{self, EstatBloco, Hwmon, ProcStat};
use nexobar_contrato::atual::{Cpu, Gpu, GpuItem, Ram, TopCpu};
use nexobar_contrato::medida::Medida;
use nexobar_contrato::nulavel::Nulavel;
use nexobar_motor::{Leitura, Sensores};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// A NVML que não abriu volta a ser tentada a cada tantos tiques.
const TIQUES_ENTRE_TENTATIVAS_NVML: u32 = 12;
const MIB: f64 = 1_048_576.0;

/// Onde o driver da NVIDIA instala a biblioteca. Só caminhos absolutos: nunca o `LD_LIBRARY_PATH`
/// nem a pasta atual.
const CAMINHOS_NVML: &[&str] = &[
    "/usr/lib/x86_64-linux-gnu/libnvidia-ml.so.1",
    "/usr/lib/aarch64-linux-gnu/libnvidia-ml.so.1",
    "/usr/lib64/libnvidia-ml.so.1",
    "/usr/lib/libnvidia-ml.so.1",
    "/lib/x86_64-linux-gnu/libnvidia-ml.so.1",
];

fn abrir_nvml() -> Option<Nvml> {
    CAMINHOS_NVML
        .iter()
        .filter(|c| Path::new(c).is_file())
        .find_map(|c| {
            // SAFETY: biblioteca do driver da NVIDIA em caminho absoluto do sistema; a rotina de
            // carga dela não roda código nosso.
            let lib = unsafe { libloading::Library::new(*c) }.ok()?;
            Nvml::de_biblioteca(lib)
        })
}

fn ler_texto(p: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(p).ok()
}

fn ler_num<T: std::str::FromStr>(p: impl AsRef<Path>) -> Option<T> {
    ler_texto(p)?.trim().parse().ok()
}

/// Entradas de um diretório, ordenadas pelo nome.
fn listar(p: impl AsRef<Path>) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(p)
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

fn nome_de(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Ordena `hwmon2` antes de `hwmon10`.
fn numero_final(p: &Path) -> u32 {
    nome_de(p)
        .trim_start_matches(|c: char| !c.is_ascii_digit())
        .parse()
        .unwrap_or(u32::MAX)
}

fn hwmons() -> Vec<Hwmon> {
    let mut dirs = listar("/sys/class/hwmon");
    dirs.sort_by_key(|d| numero_final(d));
    dirs.iter()
        .map(|d| {
            let mut fans: Vec<(u32, u32)> = listar(d)
                .iter()
                .filter_map(|f| {
                    let n = nome_de(f);
                    let i = n
                        .strip_prefix("fan")?
                        .strip_suffix("_input")?
                        .parse()
                        .ok()?;
                    Some((i, ler_num::<u32>(f)?))
                })
                .collect();
            fans.sort_unstable();
            let device = d.join("device");
            Hwmon {
                nome: ler_texto(d.join("name"))
                    .map(|n| n.trim().to_string())
                    .unwrap_or_default(),
                temp1_mc: ler_num(d.join("temp1_input")),
                ventoinhas: fans.into_iter().map(|(_, v)| v).collect(),
                dispositivo: fs::canonicalize(&device)
                    .ok()
                    .map(|p| p.to_string_lossy().into_owned()),
            }
        })
        .collect()
}

struct Statvfs {
    blocos: u64,
    livres: u64,
    disponiveis: u64,
    tamanho: u64,
}

#[allow(clippy::unnecessary_cast)]
fn statvfs(p: &str) -> Option<Statvfs> {
    let c = std::ffi::CString::new(p).ok()?;
    // SAFETY: caminho terminado em zero; a struct de saída é local e só lida se a chamada deu 0.
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: ponteiros válidos durante a chamada.
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    Some(Statvfs {
        blocos: s.f_blocks as u64,
        livres: s.f_bfree as u64,
        disponiveis: s.f_bavail as u64,
        tamanho: if s.f_frsize > 0 {
            s.f_frsize as u64
        } else {
            s.f_bsize as u64
        },
    })
}

/// Disco inteiro (`nvme0n1`) que sustenta o dispositivo de bloco `nome` (`nvme0n1p2`, `dm-0`):
/// sobe de partição ao disco e desce por `slaves/` (LVM, LUKS) até o disco físico.
fn disco_fisico(nome: &str) -> Option<String> {
    let mut atual = nome.to_string();
    for _ in 0..8 {
        let base = PathBuf::from("/sys/class/block").join(&atual);
        let real = fs::canonicalize(&base).ok()?;
        if let Some(pai) =
            procfs::disco_da_particao(&real.to_string_lossy(), real.join("partition").exists())
        {
            atual = pai;
            continue;
        }
        match listar(base.join("slaves")).first() {
            Some(escravo) => atual = nome_de(escravo),
            None => return Some(atual),
        }
    }
    None
}

/// Disco físico de uma origem de montagem (`/dev/nvme0n1p2`, `/dev/mapper/vg-root`).
fn disco_da_origem(origem: &str) -> Option<String> {
    if !origem.starts_with("/dev/") {
        return None;
    }
    let real = fs::canonicalize(origem).ok()?;
    let disco = disco_fisico(&nome_de(&real))?;
    (!procfs::disco_ignorado(&disco)).then_some(disco)
}

fn ticks_por_segundo() -> f64 {
    // SAFETY: `sysconf` sem ponteiros.
    let t = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if t > 0 { t as f64 } else { 100.0 }
}

fn bytes_por_pagina() -> u64 {
    // SAFETY: `sysconf` sem ponteiros.
    let t = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if t > 0 { t as u64 } else { 4096 }
}

/// Sensores do Linux. O estado entre chamadas (CPU, disco e processos medem por diferença) fica
/// aqui: a primeira leitura deixa `uso`, `ativo` e `top_cpu` ausentes.
pub struct SensoresLinux {
    cpu_anterior: Option<TemposCpu>,
    nome_cpu: Option<String>,
    instalada: Option<u64>,
    nvml: Option<Nvml>,
    /// Tiques desde a última tentativa de abrir a NVML; `None` com a NVML desligada.
    tiques_sem_nvml: Option<u32>,
    blocos: HashMap<String, (Instant, EstatBloco)>,
    processos: HashMap<u32, ProcStat>,
    instante_processos: Option<Instant>,
    home: Option<String>,
    ticks_por_s: f64,
    pagina: u64,
}

impl std::fmt::Debug for SensoresLinux {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SensoresLinux")
            .field("nvml", &self.nvml.is_some())
            .finish_non_exhaustive()
    }
}

impl Default for SensoresLinux {
    fn default() -> Self {
        Self::novo()
    }
}

impl SensoresLinux {
    /// Abre as fontes e toma a primeira amostra de CPU. NVML é opcional.
    pub fn novo() -> Self {
        Self {
            cpu_anterior: ler_texto("/proc/stat").and_then(|t| procfs::tempos_cpu(&t)),
            nome_cpu: ler_texto("/proc/cpuinfo").and_then(|t| procfs::nome_cpu(&t)),
            instalada: memoria_instalada(),
            nvml: abrir_nvml(),
            tiques_sem_nvml: Some(0),
            blocos: HashMap::new(),
            processos: HashMap::new(),
            instante_processos: None,
            home: std::env::var("HOME").ok().filter(|h| h.starts_with('/')),
            ticks_por_s: ticks_por_segundo(),
            pagina: bytes_por_pagina(),
        }
    }

    /// Descarta a NVML: toda GPU passa a usar só o `sysfs`. Serve para conferir o caminho sem ela.
    pub fn sem_nvml(mut self) -> Self {
        self.nvml = None;
        self.tiques_sem_nvml = None;
        self
    }
}

/// RAM instalada (soma dos pentes). A base do udev já guarda o DMI (`MEMORY_DEVICE_*_SIZE`), sem
/// root. Sem o arquivo, uma consulta única ao `udevadm`, como o `telemetria.sh`.
fn memoria_instalada() -> Option<u64> {
    if let Some(t) = ler_texto("/run/udev/data/+dmi:id") {
        let sem_prefixo: String =
            t.lines()
                .map(|l| l.strip_prefix("E:").unwrap_or(l))
                .fold(String::new(), |mut a, l| {
                    a.push_str(l);
                    a.push('\n');
                    a
                });
        if let Some(v) = procfs::memoria_instalada(&sem_prefixo) {
            return Some(v);
        }
    }
    let o = std::process::Command::new("udevadm")
        .args([
            "info",
            "-q",
            "property",
            "-p",
            "/sys/devices/virtual/dmi/id",
        ])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    o.status
        .success()
        .then(|| procfs::memoria_instalada(&String::from_utf8_lossy(&o.stdout)))
        .flatten()
}

fn hex16(p: PathBuf) -> Option<u16> {
    u16::try_from(procfs::hex_do_sysfs(&ler_texto(p)?)?).ok()
}

impl SensoresLinux {
    fn cpu(&mut self, hw: &[Hwmon]) -> Nulavel<Cpu> {
        let agora = ler_texto("/proc/stat").and_then(|t| procfs::tempos_cpu(&t));
        let uso = self
            .cpu_anterior
            .zip(agora)
            .and_then(|(a, d)| uso_cpu(&a, &d));
        if agora.is_some() {
            self.cpu_anterior = agora;
        }
        let mut c = Cpu {
            load1: ler_texto("/proc/loadavg")
                .and_then(|t| procfs::load1(&t))
                .map_or(Nulavel::Nulo, uma_casa_2),
            ..Cpu::default()
        };
        if let Some(n) = &self.nome_cpu {
            c.nome = Nulavel::Valor(n.clone());
        }
        if let Some(u) = uso {
            c.uso = uma_casa(u);
        }
        match procfs::temperatura_cpu(hw) {
            Some(t) => c.temp = uma_casa(t),
            None => {
                c.temp = Nulavel::Nulo;
                c.motivo = Nulavel::Valor(MOTIVO_SEM_TEMPERATURA_CPU_LINUX.to_string());
            }
        }
        Nulavel::Valor(c)
    }

    fn ram(&self) -> Nulavel<Ram> {
        let Some(m) = ler_texto("/proc/meminfo").and_then(|t| procfs::memoria(&t)) else {
            return Nulavel::Valor(Ram {
                motivo: Nulavel::Valor("/proc/meminfo ilegivel".to_string()),
                ..Ram::default()
            });
        };
        let mut r = Ram {
            usada_gb: gb(m.usada_bytes()),
            total_gb: gb(m.total_kb * 1024),
            swap_gb: gb(m.swap_usada_bytes()),
            ..Ram::default()
        };
        if let Some(i) = self.instalada {
            r.instalada_gb = gb(i);
        }
        Nulavel::Valor(r)
    }

    fn discos(
        &mut self,
        hw: &[Hwmon],
    ) -> (
        Nulavel<nexobar_contrato::atual::Ssd>,
        Option<Vec<nexobar_contrato::atual::Disco>>,
    ) {
        let mountinfo = ler_texto("/proc/self/mountinfo").unwrap_or_default();
        let raiz = procfs::origem_da_raiz(&mountinfo).and_then(|o| disco_da_origem(&o));
        let mut por_disco: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        for m in procfs::montagens(&mountinfo) {
            if let Some(d) = disco_da_origem(&m.origem) {
                por_disco
                    .entry(d)
                    .or_default()
                    .push((m.dispositivo, m.ponto));
            }
        }
        let mut ordem: Vec<String> = por_disco.keys().cloned().collect();
        if let Some(r) = &raiz
            && let Some(i) = ordem.iter().position(|d| d == r)
        {
            let d = ordem.remove(i);
            ordem.insert(0, d);
        }
        let raiz_vfs = statvfs("/");
        let uso_raiz = raiz_vfs
            .as_ref()
            .and_then(|v| uso_df(v.blocos, v.livres, v.disponiveis));
        let agora = Instant::now();
        let mut lidos = Vec::with_capacity(ordem.len());
        let mut vistos = HashSet::new();
        for (n, d) in ordem.iter().enumerate() {
            let livre_bytes = if n == 0 && raiz.is_some() {
                raiz_vfs.as_ref().map(|v| v.disponiveis * v.tamanho)
            } else {
                let mut soma: Option<u64> = None;
                let mut distintos = HashSet::new();
                for (dev, ponto) in &por_disco[d] {
                    if distintos.insert(dev.clone())
                        && let Some(v) = statvfs(ponto)
                    {
                        *soma.get_or_insert(0) += v.disponiveis * v.tamanho;
                    }
                }
                soma
            };
            let stat =
                ler_texto(format!("/sys/block/{d}/stat")).and_then(|t| procfs::estat_bloco(&t));
            let atividade = stat
                .zip(self.blocos.get(d))
                .and_then(|(depois, (t0, antes))| {
                    procfs::atividade_bloco(antes, &depois, agora.duration_since(*t0).as_secs_f64())
                });
            if let Some(s) = stat {
                self.blocos.insert(d.clone(), (agora, s));
                vistos.insert(d.clone());
            }
            lidos.push(DiscoLinux {
                dispositivo: d.clone(),
                modelo: ler_texto(format!("/sys/block/{d}/device/model"))
                    .map(|m| m.trim().to_string()),
                tipo: procfs::tipo_do_disco(
                    d,
                    ler_num::<u8>(format!("/sys/block/{d}/queue/rotational")).map(|r| r == 1),
                ),
                livre_bytes,
                atividade,
                temp: fs::canonicalize(format!("/sys/class/block/{d}"))
                    .ok()
                    .and_then(|r| procfs::temperatura_disco(hw, &r.to_string_lossy())),
            });
        }
        self.blocos.retain(|d, _| vistos.contains(d));
        montar_discos(&lidos, uso_raiz)
    }

    fn gpus(&mut self) -> (Nulavel<Gpu>, Option<Vec<GpuItem>>) {
        // Driver que ainda não estava pronto na partida (ou foi reiniciado): tenta de novo.
        if self.nvml.is_none()
            && let Some(n) = self.tiques_sem_nvml.as_mut()
        {
            *n += 1;
            if *n >= TIQUES_ENTRE_TENTATIVAS_NVML {
                *n = 0;
                self.nvml = abrir_nvml();
            }
        }
        let leituras = self.nvml.as_ref().map(Nvml::ler).unwrap_or_default();
        let nomes_nvml = self.nvml.as_ref().map(Nvml::nomes).unwrap_or_default();
        let mut todos = Vec::new();
        let mut uso_pdh = HashMap::new();
        let mut dedicada_pdh = HashMap::new();
        for dir in listar("/sys/bus/pci/devices") {
            let Some(classe) = ler_texto(dir.join("class")).and_then(|t| procfs::hex_do_sysfs(&t))
            else {
                continue;
            };
            if !procfs::classe_e_video(classe) {
                continue;
            }
            let Some(end) = procfs::endereco_pci(&nome_de(&dir)) else {
                continue;
            };
            let luid = todos.len() as u64;
            let fabricante = hex16(dir.join("vendor"));
            let nome = nomes_nvml
                .iter()
                .find(|(b, d, _)| {
                    *b == end.bus && *d == end.dispositivo && fabricante == Some(0x10de)
                })
                .and_then(|(_, _, n)| n.clone());
            let mut a = Adaptador {
                luid,
                pci: Some(EnderecoPci {
                    bus: end.bus,
                    dispositivo: end.dispositivo,
                    funcao: end.funcao,
                }),
                tipo: 0,
                fabricante,
                dispositivo: hex16(dir.join("device")),
                nome,
                ..Adaptador::default()
            };
            // amdgpu expõe uso, VRAM e temperatura no sysfs; os outros fabricantes ficam só
            // com a identidade (a NVIDIA vem da NVML).
            if let Some(total) = ler_num::<u64>(dir.join("mem_info_vram_total")) {
                a.dedicada_bytes = Some(total);
            }
            if let Some(u) = ler_num::<f64>(dir.join("gpu_busy_percent")) {
                uso_pdh.insert(luid, u);
            }
            if let Some(u) = ler_num::<f64>(dir.join("mem_info_vram_used")) {
                dedicada_pdh.insert(luid, u);
            }
            a.temp_perfdata = listar(dir.join("hwmon")).iter().find_map(|h| {
                ler_num::<i64>(h.join("temp1_input")).and_then(procfs::temperatura_valida)
            });
            todos.push(a);
        }
        let adaptadores = filtrar_e_ordenar(todos);
        let mut nomes = HashMap::new();
        let processos_pdh = self.nvml.as_ref().map(|n| {
            let mut v = Vec::new();
            for (bus, disp, lista) in n.processos() {
                let Some(a) = adaptadores.iter().find(|a| {
                    a.nvidia() && a.pci.is_some_and(|p| p.bus == bus && p.dispositivo == disp)
                }) else {
                    continue;
                };
                for p in lista.unwrap_or_default() {
                    if let Some(mb) = p.vram_mb {
                        v.push((p.pid, a.luid, mb * MIB));
                        nomes.entry(p.pid).or_insert_with(|| nome_de_pid(p.pid));
                    }
                }
            }
            v
        });
        crate::gpu::montar(&DadosGpu {
            adaptadores,
            nvml: leituras,
            uso_pdh,
            dedicada_pdh,
            processos_pdh,
            nomes,
        })
    }

    fn top_cpu(&mut self) -> Nulavel<Vec<TopCpu>> {
        let agora = Instant::now();
        let dt = self
            .instante_processos
            .map(|t| agora.duration_since(t).as_secs_f64());
        let eu = std::process::id();
        let mut novos = HashMap::with_capacity(self.processos.len());
        let mut medidos = Vec::new();
        for e in listar("/proc") {
            let Ok(pid) = nome_de(&e).parse::<u32>() else {
                continue;
            };
            if pid == eu {
                continue;
            }
            let Some(s) = ler_texto(e.join("stat")).and_then(|t| procfs::proc_stat(&t)) else {
                continue;
            };
            if let Some(dt) = dt
                && let Some(antes) = self.processos.get(&pid)
                && let Some(cpu) = procfs::uso_processo_ticks(antes, &s, dt, self.ticks_por_s)
            {
                medidos.push(Medido {
                    pid,
                    nome: s.comm.clone(),
                    cpu,
                });
            }
            novos.insert(pid, s);
        }
        self.processos = novos;
        self.instante_processos = Some(agora);
        if dt.is_none() {
            return Nulavel::Ausente;
        }
        let itens = mais_ocupados(medidos, TOP)
            .into_iter()
            .map(|m| {
                let raiz = PathBuf::from("/proc").join(m.pid.to_string());
                let cmdline = fs::read(raiz.join("cmdline")).unwrap_or_default();
                let mut t = item(
                    &Medido {
                        nome: procfs::nome_do_processo(&m.nome, &cmdline),
                        ..m.clone()
                    },
                    ler_texto(raiz.join("statm")).and_then(|s| procfs::rss_mb(&s, self.pagina)),
                );
                let cmd = procfs::cmd_saneado(&cmdline, self.home.as_deref());
                t.cmd = (!cmd.is_empty()).then_some(cmd);
                t
            })
            .collect();
        Nulavel::Valor(itens)
    }
}

fn nome_de_pid(pid: u32) -> String {
    let raiz = PathBuf::from("/proc").join(pid.to_string());
    let comm = ler_texto(raiz.join("comm")).unwrap_or_default();
    let cmdline = fs::read(raiz.join("cmdline")).unwrap_or_default();
    procfs::nome_do_processo(comm.trim_end(), &cmdline)
}

fn uma_casa_2(v: f64) -> Nulavel<Medida> {
    Nulavel::Valor(Medida((v * 100.0).round() / 100.0))
}

impl Sensores for SensoresLinux {
    fn ler(&mut self) -> Leitura {
        let hw = hwmons();
        let (ssd, discos) = self.discos(&hw);
        let (gpu, gpus) = self.gpus();
        Leitura {
            cpu: self.cpu(&hw),
            ram: self.ram(),
            ssd,
            gpu,
            gpus,
            discos,
            ventoinhas_rpm: Nulavel::Valor(
                procfs::ventoinhas(&hw)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|v| Medida(f64::from(v)))
                    .collect(),
            ),
            top_cpu: self.top_cpu(),
            uptime_s: ler_texto("/proc/uptime")
                .and_then(|t| procfs::uptime_s(&t))
                .map_or(Nulavel::Nulo, Nulavel::Valor),
            ..Leitura::default()
        }
    }
}
