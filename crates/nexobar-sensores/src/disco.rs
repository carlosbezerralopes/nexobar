//! Montagem de `ssd` e `discos[]`. Código puro: as consultas ao Windows ficam em `windows::disco`.
//!
//! Mesma regra do app C# atual (`DiskProbe`, `DiskReadings`): o disco é o `DiskNumber` do
//! único extent do volume; o tempo ativo vem de `IOCTL_DISK_PERFORMANCE`; a capacidade soma os
//! volumes com letra. `discos[].nome` é a letra com dois-pontos (`C:`).

use nexobar_contrato::atual::{Disco, Ssd, Volume as VolumeAtual};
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
#[derive(Debug, Clone, PartialEq)]
pub struct Volume {
    /// Número do disco físico (`PhysicalDrive<n>`).
    pub disco: u32,
    /// Letra com dois-pontos (`C:`).
    pub letra: String,
    /// Bytes do volume.
    pub total: u64,
    /// Bytes livres para o usuário.
    pub livre: u64,
    /// Pasta do Windows fica neste volume.
    pub sistema: bool,
    /// Contadores lidos pela alça do volume neste tique; `None` se a leitura falhou.
    pub contadores: Option<Contadores>,
    /// Atividade do volume desde o tique anterior; `None` sem amostra anterior do mesmo disco.
    pub atividade: Option<Atividade>,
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

/// Atividade de cada volume desde o tique anterior. `anteriores` guarda a última amostra
/// por letra, com o disco físico a que pertencia; a amostra só vale para a mesma letra no
/// mesmo disco. Volume sem leitura neste tique sai do mapa, e o mapa passa a ser o deste tique.
pub fn aplicar_atividade_volumes(
    anteriores: &mut std::collections::HashMap<String, (u32, Contadores)>,
    brutos: &mut [Volume],
) {
    let mut novas = std::collections::HashMap::new();
    for v in brutos.iter_mut() {
        let Some(agora) = v.contadores else {
            continue;
        };
        if let Some((disco, antes)) = anteriores.get(&v.letra)
            && *disco == v.disco
        {
            v.atividade = atividade(antes, &agora);
        }
        novas.insert(v.letra.clone(), (v.disco, agora));
    }
    *anteriores = novas;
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

/// `ativo`, `leitura_bs` e `escrita_bs` de uma atividade (disco ou volume). Sem atividade,
/// os três ficam ausentes: não se estima.
fn campos_atividade(a: Option<Atividade>) -> (Nulavel<Medida>, Nulavel<Medida>, Nulavel<Medida>) {
    match a {
        Some(a) => (
            medida(a.ativo),
            Nulavel::Valor(Medida(a.leitura_bs.round())),
            Nulavel::Valor(Medida(a.escrita_bs.round())),
        ),
        None => (Nulavel::Ausente, Nulavel::Ausente, Nulavel::Ausente),
    }
}

/// Disco de um `VOLUME_DISK_EXTENTS` (`n` = bytes devolvidos pelo driver). Vale só com um extent
/// de comprimento maior que zero: unidade virtual (como o Google Drive) copia o espaço do disco
/// do cache e responde com comprimento 0. Vários extents ou resposta com menos de 32 bytes: `None`.
pub fn disco_do_extent(b: &[u8], n: usize) -> Option<u32> {
    let b = b.get(..n.min(b.len()))?;
    if b.len() < 32 || u32::from_le_bytes(b[0..4].try_into().ok()?) != 1 {
        return None;
    }
    let comprimento = i64::from_le_bytes(b[24..32].try_into().ok()?);
    (comprimento > 0).then(|| u32::from_le_bytes(b[8..12].try_into().unwrap_or([0; 4])))
}

/// Letra com dois-pontos, em maiúscula, do caminho da pasta do Windows (`d:\\Windows` → `D:`).
/// `None` sem letra de unidade (UNC, vazio, caminho relativo).
pub fn letra_da_pasta(caminho: &str) -> Option<String> {
    let mut cs = caminho.chars();
    let letra = cs.next()?;
    (cs.next() == Some(':') && letra.is_ascii_alphabetic())
        .then(|| format!("{}:", letra.to_ascii_uppercase()))
}

/// Marca `sistema` só no volume da letra informada; os outros ficam sem a marca.
pub fn marcar_sistema(volumes: &mut [Volume], letra: Option<&str>) {
    for v in volumes.iter_mut() {
        v.sistema = letra == Some(v.letra.as_str());
    }
}

/// `volumes` do `atual.json`: os volumes de todos os discos, em ordem de letra. Sem nenhum
/// volume válido, `None` (o campo não aparece).
pub fn volumes(discos: &[DiscoLido]) -> Option<Vec<VolumeAtual>> {
    let mut itens: Vec<(u32, &Volume)> = discos
        .iter()
        .flat_map(|d| d.volumes.iter().map(move |v| (d.numero, v)))
        .filter(|(_, v)| v.total > 0 && v.livre <= v.total)
        .collect();
    itens.sort_by(|a, b| a.1.letra.cmp(&b.1.letra));
    if itens.is_empty() {
        return None;
    }
    Some(
        itens
            .into_iter()
            .map(|(numero, v)| {
                let (ativo, leitura_bs, escrita_bs) = campos_atividade(v.atividade);
                VolumeAtual {
                    nome: v.letra.clone(),
                    total_gb: medida(v.total as f64 / GIB),
                    livre_gb: medida(v.livre as f64 / GIB),
                    uso: Nulavel::Valor(Medida(uso_percentual(v.total, v.livre))),
                    sistema: v.sistema.then_some(true),
                    disco: Nulavel::Valor(format!("disk:{numero}")),
                    ativo,
                    leitura_bs,
                    escrita_bs,
                    extra: Default::default(),
                }
            })
            .collect(),
    )
}

/// `round((total - livre) / total * 100)`, de 0 a 100. Chamado só com `total > 0`.
fn uso_percentual(total: u64, livre: u64) -> f64 {
    (total.saturating_sub(livre) as f64 / total as f64 * 100.0).round()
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
        (i.ativo, i.leitura_bs, i.escrita_bs) = campos_atividade(d.atividade);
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

    fn extents(n: u32, disco: u32, comprimento: i64) -> Vec<u8> {
        let mut b = vec![0u8; 8 + 24 * n.max(1) as usize];
        b[0..4].copy_from_slice(&n.to_le_bytes());
        b[8..12].copy_from_slice(&disco.to_le_bytes());
        b[24..32].copy_from_slice(&comprimento.to_le_bytes());
        b
    }

    #[test]
    fn disco_do_extent_aceita_um_extent_com_comprimento() {
        let b = extents(1, 2, 1_000_187_363_328);
        assert_eq!(disco_do_extent(&b, 32), Some(2));
        assert_eq!(disco_do_extent(&b, b.len()), Some(2));
    }

    #[test]
    fn disco_do_extent_recusa_unidade_virtual_e_respostas_invalidas() {
        assert_eq!(disco_do_extent(&extents(1, 0, 0), 32), None);
        assert_eq!(disco_do_extent(&extents(1, 0, -1), 32), None);
        assert_eq!(disco_do_extent(&extents(2, 0, 100), 56), None);
        assert_eq!(disco_do_extent(&extents(1, 0, 100), 31), None);
        assert_eq!(disco_do_extent(&extents(1, 0, 100)[..20], 32), None);
        assert_eq!(disco_do_extent(&[], 0), None);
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
            sistema: false,
            contadores: None,
            atividade: None,
        }
    }

    fn ativ(ativo: f64) -> Option<Atividade> {
        Some(Atividade {
            ativo,
            leitura_bs: 10.4,
            escrita_bs: 20.6,
        })
    }

    fn disco(numero: u32, volumes: Vec<Volume>) -> DiscoLido {
        DiscoLido {
            numero,
            volumes,
            tipo: None,
            atividade: None,
            temp: None,
        }
    }

    #[test]
    fn volumes_em_ordem_de_letra_entre_discos_com_uso_e_gb() {
        let g = 1u64 << 30;
        let mut c = vol(0, "C:", 200 * g, 35 * g + g / 5);
        c.sistema = true;
        c.atividade = ativ(4.1);
        let mut d = vol(0, "D:", 1661 * g + g * 8 / 10, 780 * g + g / 5);
        d.atividade = ativ(0.0);
        let e = vol(1, "E:", 1863 * g, 1862 * g + g * 8 / 10);
        let f = vol(2, "F:", 931 * g + g / 2, 931 * g + g * 4 / 10);
        let discos = [disco(2, vec![f]), disco(0, vec![d, c]), disco(1, vec![e])];
        let v = volumes(&discos).unwrap();
        let nomes: Vec<&str> = v.iter().map(|x| x.nome.as_str()).collect();
        assert_eq!(nomes, ["C:", "D:", "E:", "F:"]);
        assert_eq!(v[0].total_gb.valor(), Some(&Medida(200.0)));
        assert_eq!(v[0].livre_gb.valor(), Some(&Medida(35.2)));
        assert_eq!(v[0].uso, Nulavel::Valor(Medida(82.0)));
        assert_eq!(v[1].uso, Nulavel::Valor(Medida(53.0)));
        assert_eq!(v[2].uso, Nulavel::Valor(Medida(0.0)));
        assert_eq!(v[3].livre_gb.valor(), Some(&Medida(931.4)));
        assert_eq!(v[0].disco.valor().unwrap(), "disk:0");
        assert_eq!(v[2].disco.valor().unwrap(), "disk:1");
        assert_eq!(v[3].disco.valor().unwrap(), "disk:2");
    }

    #[test]
    fn letra_da_pasta_do_windows() {
        assert_eq!(letra_da_pasta("D:\\Windows").as_deref(), Some("D:"));
        assert_eq!(letra_da_pasta("c:\\windows").as_deref(), Some("C:"));
        assert_eq!(letra_da_pasta("\\\\servidor\\share"), None);
        assert_eq!(letra_da_pasta("C"), None);
        assert_eq!(letra_da_pasta(""), None);
    }

    #[test]
    fn marcar_sistema_so_no_volume_da_letra() {
        let mut t = [
            vol(0, "C:", 10, 5),
            vol(0, "D:", 10, 5),
            vol(1, "E:", 10, 5),
        ];
        marcar_sistema(&mut t, Some("D:"));
        assert_eq!(
            t.iter().map(|v| v.sistema).collect::<Vec<_>>(),
            [false, true, false]
        );
        marcar_sistema(&mut t, None);
        assert!(t.iter().all(|v| !v.sistema));
        marcar_sistema(&mut t, Some("Z:"));
        assert!(
            t.iter().all(|v| !v.sistema),
            "letra fora da lista não marca nada"
        );
    }

    #[test]
    fn sistema_so_no_volume_da_pasta_do_windows() {
        let mut d = vol(0, "D:", 100 << 30, 50 << 30);
        let mut e = vol(0, "E:", 100 << 30, 60 << 30);
        d.sistema = false;
        e.sistema = true;
        let v = volumes(&[disco(0, vec![d, e])]).unwrap();
        assert_eq!(v[0].sistema, None);
        assert_eq!(v[1].sistema, Some(true));
        assert!(
            serde_json::to_value(&v[0])
                .unwrap()
                .get("sistema")
                .is_none()
        );
    }

    #[test]
    fn atividade_por_volume_e_ausente_sem_amostra() {
        let mut c = vol(0, "C:", 100 << 30, 50 << 30);
        c.atividade = ativ(4.1);
        let d = vol(0, "D:", 100 << 30, 50 << 30);
        let v = volumes(&[disco(0, vec![c, d])]).unwrap();
        assert_eq!(v[0].ativo, Nulavel::Valor(Medida(4.1)));
        assert_eq!(v[0].leitura_bs, Nulavel::Valor(Medida(10.0)));
        assert_eq!(v[0].escrita_bs, Nulavel::Valor(Medida(21.0)));
        assert_eq!(v[1].ativo, Nulavel::Ausente);
        assert_eq!(v[1].leitura_bs, Nulavel::Ausente);
        assert_eq!(v[1].escrita_bs, Nulavel::Ausente);
    }

    #[test]
    fn sem_volume_valido_e_none() {
        assert_eq!(volumes(&[]), None);
        assert_eq!(volumes(&[disco(0, vec![vol(0, "E:", 0, 0)])]), None);
        assert_eq!(volumes(&[disco(0, vec![vol(0, "E:", 10, 20)])]), None);
    }

    #[test]
    fn atividade_de_volume_usa_a_amostra_da_mesma_letra_e_disco() {
        let c = |lido: i64, ocioso: i64, consulta: i64| Contadores {
            bytes_lidos: lido,
            bytes_escritos: 0,
            ocioso,
            consulta,
        };
        let mut anteriores = std::collections::HashMap::new();
        let mut t1 = [
            vol(0, "C:", 10, 5),
            vol(0, "D:", 10, 5),
            vol(1, "E:", 10, 5),
        ];
        t1[0].contadores = Some(c(0, 0, 0));
        t1[1].contadores = Some(c(0, 0, 0));
        t1[2].contadores = Some(c(0, 0, 0));
        aplicar_atividade_volumes(&mut anteriores, &mut t1);
        assert!(
            t1.iter().all(|v| v.atividade.is_none()),
            "sem amostra anterior"
        );

        // C: 2 s com ocioso 1,5 s (25%); D: 2 s ocioso o tempo todo; E: trocou de disco.
        let mut t2 = [
            vol(0, "C:", 10, 5),
            vol(0, "D:", 10, 5),
            vol(2, "E:", 10, 5),
        ];
        t2[0].contadores = Some(c(2_000_000, 15_000_000, 20_000_000));
        t2[1].contadores = Some(c(0, 20_000_000, 20_000_000));
        t2[2].contadores = Some(c(2_000_000, 0, 20_000_000));
        aplicar_atividade_volumes(&mut anteriores, &mut t2);
        assert_eq!(t2[0].atividade.unwrap().ativo, 25.0);
        assert_eq!(t2[1].atividade.unwrap().ativo, 0.0);
        assert!(
            t2[2].atividade.is_none(),
            "letra em outro disco não reaproveita amostra"
        );
    }

    #[test]
    fn volume_sem_leitura_sai_da_memoria_e_nao_estima() {
        let c = Contadores {
            bytes_lidos: 0,
            bytes_escritos: 0,
            ocioso: 0,
            consulta: 0,
        };
        let mut anteriores = std::collections::HashMap::new();
        let mut t = [vol(0, "C:", 10, 5), vol(0, "D:", 10, 5)];
        t[0].contadores = Some(c);
        aplicar_atividade_volumes(&mut anteriores, &mut t);
        assert!(anteriores.contains_key("C:") && !anteriores.contains_key("D:"));
        // Falha de leitura de C: no tique seguinte remove a amostra; nada de atividade.
        let mut t2 = [vol(0, "C:", 10, 5)];
        aplicar_atividade_volumes(&mut anteriores, &mut t2);
        assert!(t2[0].atividade.is_none());
        assert!(anteriores.is_empty());
        // Volume que voltou depois de sumir não reaproveita a amostra velha.
        let mut t3 = [vol(0, "C:", 10, 5)];
        t3[0].contadores = Some(c);
        aplicar_atividade_volumes(&mut anteriores, &mut t3);
        assert!(t3[0].atividade.is_none());
    }

    #[test]
    fn uso_arredonda_e_nao_passa_de_100() {
        assert_eq!(uso_percentual(3, 1), 67.0);
        assert_eq!(uso_percentual(100, 0), 100.0);
        assert_eq!(uso_percentual(100, 100), 0.0);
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
