//! Cálculo puro de CPU, RAM e uptime. Os números vêm de `GetSystemTimes` e `GlobalMemoryStatusEx` (Windows) ou do `/proc` (Linux).

use nexobar_contrato::medida::Medida;
use nexobar_contrato::nulavel::Nulavel;

const GIB: f64 = 1_073_741_824.0;
/// Texto do `motivo` do `cpu` quando a temperatura não chegou (ela vem do helper elevado).
pub const MOTIVO_SEM_TEMPERATURA_CPU: &str = "temperatura exige o servico NexoBar Sensores";

/// Texto do `motivo` do `cpu` no Linux quando nenhum hwmon de CPU (`k10temp`, `coretemp`,
/// `zenpower`) tem leitura.
pub const MOTIVO_SEM_TEMPERATURA_CPU_LINUX: &str = "sensor de temperatura indisponivel";

/// Amostra de `GetSystemTimes`, em unidades de 100 ns. `nucleo` inclui o tempo ocioso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemposCpu {
    /// Tempo ocioso.
    pub ocioso: u64,
    /// Tempo de kernel (inclui o ocioso).
    pub nucleo: u64,
    /// Tempo de usuário.
    pub usuario: u64,
}

/// Uso da CPU entre duas amostras, em pontos percentuais. `None` se o relógio não andou ou
/// algum contador recuou.
pub fn uso_cpu(antes: &TemposCpu, depois: &TemposCpu) -> Option<f64> {
    if depois.nucleo < antes.nucleo || depois.usuario < antes.usuario {
        return None;
    }
    let total = (depois.nucleo - antes.nucleo) + (depois.usuario - antes.usuario);
    // O iowait do `/proc/stat` pode recuar: o ocioso que recua conta como delta 0.
    let ocioso = depois.ocioso.saturating_sub(antes.ocioso);
    if total == 0 || ocioso > total {
        return None;
    }
    Some((total - ocioso) as f64 * 100.0 / total as f64)
}

/// GB (2^30) com uma casa decimal.
pub fn gb(bytes: u64) -> Nulavel<Medida> {
    Nulavel::Valor(Medida((bytes as f64 / GIB * 10.0).round() / 10.0))
}

/// Uma casa decimal.
pub fn uma_casa(v: f64) -> Nulavel<Medida> {
    Nulavel::Valor(Medida((v * 10.0).round() / 10.0))
}

#[cfg(test)]
mod testes {
    use super::*;

    fn t(ocioso: u64, nucleo: u64, usuario: u64) -> TemposCpu {
        TemposCpu {
            ocioso,
            nucleo,
            usuario,
        }
    }

    #[test]
    fn uso_como_o_app_csharp() {
        // total = 600 + 400; ocioso 750: (1000-750)/1000 = 25%.
        assert_eq!(uso_cpu(&t(0, 0, 0), &t(750, 600, 400)), Some(25.0));
    }

    #[test]
    fn sem_delta_ou_com_recuo_nao_ha_uso() {
        assert_eq!(uso_cpu(&t(1, 1, 1), &t(1, 1, 1)), None);
        assert_eq!(uso_cpu(&t(5, 5, 5), &t(5, 4, 9)), None);
        assert_eq!(uso_cpu(&t(5, 5, 5), &t(5, 9, 4)), None);
        assert_eq!(uso_cpu(&t(0, 0, 0), &t(500, 100, 100)), None);
    }

    #[test]
    fn iowait_que_recua_conta_como_delta_zero() {
        assert_eq!(uso_cpu(&t(5, 5, 5), &t(4, 9, 9)), Some(100.0));
    }

    #[test]
    fn gb_arredonda_em_uma_casa() {
        assert_eq!(gb(64 << 30).valor().unwrap().0, 64.0);
        assert_eq!(gb((21.43 * GIB) as u64).valor().unwrap().0, 21.4);
    }
}
