//! Processos: nome por pid, uso de CPU entre tiques e memória dos que mais usam CPU.

use crate::processos::{Medido, TOP, item, mais_ocupados, uso_processo};
use nexobar_contrato::atual::TopCpu;
use std::collections::HashMap;
use std::mem::size_of;
use std::time::Instant;
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// Alça de processo fechada no `Drop`.
struct Processo(HANDLE);

impl Processo {
    fn abrir(pid: u32) -> Option<Self> {
        // SAFETY: pedido de leitura limitada; o handle é fechado no `Drop`.
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        (!h.is_null() && h != INVALID_HANDLE_VALUE).then_some(Self(h))
    }

    /// (criação, CPU de kernel mais usuário), em unidades de 100 ns.
    fn tempos(&self) -> Option<(u64, u64)> {
        let z = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut criacao, mut saida, mut nucleo, mut usuario) = (z, z, z, z);
        // SAFETY: quatro FILETIME válidos.
        let ok =
            unsafe { GetProcessTimes(self.0, &mut criacao, &mut saida, &mut nucleo, &mut usuario) };
        let u = |f: &FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
        (ok != 0).then(|| (u(&criacao), u(&nucleo) + u(&usuario)))
    }

    /// Conjunto de trabalho, em MiB.
    fn memoria_mb(&self) -> Option<f64> {
        let mut c = PROCESS_MEMORY_COUNTERS {
            cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            PageFaultCount: 0,
            PeakWorkingSetSize: 0,
            WorkingSetSize: 0,
            QuotaPeakPagedPoolUsage: 0,
            QuotaPagedPoolUsage: 0,
            QuotaPeakNonPagedPoolUsage: 0,
            QuotaNonPagedPoolUsage: 0,
            PagefileUsage: 0,
            PeakPagefileUsage: 0,
        };
        // SAFETY: `c.cb` é o tamanho da struct.
        let ok = unsafe { K32GetProcessMemoryInfo(self.0, &mut c, c.cb) };
        (ok != 0).then(|| c.WorkingSetSize as f64 / 1_048_576.0)
    }
}

impl Drop for Processo {
    fn drop(&mut self) {
        // SAFETY: handle aberto em `abrir`.
        unsafe { CloseHandle(self.0) };
    }
}

/// Lista (pid, nome base do executável) dos processos em execução.
fn listar() -> Vec<(u32, String)> {
    // SAFETY: instantâneo de processos; o handle é fechado abaixo.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE || snap.is_null() {
        return Vec::new();
    }
    let mut e = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        cntUsage: 0,
        th32ProcessID: 0,
        th32DefaultHeapID: 0,
        th32ModuleID: 0,
        cntThreads: 0,
        th32ParentProcessID: 0,
        pcPriClassBase: 0,
        dwFlags: 0,
        szExeFile: [0; 260],
    };
    let mut r = Vec::new();
    // SAFETY: `e.dwSize` preenchido; `snap` válido.
    let mut ok = unsafe { Process32FirstW(snap, &mut e) } != 0;
    while ok {
        let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(260);
        r.push((e.th32ProcessID, String::from_utf16_lossy(&e.szExeFile[..n])));
        // SAFETY: igual acima.
        ok = unsafe { Process32NextW(snap, &mut e) } != 0;
    }
    // SAFETY: fecha o instantâneo.
    unsafe { CloseHandle(snap) };
    r
}

/// Estado entre tiques: CPU de cada processo na amostra anterior.
#[derive(Debug, Default)]
pub(crate) struct Processos {
    anterior: HashMap<u32, (u64, u64)>,
    instante: Option<Instant>,
}

/// O que um tique de processos leu.
#[derive(Debug, Default)]
pub(crate) struct Leitura {
    /// Os mais ocupados; `None` na primeira amostra.
    pub top: Option<Vec<TopCpu>>,
    /// Nome base do executável por pid.
    pub nomes: HashMap<u32, String>,
}

impl Processos {
    pub(crate) fn ler(&mut self) -> Leitura {
        let agora = Instant::now();
        let relogio = self
            .instante
            .map(|t| agora.duration_since(t).as_secs_f64() * 1e7);
        let mut nomes = HashMap::new();
        let mut atual: HashMap<u32, (u64, u64)> = HashMap::new();
        let mut medidos = Vec::new();
        let mut abertos: HashMap<u32, Processo> = HashMap::new();
        for (pid, nome) in listar() {
            if pid == 0 {
                continue;
            }
            nomes.insert(pid, nome.clone());
            let Some(p) = Processo::abrir(pid) else {
                continue;
            };
            let Some((criacao, cpu)) = p.tempos() else {
                continue;
            };
            atual.insert(pid, (criacao, cpu));
            // Mesmo pid com outra criação é outro processo: sem base de comparação.
            if let (Some(&(c0, cpu0)), Some(rel)) = (self.anterior.get(&pid), relogio)
                && c0 == criacao
                && let Some(cpu_pct) = uso_processo(cpu0, cpu, rel)
            {
                medidos.push(Medido {
                    pid,
                    nome,
                    cpu: cpu_pct,
                });
                abertos.insert(pid, p);
            }
        }
        self.anterior = atual;
        self.instante = Some(agora);
        let top = relogio.map(|_| {
            mais_ocupados(medidos, TOP)
                .iter()
                .map(|m| item(m, abertos.get(&m.pid).and_then(Processo::memoria_mb)))
                .collect()
        });
        Leitura { top, nomes }
    }
}
