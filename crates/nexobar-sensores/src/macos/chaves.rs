//! Mapa das chaves do AppleSMC por geração de chip, validade das leituras e resumo das
//! temperaturas.
//!
//! Porta de `HardwareSensorDecoding` e de `HardwareNames` (`HardwareSensors.swift`). Os nomes
//! das chaves seguem o Stats (MIT, revisão `5de11712ca182d134e28c2db0b543dca0c17a407`; ver
//! `docs/HARDWARE-NOTICES.md`). As chaves do SSD (`TH0x`, `TH0a`, `TH0b`) foram medidas num M5 Pro
//! em 08/11/2026. Nenhuma chave é adivinhada por prefixo: uma chave pode nomear outro hardware
//! em outra geração.

/// Chaves das ventoinhas (`F<n>Ac`, rotação atual). Mac sem ventoinha não tem nenhuma.
pub const CHAVES_VENTOINHA: [&str; 4] = ["F0Ac", "F1Ac", "F2Ac", "F3Ac"];

/// Rotação acima disto não é leitura de ventoinha.
const RPM_MAXIMO: f64 = 20_000.0;

/// Chaves de temperatura da CPU e da GPU de um modelo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chaves {
    /// Sensores da CPU.
    pub cpu: Vec<String>,
    /// Sensores da GPU.
    pub gpu: Vec<String>,
}

fn lista(chaves: &[&str]) -> Vec<String> {
    chaves.iter().map(|c| (*c).to_string()).collect()
}

/// 0 e 128 são leituras "indisponível" comuns do SMC: nunca valem como temperatura.
pub fn temperatura_valida(v: f64) -> bool {
    v.is_finite() && v > 0.0 && v < 128.0
}

/// Rotação de ventoinha válida, arredondada para rpm inteiro.
pub fn rpm_valido(v: f64) -> Option<f64> {
    (v.is_finite() && (0.0..RPM_MAXIMO).contains(&v)).then(|| v.round())
}

/// Chaves do NAND do SSD interno do Apple Silicon. Intel e modelo desconhecido: nenhuma.
pub fn chaves_ssd(modelo: &str) -> &'static [&'static str] {
    if modelo.starts_with("Apple M") {
        &["TH0x", "TH0a", "TH0b"]
    } else {
        &[]
    }
}

/// Chaves de CPU e GPU do modelo (`machdep.cpu.brand_string`, como `Apple M5 Pro`), ou `None`
/// para modelo sem mapa validado. A geração é a segunda palavra depois de `Apple`: `Apple M10
/// Pro` não casa com `M1`.
pub fn chaves_de_temperatura(modelo: &str) -> Option<Chaves> {
    let mut palavras = modelo.split(' ').filter(|p| !p.is_empty());
    let familia = match palavras.next() {
        Some("Apple") => palavras.next(),
        _ => None,
    };
    match familia {
        Some("M5") => Some(Chaves {
            cpu: lista(&[
                "Tp00", "Tp04", "Tp08", "Tp0C", "Tp0G", "Tp0K", "Tp0O", "Tp0R", "Tp0U", "Tp0X",
                "Tp0a", "Tp0d", "Tp0g", "Tp0j", "Tp0m", "Tp0p", "Tp0u", "Tp0y",
            ]),
            gpu: lista(&[
                "Tg0U", "Tg0X", "Tg0d", "Tg0g", "Tg0j", "Tg1Y", "Tg1c", "Tg1g",
            ]),
        }),
        Some("M4") => {
            let mut gpu = if modelo.contains("Pro") || modelo.contains("Max") {
                lista(&["Tg1U", "Tg1k"])
            } else {
                lista(&["Tg0G", "Tg0H"])
            };
            gpu.extend(lista(&["Tg0K", "Tg0L", "Tg0d", "Tg0e", "Tg0j", "Tg0k"]));
            Some(Chaves {
                cpu: lista(&[
                    "Te05", "Te0S", "Te09", "Te0H", "Tp01", "Tp05", "Tp09", "Tp0D", "Tp0V", "Tp0Y",
                    "Tp0b", "Tp0e",
                ]),
                gpu,
            })
        }
        Some("M3") => Some(Chaves {
            cpu: lista(&[
                "Te05", "Te0L", "Te0P", "Te0S", "Tf04", "Tf09", "Tf0A", "Tf0B", "Tf0D", "Tf0E",
                "Tf44", "Tf49", "Tf4A", "Tf4B", "Tf4D", "Tf4E",
            ]),
            gpu: lista(&[
                "Tf14", "Tf18", "Tf19", "Tf1A", "Tf24", "Tf28", "Tf29", "Tf2A",
            ]),
        }),
        Some("M2") => Some(Chaves {
            cpu: lista(&[
                "Tp1h", "Tp1t", "Tp1p", "Tp1l", "Tp01", "Tp05", "Tp09", "Tp0D", "Tp0X", "Tp0b",
                "Tp0f", "Tp0j",
            ]),
            gpu: lista(&["Tg0f", "Tg0j"]),
        }),
        Some("M1") => Some(Chaves {
            cpu: lista(&[
                "Tp09", "Tp0T", "Tp01", "Tp05", "Tp0D", "Tp0H", "Tp0L", "Tp0P", "Tp0X", "Tp0b",
            ]),
            gpu: lista(&["Tg05", "Tg0D", "Tg0L", "Tg0T"]),
        }),
        _ if modelo.contains("Intel") => {
            let mut cpu = lista(&["TC0D", "TCAD", "TCAC", "TCBC"]);
            for c in "0123456789ABCDEF".chars() {
                cpu.push(format!("TC{c}c"));
                cpu.push(format!("TC{c}C"));
            }
            Some(Chaves {
                cpu,
                gpu: lista(&["TCGC", "TG0D", "TGDD"]),
            })
        }
        _ => None,
    }
}

/// O nome do hardware que escolhe o mapa: o modelo da CPU; sem ele, o primeiro acelerador que
/// diz `Apple M`; sem nenhum, `hardware desconhecido`.
pub fn modelo_do_hardware(nome_cpu: Option<&str>, modelos_gpu: &[String]) -> String {
    nome_cpu
        .map(str::to_string)
        .or_else(|| modelos_gpu.iter().find(|m| m.contains("Apple M")).cloned())
        .unwrap_or_else(|| "hardware desconhecido".to_string())
}

/// Máximo, média e quantidade das leituras válidas de um grupo de sensores.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Resumo {
    /// Maior temperatura, em °C.
    pub maxima: f64,
    /// Média aritmética, em °C. Nunca passa de `maxima`.
    pub media: f64,
    /// Quantos sensores entraram.
    pub sensores: usize,
}

/// Resume as leituras: descarta as inválidas e devolve o máximo (o valor da barra) e a média.
/// Sem nenhuma válida, `None`; ausência nunca vira zero.
pub fn resumir(leituras: &[(String, f64)]) -> Option<Resumo> {
    let validas: Vec<f64> = leituras
        .iter()
        .map(|(_, v)| *v)
        .filter(|v| temperatura_valida(*v))
        .collect();
    let maxima = validas.iter().copied().reduce(f64::max)?;
    let media = validas.iter().sum::<f64>() / validas.len() as f64;
    Some(Resumo {
        maxima,
        media: media.min(maxima),
        sensores: validas.len(),
    })
}

#[cfg(test)]
mod testes {
    use super::*;

    fn tem(c: &[String], chave: &str) -> bool {
        c.iter().any(|x| x == chave)
    }

    #[test]
    fn mapas_conhecidos_sem_adivinhar_o_desconhecido() {
        // `testMapsKnownGenerationsWithoutGuessingUnknown`.
        let m5 = chaves_de_temperatura("Apple M5 Pro").unwrap();
        assert!(tem(&m5.cpu, "Tp00"));
        assert!(tem(&m5.gpu, "Tg0U"));
        assert!(!tem(&m5.cpu, "Tp01"));
        assert_eq!(chaves_de_temperatura("Unknown Apple chip"), None);
        assert_eq!(chaves_de_temperatura("Apple M10 Pro"), None);
        let m3 = chaves_de_temperatura("Apple M3 Max").unwrap();
        assert!(tem(&m3.cpu, "Tf04"));
        assert!(tem(&m3.gpu, "Tf14"));
        assert!(!tem(&m3.cpu, "Tf14"));
        let m4 = chaves_de_temperatura("Apple M4").unwrap();
        let m4_pro = chaves_de_temperatura("Apple M4 Pro").unwrap();
        assert!(tem(&m4.gpu, "Tg0G"));
        assert!(!tem(&m4_pro.gpu, "Tg0G"));
        assert!(tem(&m4_pro.gpu, "Tg1U"));
    }

    #[test]
    fn contagem_das_chaves_de_cada_geracao() {
        let n = |m: &str| {
            let c = chaves_de_temperatura(m).unwrap();
            (c.cpu.len(), c.gpu.len())
        };
        assert_eq!(n("Apple M5 Pro"), (18, 8));
        assert_eq!(n("Apple M4"), (12, 8));
        assert_eq!(n("Apple M4 Max"), (12, 8));
        assert_eq!(n("Apple M3"), (16, 8));
        assert_eq!(n("Apple M2 Ultra"), (12, 2));
        assert_eq!(n("Apple M1"), (10, 4));
        assert_eq!(n("Intel(R) Core(TM) i9-9980HK CPU @ 2.40GHz"), (36, 3));
    }

    #[test]
    fn intel_vem_depois_das_familias_m() {
        let c = chaves_de_temperatura("Intel(R) Core(TM) i7").unwrap();
        assert_eq!(&c.cpu[..4], &["TC0D", "TCAD", "TCAC", "TCBC"]);
        assert!(tem(&c.cpu, "TC0c") && tem(&c.cpu, "TCFC"));
        assert_eq!(c.gpu, ["TCGC", "TG0D", "TGDD"]);
    }

    #[test]
    fn ssd_so_no_apple_silicon() {
        assert_eq!(chaves_ssd("Apple M5 Pro"), ["TH0x", "TH0a", "TH0b"]);
        assert!(chaves_ssd("Intel(R) Core(TM) i7").is_empty());
        assert!(chaves_ssd("hardware desconhecido").is_empty());
    }

    #[test]
    fn faixas_de_validade() {
        for v in [1.0, 39.4, 127.9] {
            assert!(temperatura_valida(v), "{v}");
        }
        for v in [0.0, -1.0, 128.0, f64::NAN, f64::INFINITY] {
            assert!(!temperatura_valida(v), "{v}");
        }
        assert_eq!(rpm_valido(1353.6), Some(1354.0));
        assert_eq!(rpm_valido(0.0), Some(0.0));
        assert_eq!(rpm_valido(20_000.0), None);
        assert_eq!(rpm_valido(-1.0), None);
        assert_eq!(rpm_valido(f64::NAN), None);
    }

    #[test]
    fn modelo_cai_para_o_acelerador_e_depois_para_desconhecido() {
        let gpus = vec!["AMD Radeon".to_string(), "Apple M2 GPU".to_string()];
        assert_eq!(
            modelo_do_hardware(Some("Apple M5 Pro"), &gpus),
            "Apple M5 Pro"
        );
        assert_eq!(modelo_do_hardware(None, &gpus), "Apple M2 GPU");
        assert_eq!(modelo_do_hardware(None, &[]), "hardware desconhecido");
    }

    fn l(c: &str, v: f64) -> (String, f64) {
        (c.to_string(), v)
    }

    #[test]
    fn maximo_e_media_sao_explicitos_e_sentinela_fica_de_fora() {
        // `testMaximumAndAverageAreExplicitAndFailuresNeverBecomeZero`.
        let r = resumir(&[l("A", 40.0), l("B", 60.0), l("sentinela", 128.0)]).unwrap();
        assert_eq!(r.maxima, 60.0);
        assert_eq!(r.media, 50.0);
        assert_eq!(r.sensores, 2);
        assert_eq!(resumir(&[]), None);
        assert_eq!(resumir(&[l("A", 0.0), l("B", f64::NAN)]), None);
    }
}
