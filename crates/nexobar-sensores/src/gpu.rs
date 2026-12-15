//! Montagem de `gpus[]` e `gpu` a partir dos dados brutos dos adaptadores. Código puro (sem
//! `unsafe`, sem E/S): os números do S2 viram testes em qualquer sistema.
//!
//! Regras medidas no S2 (Windows, sem elevação):
//! - `D3DKMTEnumAdapters2` lista o Basic Render (flag `Software`, endereço PCI `0xFFFFFFFF`).
//!   Ele e qualquer adaptador com endereço sentinela ficam de fora.
//! - A ordem de `gpu:<n>` é o endereço PCI crescente. O LUID muda a cada boot.
//! - NVML (NVIDIA) fornece uso, temperatura, VRAM e potência. Os demais usam PDH (uso e VRAM
//!   em uso) e o segmento dedicado do tipo 3 (total). Nunca se mistura "usada" de uma fonte
//!   com "total" de outra.
//! - Tipo 62 todo zero significa "sem dados", não 0 °C. `PowerUsage` do tipo 62 não está em
//!   watts e não é lido.

use nexobar_contrato::atual::{Gpu, GpuItem, GpuProcesso, gpu_principal};
use nexobar_contrato::medida::Medida;
use nexobar_contrato::nulavel::Nulavel;
use std::collections::HashMap;

const MIB: f64 = 1_048_576.0;
/// Bit `SoftwareDevice` de `D3DKMT_ADAPTERTYPE`.
const TIPO_SOFTWARE: u32 = 1 << 2;
/// Texto do `motivo` quando falta a temperatura.
pub const MOTIVO_SEM_TEMPERATURA: &str = "sensor de temperatura indisponivel";

/// Endereço PCI do adaptador (tipo 6, struct de 12 bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct EnderecoPci {
    /// Barramento.
    pub bus: u32,
    /// Dispositivo.
    pub dispositivo: u32,
    /// Função.
    pub funcao: u32,
}

impl EnderecoPci {
    /// Endereço de um PCI real: bus até 0xFF, dispositivo até 0x1F e função até 7. O adaptador
    /// de software devolve `0xFFFFFFFF/0xFFFF/0xFFFF`.
    pub fn valido(&self) -> bool {
        self.bus <= 0xFF && self.dispositivo <= 0x1F && self.funcao <= 7
    }
}

/// Um adaptador visto pelo D3DKMT.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Adaptador {
    /// LUID (alto e baixo juntos). Muda a cada boot: só serve para casar com o PDH no mesmo tique.
    pub luid: u64,
    /// Endereço PCI (tipo 6); `None` se a consulta falhou.
    pub pci: Option<EnderecoPci>,
    /// Bits de `D3DKMT_ADAPTERTYPE` (tipo 15).
    pub tipo: u32,
    /// Fabricante PCI (tipo 31).
    pub fabricante: Option<u16>,
    /// Dispositivo PCI (tipo 31).
    pub dispositivo: Option<u16>,
    /// Nome do adaptador (tipo 8).
    pub nome: Option<String>,
    /// Segmento dedicado em bytes (tipo 3).
    pub dedicada_bytes: Option<u64>,
    /// Temperatura em °C do tipo 62; `None` quando o driver devolve tudo zero.
    pub temp_perfdata: Option<f64>,
}

impl Adaptador {
    /// Basic Render (WARP) e afins.
    pub fn software(&self) -> bool {
        self.tipo & TIPO_SOFTWARE != 0
    }

    /// Fabricante `0x10de`.
    pub fn nvidia(&self) -> bool {
        self.fabricante == Some(0x10de)
    }

    /// Texto `<vendor>:<device>@<bus>:<dev>.<fn>` do contrato, em minúsculas; `None` se faltar
    /// qualquer parte ou o endereço sair da faixa.
    pub fn chave_pci(&self) -> Option<String> {
        chave_pci(self.fabricante?, self.dispositivo?, self.pci?)
    }
}

/// `10de:2684@01:00.0` (bus e dispositivo com 2 dígitos hexadecimais, função de 0 a 7).
pub fn chave_pci(fabricante: u16, dispositivo: u16, pci: EnderecoPci) -> Option<String> {
    if !pci.valido() {
        return None;
    }
    Some(format!(
        "{fabricante:04x}:{dispositivo:04x}@{:02x}:{:02x}.{:x}",
        pci.bus, pci.dispositivo, pci.funcao
    ))
}

/// Descarta o Basic Render e os endereços sentinela e ordena por endereço PCI crescente.
/// Quem não tem endereço (consulta falhou) vai para o fim, por LUID.
pub fn filtrar_e_ordenar(todos: Vec<Adaptador>) -> Vec<Adaptador> {
    let mut v: Vec<Adaptador> = todos
        .into_iter()
        .filter(|a| !a.software() && a.pci.is_none_or(|p| p.valido()))
        .collect();
    v.sort_by_key(|a| (a.pci.is_none(), a.pci, a.luid));
    v
}

/// Leitura de uma GPU NVIDIA pela NVML.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LeituraNvml {
    /// Barramento PCI.
    pub bus: u32,
    /// Dispositivo PCI.
    pub dispositivo: u32,
    /// Uso em pontos percentuais.
    pub uso: Option<f64>,
    /// Temperatura em °C.
    pub temp: Option<f64>,
    /// VRAM em uso, MiB.
    pub vram_mb: Option<f64>,
    /// VRAM total, MiB.
    pub vram_total_mb: Option<f64>,
    /// Potência em watts.
    pub watts: Option<f64>,
}

/// Tudo que o tique leu para montar as GPUs.
#[derive(Debug, Clone, Default)]
pub struct DadosGpu {
    /// Adaptadores já filtrados e ordenados ([`filtrar_e_ordenar`]).
    pub adaptadores: Vec<Adaptador>,
    /// Leituras NVML, qualquer ordem.
    pub nvml: Vec<LeituraNvml>,
    /// Uso por LUID, do PDH ([`uso_por_luid`]). Vazio no primeiro tique (contador de taxa).
    pub uso_pdh: HashMap<u64, f64>,
    /// Memória dedicada em uso por LUID, em bytes, do PDH.
    pub dedicada_pdh: HashMap<u64, f64>,
    /// Memória dedicada por processo (`GPU Process Memory`): pid, LUID e bytes. `None` sem PDH.
    pub processos_pdh: Option<Vec<(u32, u64, f64)>>,
    /// Nome base do executável por pid.
    pub nomes: HashMap<u32, String>,
}

/// Quantos processos entram em `gpu.processos`.
pub const MAX_PROCESSOS_GPU: usize = 8;

fn medida(v: f64) -> Nulavel<Medida> {
    Nulavel::Valor(Medida(arredondar(v)))
}

/// Uma casa decimal, como o `nvidia-smi` mostra; mantém o JSON curto.
fn arredondar(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn texto(s: &str) -> Nulavel<String> {
    Nulavel::Valor(s.to_string())
}

fn nome_contrato(n: &str) -> Option<String> {
    let t: String = n.chars().filter(|c| !c.is_control()).collect();
    let t = t.trim();
    (!t.is_empty()).then(|| t.chars().take(80).collect())
}

/// Monta `gpus[]` e o bloco `gpu`. O `gpu` é a GPU principal do contrato ([`gpu_principal`]);
/// os watts só existem no bloco `gpu` e vêm da NVML.
pub fn montar(d: &DadosGpu) -> (Nulavel<Gpu>, Option<Vec<GpuItem>>) {
    if d.adaptadores.is_empty() {
        return (Nulavel::Nulo, None);
    }
    let mut itens = Vec::with_capacity(d.adaptadores.len());
    let mut watts: Vec<Option<f64>> = Vec::with_capacity(d.adaptadores.len());
    for (n, a) in d.adaptadores.iter().enumerate() {
        let nvml = a.pci.filter(|_| a.nvidia()).and_then(|p| {
            d.nvml
                .iter()
                .find(|g| g.bus == p.bus && g.dispositivo == p.dispositivo)
        });
        let mut item = GpuItem {
            id: format!("gpu:{n}"),
            ..GpuItem::default()
        };
        if let Some(c) = a.chave_pci() {
            item.pci = Nulavel::Valor(c);
        }
        if let Some(nome) = a.nome.as_deref().and_then(nome_contrato) {
            item.nome = Nulavel::Valor(nome);
        }
        // NVML primeiro, campo a campo: o que ela não devolveu cai para PDH e D3DKMT.
        let dedicada = d.dedicada_pdh.get(&a.luid).map(|b| b / MIB);
        let total_d3d = a.dedicada_bytes.filter(|&b| b > 0).map(|b| b as f64 / MIB);
        let uso_pdh = d.uso_pdh.get(&a.luid).copied();
        let (uso, temp, usada, total) = (
            nvml.and_then(|g| g.uso).or(uso_pdh),
            nvml.and_then(|g| g.temp).or(a.temp_perfdata),
            nvml.and_then(|g| g.vram_mb).or(dedicada),
            nvml.and_then(|g| g.vram_total_mb).or(total_d3d),
        );
        if let Some(v) = uso {
            item.uso = medida(v.clamp(0.0, 100.0));
        }
        match temp {
            Some(v) => item.temp = medida(v),
            None => {
                item.temp = Nulavel::Nulo;
                item.motivo = texto(MOTIVO_SEM_TEMPERATURA);
            }
        }
        if let Some(v) = usada {
            item.vram_mb = medida(v);
        }
        if let Some(v) = total {
            item.vram_total_mb = medida(v);
        }
        watts.push(nvml.and_then(|g| g.watts));
        itens.push(item);
    }
    let mut gpu = Nulavel::Nulo;
    if let Some(principal) = gpu_principal(&itens) {
        let pos = itens.iter().position(|i| i.id == principal.id).unwrap_or(0);
        let mut g = Gpu::de_item(principal);
        if let Some(w) = watts[pos] {
            g.watts = medida(w);
        }
        g.processos = d
            .processos_pdh
            .as_ref()
            .map(|p| processos_da_gpu(p, d.adaptadores[pos].luid, &d.nomes));
        gpu = Nulavel::Valor(g);
    }
    (gpu, Some(itens))
}

/// Processos que usam memória dedicada do adaptador `luid`, do maior para o menor.
fn processos_da_gpu(
    lista: &[(u32, u64, f64)],
    luid: u64,
    nomes: &HashMap<u32, String>,
) -> Vec<GpuProcesso> {
    let mut v: Vec<(u32, f64)> = lista
        .iter()
        .filter(|(_, l, b)| *l == luid && b.is_finite() && *b > 0.0)
        .map(|(p, _, b)| (*p, *b))
        .collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    v.truncate(MAX_PROCESSOS_GPU);
    v.into_iter()
        .map(|(pid, bytes)| GpuProcesso {
            pid: Nulavel::Valor(i64::from(pid)),
            vram_mb: Some(Medida(arredondar(bytes / MIB))),
            nome: nomes.get(&pid).and_then(|n| nome_contrato(n)),
            ..GpuProcesso::default()
        })
        .collect()
}

/// Instância do contador `GPU Engine`: `pid_<pid>_luid_0x<alto>_0x<baixo>_phys_<p>_eng_<n>_engtype_<tipo>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanciaEngine {
    /// LUID (alto e baixo juntos).
    pub luid: u64,
    /// Adaptador físico.
    pub fisico: u32,
    /// Índice do engine.
    pub engine: u32,
    /// Tipo (`3D`, `Copy`, `VideoDecode`...).
    pub tipo: String,
}

fn luid_de(alto: &str, baixo: &str) -> Option<u64> {
    let a = u32::from_str_radix(alto.strip_prefix("0x")?, 16).ok()?;
    let b = u32::from_str_radix(baixo.strip_prefix("0x")?, 16).ok()?;
    Some((u64::from(a) << 32) | u64::from(b))
}

/// Lê o nome de instância de `GPU Engine`. `None` se o formato não for o esperado.
pub fn parse_engine(nome: &str) -> Option<InstanciaEngine> {
    let p: Vec<&str> = nome.split('_').collect();
    let i = p.iter().position(|s| *s == "luid")?;
    let luid = luid_de(p.get(i + 1)?, p.get(i + 2)?)?;
    if *p.get(i + 3)? != "phys" || *p.get(i + 5)? != "eng" || *p.get(i + 7)? != "engtype" {
        return None;
    }
    Some(InstanciaEngine {
        luid,
        fisico: p.get(i + 4)?.parse().ok()?,
        engine: p.get(i + 6)?.parse().ok()?,
        tipo: p.get(i + 8..)?.join("_"),
    })
}

/// Lê o nome de instância de `GPU Process Memory`: `pid_<pid>_luid_0x<alto>_0x<baixo>_phys_<p>`.
pub fn parse_processo_memoria(nome: &str) -> Option<(u32, u64)> {
    let p: Vec<&str> = nome.split('_').collect();
    if p.first() != Some(&"pid") || p.get(2) != Some(&"luid") || p.get(5) != Some(&"phys") {
        return None;
    }
    Some((p.get(1)?.parse().ok()?, luid_de(p.get(3)?, p.get(4)?)?))
}

/// Lê o nome de instância de `GPU Adapter Memory`: `luid_0x<alto>_0x<baixo>_phys_<p>`.
pub fn parse_luid_memoria(nome: &str) -> Option<u64> {
    let p: Vec<&str> = nome.split('_').collect();
    if p.first() != Some(&"luid") || p.get(3) != Some(&"phys") {
        return None;
    }
    luid_de(p.get(1)?, p.get(2)?)
}

/// Uso por adaptador, como o Gerenciador de Tarefas: soma os processos de cada engine, e o
/// uso do adaptador é o engine mais ocupado (sem passar de 100). Só entram os LUIDs de
/// `validos` (os de `EnumAdapters2` sem `Software`): isso descarta o WARP e a NPU. Todo
/// adaptador válido aparece, com 0 se nenhum engine reportou uso: chame só com uma amostra
/// válida (a primeira do contador de taxa não é).
pub fn uso_por_luid(instancias: &[(InstanciaEngine, f64)], validos: &[u64]) -> HashMap<u64, f64> {
    let mut por_engine: HashMap<(u64, u32, u32), f64> = HashMap::new();
    for (i, v) in instancias {
        if validos.contains(&i.luid) && v.is_finite() && *v >= 0.0 {
            *por_engine.entry((i.luid, i.fisico, i.engine)).or_default() += v;
        }
    }
    let mut r: HashMap<u64, f64> = validos.iter().map(|&l| (l, 0.0)).collect();
    for ((luid, _, _), v) in por_engine {
        let e = r.entry(luid).or_insert(0.0);
        *e = e.max(v.min(100.0));
    }
    r
}

#[cfg(test)]
mod testes {
    use super::*;

    fn pci(bus: u32, dev: u32, f: u32) -> Option<EnderecoPci> {
        Some(EnderecoPci {
            bus,
            dispositivo: dev,
            funcao: f,
        })
    }

    // Proporções do S2 (128 MiB dedicados na integrada, 24161 MiB na dedicada), com identificadores sintéticos.
    fn integrada_s2() -> Adaptador {
        Adaptador {
            luid: 0x10abf,
            pci: pci(0, 2, 0),
            tipo: 0x2323,
            fabricante: Some(0x8086),
            dispositivo: Some(0xa780),
            nome: Some("GPU Integrada Exemplo".into()),
            dedicada_bytes: Some(128 * 1_048_576),
            ..Adaptador::default()
        }
    }

    fn nvidia_s2() -> Adaptador {
        Adaptador {
            luid: 0xf663,
            pci: pci(2, 0, 0),
            tipo: 0x231b,
            fabricante: Some(0x10de),
            dispositivo: Some(0x2684),
            nome: Some("GPU Exemplo".into()),
            dedicada_bytes: Some(24_161 * 1_048_576),
            temp_perfdata: Some(30.6),
        }
    }

    fn warp_s2() -> Adaptador {
        Adaptador {
            luid: 0x10a50,
            pci: pci(0xFFFF_FFFF, 0xFFFF, 0xFFFF),
            tipo: 0x105,
            fabricante: Some(0x1414),
            dispositivo: Some(0x008c),
            nome: Some("Basic Render Exemplo".into()),
            ..Adaptador::default()
        }
    }

    #[test]
    fn nvml_vazia_cai_para_pdh_e_d3dkmt_campo_a_campo() {
        let a = nvidia_s2();
        let mut d = DadosGpu {
            adaptadores: vec![a.clone()],
            nvml: vec![LeituraNvml {
                bus: 2,
                dispositivo: 0,
                ..LeituraNvml::default()
            }],
            ..DadosGpu::default()
        };
        d.uso_pdh.insert(a.luid, 42.0);
        d.dedicada_pdh.insert(a.luid, 1024.0 * 1_048_576.0);
        let (_, itens) = montar(&d);
        let item = &itens.unwrap()[0];
        assert_eq!(item.uso.valor().copied(), Some(Medida(42.0)));
        assert_eq!(item.temp.valor().copied(), Some(Medida(30.6)));
        assert_eq!(item.vram_mb.valor().copied(), Some(Medida(1024.0)));
        assert_eq!(item.vram_total_mb.valor().copied(), Some(Medida(24_161.0)));
    }

    #[test]
    fn descarta_warp_e_ordena_por_pci() {
        let r = filtrar_e_ordenar(vec![warp_s2(), nvidia_s2(), integrada_s2()]);
        let nomes: Vec<_> = r.iter().map(|a| a.luid).collect();
        assert_eq!(nomes, vec![0x10abf, 0xf663]);
    }

    #[test]
    fn descarta_sentinela_mesmo_sem_flag_software() {
        let mut w = warp_s2();
        w.tipo = 0x1;
        assert!(filtrar_e_ordenar(vec![w]).is_empty());
    }

    #[test]
    fn sem_endereco_vai_para_o_fim() {
        let mut sem = nvidia_s2();
        sem.pci = None;
        sem.luid = 1;
        let r = filtrar_e_ordenar(vec![sem, integrada_s2()]);
        assert_eq!(r[0].luid, 0x10abf);
        assert_eq!(r[1].luid, 1);
        assert_eq!(r[1].chave_pci(), None);
    }

    #[test]
    fn chave_pci_do_contrato() {
        assert_eq!(
            nvidia_s2().chave_pci().as_deref(),
            Some("10de:2684@02:00.0")
        );
        assert_eq!(
            integrada_s2().chave_pci().as_deref(),
            Some("8086:a780@00:02.0")
        );
        let fora = EnderecoPci {
            bus: 0x1ff,
            dispositivo: 0,
            funcao: 0,
        };
        assert_eq!(chave_pci(0x10de, 1, fora), None);
        let fn8 = EnderecoPci {
            bus: 1,
            dispositivo: 0,
            funcao: 8,
        };
        assert_eq!(chave_pci(0x10de, 1, fn8), None);
    }

    #[test]
    fn nvidia_continua_principal_com_a_igpu_em_gpu_0() {
        let d = DadosGpu {
            adaptadores: filtrar_e_ordenar(vec![warp_s2(), nvidia_s2(), integrada_s2()]),
            nvml: vec![LeituraNvml {
                bus: 2,
                dispositivo: 0,
                uso: Some(7.0),
                temp: Some(31.0),
                vram_mb: Some(4931.0),
                vram_total_mb: Some(24467.0),
                watts: Some(15.58),
            }],
            uso_pdh: HashMap::from([(0x10abf, 3.0)]),
            dedicada_pdh: HashMap::from([(0x10abf, 0.0)]),
            processos_pdh: Some(vec![
                (10, 0xf663, 900.0 * MIB),
                (11, 0xf663, 3000.0 * MIB),
                (12, 0x10abf, 50.0 * MIB),
                (13, 0xf663, 0.0),
            ]),
            nomes: HashMap::from([(11, "modelo.exe".to_string())]),
        };
        let (gpu, gpus) = montar(&d);
        let gpus = gpus.unwrap();
        assert_eq!(gpus[0].id, "gpu:0");
        assert_eq!(gpus[1].id, "gpu:1");
        let g = gpu.valor().unwrap();
        assert_eq!(g.nome.valor().unwrap(), "GPU Exemplo");
        assert_eq!(g.watts.valor().unwrap().0, 15.6);
        // Processos da GPU principal: só os da NVIDIA, do maior para o menor, sem os de 0 byte.
        let p = g.processos.as_ref().unwrap();
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].pid.valor(), Some(&11));
        assert_eq!(p[0].vram_mb.unwrap().0, 3000.0);
        assert_eq!(p[0].nome.as_deref(), Some("modelo.exe"));
        assert_eq!(p[1].nome, None);
        // iGPU: total é o segmento dedicado (128 MiB), nunca o compartilhado.
        assert_eq!(gpus[0].vram_total_mb.valor().unwrap().0, 128.0);
        // iGPU: sem temperatura, com motivo; nunca zero.
        assert_eq!(gpus[0].temp, Nulavel::Nulo);
        assert_eq!(gpus[0].motivo.valor().unwrap(), MOTIVO_SEM_TEMPERATURA);
        // NVIDIA pela NVML: total da NVML, não o do D3DKMT.
        assert_eq!(gpus[1].vram_total_mb.valor().unwrap().0, 24467.0);
    }

    #[test]
    fn sem_nvml_a_nvidia_usa_pdh_e_perfdata() {
        let d = DadosGpu {
            adaptadores: filtrar_e_ordenar(vec![nvidia_s2()]),
            uso_pdh: HashMap::from([(0xf663, 12.34)]),
            dedicada_pdh: HashMap::from([(0xf663, 4941.2 * MIB)]),
            ..DadosGpu::default()
        };
        let (_, gpus) = montar(&d);
        let g = &gpus.unwrap()[0];
        assert_eq!(g.uso.valor().unwrap().0, 12.3);
        assert_eq!(g.temp.valor().unwrap().0, 30.6);
        assert_eq!(g.vram_mb.valor().unwrap().0, 4941.2);
        assert_eq!(g.vram_total_mb.valor().unwrap().0, 24161.0);
    }

    #[test]
    fn primeiro_tique_deixa_o_uso_ausente() {
        let d = DadosGpu {
            adaptadores: filtrar_e_ordenar(vec![integrada_s2()]),
            ..DadosGpu::default()
        };
        let (_, gpus) = montar(&d);
        assert_eq!(gpus.unwrap()[0].uso, Nulavel::Ausente);
    }

    #[test]
    fn sem_gpu_o_bloco_e_nulo() {
        let (gpu, gpus) = montar(&DadosGpu::default());
        assert_eq!(gpu, Nulavel::Nulo);
        assert!(gpus.is_none());
    }

    #[test]
    fn instancia_engine() {
        let i =
            parse_engine("pid_12345_luid_0x00000000_0x0000F663_phys_0_eng_3_engtype_VideoDecode")
                .unwrap();
        assert_eq!(i.luid, 0xf663);
        assert_eq!(i.engine, 3);
        assert_eq!(i.tipo, "VideoDecode");
        assert!(parse_engine("qualquer coisa").is_none());
        assert_eq!(
            parse_luid_memoria("luid_0x00000000_0x0000F663_phys_0"),
            Some(0xf663)
        );
        assert_eq!(parse_luid_memoria("pid_1"), None);
        assert_eq!(
            parse_processo_memoria("pid_4321_luid_0x00000000_0x0000F663_phys_0"),
            Some((4321, 0xf663))
        );
        assert_eq!(parse_processo_memoria("luid_0x0_0x1_phys_0"), None);
    }

    #[test]
    fn uso_soma_processos_e_pega_o_engine_mais_ocupado() {
        let e = |n: &str| parse_engine(n).unwrap();
        let dados = vec![
            (
                e("pid_1_luid_0x00000000_0x0000F663_phys_0_eng_0_engtype_3D"),
                30.0,
            ),
            (
                e("pid_2_luid_0x00000000_0x0000F663_phys_0_eng_0_engtype_3D"),
                25.0,
            ),
            (
                e("pid_1_luid_0x00000000_0x0000F663_phys_0_eng_1_engtype_Copy"),
                10.0,
            ),
            // NPU e WARP não estão em `validos`.
            (
                e("pid_1_luid_0x00000000_0x00010E72_phys_0_eng_0_engtype_Neural"),
                90.0,
            ),
            (
                e("pid_1_luid_0x00000000_0x00010A50_phys_0_eng_0_engtype_3D"),
                90.0,
            ),
        ];
        let r = uso_por_luid(&dados, &[0xf663, 0x10abf]);
        assert_eq!(r.len(), 2);
        assert_eq!(r[&0xf663], 55.0);
        assert_eq!(r[&0x10abf], 0.0);
    }
}
