//! Registradores brutos da CPU e a temperatura que o serviço publica. Código puro.
//!
//! As regras seguem o LibreHardwareMonitorLib 0.9.6 (`IntelCpu`, `Amd17Cpu`) com a escolha do
//! serviço .NET de hoje (`windows/sensors/Program.cs`): o sensor "CPU Package" quando existe;
//! senão o maior dos núcleos. No AMD o LHM não tem "CPU Package", e o maior sensor com "Core"
//! no nome é o Tctl (o Tdie é o Tctl menos um deslocamento positivo): por isso o AMD publica o Tctl.

use serde::{Deserialize, Serialize};

/// `IA32_THERM_STATUS`: leitura digital de um núcleo (bits 22:16) e "leitura válida" (bit 31).
pub const IA32_THERM_STATUS: u32 = 0x19C;
/// `MSR_TEMPERATURE_TARGET`: TjMax nos bits 23:16.
pub const IA32_TEMPERATURE_TARGET: u32 = 0x1A2;
/// `IA32_PACKAGE_THERM_STATUS`: leitura digital do pacote (bits 22:16).
pub const IA32_PACKAGE_THERM_STATUS: u32 = 0x1B1;
/// Registrador SMN `THM_TCON_CUR_TMP` das famílias 17h a 1Ah.
pub const SMN_THM_TCON_CUR_TMP: u32 = 0x0005_9800;
/// TjMax quando o MSR não responde ou devolve zero (o LHM usa 100 quando a leitura falha).
pub const TJMAX_PADRAO: f64 = 100.0;

const BIT_LEITURA_VALIDA: u64 = 1 << 31;
const BIT_FAIXA_AMD: u32 = 0x8_0000;

/// Fabricante pelo `CPUID` folha 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fabricante {
    /// `GenuineIntel`.
    Intel,
    /// `AuthenticAMD`.
    Amd,
    /// Qualquer outro, ou CPUID indisponível.
    Outro,
}

/// Módulo PawnIO que lê a temperatura desta CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modulo {
    /// `IntelMSR.bin`: `ioctl_read_msr`.
    IntelMsr,
    /// `AMDFamily17.bin`: `ioctl_read_smn`, famílias 17h a 1Ah.
    AmdFamilia17,
}

/// Identificação da CPU a partir do `CPUID`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identificacao {
    /// Fabricante.
    pub fabricante: Fabricante,
    /// Família efetiva (base + estendida quando a base é 0xF).
    pub familia: u32,
    /// Modelo efetivo (base + estendido nas famílias 6 e 0xF).
    pub modelo: u32,
    /// `CPUID.06H:EAX[6]` (PTM): o MSR de temperatura do pacote existe.
    pub sensor_pacote: bool,
}

impl Identificacao {
    /// Monta a identificação. `fabricante` são os 12 bytes de EBX, EDX e ECX da folha 0;
    /// `assinatura` é o EAX da folha 1; `termica` é o EAX da folha 6, se a folha existir.
    pub fn de_cpuid(fabricante: &[u8; 12], assinatura: u32, termica: Option<u32>) -> Self {
        let fabricante = match fabricante {
            b"GenuineIntel" => Fabricante::Intel,
            b"AuthenticAMD" => Fabricante::Amd,
            _ => Fabricante::Outro,
        };
        let base = (assinatura >> 8) & 0xF;
        let familia = if base == 0xF {
            base + ((assinatura >> 20) & 0xFF)
        } else {
            base
        };
        let modelo_base = (assinatura >> 4) & 0xF;
        let modelo = if base == 0x6 || base == 0xF {
            modelo_base | (((assinatura >> 16) & 0xF) << 4)
        } else {
            modelo_base
        };
        Self {
            fabricante,
            familia,
            modelo,
            sensor_pacote: termica.is_some_and(|eax| eax & (1 << 6) != 0),
        }
    }

    /// Módulo que serve a esta CPU. `None`: sem suporte (o serviço não abre o driver).
    pub fn modulo(&self) -> Option<Modulo> {
        match self.fabricante {
            Fabricante::Intel => Some(Modulo::IntelMsr),
            Fabricante::Amd if (0x17..=0x1A).contains(&self.familia) => Some(Modulo::AmdFamilia17),
            _ => None,
        }
    }
}

/// O que foi lido do hardware num ciclo. Também é a saída de `--bruto`, que grava fixtures.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bruto {
    /// CPU lida.
    pub cpu: Identificacao,
    /// `MSR_TEMPERATURE_TARGET` (Intel).
    #[serde(default)]
    pub msr_temperature_target: Option<u64>,
    /// `IA32_PACKAGE_THERM_STATUS` (Intel, com PTM).
    #[serde(default)]
    pub msr_package_therm_status: Option<u64>,
    /// `IA32_THERM_STATUS` de cada processador lógico (Intel, só sem PTM ou sem pacote).
    #[serde(default)]
    pub msr_therm_status: Vec<Option<u64>>,
    /// `THM_TCON_CUR_TMP` (AMD).
    #[serde(default)]
    pub smn_thm_tcon_cur_tmp: Option<u32>,
}

/// TjMax pelos bits 23:16 do `MSR_TEMPERATURE_TARGET`; zero ou ausente vira [`TJMAX_PADRAO`].
pub fn tjmax(temperature_target: Option<u64>) -> f64 {
    match temperature_target.map(|v| (v >> 16) & 0xFF) {
        Some(t) if t > 0 => t as f64,
        _ => TJMAX_PADRAO,
    }
}

/// Pacote Intel: TjMax menos a leitura digital (bits 22:16). O MSR do pacote não tem bit de validade.
pub fn intel_pacote(tjmax: f64, package_therm_status: u64) -> f64 {
    tjmax - ((package_therm_status >> 16) & 0x7F) as f64
}

/// Núcleo Intel: como o pacote, mas só com o bit 31 ("leitura válida") ligado.
pub fn intel_nucleo(tjmax: f64, therm_status: u64) -> Option<f64> {
    (therm_status & BIT_LEITURA_VALIDA != 0).then_some(intel_pacote(tjmax, therm_status))
}

/// Tctl do AMD: bits 31:21 em oitavos de grau; com o bit 19 (faixa estendida) ligado, menos 49 °C.
pub fn amd_tctl(cur_tmp: u32) -> f64 {
    let t = f64::from(cur_tmp >> 21) * 0.125;
    if cur_tmp & BIT_FAIXA_AMD != 0 {
        t - 49.0
    } else {
        t
    }
}

/// Faixa aceita pelo protocolo (`SensorProtocol.Temperature`): maior que −20 e menor que 150 °C.
pub fn temperatura_valida(t: f64) -> Option<f64> {
    (t.is_finite() && t > -20.0 && t < 150.0).then_some(t)
}

/// Temperatura da CPU a partir do bruto, ou o motivo da ausência (texto do `CpuStatus`).
pub fn temperatura(b: &Bruto) -> Result<f64, &'static str> {
    let lida = match b.cpu.fabricante {
        Fabricante::Intel => {
            let tj = tjmax(b.msr_temperature_target);
            match (b.cpu.sensor_pacote, b.msr_package_therm_status) {
                (true, Some(pacote)) => Some(intel_pacote(tj, pacote)),
                _ => b
                    .msr_therm_status
                    .iter()
                    .flatten()
                    .filter_map(|&v| intel_nucleo(tj, v))
                    .reduce(f64::max),
            }
        }
        Fabricante::Amd => b.smn_thm_tcon_cur_tmp.map(amd_tctl),
        Fabricante::Outro => return Err(STATUS_SEM_SUPORTE),
    };
    let lida = lida.ok_or(STATUS_LEITURA_FALHOU)?;
    temperatura_valida(lida).ok_or(STATUS_FORA_DA_FAIXA)
}

/// `CpuStatus` antes da primeira leitura (o mesmo texto do serviço .NET).
pub const STATUS_AGUARDANDO: &str = "aguardando primeira leitura";
/// CPU sem módulo PawnIO conhecido.
pub const STATUS_SEM_SUPORTE: &str = "indisponível: CPU sem suporte";
/// O driver respondeu, mas os registradores não.
pub const STATUS_LEITURA_FALHOU: &str = "indisponível: leitura do sensor falhou";
/// Valor fora da faixa do protocolo.
pub const STATUS_FORA_DA_FAIXA: &str = "indisponível: leitura fora da faixa";

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn identifica_arrow_lake_e_zen4() {
        // Core Ultra 9 285: família 6, modelo C6h (estendido C, base 6).
        let intel = Identificacao::de_cpuid(b"GenuineIntel", 0x000C_0662, Some(0x0000_00F7));
        assert_eq!(intel.fabricante, Fabricante::Intel);
        assert_eq!((intel.familia, intel.modelo), (6, 0xC6));
        assert!(intel.sensor_pacote);
        assert_eq!(intel.modulo(), Some(Modulo::IntelMsr));
        // Ryzen 7000: família base F + estendida 0xA = 19h, modelo 61h.
        let amd = Identificacao::de_cpuid(b"AuthenticAMD", 0x00A6_0F12, None);
        assert_eq!((amd.familia, amd.modelo), (0x19, 0x61));
        assert!(!amd.sensor_pacote);
        assert_eq!(amd.modulo(), Some(Modulo::AmdFamilia17));
    }

    #[test]
    fn amd_antigo_e_outros_fabricantes_ficam_sem_modulo() {
        let k10 = Identificacao::de_cpuid(b"AuthenticAMD", 0x0010_0F42, None);
        assert_eq!(k10.familia, 0x10);
        assert_eq!(k10.modulo(), None);
        let outro = Identificacao::de_cpuid(b"CentaurHauls", 0x0000_06F2, None);
        assert_eq!(outro.modulo(), None);
    }

    #[test]
    fn tjmax_vem_dos_bits_23_16_e_zero_vira_cem() {
        assert_eq!(tjmax(Some(0x0069_0000)), 105.0);
        assert_eq!(tjmax(Some(0x0A64_0000)), 100.0); // bits de deslocamento TCC ignorados, como no LHM
        assert_eq!(tjmax(Some(0)), TJMAX_PADRAO);
        assert_eq!(tjmax(None), TJMAX_PADRAO);
    }

    #[test]
    fn nucleo_sem_bit_de_validade_e_ignorado() {
        assert_eq!(intel_nucleo(100.0, 0x8833_0000), Some(49.0));
        assert_eq!(intel_nucleo(100.0, 0x0833_0000), None);
    }

    #[test]
    fn amd_aplica_a_faixa_estendida() {
        // 300 oitavos = 37,5 °C; 442 oitavos = 55,25 °C.
        assert_eq!(amd_tctl(300 << 21), 37.5);
        assert_eq!(amd_tctl((300 << 21) | 0x8_0000), -11.5);
        assert_eq!(amd_tctl((442 << 21) | 0x8_0000), 6.25);
    }

    #[test]
    fn intel_sem_ptm_usa_o_maior_nucleo_valido() {
        let b = Bruto {
            cpu: Identificacao {
                fabricante: Fabricante::Intel,
                familia: 6,
                modelo: 0x3A,
                sensor_pacote: false,
            },
            msr_temperature_target: Some(0x0069_0000),
            msr_package_therm_status: Some(0x0000_0000),
            msr_therm_status: vec![
                Some(0x8837_0000),
                None,
                Some(0x8830_0000),
                Some(0x0801_0000),
            ],
            smn_thm_tcon_cur_tmp: None,
        };
        assert_eq!(temperatura(&b), Ok(105.0 - 0x30 as f64));
    }

    #[test]
    fn sem_leitura_ou_fora_da_faixa_vira_motivo() {
        let mut b = Bruto {
            cpu: Identificacao {
                fabricante: Fabricante::Amd,
                familia: 0x19,
                modelo: 0x61,
                sensor_pacote: false,
            },
            msr_temperature_target: None,
            msr_package_therm_status: None,
            msr_therm_status: vec![],
            smn_thm_tcon_cur_tmp: None,
        };
        assert_eq!(temperatura(&b), Err(STATUS_LEITURA_FALHOU));
        b.smn_thm_tcon_cur_tmp = Some(0xFFE0_0000);
        assert_eq!(temperatura(&b), Err(STATUS_FORA_DA_FAIXA));
        b.cpu.fabricante = Fabricante::Outro;
        assert_eq!(temperatura(&b), Err(STATUS_SEM_SUPORTE));
    }
}
