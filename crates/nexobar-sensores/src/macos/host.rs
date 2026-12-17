//! CPU, memória e processos do macOS: fórmulas e leitura do `ps`, sem tocar no sistema.
//!
//! Porta de `MachineMonitor.swift` (`CPUTicks`, `PhysicalMemorySample`) e de `MacTelemetry.swift`
//! (`parseTop`). O `sys` lê `host_statistics`, `host_statistics64` e o `ps`; aqui ficam as contas.

use crate::processos::Medido;

/// Ticks acumulados de `HOST_CPU_LOAD_INFO`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TicksCpu {
    /// Tempo de usuário.
    pub usuario: u64,
    /// Tempo de sistema.
    pub sistema: u64,
    /// Tempo ocioso.
    pub ocioso: u64,
    /// Tempo de processos com prioridade rebaixada (`nice`).
    pub nice: u64,
}

/// Uso da CPU entre duas amostras, em pontos percentuais: usuário, sistema e `nice` sobre o
/// total. `None` se algum contador recuou ou o total não andou. O ocioso conta no total.
pub fn uso_cpu(antes: &TicksCpu, depois: &TicksCpu) -> Option<f64> {
    let delta = |d: u64, a: u64| d.checked_sub(a);
    let usuario = delta(depois.usuario, antes.usuario)?;
    let sistema = delta(depois.sistema, antes.sistema)?;
    let ocioso = delta(depois.ocioso, antes.ocioso)?;
    let nice = delta(depois.nice, antes.nice)?;
    let total = usuario as f64 + sistema as f64 + ocioso as f64 + nice as f64;
    (total > 0.0).then(|| (usuario as f64 + sistema as f64 + nice as f64) / total * 100.0)
}

/// Contadores de páginas de `HOST_VM_INFO64`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AmostraMemoria {
    /// Páginas ativas.
    pub ativas: u64,
    /// Páginas reservadas pelo sistema (`wire_count`).
    pub fixas: u64,
    /// Páginas residentes do compressor.
    pub comprimidas: u64,
    /// Bytes por página.
    pub tamanho_pagina: u64,
    /// RAM física, em bytes.
    pub total_bytes: u64,
}

impl AmostraMemoria {
    /// (ativas + fixas + comprimidas) × página. Exclui o cache inativo e conta o compressor
    /// uma vez. `None` com página ou total zero, ou com soma maior que a RAM.
    pub fn usada_bytes(&self) -> Option<f64> {
        if self.tamanho_pagina == 0 || self.total_bytes == 0 {
            return None;
        }
        let paginas = self.ativas as f64 + self.fixas as f64 + self.comprimidas as f64;
        let bytes = paginas * self.tamanho_pagina as f64;
        (bytes.is_finite() && bytes <= self.total_bytes as f64).then_some(bytes)
    }
}

/// Uma linha de `ps -Aceo pid=,pcpu=,rss=,comm=`.
#[derive(Debug, Clone, PartialEq)]
pub struct LinhaPs {
    /// Identificador.
    pub pid: u32,
    /// `%CPU` do `ps`: 100 é um núcleo.
    pub cpu: f64,
    /// Memória residente, em KiB.
    pub rss_kb: f64,
    /// Nome base do executável (`comm` com `-c`); pode ter espaço.
    pub nome: String,
}

/// Interpreta a saída do `ps`. Linha que não tem os quatro campos ou tem número inválido é
/// ignorada. O `%CPU` aceita vírgula decimal (o `ps` segue a localidade).
pub fn interpretar_ps(saida: &str) -> Vec<LinhaPs> {
    saida
        .lines()
        .filter_map(|linha| {
            let (pid, resto) = proximo_campo(linha)?;
            let (cpu, resto) = proximo_campo(resto)?;
            let (rss, nome) = proximo_campo(resto)?;
            let nome = nome.trim();
            if nome.is_empty() {
                return None;
            }
            let cpu: f64 = cpu.replace(',', ".").parse().ok()?;
            let rss: f64 = rss.parse().ok()?;
            Some(LinhaPs {
                pid: pid.parse().ok()?,
                cpu,
                rss_kb: rss,
                nome: nome.to_string(),
            })
        })
        .collect()
}

fn proximo_campo(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start();
    let fim = s.find(char::is_whitespace)?;
    Some((&s[..fim], &s[fim..]))
}

/// As linhas do `ps` como [`Medido`], para a escolha dos mais ocupados. A RAM de cada processo
/// (MB) acompanha o `pid`.
pub fn medidos(linhas: &[LinhaPs]) -> Vec<Medido> {
    linhas
        .iter()
        .map(|l| Medido {
            pid: l.pid,
            nome: l.nome.clone(),
            cpu: l.cpu,
        })
        .collect()
}

#[cfg(test)]
mod testes {
    use super::*;

    fn t(usuario: u64, sistema: u64, ocioso: u64, nice: u64) -> TicksCpu {
        TicksCpu {
            usuario,
            sistema,
            ocioso,
            nice,
        }
    }

    #[test]
    fn cpu_usa_deltas_e_inclui_nice() {
        // `testCPUUsesDeltasAndIncludesNice`.
        let antes = t(100, 50, 800, 50);
        let depois = t(110, 70, 860, 60);
        let u = uso_cpu(&antes, &depois).unwrap();
        assert!((u - 40.0).abs() < 1e-9, "{u}");
        assert_eq!(uso_cpu(&antes, &antes), None);
        assert_eq!(uso_cpu(&depois, &antes), None);
    }

    #[test]
    fn cpu_sem_avanco_ou_com_contador_zerado_nao_e_zero() {
        // `testResetAndSuspensionRequireFreshDelta` e `testFirstSampleFailure...`.
        assert_eq!(uso_cpu(&t(100, 100, 100, 0), &t(1, 1, 1, 0)), None);
        assert_eq!(uso_cpu(&t(1, 1, 2, 0), &t(3, 3, 8, 0)), Some(40.0));
        assert_eq!(uso_cpu(&t(10, 10, 20, 0), &t(10, 10, 30, 0)), Some(0.0));
    }

    #[test]
    fn memoria_e_a_formula_e_os_valores_invalidos() {
        // `testMemoryFormulaAndInvalidValues`.
        let m = AmostraMemoria {
            ativas: 100,
            fixas: 50,
            comprimidas: 25,
            tamanho_pagina: 4096,
            total_bytes: 4096 * 1000,
        };
        assert_eq!(m.usada_bytes(), Some(4096.0 * 175.0));
        let sem_pagina = AmostraMemoria {
            tamanho_pagina: 0,
            total_bytes: 1,
            ..m
        };
        assert_eq!(sem_pagina.usada_bytes(), None);
        assert_eq!(
            AmostraMemoria {
                total_bytes: 0,
                ..m
            }
            .usada_bytes(),
            None
        );
        let estouro = AmostraMemoria {
            ativas: u64::MAX,
            fixas: u64::MAX,
            comprimidas: 1,
            tamanho_pagina: 4096,
            total_bytes: 1,
        };
        assert_eq!(estouro.usada_bytes(), None);
    }

    #[test]
    fn ps_do_teste_do_swift_com_virgula_e_nome_com_espaco() {
        // `testTopProcessesComeFromPsSortedByCPU`.
        let saida = "  1   0,0   16384 launchd\n\
                     812  12.5  204800 Google Chrome Helper\n\
                     900   3.0   10240 claude\n\
                     901   7.0    1024 WindowServer\n\
                     lixo\n";
        let l = interpretar_ps(saida);
        assert_eq!(l.len(), 4);
        assert_eq!(l[0].cpu, 0.0, "vírgula decimal");
        assert_eq!(l[1].nome, "Google Chrome Helper");
        assert_eq!(l[1].rss_kb / 1024.0, 200.0);
        let m = medidos(&l);
        let top = crate::processos::mais_ocupados(m, crate::processos::TOP);
        let nomes: Vec<_> = top.iter().map(|m| m.nome.as_str()).collect();
        assert_eq!(nomes, ["Google Chrome Helper", "WindowServer", "claude"]);
    }

    #[test]
    fn ps_ignora_linha_incompleta_ou_com_numero_ruim() {
        assert!(interpretar_ps("1 0.0 5").is_empty());
        assert!(interpretar_ps("x 0.0 5 nome").is_empty());
        assert!(interpretar_ps("1 abc 5 nome").is_empty());
        assert!(interpretar_ps("1 0.0 5     \n").is_empty());
        assert!(interpretar_ps("").is_empty());
    }
}
