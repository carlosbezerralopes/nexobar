//! Montagem da [`Leitura`] do macOS a partir de uma [`Coleta`] de valores brutos. Código puro: a
//! coleta (IOKit, IOReport, mach, `ps`) fica em `sys` e em `sistema`.
//!
//! Porta de `MacTelemetry.json(hardware:now:)` para os blocos do `atual.json` (`cpu`, `ram`,
//! `ssd`, `gpu`, `gpus`, `discos`, `ventoinhas_rpm`, `top_cpu`, `uptime_s`). `claude_sessoes`
//! não é daqui: quem embrulha os sensores com a lista de processos o preenche.
//!
//! Regras de ausência: valor sem leitura fica ausente ou `null`, com `motivo` quando o contrato
//! o prevê, e nunca vira zero. O que depende de duas amostras (uso da CPU, atividade do disco)
//! sai ausente na primeira leitura.

use nexobar_contrato::atual::{Cpu, Disco, Gpu, GpuItem, Ram, Ssd};
use nexobar_contrato::medida::Medida;
use nexobar_contrato::nulavel::Nulavel;
use nexobar_motor::Leitura;

use super::chaves::{self, Resumo};
use super::host::{self, AmostraMemoria, TicksCpu};
use super::registro::{self, Acelerador, Bloco, ContadoresDisco, INTERVALO_MAXIMO_S};
use super::smc::{EstadoSmc, Varredura};
use crate::cpu_ram::{gb, uma_casa};
use crate::processos;

/// Tamanho máximo de `motivo`.
const TAM_MOTIVO: usize = 120;
/// Tamanho máximo de `nome`.
const TAM_NOME: usize = 80;
const GIB: f64 = 1_073_741_824.0;

/// Tudo que um tique leu do sistema, ainda sem interpretação.
#[derive(Debug, Clone)]
pub struct Coleta {
    /// Relógio monotônico, em segundos. Só as diferenças valem.
    pub monotono_s: f64,
    /// Modelo da CPU (`machdep.cpu.brand_string`).
    pub nome_cpu: Option<String>,
    /// Ticks de CPU.
    pub ticks_cpu: Option<TicksCpu>,
    /// Carga média de 1 minuto.
    pub carga_1min: Option<f64>,
    /// Páginas de memória.
    pub memoria: Option<AmostraMemoria>,
    /// RAM física (`hw.memsize`), em bytes.
    pub ram_fisica_bytes: Option<u64>,
    /// Swap em uso, em bytes.
    pub swap_usado_bytes: Option<u64>,
    /// Aceleradores do IORegistry.
    pub aceleradores: Vec<Acelerador>,
    /// Modelo que escolheu o mapa de chaves do AppleSMC.
    pub modelo: String,
    /// Varredura do AppleSMC.
    pub smc: Varredura,
    /// Watts da GPU no intervalo desde a coleta anterior (IOReport).
    pub watts_gpu: Option<f64>,
    /// Limite de memória que o macOS dá à GPU (Metal), em MiB.
    pub limite_gpu_mib: Option<f64>,
    /// O disco interno escolhido.
    pub disco: Option<Bloco>,
    /// Bytes livres do volume de inicialização.
    pub livre_bytes: Option<u64>,
    /// Saída de `ps -Aceo pid=,pcpu=,rss=,comm=`.
    pub ps: Option<String>,
    /// Segundos desde o boot.
    pub uptime_s: Option<i64>,
}

impl Coleta {
    /// Coleta sem nenhuma leitura: o ponto de partida dos testes e do que o sistema não deu.
    pub fn vazia(monotono_s: f64) -> Self {
        Self {
            monotono_s,
            nome_cpu: None,
            ticks_cpu: None,
            carga_1min: None,
            memoria: None,
            ram_fisica_bytes: None,
            swap_usado_bytes: None,
            aceleradores: Vec::new(),
            modelo: "hardware desconhecido".to_string(),
            smc: Varredura::vazia(EstadoSmc::SemMapa),
            watts_gpu: None,
            limite_gpu_mib: None,
            disco: None,
            livre_bytes: None,
            ps: None,
            uptime_s: None,
        }
    }
}

/// O estado entre tiques: a referência do uso da CPU e dos contadores do disco.
#[derive(Debug, Default)]
pub struct Montador {
    ticks: Option<(TicksCpu, f64)>,
    disco: Option<(ContadoresDisco, f64)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Grupo {
    Cpu,
    Gpu,
    Ssd,
}

fn limitar(texto: &str, n: usize) -> String {
    texto.chars().take(n).collect()
}

fn nome(texto: &str) -> Option<String> {
    let t = limitar(texto.trim(), TAM_NOME);
    (!t.is_empty()).then_some(t)
}

fn medida(v: f64, casas: i32) -> Nulavel<Medida> {
    let f = 10f64.powi(casas);
    Nulavel::Valor(Medida((v * f).round() / f))
}

fn motivo_temperatura(c: &Coleta, grupo: Grupo) -> String {
    match &c.smc.estado {
        EstadoSmc::SemMapa => format!("Mapa AppleSMC ainda não validado para {}.", c.modelo),
        EstadoSmc::Indisponivel(m) => m.clone(),
        EstadoSmc::Excedeu => "Coleta do AppleSMC excedeu 2,5 s; amostra descartada.".to_string(),
        EstadoSmc::Lido if grupo == Grupo::Ssd && !c.smc.ssd_mapeado => {
            format!("Sem mapa AppleSMC do SSD para {}.", c.modelo)
        }
        EstadoSmc::Lido => match &c.smc.erro {
            Some(e) => format!("Sem leitura válida de temperatura. {e}"),
            None => "Sem leitura válida de temperatura.".to_string(),
        },
    }
}

fn juntar(motivos: &[String]) -> Nulavel<String> {
    if motivos.is_empty() {
        Nulavel::Ausente
    } else {
        Nulavel::Valor(limitar(&motivos.join(" "), TAM_MOTIVO))
    }
}

fn resumo_do_grupo(c: &Coleta, grupo: Grupo) -> Option<Resumo> {
    let leituras = match grupo {
        Grupo::Cpu => &c.smc.cpu,
        Grupo::Gpu => &c.smc.gpu,
        Grupo::Ssd => &c.smc.ssd,
    };
    chaves::resumir(leituras)
}

impl Montador {
    /// Montador sem referência: a primeira leitura sai sem uso de CPU nem atividade de disco.
    pub fn novo() -> Self {
        Self::default()
    }

    /// Interpreta a coleta e atualiza as referências.
    pub fn montar(&mut self, c: &Coleta) -> Leitura {
        let (ssd, discos) = self.armazenamento(c);
        let (gpu, gpus) = monta_gpu(c);
        Leitura {
            cpu: self.cpu(c),
            ram: ram(c),
            ssd,
            gpu,
            gpus,
            discos,
            ventoinhas_rpm: match &c.smc.ventoinhas {
                Some(v) => Nulavel::Valor(v.iter().copied().map(Medida).collect()),
                None => Nulavel::Nulo,
            },
            top_cpu: top_cpu(c),
            uptime_s: c.uptime_s.map_or(Nulavel::Ausente, Nulavel::Valor),
            ..Leitura::default()
        }
    }

    fn cpu(&mut self, c: &Coleta) -> Nulavel<Cpu> {
        let uso = match (self.ticks, c.ticks_cpu) {
            (Some((antes, t0)), Some(agora)) => {
                let dt = c.monotono_s - t0;
                (dt > 0.0 && dt <= INTERVALO_MAXIMO_S)
                    .then(|| host::uso_cpu(&antes, &agora))
                    .flatten()
            }
            _ => None,
        };
        // Leitura que falha apaga a referência: o uso volta só com duas amostras seguidas.
        self.ticks = c.ticks_cpu.map(|t| (t, c.monotono_s));
        let mut cpu = Cpu {
            load1: Nulavel::Nulo,
            ..Cpu::default()
        };
        if let Some(n) = c.nome_cpu.as_deref().and_then(nome) {
            cpu.nome = Nulavel::Valor(n);
        }
        if let Some(u) = uso {
            cpu.uso = uma_casa(u);
        }
        if let Some(l) = c.carga_1min.filter(|l| l.is_finite() && *l >= 0.0) {
            cpu.load1 = medida(l, 2);
        }
        match resumo_do_grupo(c, Grupo::Cpu) {
            Some(r) => {
                cpu.temp = uma_casa(r.maxima);
                cpu.temp_media = uma_casa(r.media);
            }
            None => {
                cpu.temp = Nulavel::Nulo;
                cpu.temp_media = Nulavel::Nulo;
                cpu.motivo = juntar(&[motivo_temperatura(c, Grupo::Cpu)]);
            }
        }
        Nulavel::Valor(cpu)
    }

    fn armazenamento(&mut self, c: &Coleta) -> (Nulavel<Ssd>, Option<Vec<Disco>>) {
        let atividade = match (&c.disco, self.disco) {
            (Some(b), Some((antes, t0))) => b.contadores.atividade_desde(&antes, c.monotono_s - t0),
            _ => None,
        };
        self.disco = c.disco.as_ref().map(|b| (b.contadores, c.monotono_s));
        if c.disco.is_none() && c.livre_bytes.is_none() {
            return (Nulavel::Nulo, None);
        }
        let mut d = Disco {
            id: "disk:0".to_string(),
            ..Disco::default()
        };
        let mut motivos = Vec::new();
        match &c.disco {
            Some(b) => {
                if let Some(n) = b.nome.as_deref().and_then(nome) {
                    d.nome = Nulavel::Valor(n);
                }
                if b.estado_solido {
                    d.tipo = Nulavel::Valor("ssd".to_string());
                } else if b.rotacional {
                    d.tipo = Nulavel::Valor("hdd".to_string());
                }
            }
            None => motivos.push("Contadores do disco interno indisponíveis.".to_string()),
        }
        if let Some(a) = atividade {
            d.ativo = uma_casa(a.ativo);
            d.leitura_bs = Nulavel::Valor(Medida(a.leitura_bs.round()));
            d.escrita_bs = Nulavel::Valor(Medida(a.escrita_bs.round()));
        }
        if let Some(l) = c.livre_bytes {
            d.livre_gb = medida(l as f64 / GIB, 1);
        }
        match resumo_do_grupo(c, Grupo::Ssd) {
            Some(r) => d.temp = uma_casa(r.maxima),
            None => {
                d.temp = Nulavel::Nulo;
                motivos.push(motivo_temperatura(c, Grupo::Ssd));
            }
        }
        d.motivo = juntar(&motivos);
        let ssd = Ssd {
            ativo: d.ativo.clone(),
            leitura_bs: d.leitura_bs.clone(),
            escrita_bs: d.escrita_bs.clone(),
            livre_gb: d.livre_gb.clone(),
            temp: d.temp.clone(),
            motivo: d.motivo.clone(),
            ..Ssd::default()
        };
        (Nulavel::Valor(ssd), Some(vec![d]))
    }
}

fn ram(c: &Coleta) -> Nulavel<Ram> {
    let mut r = Ram::default();
    if let Some(total) = c.ram_fisica_bytes {
        r.total_gb = gb(total);
        r.instalada_gb = gb(total);
    }
    match c.memoria.and_then(|m| m.usada_bytes()) {
        Some(b) => r.usada_gb = gb(b as u64),
        None => {
            r.motivo = Nulavel::Valor(
                "Falha ou contadores inválidos na leitura de memória física.".to_string(),
            );
        }
    }
    if let Some(s) = c.swap_usado_bytes {
        r.swap_gb = gb(s);
    }
    Nulavel::Valor(r)
}

fn monta_gpu(c: &Coleta) -> (Nulavel<Gpu>, Option<Vec<GpuItem>>) {
    if c.aceleradores.is_empty() {
        return (Nulavel::Nulo, None);
    }
    let uso = c
        .aceleradores
        .iter()
        .filter_map(|a| registro::uso_gpu(&a.estatisticas))
        .reduce(f64::max);
    let vram = c
        .aceleradores
        .iter()
        .filter_map(|a| registro::memoria_gpu_em_uso_mib(&a.estatisticas))
        .reduce(|a, b| a + b);
    let mut item = GpuItem {
        id: "gpu:0".to_string(),
        ..GpuItem::default()
    };
    if let Some(n) = c.aceleradores[0].modelo.as_deref().and_then(nome) {
        item.nome = Nulavel::Valor(n);
    }
    let mut motivos = Vec::new();
    match uso {
        Some(u) => item.uso = uma_casa(u),
        None => {
            motivos.push("IOAccelerator não forneceu um contador de utilização válido.".to_string())
        }
    }
    match resumo_do_grupo(c, Grupo::Gpu) {
        Some(r) => {
            item.temp = uma_casa(r.maxima);
            item.temp_media = uma_casa(r.media);
        }
        None => {
            item.temp = Nulavel::Nulo;
            item.temp_media = Nulavel::Nulo;
            motivos.push(motivo_temperatura(c, Grupo::Gpu));
        }
    }
    if let Some(v) = vram {
        item.vram_mb = uma_casa(v);
    }
    if let Some(t) = c.limite_gpu_mib {
        item.vram_total_mb = uma_casa(t);
    }
    item.motivo = juntar(&motivos);
    let mut gpu = Gpu::de_item(&item);
    if let Some(w) = c.watts_gpu.filter(|w| w.is_finite() && *w >= 0.0) {
        gpu.watts = medida(w, 2);
    }
    (Nulavel::Valor(gpu), Some(vec![item]))
}

fn top_cpu(c: &Coleta) -> Nulavel<Vec<nexobar_contrato::atual::TopCpu>> {
    let Some(saida) = &c.ps else {
        return Nulavel::Ausente;
    };
    let linhas = host::interpretar_ps(saida);
    if linhas.is_empty() {
        return Nulavel::Ausente;
    }
    let ram_de = |pid: u32| {
        linhas
            .iter()
            .find(|l| l.pid == pid)
            .map(|l| l.rss_kb / 1024.0)
    };
    let top = processos::mais_ocupados(host::medidos(&linhas), processos::TOP);
    Nulavel::Valor(
        top.iter()
            .map(|m| processos::item(m, ram_de(m.pid)))
            .collect(),
    )
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::macos::registro::Valor;

    fn fixa() -> Coleta {
        let mut c = Coleta::vazia(100.0);
        c.nome_cpu = Some("Apple M5 Pro".into());
        c.modelo = "Apple M5 Pro".into();
        c.smc = Varredura {
            estado: EstadoSmc::Lido,
            cpu: vec![
                ("Tp00".into(), 60.0),
                ("Tp04".into(), 70.0),
                ("Tp08".into(), 128.0),
            ],
            gpu: vec![("Tg0U".into(), 52.0), ("Tg0X".into(), 46.0)],
            ssd: vec![("TH0x".into(), 39.9), ("TH0a".into(), 39.4)],
            ssd_mapeado: true,
            ventoinhas: Some(vec![1354.0]),
            erro: None,
        };
        c.ticks_cpu = Some(TicksCpu {
            usuario: 100,
            sistema: 50,
            ocioso: 800,
            nice: 50,
        });
        c.carga_1min = Some(1.234);
        c.memoria = Some(AmostraMemoria {
            ativas: 1_000_000,
            fixas: 500_000,
            comprimidas: 250_000,
            tamanho_pagina: 16_384,
            total_bytes: 48 * (1 << 30),
        });
        c.ram_fisica_bytes = Some(48 * (1 << 30));
        c.swap_usado_bytes = Some(1 << 30);
        let mut estat = registro::Dicionario::new();
        estat.insert("Device Utilization %".into(), Valor::Num(51.5));
        estat.insert("In use system memory".into(), Valor::Num(3_221_225_472.0));
        c.aceleradores = vec![Acelerador {
            modelo: Some("Apple M5 Pro".into()),
            estatisticas: estat,
        }];
        c.watts_gpu = Some(4.567);
        c.limite_gpu_mib = Some(36_864.0);
        c.disco = Some(Bloco {
            contadores: ContadoresDisco {
                bytes_lidos: 1000.0,
                bytes_escritos: 2000.0,
                ocupado_ns: 0.0,
            },
            nome: Some("APPLE SSD AP2048Z".into()),
            interno: true,
            estado_solido: true,
            rotacional: false,
        });
        c.livre_bytes = Some(420 * (1 << 30));
        c.ps = Some(
            "  1  0.0 16384 launchd\n812 12.5 204800 Google Chrome Helper\n900 3.0 10240 claude\n901 7.0 1024 WindowServer\n"
                .into(),
        );
        c.uptime_s = Some(43_200);
        c
    }

    fn v<T: Clone>(n: &Nulavel<T>) -> T {
        n.valor().expect("presente").clone()
    }

    #[test]
    fn primeira_leitura_nao_inventa_uso_nem_atividade() {
        let l = Montador::novo().montar(&fixa());
        let cpu = v(&l.cpu);
        assert_eq!(cpu.uso, Nulavel::Ausente);
        assert_eq!(v(&cpu.temp).0, 70.0);
        assert_eq!(v(&cpu.temp_media).0, 65.0, "128 é sentinela e fica de fora");
        assert_eq!(v(&cpu.load1).0, 1.23);
        assert_eq!(v(&cpu.nome), "Apple M5 Pro");
        let d = &l.discos.unwrap()[0];
        assert_eq!(d.ativo, Nulavel::Ausente);
        assert_eq!(d.id, "disk:0");
        assert_eq!(v(&d.nome), "APPLE SSD AP2048Z");
        assert_eq!(v(&d.tipo), "ssd");
        assert_eq!(v(&d.livre_gb).0, 420.0);
        assert_eq!(v(&d.temp).0, 39.9);
        assert_eq!(d.motivo, Nulavel::Ausente);
    }

    #[test]
    fn segunda_leitura_calcula_cpu_e_disco_por_diferenca() {
        let mut m = Montador::novo();
        let _ = m.montar(&fixa());
        let mut c = fixa();
        c.monotono_s = 105.0;
        c.ticks_cpu = Some(TicksCpu {
            usuario: 110,
            sistema: 70,
            ocioso: 860,
            nice: 60,
        });
        c.disco.as_mut().unwrap().contadores = ContadoresDisco {
            bytes_lidos: 1000.0 + 10_485_760.0,
            bytes_escritos: 2000.0 + 5_242_880.0,
            ocupado_ns: 1.4e9,
        };
        let l = m.montar(&c);
        assert_eq!(v(&v(&l.cpu).uso).0, 40.0);
        let d = &l.discos.as_ref().unwrap()[0];
        assert_eq!(v(&d.ativo).0, 28.0);
        assert_eq!(v(&d.leitura_bs).0, 2_097_152.0);
        assert_eq!(v(&d.escrita_bs).0, 1_048_576.0);
        let ssd = v(&l.ssd);
        assert_eq!(ssd.ativo, d.ativo);
        assert_eq!(ssd.temp, d.temp);
    }

    #[test]
    fn leitura_que_falha_apaga_a_referencia_e_intervalo_grande_nao_vale() {
        let mut m = Montador::novo();
        let _ = m.montar(&fixa());
        let mut c = fixa();
        c.monotono_s = 105.0;
        c.ticks_cpu = None;
        assert_eq!(v(&m.montar(&c).cpu).uso, Nulavel::Ausente);
        // Sem referência: a próxima também sai sem uso.
        let mut c = fixa();
        c.monotono_s = 110.0;
        assert_eq!(v(&m.montar(&c).cpu).uso, Nulavel::Ausente);
        // Intervalo maior que o teto: sem uso.
        let mut c = fixa();
        c.monotono_s = 110.0 + INTERVALO_MAXIMO_S + 1.0;
        c.ticks_cpu = Some(TicksCpu {
            usuario: 200,
            sistema: 100,
            ocioso: 900,
            nice: 60,
        });
        assert_eq!(v(&m.montar(&c).cpu).uso, Nulavel::Ausente);
    }

    #[test]
    fn ram_gpu_e_top_cpu_como_o_mactelemetry() {
        let l = Montador::novo().montar(&fixa());
        let r = v(&l.ram);
        // (1.000.000 + 500.000 + 250.000) páginas de 16 KiB = 26,7 GiB.
        assert_eq!(v(&r.usada_gb).0, 26.7);
        assert_eq!(v(&r.total_gb).0, 48.0);
        assert_eq!(v(&r.instalada_gb).0, 48.0);
        assert_eq!(v(&r.swap_gb).0, 1.0);
        let g = v(&l.gpu);
        assert_eq!(v(&g.uso).0, 51.5);
        assert_eq!(v(&g.temp).0, 52.0);
        assert_eq!(v(&g.temp_media).0, 49.0);
        assert_eq!(v(&g.vram_mb).0, 3072.0);
        assert_eq!(v(&g.vram_total_mb).0, 36_864.0);
        assert_eq!(v(&g.watts).0, 4.57);
        let gpus = l.gpus.unwrap();
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].id, "gpu:0");
        assert_eq!(
            gpus[0].pci,
            Nulavel::Ausente,
            "o Apple Silicon não tem endereço PCI"
        );
        let top = v(&l.top_cpu);
        let nomes: Vec<_> = top.iter().map(|t| t.nome.clone().unwrap()).collect();
        assert_eq!(nomes, ["Google Chrome Helper", "WindowServer", "claude"]);
        assert_eq!(top[0].ram_mb.unwrap().0, 200.0);
        assert_eq!(v(&l.ventoinhas_rpm), vec![Medida(1354.0)]);
        assert_eq!(v(&l.uptime_s), 43_200);
        assert_eq!(l.claude_sessoes, Nulavel::Ausente);
    }

    #[test]
    fn sem_mapa_de_chaves_as_temperaturas_ficam_nulas_com_motivo() {
        let mut c = fixa();
        c.modelo = "Apple M10 Pro".into();
        c.smc = Varredura {
            ssd_mapeado: true,
            ..Varredura::vazia(EstadoSmc::SemMapa)
        };
        let l = Montador::novo().montar(&c);
        let cpu = v(&l.cpu);
        assert_eq!(cpu.temp, Nulavel::Nulo);
        assert_eq!(cpu.temp_media, Nulavel::Nulo);
        assert_eq!(
            v(&cpu.motivo),
            "Mapa AppleSMC ainda não validado para Apple M10 Pro."
        );
        let g = v(&l.gpu);
        assert_eq!(g.temp, Nulavel::Nulo);
        assert!(v(&g.motivo).starts_with("Mapa AppleSMC"));
        assert_eq!(
            g.uso,
            Nulavel::Valor(Medida(51.5)),
            "o uso da GPU não depende do AppleSMC"
        );
        assert_eq!(l.ventoinhas_rpm, Nulavel::Nulo);
        assert_eq!(l.ssd.valor().unwrap().temp, Nulavel::Nulo);
    }

    #[test]
    fn smc_fechado_leva_o_motivo_do_driver_e_o_prazo_vencido_o_seu() {
        let mut c = fixa();
        c.smc = Varredura::vazia(EstadoSmc::Indisponivel(
            "AppleSMC IOServiceOpen recusado: 0xe00002e2.".into(),
        ));
        let l = Montador::novo().montar(&c);
        assert_eq!(
            v(&v(&l.cpu).motivo),
            "AppleSMC IOServiceOpen recusado: 0xe00002e2."
        );
        c.smc = Varredura::vazia(EstadoSmc::Excedeu);
        let l = Montador::novo().montar(&c);
        assert!(v(&v(&l.cpu).motivo).contains("excedeu 2,5 s"));
    }

    #[test]
    fn gpu_sem_contador_de_uso_diz_por_que_e_junta_os_motivos() {
        let mut c = fixa();
        c.aceleradores[0].estatisticas.clear();
        c.smc.gpu.clear();
        let l = Montador::novo().montar(&c);
        let g = v(&l.gpu);
        assert_eq!(g.uso, Nulavel::Ausente);
        let m = v(&g.motivo);
        assert!(m.starts_with("IOAccelerator não forneceu"), "{m}");
        assert!(m.contains("Sem leitura válida de temperatura."), "{m}");
        assert!(m.chars().count() <= TAM_MOTIVO);
    }

    #[test]
    fn sem_gpu_o_bloco_e_nulo_e_sem_disco_nem_volume_tambem() {
        let mut c = fixa();
        c.aceleradores.clear();
        c.disco = None;
        c.livre_bytes = None;
        let l = Montador::novo().montar(&c);
        assert_eq!(l.gpu, Nulavel::Nulo);
        assert_eq!(l.gpus, None);
        assert_eq!(l.ssd, Nulavel::Nulo);
        assert_eq!(l.discos, None);
    }

    #[test]
    fn so_o_volume_sem_contadores_mantem_o_livre_e_diz_o_motivo() {
        let mut c = fixa();
        c.disco = None;
        let l = Montador::novo().montar(&c);
        let d = &l.discos.unwrap()[0];
        assert_eq!(v(&d.livre_gb).0, 420.0);
        assert_eq!(d.nome, Nulavel::Ausente);
        assert!(v(&d.motivo).starts_with("Contadores do disco interno indisponíveis."));
    }

    #[test]
    fn memoria_invalida_nao_vira_zero() {
        let mut c = fixa();
        c.memoria = Some(AmostraMemoria {
            ativas: u64::MAX,
            fixas: u64::MAX,
            comprimidas: 1,
            tamanho_pagina: 4096,
            total_bytes: 1,
        });
        let r = v(&Montador::novo().montar(&c).ram);
        assert_eq!(r.usada_gb, Nulavel::Ausente);
        assert!(r.motivo.valor().is_some());
        assert_eq!(v(&r.total_gb).0, 48.0);
    }

    #[test]
    fn ps_vazio_ou_ausente_deixa_o_top_ausente() {
        let mut c = fixa();
        c.ps = Some("lixo\n".into());
        assert_eq!(Montador::novo().montar(&c).top_cpu, Nulavel::Ausente);
        c.ps = None;
        assert_eq!(Montador::novo().montar(&c).top_cpu, Nulavel::Ausente);
    }
}
