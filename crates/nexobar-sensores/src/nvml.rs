//! NVML (NVIDIA) carregada em tempo de execução, sem elevação, igual nos dois sistemas. Opcional:
//! sem a biblioteca ou sem GPU NVIDIA, a carga devolve `None` e as GPUs caem em outras fontes.
//!
//! Quem carrega a biblioteca decide de onde ela vem (Windows: só `System32`; Linux: caminhos
//! absolutos do driver). Este módulo só conhece os símbolos e os layouts da API pública.
//!
//! Nome e processos de computação só o Linux usa (no Windows os processos vêm do PDH).

#![cfg_attr(windows, allow(dead_code))]

use crate::gpu::LeituraNvml;
use libloading::Library;
use std::ffi::{c_int, c_uint, c_void};

type Dispositivo = *mut c_void;

#[repr(C)]
struct PciInfo {
    id_legado: [u8; 16],
    dominio: c_uint,
    bus: c_uint,
    dispositivo: c_uint,
    id_dispositivo: c_uint,
    id_subsistema: c_uint,
    id: [u8; 32],
}

#[repr(C)]
struct Utilizacao {
    gpu: c_uint,
    memoria: c_uint,
}

#[repr(C)]
struct Memoria {
    total: u64,
    livre: u64,
    usada: u64,
}

/// `nvmlMemory_v2_t`: a `used` desconta a memória reservada pelo driver, como o `nvidia-smi`
/// (a v1 inclui a reserva e passa dela em centenas de MiB).
#[repr(C)]
struct MemoriaV2 {
    versao: c_uint,
    total: u64,
    reservada: u64,
    livre: u64,
    usada: u64,
}

/// `nvmlMemory_v2` = `sizeof(struct) | (2 << 24)`.
const VERSAO_MEMORIA_2: c_uint = (size_of::<MemoriaV2>() as c_uint) | (2 << 24);

const _: () = assert!(size_of::<PciInfo>() == 68);
const _: () = assert!(size_of::<MemoriaV2>() == 40);

type Init = unsafe extern "C" fn() -> c_int;
type Shutdown = unsafe extern "C" fn() -> c_int;
type Contagem = unsafe extern "C" fn(*mut c_uint) -> c_int;
type PorIndice = unsafe extern "C" fn(c_uint, *mut Dispositivo) -> c_int;
type Pci = unsafe extern "C" fn(Dispositivo, *mut PciInfo) -> c_int;
type Temperatura = unsafe extern "C" fn(Dispositivo, c_int, *mut c_uint) -> c_int;
type Utilizacoes = unsafe extern "C" fn(Dispositivo, *mut Utilizacao) -> c_int;
type MemoriaInfo = unsafe extern "C" fn(Dispositivo, *mut Memoria) -> c_int;
type MemoriaInfo2 = unsafe extern "C" fn(Dispositivo, *mut MemoriaV2) -> c_int;
type Potencia = unsafe extern "C" fn(Dispositivo, *mut c_uint) -> c_int;
type Nome = unsafe extern "C" fn(Dispositivo, *mut std::ffi::c_char, c_uint) -> c_int;
type ProcessosComputacao =
    unsafe extern "C" fn(Dispositivo, *mut c_uint, *mut InfoProcesso) -> c_int;

/// `nvmlProcessInfo_t` (v2/v3): `pid`, `usedGpuMemory` e as duas instâncias.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct InfoProcesso {
    pid: c_uint,
    memoria: u64,
    instancia_gpu: c_uint,
    instancia_computacao: c_uint,
}

const _: () = assert!(size_of::<InfoProcesso>() == 24);
/// `NVML_VALUE_NOT_AVAILABLE`.
const MEMORIA_INDISPONIVEL: u64 = u64::MAX;
/// `NVML_ERROR_INSUFFICIENT_SIZE`.
const ERRO_TAMANHO: c_int = 7;

/// Processo de computação numa GPU: pid e VRAM em MiB (se o driver informa).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ProcessoGpu {
    pub(crate) pid: u32,
    pub(crate) vram_mb: Option<f64>,
}

/// NVML inicializada, com as GPUs achadas na partida.
pub(crate) struct Nvml {
    _lib: Library,
    shutdown: Shutdown,
    temperatura: Temperatura,
    utilizacao: Utilizacoes,
    memoria: MemoriaInfo,
    memoria_2: Option<MemoriaInfo2>,
    potencia: Potencia,
    nome: Option<Nome>,
    processos: Option<ProcessosComputacao>,
    gpus: Vec<(Dispositivo, u32, u32)>,
}

// SAFETY: os handles de dispositivo da NVML são ponteiros opacos válidos até `nvmlShutdown`,
// e a NVML aceita chamadas de qualquer fio.
unsafe impl Send for Nvml {}

impl std::fmt::Debug for Nvml {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Nvml")
            .field("gpus", &self.gpus.len())
            .finish()
    }
}

impl Nvml {
    /// Inicializa a NVML já carregada. `None` se um símbolo ou a inicialização faltar.
    pub(crate) fn de_biblioteca(lib: Library) -> Option<Self> {
        // SAFETY: os símbolos abaixo têm a assinatura da API pública da NVML.
        unsafe {
            let init: Init = *lib.get(b"nvmlInit_v2\0").ok()?;
            let shutdown: Shutdown = *lib.get(b"nvmlShutdown\0").ok()?;
            let contagem: Contagem = *lib.get(b"nvmlDeviceGetCount_v2\0").ok()?;
            let por_indice: PorIndice = *lib.get(b"nvmlDeviceGetHandleByIndex_v2\0").ok()?;
            let pci: Pci = *lib.get(b"nvmlDeviceGetPciInfo_v3\0").ok()?;
            let temperatura: Temperatura = *lib.get(b"nvmlDeviceGetTemperature\0").ok()?;
            let utilizacao: Utilizacoes = *lib.get(b"nvmlDeviceGetUtilizationRates\0").ok()?;
            let memoria: MemoriaInfo = *lib.get(b"nvmlDeviceGetMemoryInfo\0").ok()?;
            let memoria_2: Option<MemoriaInfo2> =
                lib.get(b"nvmlDeviceGetMemoryInfo_v2\0").ok().map(|f| *f);
            let potencia: Potencia = *lib.get(b"nvmlDeviceGetPowerUsage\0").ok()?;
            let nome: Option<Nome> = lib.get(b"nvmlDeviceGetName\0").ok().map(|f| *f);
            let processos: Option<ProcessosComputacao> = lib
                .get(b"nvmlDeviceGetComputeRunningProcesses_v3\0")
                .ok()
                .map(|f| *f);
            if init() != 0 {
                return None;
            }
            let mut n: c_uint = 0;
            let mut gpus = Vec::new();
            if contagem(&mut n) == 0 {
                for i in 0..n {
                    let mut h: Dispositivo = std::ptr::null_mut();
                    let mut p = std::mem::zeroed::<PciInfo>();
                    if por_indice(i, &mut h) == 0 && pci(h, &mut p) == 0 {
                        gpus.push((h, p.bus, p.dispositivo));
                    }
                }
            }
            if gpus.is_empty() {
                shutdown();
                return None;
            }
            Some(Self {
                _lib: lib,
                shutdown,
                temperatura,
                utilizacao,
                memoria,
                memoria_2,
                potencia,
                nome,
                processos,
                gpus,
            })
        }
    }

    /// Nome de cada GPU, na ordem de [`Nvml::ler`], com o `bus` e o `dispositivo` PCI.
    pub(crate) fn nomes(&self) -> Vec<(u32, u32, Option<String>)> {
        self.gpus
            .iter()
            .map(|&(h, bus, dispositivo)| {
                let nome = self.nome.and_then(|f| {
                    let mut b = [0 as std::ffi::c_char; 96];
                    // SAFETY: `h` vale até o `Drop`; o buffer tem o tamanho informado.
                    let ok = unsafe { f(h, b.as_mut_ptr(), b.len() as c_uint) } == 0;
                    // SAFETY: a NVML termina a cadeia em zero dentro do buffer.
                    ok.then(|| unsafe { std::ffi::CStr::from_ptr(b.as_ptr()) })
                        .map(|c| c.to_string_lossy().into_owned())
                });
                (bus, dispositivo, nome)
            })
            .collect()
    }

    /// Processos de computação de cada GPU (`bus`, `dispositivo`, lista). `None` na GPU cuja
    /// consulta falhou; símbolo ausente (driver antigo) devolve lista vazia.
    #[allow(clippy::type_complexity)]
    pub(crate) fn processos(&self) -> Vec<(u32, u32, Option<Vec<ProcessoGpu>>)> {
        const MIB: f64 = 1_048_576.0;
        self.gpus
            .iter()
            .map(|&(h, bus, dispositivo)| {
                let lista = self.processos.and_then(|f| {
                    let mut buf = vec![InfoProcesso::default(); 32];
                    for _ in 0..3 {
                        let mut n = buf.len() as c_uint;
                        // SAFETY: `buf` tem `n` entradas do layout da API; `h` vale até o `Drop`.
                        let r = unsafe { f(h, &mut n, buf.as_mut_ptr()) };
                        if r == ERRO_TAMANHO {
                            buf = vec![InfoProcesso::default(); (n as usize).max(buf.len() * 2)];
                            continue;
                        }
                        if r != 0 {
                            return None;
                        }
                        buf.truncate(n as usize);
                        return Some(
                            buf.iter()
                                .map(|p| ProcessoGpu {
                                    pid: p.pid,
                                    vram_mb: (p.memoria != MEMORIA_INDISPONIVEL)
                                        .then(|| p.memoria as f64 / MIB),
                                })
                                .collect(),
                        );
                    }
                    None
                });
                (
                    bus,
                    dispositivo,
                    lista.or_else(|| self.processos.is_none().then(Vec::new)),
                )
            })
            .collect()
    }

    /// Uma leitura por GPU. Leitura que falha fica `None`.
    pub(crate) fn ler(&self) -> Vec<LeituraNvml> {
        const MIB: f64 = 1_048_576.0;
        self.gpus
            .iter()
            .map(|&(h, bus, dispositivo)| {
                let mut l = LeituraNvml {
                    bus,
                    dispositivo,
                    ..LeituraNvml::default()
                };
                // SAFETY: `h` vem de `nvmlDeviceGetHandleByIndex_v2` e vale até o `Drop`;
                // cada saída é uma struct local do tamanho que a API espera.
                unsafe {
                    let mut t: c_uint = 0;
                    if (self.temperatura)(h, 0, &mut t) == 0 {
                        l.temp = Some(f64::from(t));
                    }
                    let mut u = Utilizacao { gpu: 0, memoria: 0 };
                    if (self.utilizacao)(h, &mut u) == 0 {
                        l.uso = Some(f64::from(u.gpu));
                    }
                    let mut m2 = MemoriaV2 {
                        versao: VERSAO_MEMORIA_2,
                        total: 0,
                        reservada: 0,
                        livre: 0,
                        usada: 0,
                    };
                    if let Some(f) = self.memoria_2
                        && f(h, &mut m2) == 0
                    {
                        l.vram_mb = Some(m2.usada as f64 / MIB);
                        l.vram_total_mb = Some(m2.total as f64 / MIB);
                    } else {
                        let mut m = Memoria {
                            total: 0,
                            livre: 0,
                            usada: 0,
                        };
                        if (self.memoria)(h, &mut m) == 0 {
                            l.vram_mb = Some(m.usada as f64 / MIB);
                            l.vram_total_mb = Some(m.total as f64 / MIB);
                        }
                    }
                    let mut w: c_uint = 0;
                    if (self.potencia)(h, &mut w) == 0 {
                        l.watts = Some(f64::from(w) / 1000.0);
                    }
                }
                l
            })
            .collect()
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        // SAFETY: par do `nvmlInit_v2` de `abrir`; os handles não são usados depois.
        unsafe { (self.shutdown)() };
    }
}
