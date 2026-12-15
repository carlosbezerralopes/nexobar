//! Energia da GPU pelo IOReport: conversão de unidade e watts médios, sem tocar no sistema.
//!
//! Porta de `GPUEnergy.swift`. O IOReport é interface privada da Apple (a mesma de ferramentas
//! como o macmon, MIT): grupo `Energy Model`, canal `GPU Energy`. Se um macOS novo a mudar, os
//! watts ficam ausentes em vez de errados. A leitura do IOReport (assinatura, amostras e delta)
//! fica em `sys`; ele entrega aqui os canais já convertidos em [`Canal`].

/// Nome do canal de energia da GPU no grupo `Energy Model`.
pub const CANAL_GPU: &str = "GPU Energy";
/// Grupo do IOReport que traz os canais de energia.
pub const GRUPO_ENERGIA: &str = "Energy Model";

/// Um canal do delta entre duas amostras do IOReport.
#[derive(Debug, Clone, PartialEq)]
pub struct Canal {
    /// Nome do canal (`IOReportChannelGetChannelName`).
    pub nome: String,
    /// Rótulo da unidade (`IOReportChannelGetUnitLabel`): `nJ`, `uJ`, `mJ` ou `J`.
    pub unidade: String,
    /// Valor inteiro do delta (`IOReportSimpleGetIntegerValue`).
    pub valor: i64,
}

/// Converte a energia do canal para joules pela unidade informada. Unidade desconhecida não
/// vira número.
pub fn joules(valor: f64, unidade: &str) -> Option<f64> {
    match unidade.trim() {
        "J" => Some(valor),
        "mJ" => Some(valor / 1e3),
        "uJ" | "µJ" => Some(valor / 1e6),
        "nJ" => Some(valor / 1e9),
        _ => None,
    }
}

/// Watts médios da GPU no intervalo: a soma da energia dos canais `GPU Energy` (um por
/// partição da GPU) dividida pelos segundos. `None` sem canal de GPU, com unidade desconhecida
/// em todos eles, ou com intervalo que não andou.
pub fn watts_gpu(canais: &[Canal], segundos: f64) -> Option<f64> {
    if !(segundos.is_finite() && segundos > 0.0) {
        return None;
    }
    let total: Vec<f64> = canais
        .iter()
        .filter(|c| c.nome == CANAL_GPU)
        .filter_map(|c| joules(c.valor as f64, &c.unidade))
        .collect();
    if total.is_empty() {
        return None;
    }
    Some(total.iter().sum::<f64>() / segundos)
}

#[cfg(test)]
mod testes {
    use super::*;

    fn canal(nome: &str, unidade: &str, valor: i64) -> Canal {
        Canal {
            nome: nome.into(),
            unidade: unidade.into(),
            valor,
        }
    }

    #[test]
    fn unidades_viram_joules_e_a_desconhecida_cai() {
        // `testEnergyUnitsConvertToJoulesAndUnknownUnitsAreDropped`.
        assert_eq!(joules(139_193_801.0, "nJ"), Some(0.139_193_801));
        assert_eq!(joules(2500.0, "mJ"), Some(2.5));
        assert_eq!(joules(2_000_000.0, "uJ"), Some(2.0));
        assert_eq!(joules(2_000_000.0, "µJ"), Some(2.0));
        assert_eq!(joules(3.0, " J "), Some(3.0));
        assert_eq!(joules(5.0, "W"), None);
        assert_eq!(joules(5.0, ""), None);
    }

    #[test]
    fn watts_somam_os_canais_de_gpu_e_dividem_pelo_intervalo() {
        let canais = [
            canal("CPU Energy", "nJ", 9_000_000_000),
            canal("GPU Energy", "nJ", 139_193_801),
            canal("GPU Energy", "mJ", 1500),
            canal("GPU Energy", "W", 7),
            canal("ANE", "mJ", 40),
        ];
        // 0,139193801 J + 1,5 J, em 2 s; o canal em "W" não entra.
        let w = watts_gpu(&canais, 2.0).unwrap();
        assert!((w - 0.819_596_900_5).abs() < 1e-9, "{w}");
    }

    #[test]
    fn sem_canal_de_gpu_ou_sem_intervalo_nao_ha_watts() {
        assert_eq!(watts_gpu(&[canal("CPU Energy", "nJ", 5)], 1.0), None);
        assert_eq!(watts_gpu(&[canal("GPU Energy", "W", 5)], 1.0), None);
        assert_eq!(watts_gpu(&[], 1.0), None);
        let c = [canal("GPU Energy", "J", 3)];
        assert_eq!(watts_gpu(&c, 0.0), None);
        assert_eq!(watts_gpu(&c, -1.0), None);
        assert_eq!(watts_gpu(&c, f64::NAN), None);
        assert_eq!(watts_gpu(&c, 3.0), Some(1.0));
    }
}
