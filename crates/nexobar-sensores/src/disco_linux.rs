//! Montagem de `ssd` e `discos[]` no Linux. Código puro; a leitura do `/sys` fica em `linux`.
//!
//! Diferenças do Windows ([`crate::disco`]): o disco é o dispositivo de bloco (`nvme0n1`), o
//! `nome` é o modelo e o `ssd` herda o primeiro item, que é o disco da raiz. `ssd.uso` (df da
//! raiz, em %) só existe aqui: o `telemetria.sh` o grava e os leitores legados o usam.

use crate::disco::{Atividade, MOTIVO_SEM_TEMPERATURA};
use nexobar_contrato::atual::{Disco, Ssd};
use nexobar_contrato::medida::Medida;
use nexobar_contrato::nulavel::Nulavel;

const GIB: f64 = 1_073_741_824.0;

/// Um disco físico lido neste tique. O primeiro da lista é o da raiz.
#[derive(Debug, Clone, PartialEq)]
pub struct DiscoLinux {
    /// Nome do dispositivo (`nvme0n1`).
    pub dispositivo: String,
    /// Modelo (`/sys/block/<d>/device/model`), sem espaços nas pontas.
    pub modelo: Option<String>,
    /// `nvme`, `ssd` ou `hdd`.
    pub tipo: &'static str,
    /// Bytes livres para o usuário nos sistemas de arquivos do disco.
    pub livre_bytes: Option<u64>,
    /// Atividade desde o tique anterior; `None` no primeiro.
    pub atividade: Option<Atividade>,
    /// Temperatura em °C; `None` sem sensor.
    pub temp: Option<f64>,
}

fn medida(v: f64) -> Nulavel<Medida> {
    Nulavel::Valor(Medida((v * 10.0).round() / 10.0))
}

/// Percentual usado como o `df` do GNU: `ceil(usado * 100 / (usado + disponível))`.
pub fn uso_df(blocos: u64, livres_root: u64, disponiveis: u64) -> Option<f64> {
    let usado = blocos.checked_sub(livres_root)?;
    let base = usado.checked_add(disponiveis)?;
    if base == 0 {
        return None;
    }
    Some((usado as u128 * 100).div_ceil(base as u128) as f64)
}

fn nome_do_modelo(m: &Option<String>, dispositivo: &str) -> String {
    let t: String = m
        .as_deref()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() {
        dispositivo.to_string()
    } else {
        t.chars().take(80).collect()
    }
}

/// `discos[]` (ids `disk:0`, `disk:1`... na ordem recebida) e `ssd` (o primeiro). Sem disco,
/// `(Nulo, None)`. `uso_raiz` é o df da raiz em %.
pub fn montar(discos: &[DiscoLinux], uso_raiz: Option<f64>) -> (Nulavel<Ssd>, Option<Vec<Disco>>) {
    if discos.is_empty() {
        return (Nulavel::Nulo, None);
    }
    let itens: Vec<Disco> = discos
        .iter()
        .enumerate()
        .map(|(n, d)| {
            let mut i = Disco {
                id: format!("disk:{n}"),
                nome: Nulavel::Valor(nome_do_modelo(&d.modelo, &d.dispositivo)),
                tipo: Nulavel::Valor(d.tipo.to_string()),
                ..Disco::default()
            };
            if let Some(l) = d.livre_bytes {
                i.livre_gb = medida(l as f64 / GIB);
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
            i
        })
        .collect();
    let p = &itens[0];
    let ssd = Ssd {
        uso: uso_raiz.map_or(Nulavel::Ausente, medida),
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

    fn d(n: &str, temp: Option<f64>) -> DiscoLinux {
        DiscoLinux {
            dispositivo: n.into(),
            modelo: Some("  Modelo  Exemplo 512GB ".into()),
            tipo: "nvme",
            livre_bytes: Some(310 * (1 << 30)),
            atividade: Some(Atividade {
                ativo: 2.0,
                leitura_bs: 40_000.4,
                escrita_bs: 120_000.0,
            }),
            temp,
        }
    }

    #[test]
    fn df_arredonda_para_cima_como_o_gnu() {
        // 1000 blocos, 620 livres (root), 600 disponíveis: usado 380, base 980 -> 38,77 -> 39.
        assert_eq!(uso_df(1000, 620, 600), Some(39.0));
        assert_eq!(uso_df(1000, 1000, 1000), Some(0.0));
        assert_eq!(uso_df(0, 0, 0), None);
        assert_eq!(uso_df(10, 20, 0), None);
    }

    #[test]
    fn raiz_primeiro_e_ssd_herda_o_primeiro() {
        let (ssd, discos) = montar(&[d("nvme0n1", Some(36.0)), d("sda", None)], Some(38.0));
        let v = discos.unwrap();
        assert_eq!(v[0].id, "disk:0");
        assert_eq!(v[1].id, "disk:1");
        assert_eq!(v[0].nome.valor().unwrap(), "Modelo Exemplo 512GB");
        assert_eq!(v[0].livre_gb.valor().unwrap().0, 310.0);
        assert_eq!(v[0].leitura_bs.valor().unwrap().0, 40_000.0);
        assert_eq!(v[1].temp, Nulavel::Nulo);
        assert_eq!(v[1].motivo.valor().unwrap(), MOTIVO_SEM_TEMPERATURA);
        let s = ssd.valor().unwrap();
        assert_eq!(s.uso.valor().unwrap().0, 38.0);
        assert_eq!(s.ativo.valor().unwrap().0, 2.0);
        assert_eq!(s.temp.valor().unwrap().0, 36.0);
        assert_eq!(s.livre_gb.valor().unwrap().0, 310.0);
    }

    #[test]
    fn sem_modelo_usa_o_dispositivo_e_sem_disco_e_nulo() {
        let mut x = d("vda", Some(30.0));
        x.modelo = None;
        x.atividade = None;
        let (ssd, discos) = montar(&[x], None);
        assert_eq!(discos.as_ref().unwrap()[0].nome.valor().unwrap(), "vda");
        assert_eq!(discos.unwrap()[0].ativo, Nulavel::Ausente);
        assert_eq!(ssd.valor().unwrap().uso, Nulavel::Ausente);
        assert_eq!(montar(&[], None), (Nulavel::Nulo, None));
    }
}
