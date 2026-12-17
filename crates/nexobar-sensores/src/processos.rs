//! Escolha dos processos que mais usam CPU. Código puro: a leitura dos processos fica em
//! `windows::processos`.
//!
//! `cpu` segue o `top` e o `ps` do Linux e do Mac: 100 é um núcleo inteiro (um processo em
//! quatro núcleos ocupados passa de 100). `nome` é só o nome base do executável.

use nexobar_contrato::atual::TopCpu;
use nexobar_contrato::medida::Medida;
use nexobar_contrato::nulavel::Nulavel;

/// Quantos processos entram em `top_cpu` (o mesmo número do `telemetria.sh` e do Mac).
pub const TOP: usize = 3;

/// Um processo com o uso medido entre dois tiques.
#[derive(Debug, Clone, PartialEq)]
pub struct Medido {
    /// Identificador do processo.
    pub pid: u32,
    /// Nome base do executável.
    pub nome: String,
    /// Uso em pontos percentuais de um núcleo.
    pub cpu: f64,
}

/// Uso de CPU de um processo entre duas amostras: tempo de CPU gasto (unidades de 100 ns)
/// sobre o tempo de relógio do mesmo intervalo (também em 100 ns). `None` se o tempo de CPU
/// recuou ou o relógio não andou.
pub fn uso_processo(cpu_antes: u64, cpu_depois: u64, relogio_100ns: f64) -> Option<f64> {
    if cpu_depois < cpu_antes || relogio_100ns <= 0.0 {
        return None;
    }
    Some((cpu_depois - cpu_antes) as f64 * 100.0 / relogio_100ns)
}

/// Os `n` mais ocupados, do maior para o menor (empate: o menor `pid`).
pub fn mais_ocupados(mut v: Vec<Medido>, n: usize) -> Vec<Medido> {
    v.retain(|m| m.cpu.is_finite() && m.cpu >= 0.0);
    v.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(a.pid.cmp(&b.pid)));
    v.truncate(n);
    v
}

/// Item de `top_cpu[]` (sem `cmd`: o Windows não o informa sem ler a memória do processo).
pub fn item(m: &Medido, ram_mb: Option<f64>) -> TopCpu {
    TopCpu {
        pid: Nulavel::Valor(i64::from(m.pid)),
        cpu: Some(Medida((m.cpu * 10.0).round() / 10.0)),
        ram_mb: ram_mb.map(|r| Medida(r.round())),
        nome: Some(m.nome.chars().take(80).collect()),
        ..TopCpu::default()
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn m(pid: u32, cpu: f64) -> Medido {
        Medido {
            pid,
            nome: format!("p{pid}"),
            cpu,
        }
    }

    #[test]
    fn uso_em_pontos_de_um_nucleo() {
        // 3 s de CPU em 2 s de relógio: 150 (um núcleo e meio).
        assert_eq!(uso_processo(0, 30_000_000, 20_000_000.0), Some(150.0));
        assert_eq!(uso_processo(5, 4, 1.0), None);
        assert_eq!(uso_processo(1, 2, 0.0), None);
    }

    #[test]
    fn escolhe_os_tres_maiores() {
        let r = mais_ocupados(
            vec![
                m(1, 5.0),
                m(2, 50.0),
                m(3, 20.0),
                m(4, 50.0),
                m(5, f64::NAN),
            ],
            TOP,
        );
        let pids: Vec<_> = r.iter().map(|x| x.pid).collect();
        assert_eq!(pids, vec![2, 4, 3]);
    }

    #[test]
    fn item_sem_cmd_e_com_uma_casa() {
        let i = item(&m(7, 12.34), Some(511.6));
        assert_eq!(i.cpu.unwrap().0, 12.3);
        assert_eq!(i.ram_mb.unwrap().0, 512.0);
        assert!(i.cmd.is_none());
    }
}
