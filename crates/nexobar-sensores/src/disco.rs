//! Montagem de `ssd` e `discos[]`. Código puro: as consultas ao Windows ficam em `windows::disco`.
//!
//! Mesma regra do app C# atual (`DiskProbe`, `DiskReadings`): o disco é o `DiskNumber` do
//! único extent do volume; o tempo ativo vem de `IOCTL_DISK_PERFORMANCE`; a capacidade soma os
//! volumes com letra. `discos[].nome` é a letra com dois-pontos (`C:`).

use nexobar_contrato::atual::{Disco, Ssd};
use nexobar_contrato::medida::Medida;
use nexobar_contrato::nulavel::Nulavel;

const GIB: f64 = 1_073_741_824.0;
/// Texto do `motivo` quando falta a temperatura do disco.
pub const MOTIVO_SEM_TEMPERATURA: &str = "sensor de temperatura indisponivel";

/// Contadores de `IOCTL_DISK_PERFORMANCE` (tempos em unidades de 100 ns).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Contadores {
    /// Bytes lidos desde o boot.
    pub bytes_lidos: i64,
    /// Bytes escritos desde o boot.
    pub bytes_escritos: i64,
    /// Tempo ocioso acumulado.
    pub ocioso: i64,
    /// Instante da consulta.
    pub consulta: i64,
}

/// Atividade entre duas amostras.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Atividade {
    /// Tempo ativo em pontos percentuais.
    pub ativo: f64,
    /// Bytes lidos por segundo.
    pub leitura_bs: f64,
    /// Bytes escritos por segundo.
    pub escrita_bs: f64,
}

/// Diferença entre duas amostras; `None` se o relógio não andou ou algum contador recuou.
pub fn atividade(antes: &Contadores, depois: &Contadores) -> Option<Atividade> {
    let decorrido = depois.consulta - antes.consulta;
    let ocioso = depois.ocioso - antes.ocioso;
    let lido = depois.bytes_lidos - antes.bytes_lidos;
    let escrito = depois.bytes_escritos - antes.bytes_escritos;
    if decorrido <= 0 || ocioso < 0 || lido < 0 || escrito < 0 {
        return None;
    }
    let s = decorrido as f64 / 1e7;
    Some(Atividade {
        ativo: (100.0 * (1.0 - ocioso as f64 / decorrido as f64)).clamp(0.0, 100.0),
        leitura_bs: lido as f64 / s,
        escrita_bs: escrito as f64 / s,
    })
}

/// Um volume com letra.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    /// Número do disco físico (`PhysicalDrive<n>`).
    pub disco: u32,
    /// Letra com dois-pontos (`C:`).
    pub letra: String,
    /// Bytes do volume.
    pub total: u64,
    /// Bytes livres para o usuário.
    pub livre: u64,
}

/// Natureza do disco.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tipo {
    /// Barramento NVMe.
    Nvme,
    /// Sem penalidade de busca.
    Ssd,
    /// Com penalidade de busca.
    Hdd,
}

impl Tipo {
    fn texto(self) -> &'static str {
        match self {
            Self::Nvme => "nvme",
            Self::Ssd => "ssd",
            Self::Hdd => "hdd",
        }
    }
}

/// Um disco físico lido neste tique.
#[derive(Debug, Clone, PartialEq)]
pub struct DiscoLido {
    /// Número do disco.
    pub numero: u32,
    /// Volumes do disco, em ordem de letra.
    pub volumes: Vec<Volume>,
    /// Natureza, se o sistema informou.
    pub tipo: Option<Tipo>,
    /// Atividade desde o tique anterior; `None` no primeiro.
    pub atividade: Option<Atividade>,
    /// Temperatura em °C (`StorageDeviceTemperatureProperty`); `None` sem leitura.
    pub temp: Option<f64>,
}

/// Faixa que o contrato aceita para temperatura (a mesma do `SensorProtocol.Temperature`).
pub fn temperatura_valida(t: f64) -> Option<f64> {
    (t.is_finite() && t > -20.0 && t < 150.0).then_some(t)
}

/// Disco físico (`PhysicalDrive<n>`) com modelo e temperatura, como o serviço elevado o publica
/// no pipe `NexoBar.Sensors.v1`.
#[derive(Debug, Clone, PartialEq)]
pub struct DiscoFisico {
    /// Número do disco físico, entre 0 e 31.
    pub numero: u32,
    /// Modelo lido do `STORAGE_DEVICE_DESCRIPTOR`, se houver.
    pub modelo: Option<String>,
    /// Temperatura em °C, se válida.
    pub temperatura: Option<f64>,
}

/// Modelo do disco a partir do `STORAGE_DEVICE_DESCRIPTOR` (propriedade 0): fabricante e
/// produto, em ASCII terminado em NUL nos deslocamentos dos campos 12 e 16. O fabricante
/// genérico `NVMe` (e o vazio) fica de fora; o produto já traz a marca nesses casos.
pub fn modelo_do_descritor(b: &[u8]) -> Option<String> {
    let texto = |campo: usize| -> Option<String> {
        let inicio = u32::from_le_bytes(b.get(campo..campo + 4)?.try_into().ok()?) as usize;
        if inicio == 0 || inicio >= b.len() {
            return None;
        }
        let fim = b[inicio..]
            .iter()
            .position(|&c| c == 0)
            .map_or(b.len(), |n| inicio + n);
        let t: String = b[inicio..fim]
            .iter()
            .filter(|c| c.is_ascii_graphic() || **c == b' ')
            .map(|&c| char::from(c))
            .collect();
        let t = t.trim().to_owned();
        (!t.is_empty()).then_some(t)
    };
    let produto = texto(16)?;
    match texto(12) {
        Some(f) if !f.eq_ignore_ascii_case("nvme") && !produto.starts_with(&f) => {
            Some(format!("{f} {produto}"))
        }
        _ => Some(produto),
    }
}

fn medida(v: f64) -> Nulavel<Medida> {
    Nulavel::Valor(Medida((v * 10.0).round() / 10.0))
}

/// Agrupa os volumes por disco, ignorando volume sem tamanho ou com livre maior que o total.
pub fn agrupar(volumes: Vec<Volume>) -> Vec<(u32, Vec<Volume>)> {
    let mut m: std::collections::BTreeMap<u32, Vec<Volume>> = Default::default();
    for v in volumes {
        if v.total > 0 && v.livre <= v.total {
            m.entry(v.disco).or_default().push(v);
        }
    }
    m.into_iter()
        .map(|(n, mut v)| {
            v.sort_by(|a, b| a.letra.cmp(&b.letra));
            (n, v)
        })
        .collect()
}

fn livre_gb(d: &DiscoLido) -> f64 {
    d.volumes.iter().map(|v| v.livre).sum::<u64>() as f64 / GIB
}

/// `discos[]` (ordenado por número) e `ssd` (o primeiro disco). Sem disco, `(Nulo, None)`.
pub fn montar(discos: &[DiscoLido]) -> (Nulavel<Ssd>, Option<Vec<Disco>>) {
    if discos.is_empty() {
        return (Nulavel::Nulo, None);
    }
    let mut itens = Vec::with_capacity(discos.len());
    for d in discos {
        let mut i = Disco {
            id: format!("disk:{}", d.numero),
            livre_gb: medida(livre_gb(d)),
            ..Disco::default()
        };
        if let Some(v) = d.volumes.first() {
            i.nome = Nulavel::Valor(v.letra.clone());
        }
        if let Some(t) = d.tipo {
            i.tipo = Nulavel::Valor(t.texto().to_string());
        }
        if let Some(a) = d.atividade {
            i.ativo = medida(a.ativo);
            i.leitura_bs = Nulavel::Valor(Medida(a.leitura_bs.round()));
            i.escrita_bs = Nulavel::Valor(Medida(a.escrita_bs.round()));
        }
        match d.temp {
            Some(t) => i.temp = medida(t),
            None => {
                i.temp = Nulavel::Nulo;
                i.motivo = Nulavel::Valor(MOTIVO_SEM_TEMPERATURA.to_string());
            }
        }
        itens.push(i);
    }
    let p = &itens[0];
    let ssd = Ssd {
        ativo: p.ativo.clone(),
        leitura_bs: p.leitura_bs.clone(),
        escrita_bs: p.escrita_bs.clone(),
        livre_gb: p.livre_gb.clone(),
        temp: p.temp.clone(),
        motivo: p.motivo.clone(),
        ..Ssd::default()
    };
    (Nulavel::Valor(ssd), Some(itens))
}

#[cfg(test)]
mod testes {
    use super::*;

    fn descritor(fabricante: &[u8], produto: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; 40];
        let f = b.len();
        b.extend_from_slice(fabricante);
        b.push(0);
        let p = b.len();
        b.extend_from_slice(produto);
        b.push(0);
        if !fabricante.is_empty() {
            b[12..16].copy_from_slice(&(f as u32).to_le_bytes());
        }
        b[16..20].copy_from_slice(&(p as u32).to_le_bytes());
        b
    }

    #[test]
    fn modelo_do_descritor_junta_fabricante_e_produto() {
        assert_eq!(
            modelo_do_descritor(&descritor(b"NVMe", b"Samsung SSD 9100 PRO 2TB   ")).as_deref(),
            Some("Samsung SSD 9100 PRO 2TB")
        );
        assert_eq!(
            modelo_do_descritor(&descritor(b"", b"ADATA SM2P41D3")).as_deref(),
            Some("ADATA SM2P41D3")
        );
        assert_eq!(
            modelo_do_descritor(&descritor(b"SanDisk ", b"Ultra")).as_deref(),
            Some("SanDisk Ultra")
        );
        assert_eq!(
            modelo_do_descritor(&descritor(b"WDC", b"WDC WD10EZEX")).as_deref(),
            Some("WDC WD10EZEX")
        );
    }

    #[test]
    fn modelo_do_descritor_recusa_deslocamento_invalido_e_controle() {
        let mut b = descritor(b"", b"X");
        b[16..20].copy_from_slice(&9999u32.to_le_bytes());
        assert_eq!(modelo_do_descritor(&b), None);
        assert_eq!(modelo_do_descritor(&[0u8; 8]), None);
        assert_eq!(
            modelo_do_descritor(&descritor(b"", b"\x07Disco\x1b")).as_deref(),
            Some("Disco")
        );
    }

    fn c(lido: i64, escrito: i64, ocioso: i64, consulta: i64) -> Contadores {
        Contadores {
            bytes_lidos: lido,
            bytes_escritos: escrito,
            ocioso,
            consulta,
        }
    }

    #[test]
    fn atividade_igual_ao_app_csharp() {
        // 2 s, ocioso 1,5 s: ativo 25%.
        let a = atividade(
            &c(0, 0, 0, 0),
            &c(2_000_000, 4_000_000, 15_000_000, 20_000_000),
        )
        .unwrap();
        assert_eq!(a.ativo, 25.0);
        assert_eq!(a.leitura_bs, 1_000_000.0);
        assert_eq!(a.escrita_bs, 2_000_000.0);
    }

    #[test]
    fn atividade_recusa_relogio_parado_e_contador_que_recua() {
        assert!(atividade(&c(0, 0, 0, 5), &c(0, 0, 0, 5)).is_none());
        assert!(atividade(&c(10, 0, 0, 0), &c(5, 0, 0, 10)).is_none());
        assert!(atividade(&c(0, 0, 9, 0), &c(0, 0, 3, 10)).is_none());
    }

    #[test]
    fn ativo_fica_entre_0_e_100() {
        let a = atividade(&c(0, 0, 0, 0), &c(0, 0, 0, 10)).unwrap();
        assert_eq!(a.ativo, 100.0);
    }

    fn vol(disco: u32, letra: &str, total: u64, livre: u64) -> Volume {
        Volume {
            disco,
            letra: letra.into(),
            total,
            livre,
        }
    }

    #[test]
    fn agrupa_e_soma_volumes_do_mesmo_disco() {
        let g = agrupar(vec![
            vol(0, "D:", 100, 40),
            vol(1, "E:", 0, 0),
            vol(0, "C:", 200, 100),
            vol(2, "F:", 10, 20),
        ]);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].0, 0);
        assert_eq!(g[0].1[0].letra, "C:");
    }

    #[test]
    fn monta_ssd_e_discos() {
        let lido = DiscoLido {
            numero: 0,
            volumes: vec![
                vol(0, "C:", 500 << 30, 200 << 30),
                vol(0, "D:", 500 << 30, 100 << 30),
            ],
            tipo: Some(Tipo::Nvme),
            atividade: Some(Atividade {
                ativo: 3.04,
                leitura_bs: 120_000.4,
                escrita_bs: 800_000.0,
            }),
            temp: Some(36.0),
        };
        let (ssd, discos) = montar(&[lido]);
        let d = &discos.unwrap()[0];
        assert_eq!(d.id, "disk:0");
        assert_eq!(d.nome.valor().unwrap(), "C:");
        assert_eq!(d.tipo.valor().unwrap(), "nvme");
        assert_eq!(d.livre_gb.valor().unwrap().0, 300.0);
        assert_eq!(d.ativo.valor().unwrap().0, 3.0);
        assert_eq!(d.leitura_bs.valor().unwrap().0, 120_000.0);
        let s = ssd.valor().unwrap();
        assert_eq!(s.temp.valor().unwrap().0, 36.0);
        assert_eq!(s.livre_gb.valor().unwrap().0, 300.0);
    }

    #[test]
    fn sem_temperatura_vira_nulo_com_motivo() {
        let lido = DiscoLido {
            numero: 3,
            volumes: vec![vol(3, "E:", 10, 5)],
            tipo: None,
            atividade: None,
            temp: None,
        };
        let (ssd, discos) = montar(&[lido]);
        let d = &discos.unwrap()[0];
        assert_eq!(d.temp, Nulavel::Nulo);
        assert_eq!(d.motivo.valor().unwrap(), MOTIVO_SEM_TEMPERATURA);
        assert_eq!(d.ativo, Nulavel::Ausente);
        assert_eq!(
            ssd.valor().unwrap().motivo.valor().unwrap(),
            MOTIVO_SEM_TEMPERATURA
        );
    }

    #[test]
    fn faixa_de_temperatura() {
        assert_eq!(temperatura_valida(36.0), Some(36.0));
        assert_eq!(temperatura_valida(0.0), Some(0.0));
        assert_eq!(temperatura_valida(150.0), None);
        assert_eq!(temperatura_valida(f64::NAN), None);
    }

    #[test]
    fn sem_disco_o_bloco_e_nulo() {
        assert_eq!(montar(&[]), (Nulavel::Nulo, None));
    }
}
