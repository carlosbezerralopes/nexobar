//! Sensores do Windows sem elevação. Todo o `unsafe` do crate fica nesta pasta.

mod d3dkmt;
mod disco;
mod nvml;
mod pdh;
mod pipe;
mod processos;
mod sistema;

use crate::carga::{MediaCarga, carga_instantanea, duas_casas};
use crate::cpu_ram::{MOTIVO_SEM_TEMPERATURA_CPU, TemposCpu, gb, uma_casa, uso_cpu};
use crate::disco::{Contadores, DiscoLido, Tipo, atividade};
use crate::gpu::{DadosGpu, filtrar_e_ordenar, uso_por_luid};
use nexobar_contrato::atual::{Cpu, Ram};
use nexobar_contrato::medida::Medida;
use nexobar_contrato::nulavel::Nulavel;
use nexobar_motor::{Leitura, Sensores};
use std::collections::HashMap;
use std::time::Instant;

/// A NVML que não abriu volta a ser tentada a cada tantos tiques.
const TIQUES_ENTRE_TENTATIVAS_NVML: u32 = 12;

type FonteTemperatura = Box<dyn FnMut() -> Option<f64> + Send>;

/// Sensores do Windows: CPU, RAM, discos e GPUs sem privilégio de administrador.
///
/// O estado entre chamadas (CPU, disco e PDH medem por diferença) fica aqui: a primeira
/// leitura deixa `uso` e `ativo` ausentes quando ainda não há diferença.
pub struct SensoresWindows {
    cpu_anterior: Option<TemposCpu>,
    nome_cpu: Option<String>,
    carga: CargaCpu,
    temperatura_cpu: Option<FonteTemperatura>,
    pdh: Option<pdh::Pdh>,
    nvml: Option<nvml::Nvml>,
    /// Tiques desde a última tentativa de abrir a NVML; `None` com a NVML desligada.
    tiques_sem_nvml: Option<u32>,
    processos: processos::Processos,
    contadores: HashMap<u32, Contadores>,
    tipos: HashMap<u32, Tipo>,
    /// Letra do volume da pasta do Windows (`C:`), lida na criação; `None` se a chamada falhou.
    letra_sistema: Option<String>,
    /// Última amostra de cada volume, pela letra, com o disco físico a que pertencia.
    contadores_volumes: HashMap<String, (u32, Contadores)>,
}

/// Estado do `cpu.load1`: o Windows não tem load average, e a média de 1 minuto é estimada
/// ([`crate::carga`]) a cada tique com a fila do processador e o uso da CPU.
#[derive(Debug)]
struct CargaCpu {
    /// Fila do processador; `None` se o contador não abriu: `load1` fica `null`, sem trocar de
    /// medida.
    fila: Option<pdh::FilaProcessador>,
    logicos: Option<u32>,
    media: MediaCarga,
    inicio: Instant,
}

impl CargaCpu {
    fn novo() -> Self {
        Self {
            fila: pdh::FilaProcessador::abrir(),
            logicos: sistema::processadores_logicos(),
            media: MediaCarga::nova(),
            inicio: Instant::now(),
        }
    }

    /// `load1` do tique. Sem `uso` (primeiro tique ou relógio parado), sem fila ou sem
    /// processadores, o tique não conta e a média segue como está.
    fn ler(&mut self, uso: Option<f64>) -> Nulavel<Medida> {
        let fila = self.fila.as_mut().and_then(pdh::FilaProcessador::ler);
        let amostra = uso
            .zip(fila)
            .zip(self.logicos)
            .and_then(|((uso, fila), logicos)| carga_instantanea(uso, logicos, fila));
        let agora = self.inicio.elapsed().as_secs_f64();
        self.media
            .atualizar(agora, amostra)
            .map_or(Nulavel::Nulo, duas_casas)
    }
}

impl std::fmt::Debug for SensoresWindows {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SensoresWindows")
            .field("pdh", &self.pdh.is_some())
            .field("nvml", &self.nvml.is_some())
            .finish_non_exhaustive()
    }
}

impl Default for SensoresWindows {
    fn default() -> Self {
        Self::novo()
    }
}

/// Discos físicos `PhysicalDrive0` a `PhysicalDrive31` com modelo e temperatura
/// (`StorageDeviceTemperatureProperty`), abertos com acesso 0. Os números ausentes ficam de fora.
/// Serve ao serviço elevado `nexobar-sensores-cpu`, que publica os discos no pipe v1.
pub fn discos_fisicos() -> Vec<crate::disco::DiscoFisico> {
    (0..32)
        .filter_map(|numero| {
            let sonda = disco::Sonda::abrir(numero)?;
            Some(crate::disco::DiscoFisico {
                numero,
                modelo: sonda.modelo(),
                temperatura: sonda.temperatura(),
            })
        })
        .collect()
}

impl SensoresWindows {
    /// Abre as fontes e toma a primeira amostra de CPU, PDH e discos. NVML e PDH são
    /// opcionais: sem eles, os campos que dependem deles ficam ausentes.
    pub fn novo() -> Self {
        Self {
            cpu_anterior: sistema::tempos_cpu(),
            nome_cpu: sistema::nome_cpu(),
            carga: CargaCpu::novo(),
            temperatura_cpu: None,
            pdh: pdh::Pdh::abrir(),
            nvml: nvml::abrir(),
            tiques_sem_nvml: Some(0),
            processos: processos::Processos::default(),
            contadores: HashMap::new(),
            tipos: HashMap::new(),
            letra_sistema: disco::letra_do_sistema(),
            contadores_volumes: HashMap::new(),
        }
    }

    /// Liga a temperatura da CPU pelo serviço `NexoBar Sensores` (pipe `NexoBar.Sensors.v1`).
    /// Sem o serviço, ou com amostra velha ou inválida, `cpu.temp` é `null` com `motivo`.
    pub fn com_servico_de_sensores(self) -> Self {
        self.com_temperatura_cpu(pipe::temperatura_cpu)
    }

    /// Liga uma fonte de temperatura da CPU própria. Sem ela, `cpu.temp` é `null` com `motivo`.
    pub fn com_temperatura_cpu(
        mut self,
        fonte: impl FnMut() -> Option<f64> + Send + 'static,
    ) -> Self {
        self.temperatura_cpu = Some(Box::new(fonte));
        self
    }

    /// Descarta a NVML: toda GPU, inclusive a NVIDIA, passa a usar PDH (uso e VRAM em uso) e
    /// D3DKMT (total e temperatura). Serve para conferir o caminho sem NVML.
    pub fn sem_nvml(mut self) -> Self {
        self.nvml = None;
        self.tiques_sem_nvml = None;
        self
    }

    fn cpu(&mut self) -> Nulavel<Cpu> {
        let agora = sistema::tempos_cpu();
        let uso = self
            .cpu_anterior
            .zip(agora)
            .and_then(|(a, d)| uso_cpu(&a, &d));
        if agora.is_some() {
            self.cpu_anterior = agora;
        }
        let temp = self.temperatura_cpu.as_mut().and_then(|f| f());
        let mut c = Cpu {
            load1: self.carga.ler(uso),
            ..Cpu::default()
        };
        if let Some(n) = &self.nome_cpu {
            c.nome = Nulavel::Valor(n.clone());
        }
        if let Some(u) = uso {
            c.uso = uma_casa(u);
        }
        match temp {
            Some(t) => c.temp = uma_casa(t),
            None => {
                c.temp = Nulavel::Nulo;
                c.motivo = Nulavel::Valor(MOTIVO_SEM_TEMPERATURA_CPU.to_string());
            }
        }
        Nulavel::Valor(c)
    }

    fn ram() -> Nulavel<Ram> {
        let Some((total, livre)) = sistema::memoria() else {
            return Nulavel::Valor(Ram {
                motivo: Nulavel::Valor("GlobalMemoryStatusEx falhou".to_string()),
                ..Ram::default()
            });
        };
        let mut r = Ram {
            usada_gb: gb(total.saturating_sub(livre)),
            total_gb: gb(total),
            swap_gb: sistema::swap_usado().map_or(Nulavel::Nulo, gb),
            ..Ram::default()
        };
        if let Some(i) = sistema::memoria_instalada() {
            r.instalada_gb = gb(i);
        }
        Nulavel::Valor(r)
    }

    fn discos(&mut self) -> Vec<DiscoLido> {
        let mut brutos = disco::volumes(self.letra_sistema.as_deref());
        crate::disco::aplicar_atividade_volumes(&mut self.contadores_volumes, &mut brutos);
        let grupos = crate::disco::agrupar(brutos);
        self.contadores
            .retain(|n, _| grupos.iter().any(|(g, _)| g == n));
        self.tipos.retain(|n, _| grupos.iter().any(|(g, _)| g == n));
        let mut r = Vec::with_capacity(grupos.len());
        for (numero, volumes) in grupos {
            let sonda = disco::Sonda::abrir(numero);
            // Só tipo conhecido entra no cache: falha de abertura tenta de novo no tique seguinte.
            let tipo = match self.tipos.get(&numero) {
                Some(t) => Some(*t),
                None => {
                    let t = sonda.as_ref().and_then(|s| s.tipo());
                    if let Some(t) = t {
                        self.tipos.insert(numero, t);
                    }
                    t
                }
            };
            let agora = sonda.as_ref().and_then(|s| s.contadores());
            let ativ = agora
                .zip(self.contadores.get(&numero))
                .and_then(|(d, a)| atividade(a, &d));
            match agora {
                Some(c) => {
                    self.contadores.insert(numero, c);
                }
                None => {
                    self.contadores.remove(&numero);
                }
            }
            r.push(DiscoLido {
                numero,
                volumes,
                tipo,
                atividade: ativ,
                temp: sonda.as_ref().and_then(|s| s.temperatura()),
            });
        }
        r
    }

    fn gpus(&mut self, nomes: HashMap<u32, String>) -> DadosGpu {
        // Driver que ainda não estava pronto na partida (ou foi reiniciado): tenta de novo.
        if self.nvml.is_none()
            && let Some(n) = self.tiques_sem_nvml.as_mut()
        {
            *n += 1;
            if *n >= TIQUES_ENTRE_TENTATIVAS_NVML {
                *n = 0;
                self.nvml = nvml::abrir();
            }
        }
        let adaptadores = filtrar_e_ordenar(d3dkmt::enumerar());
        let validos: Vec<u64> = adaptadores.iter().map(|a| a.luid).collect();
        let amostra = self.pdh.as_mut().map(pdh::Pdh::coletar);
        let (uso_pdh, dedicada_pdh, processos_pdh) = match amostra {
            Some(a) => (
                a.engines
                    .map(|e| uso_por_luid(&e, &validos))
                    .unwrap_or_default(),
                a.dedicada,
                a.processos,
            ),
            None => Default::default(),
        };
        let leituras_nvml = self.nvml.as_ref().map(nvml::Nvml::ler).unwrap_or_default();
        // NVML aberta, mas sem nenhum dado útil (driver reiniciado, TDR): solta o handle e deixa
        // a nova tentativa reabri-la.
        if self.nvml.is_some()
            && !leituras_nvml.is_empty()
            && leituras_nvml.iter().all(|g| {
                g.uso.is_none()
                    && g.temp.is_none()
                    && g.vram_mb.is_none()
                    && g.vram_total_mb.is_none()
                    && g.watts.is_none()
            })
        {
            self.nvml = None;
            self.tiques_sem_nvml = Some(0);
        }
        DadosGpu {
            adaptadores,
            nvml: leituras_nvml,
            uso_pdh,
            dedicada_pdh,
            processos_pdh,
            nomes,
        }
    }
}

impl Sensores for SensoresWindows {
    fn ler(&mut self) -> Leitura {
        let lidos = self.discos();
        let volumes = crate::disco::volumes(&lidos);
        let (ssd, discos) = crate::disco::montar(&lidos);
        let procs = self.processos.ler();
        let dados = self.gpus(procs.nomes);
        let (gpu, gpus) = crate::gpu::montar(&dados);
        Leitura {
            cpu: self.cpu(),
            ram: Self::ram(),
            ssd,
            gpu,
            gpus,
            discos,
            volumes,
            top_cpu: procs.top.map_or(Nulavel::Ausente, Nulavel::Valor),
            uptime_s: Nulavel::Valor(sistema::uptime_s()),
            ..Leitura::default()
        }
    }
}
