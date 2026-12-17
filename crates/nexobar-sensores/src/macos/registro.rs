//! Propriedades do IORegistry em valores simples: estatísticas do `IOAccelerator` (uso e memória
//! da GPU) e do `IOBlockStorageDriver` (contadores e escolha do disco).
//!
//! Porta de `HardwareSensorDecoding.gpuUsage` e `readAccelerators` (`HardwareSensors.swift`),
//! de `GPUEnergy.memory` e de `SSDMonitor.choose` e `internalDisk`. O `sys` converte os objetos
//! CF em [`Valor`]; a decisão do que vale como leitura fica aqui e roda em qualquer sistema.

use std::collections::BTreeMap;

/// Dicionário de propriedades.
pub type Dicionario = BTreeMap<String, Valor>;

/// Valor de uma propriedade do IORegistry, depois da conversão de CFNumber, CFBoolean,
/// CFString, CFData e CFDictionary.
#[derive(Debug, Clone, PartialEq)]
pub enum Valor {
    /// Número (CFNumber).
    Num(f64),
    /// Booleano (CFBoolean). Não é número: `true` nunca vale como 1.
    Bool(bool),
    /// Texto (CFString).
    Texto(String),
    /// Bytes (CFData).
    Dados(Vec<u8>),
    /// Dicionário (CFDictionary).
    Dic(Dicionario),
    /// Qualquer outro tipo.
    Outro,
}

impl Valor {
    fn num(&self) -> Option<f64> {
        match self {
            Self::Num(v) => Some(*v),
            _ => None,
        }
    }

    fn texto(&self) -> Option<&str> {
        match self {
            Self::Texto(t) => Some(t),
            _ => None,
        }
    }
}

/// Contadores do `IOBlockStorageDriver`, acumulados desde o boot.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ContadoresDisco {
    /// Bytes lidos.
    pub bytes_lidos: f64,
    /// Bytes escritos.
    pub bytes_escritos: f64,
    /// Tempo ocupado (leitura e escrita), em ns.
    pub ocupado_ns: f64,
}

/// Atividade entre duas amostras.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AtividadeDisco {
    /// Tempo com E/S, em pontos percentuais (como o "Tempo ativo" do Monitor de Recursos).
    pub ativo: f64,
    /// Bytes lidos por segundo.
    pub leitura_bs: f64,
    /// Bytes escritos por segundo.
    pub escrita_bs: f64,
}

/// Intervalo máximo entre duas amostras que ainda vale como medida. O Swift recusa mais de 15
/// s; `maquina_s` vai até 15, então o intervalo real passa disso e o teto sobe para 30 s.
pub const INTERVALO_MAXIMO_S: f64 = 30.0;

impl ContadoresDisco {
    /// Atividade desde `antes`. `None` se o intervalo não vale (zero, negativo ou maior que
    /// [`INTERVALO_MAXIMO_S`]) ou se algum contador recuou (o driver reiniciou).
    pub fn atividade_desde(&self, antes: &Self, segundos: f64) -> Option<AtividadeDisco> {
        let valido = segundos.is_finite() && segundos > 0.0 && segundos <= INTERVALO_MAXIMO_S;
        if !valido
            || self.bytes_lidos < antes.bytes_lidos
            || self.bytes_escritos < antes.bytes_escritos
            || self.ocupado_ns < antes.ocupado_ns
        {
            return None;
        }
        Some(AtividadeDisco {
            ativo: ((self.ocupado_ns - antes.ocupado_ns) / (segundos * 1e9) * 100.0).min(100.0),
            leitura_bs: (self.bytes_lidos - antes.bytes_lidos) / segundos,
            escrita_bs: (self.bytes_escritos - antes.bytes_escritos) / segundos,
        })
    }
}

/// Um acelerador (`IOAccelerator`): o modelo e as `PerformanceStatistics`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Acelerador {
    /// Propriedade `model`, sem terminador nem caractere de controle.
    pub modelo: Option<String>,
    /// `PerformanceStatistics`.
    pub estatisticas: Dicionario,
}

/// Texto de uma propriedade que o driver grava como CFString ou como CFData terminado em NUL.
pub fn texto_da_propriedade(v: &Valor) -> Option<String> {
    let t = match v {
        Valor::Texto(t) => t.clone(),
        Valor::Dados(b) => String::from_utf8(b.clone()).ok()?,
        _ => return None,
    };
    let t = t.trim_matches(char::is_control).trim().to_string();
    (!t.is_empty()).then_some(t)
}

/// Uso da GPU em pontos percentuais: o primeiro contador percentual válido
/// (`Device Utilization %`, depois `GPU Activity(%)`). Booleano, texto, valor fora de 0 a 100
/// e outros contadores (`Renderer Utilization %`) não valem.
pub fn uso_gpu(estatisticas: &Dicionario) -> Option<f64> {
    ["Device Utilization %", "GPU Activity(%)"]
        .iter()
        .filter_map(|k| estatisticas.get(*k)?.num())
        .find(|v| v.is_finite() && (0.0..=100.0).contains(v))
}

/// Memória do sistema que o acelerador usa (`In use system memory`), em MiB.
pub fn memoria_gpu_em_uso_mib(estatisticas: &Dicionario) -> Option<f64> {
    let bytes = estatisticas.get("In use system memory")?.num()?;
    (bytes.is_finite() && bytes >= 0.0).then(|| bytes / 1_048_576.0)
}

/// Um `IOBlockStorageDriver` com o que o pai no registro diz do dispositivo.
#[derive(Debug, Clone, PartialEq)]
pub struct Bloco {
    /// Contadores acumulados.
    pub contadores: ContadoresDisco,
    /// Nome do produto (`Device Characteristics`), sem espaço nas pontas.
    pub nome: Option<String>,
    /// `Physical Interconnect Location` é `Internal`.
    pub interno: bool,
    /// `Medium Type` é `Solid State`.
    pub estado_solido: bool,
    /// `Medium Type` é `Rotational`.
    pub rotacional: bool,
}

/// Monta o [`Bloco`] das `Statistics` do driver e das propriedades do pai. Sem `Statistics`
/// não há bloco. Contador ausente conta como zero, como no Swift.
pub fn bloco_de(
    estatisticas: &Dicionario,
    protocolo: Option<&Dicionario>,
    dispositivo: Option<&Dicionario>,
) -> Bloco {
    let n = |k: &str| estatisticas.get(k).and_then(Valor::num).unwrap_or(0.0);
    let nome = dispositivo
        .and_then(|d| d.get("Product Name"))
        .and_then(Valor::texto)
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    let medio = dispositivo
        .and_then(|d| d.get("Medium Type"))
        .and_then(Valor::texto);
    Bloco {
        contadores: ContadoresDisco {
            bytes_lidos: n("Bytes (Read)"),
            bytes_escritos: n("Bytes (Write)"),
            ocupado_ns: n("Total Time (Read)") + n("Total Time (Write)"),
        },
        nome,
        interno: protocolo
            .and_then(|p| p.get("Physical Interconnect Location"))
            .and_then(Valor::texto)
            == Some("Internal"),
        estado_solido: medio == Some("Solid State"),
        rotacional: medio == Some("Rotational"),
    }
}

/// O disco que o indicador mostra: o interno de estado sólido primeiro (o leitor de cartão SD
/// também é "Internal", então o tipo do meio decide); senão, o interno com mais tráfego. Sem
/// disco interno, `None`: um disco externo não é o SSD da máquina.
pub fn escolher(blocos: Vec<Bloco>) -> Option<Bloco> {
    if let Some(i) = blocos.iter().position(|b| b.interno && b.estado_solido) {
        return blocos.into_iter().nth(i);
    }
    let trafego = |b: &Bloco| b.contadores.bytes_lidos + b.contadores.bytes_escritos;
    blocos
        .into_iter()
        .filter(|b| b.interno)
        .max_by(|a, b| trafego(a).total_cmp(&trafego(b)))
}

#[cfg(test)]
mod testes {
    use super::*;

    fn dic(itens: &[(&str, Valor)]) -> Dicionario {
        itens
            .iter()
            .map(|(k, v)| ((*k).to_string(), v.clone()))
            .collect()
    }

    #[test]
    fn gpu_so_usa_contador_percentual_de_verdade() {
        // `testGPUOnlyUsesActualPercentageCounters`.
        let u = |k: &str, v: Valor| uso_gpu(&dic(&[(k, v)]));
        assert_eq!(u("Device Utilization %", Valor::Num(0.0)), Some(0.0));
        assert_eq!(
            uso_gpu(&dic(&[
                ("Device Utilization %", Valor::Num(51.5)),
                ("GPU Activity(%)", Valor::Num(22.0)),
            ])),
            Some(51.5)
        );
        assert_eq!(u("GPU Activity(%)", Valor::Num(100.0)), Some(100.0));
        assert_eq!(u("Renderer Utilization %", Valor::Num(60.0)), None);
        assert_eq!(u("Device Utilization %", Valor::Bool(true)), None);
        assert_eq!(u("Device Utilization %", Valor::Texto("20".into())), None);
        for v in [-1.0, 100.1, f64::NAN, f64::INFINITY] {
            assert_eq!(u("Device Utilization %", Valor::Num(v)), None, "{v}");
        }
    }

    #[test]
    fn contador_invalido_cai_para_o_seguinte() {
        let d = dic(&[
            ("Device Utilization %", Valor::Num(250.0)),
            ("GPU Activity(%)", Valor::Num(33.0)),
        ]);
        assert_eq!(uso_gpu(&d), Some(33.0));
    }

    #[test]
    fn memoria_da_gpu_em_mib() {
        let d = dic(&[("In use system memory", Valor::Num(3_221_225_472.0))]);
        assert_eq!(memoria_gpu_em_uso_mib(&d), Some(3072.0));
        assert_eq!(memoria_gpu_em_uso_mib(&Dicionario::new()), None);
        let negativa = dic(&[("In use system memory", Valor::Num(-1.0))]);
        assert_eq!(memoria_gpu_em_uso_mib(&negativa), None);
    }

    #[test]
    fn modelo_vem_como_texto_ou_como_dados_com_nul() {
        assert_eq!(
            texto_da_propriedade(&Valor::Texto("Apple M5 Pro".into())).as_deref(),
            Some("Apple M5 Pro")
        );
        let mut b = b"Apple M5 Pro".to_vec();
        b.push(0);
        assert_eq!(
            texto_da_propriedade(&Valor::Dados(b)).as_deref(),
            Some("Apple M5 Pro")
        );
        assert_eq!(texto_da_propriedade(&Valor::Dados(vec![0])), None);
        assert_eq!(texto_da_propriedade(&Valor::Num(1.0)), None);
    }

    fn bloco(lido: f64, escrito: f64, interno: bool, ssd: bool) -> Bloco {
        Bloco {
            contadores: ContadoresDisco {
                bytes_lidos: lido,
                bytes_escritos: escrito,
                ocupado_ns: 0.0,
            },
            nome: None,
            interno,
            estado_solido: ssd,
            rotacional: false,
        }
    }

    #[test]
    fn escolhe_o_interno_de_estado_solido_e_depois_o_de_mais_trafego() {
        // O leitor de cartão SD também é interno: o tipo do meio decide.
        let sd = bloco(900.0, 900.0, true, false);
        let ssd = bloco(1.0, 1.0, true, true);
        let externo = bloco(9e9, 9e9, false, true);
        let r = escolher(vec![externo.clone(), sd.clone(), ssd.clone()]).unwrap();
        assert_eq!(r, ssd);
        let outro = bloco(5.0, 5.0, true, false);
        let r = escolher(vec![outro.clone(), sd.clone()]).unwrap();
        assert_eq!(r, sd);
        assert_eq!(escolher(vec![externo]), None);
        assert_eq!(escolher(vec![]), None);
    }

    #[test]
    fn bloco_le_contadores_e_propriedades_do_pai() {
        let stats = dic(&[
            ("Bytes (Read)", Valor::Num(10.0)),
            ("Bytes (Write)", Valor::Num(20.0)),
            ("Total Time (Read)", Valor::Num(300.0)),
            ("Total Time (Write)", Valor::Num(400.0)),
        ]);
        let proto = dic(&[(
            "Physical Interconnect Location",
            Valor::Texto("Internal".into()),
        )]);
        let disp = dic(&[
            (
                "Product Name",
                Valor::Texto("  APPLE SSD AP2048Z \n".into()),
            ),
            ("Medium Type", Valor::Texto("Solid State".into())),
        ]);
        let b = bloco_de(&stats, Some(&proto), Some(&disp));
        assert_eq!(b.contadores.bytes_lidos, 10.0);
        assert_eq!(b.contadores.bytes_escritos, 20.0);
        assert_eq!(b.contadores.ocupado_ns, 700.0);
        assert_eq!(b.nome.as_deref(), Some("APPLE SSD AP2048Z"));
        assert!(b.interno && b.estado_solido && !b.rotacional);
        let vazio = bloco_de(&Dicionario::new(), None, None);
        assert!(!vazio.interno && vazio.nome.is_none());
        assert_eq!(vazio.contadores, ContadoresDisco::default());
    }

    #[test]
    fn atividade_do_disco_como_no_swift() {
        // `testDiskActivityIsBusyTimeOverTheIntervalAndRejectsResets`.
        let a = ContadoresDisco::default();
        let b = ContadoresDisco {
            bytes_lidos: 10_485_760.0,
            bytes_escritos: 5_242_880.0,
            ocupado_ns: 1.4e9,
        };
        let r = b.atividade_desde(&a, 5.0).unwrap();
        assert_eq!(r.ativo.round(), 28.0);
        assert_eq!(r.leitura_bs, 2_097_152.0);
        assert_eq!(r.escrita_bs, 1_048_576.0);
        let saturado = ContadoresDisco {
            ocupado_ns: 9e9,
            ..a
        };
        assert_eq!(saturado.atividade_desde(&a, 5.0).unwrap().ativo, 100.0);
        assert_eq!(a.atividade_desde(&b, 5.0), None, "contador recuou");
        assert_eq!(b.atividade_desde(&a, 0.0), None);
        assert_eq!(b.atividade_desde(&a, 30.5), None);
        assert!(b.atividade_desde(&a, 15.2).is_some(), "maquina_s de 15 s");
    }
}
