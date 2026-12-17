//! Contadores de desempenho (PDH) da GPU. `PdhAddEnglishCounterW` torna os caminhos
//! independentes do idioma do Windows.

use crate::gpu::{InstanciaEngine, parse_engine, parse_luid_memoria, parse_processo_memoria};
use std::collections::HashMap;
use windows_sys::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
    PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData,
    PdhGetFormattedCounterArrayW, PdhGetFormattedCounterValue, PdhOpenQueryW,
};

/// `PDH_FMT_NOCAP100`: não limita a 100 cada instância (a soma por engine é feita depois).
const PDH_FMT_NOCAP100: u32 = 0x0000_8000;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Query PDH aberta entre os tiques: o uso é contador de taxa e precisa de duas amostras.
#[derive(Debug)]
pub(crate) struct Pdh {
    query: PDH_HQUERY,
    engine: PDH_HCOUNTER,
    memoria: PDH_HCOUNTER,
    processos: PDH_HCOUNTER,
    amostras: u32,
}

// SAFETY: os handles do PDH são inteiros opacos; a struct só é usada por um fio por vez
// (`&mut self`), e o PDH aceita chamadas de fios diferentes em sequência.
unsafe impl Send for Pdh {}

/// O que um tique do PDH devolveu.
#[derive(Debug, Default)]
pub(crate) struct Amostra {
    /// Instâncias de `GPU Engine` com o uso (%); `None` na primeira amostra.
    pub engines: Option<Vec<(InstanciaEngine, f64)>>,
    /// Memória dedicada em uso por LUID, em bytes.
    pub dedicada: HashMap<u64, f64>,
    /// Memória dedicada por processo: pid, LUID e bytes. `None` se o contador falhou.
    pub processos: Option<Vec<(u32, u64, f64)>>,
}

impl Pdh {
    pub(crate) fn abrir() -> Option<Self> {
        let mut query: PDH_HQUERY = std::ptr::null_mut();
        // SAFETY: ponteiro para handle gravável; fonte nula = dados em tempo real.
        if unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut query) } != 0 {
            return None;
        }
        let mut p = Self {
            query,
            engine: std::ptr::null_mut(),
            memoria: std::ptr::null_mut(),
            processos: std::ptr::null_mut(),
            amostras: 0,
        };
        let engine = wide(r"\GPU Engine(*)\Utilization Percentage");
        let memoria = wide(r"\GPU Adapter Memory(*)\Dedicated Usage");
        let processos = wide(r"\GPU Process Memory(*)\Dedicated Usage");
        // SAFETY: strings terminadas em NUL; `p.query` é válido; Drop fecha a query.
        let ok = unsafe {
            PdhAddEnglishCounterW(p.query, engine.as_ptr(), 0, &mut p.engine) == 0
                && PdhAddEnglishCounterW(p.query, memoria.as_ptr(), 0, &mut p.memoria) == 0
                && PdhAddEnglishCounterW(p.query, processos.as_ptr(), 0, &mut p.processos) == 0
        };
        if !ok {
            return None;
        }
        // Primeira coleta: prepara a taxa. O uso só vale a partir da segunda.
        p.coletar_dados();
        Some(p)
    }

    fn coletar_dados(&mut self) -> bool {
        // SAFETY: `query` válido.
        let ok = unsafe { PdhCollectQueryData(self.query) } == 0;
        if ok {
            self.amostras += 1;
        }
        ok
    }

    pub(crate) fn coletar(&mut self) -> Amostra {
        if !self.coletar_dados() {
            return Amostra::default();
        }
        let engines = (self.amostras >= 2)
            .then(|| matriz(self.engine))
            .flatten()
            .map(|v| {
                v.into_iter()
                    .filter_map(|(n, x)| parse_engine(&n).map(|i| (i, x)))
                    .collect()
            });
        let dedicada = matriz(self.memoria)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(n, x)| parse_luid_memoria(&n).map(|l| (l, x)))
            .collect();
        let processos = matriz(self.processos).map(|v| {
            v.into_iter()
                .filter_map(|(n, x)| parse_processo_memoria(&n).map(|(pid, l)| (pid, l, x)))
                .collect()
        });
        Amostra {
            engines,
            dedicada,
            processos,
        }
    }
}

impl Drop for Pdh {
    fn drop(&mut self) {
        // SAFETY: fecha a query aberta em `abrir`.
        unsafe { PdhCloseQuery(self.query) };
    }
}

const STATUS_VALIDO: u32 = 0;
const STATUS_NOVO: u32 = 1;

/// Fila do processador (`\System\Processor Queue Length`): threads prontas à espera de CPU, sem
/// contar as que estão executando. É um valor instantâneo, não uma taxa. Fica numa query própria:
/// sem GPU ou sem os contadores dela, a carga da CPU continua saindo, e o contrário também.
#[derive(Debug)]
pub(crate) struct FilaProcessador {
    query: PDH_HQUERY,
    contador: PDH_HCOUNTER,
}

// SAFETY: os handles do PDH são inteiros opacos; a struct só é usada por um fio por vez
// (`&mut self`), e o PDH aceita chamadas de fios diferentes em sequência.
unsafe impl Send for FilaProcessador {}

impl FilaProcessador {
    pub(crate) fn abrir() -> Option<Self> {
        let mut query: PDH_HQUERY = std::ptr::null_mut();
        // SAFETY: ponteiro para handle gravável; fonte nula = dados em tempo real.
        if unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut query) } != 0 {
            return None;
        }
        // Com a struct montada, o `Drop` fecha a query em qualquer saída.
        let mut f = Self {
            query,
            contador: std::ptr::null_mut(),
        };
        let caminho = wide(r"\System\Processor Queue Length");
        // SAFETY: string terminada em NUL; `f.query` é válido.
        let ok =
            unsafe { PdhAddEnglishCounterW(f.query, caminho.as_ptr(), 0, &mut f.contador) } == 0;
        // SAFETY: `query` válido.
        (ok && unsafe { PdhCollectQueryData(f.query) } == 0).then_some(f)
    }

    /// Threads na fila agora; `None` se a coleta ou o formato falhou.
    pub(crate) fn ler(&mut self) -> Option<f64> {
        // SAFETY: `query` válido.
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return None;
        }
        // SAFETY: `PDH_FMT_COUNTERVALUE` é só inteiros e um f64; zero é um valor válido.
        let mut v: PDH_FMT_COUNTERVALUE = unsafe { std::mem::zeroed() };
        // SAFETY: `contador` pertence a `query`; o tipo de retorno pode ser nulo; `v` é gravável.
        let st = unsafe {
            PdhGetFormattedCounterValue(self.contador, PDH_FMT_DOUBLE, std::ptr::null_mut(), &mut v)
        };
        if st != 0 || (v.CStatus != STATUS_VALIDO && v.CStatus != STATUS_NOVO) {
            return None;
        }
        // SAFETY: com `PDH_FMT_DOUBLE` e status válido, a união guarda um f64.
        let fila = unsafe { v.Anonymous.doubleValue };
        (fila.is_finite() && fila >= 0.0).then_some(fila)
    }
}

impl Drop for FilaProcessador {
    fn drop(&mut self) {
        // SAFETY: fecha a query aberta em `abrir`.
        unsafe { PdhCloseQuery(self.query) };
    }
}

/// Instâncias de um contador curinga e o valor de cada uma. Ignora as que ainda não têm dado.
fn matriz(contador: PDH_HCOUNTER) -> Option<Vec<(String, f64)>> {
    let formato = PDH_FMT_DOUBLE | PDH_FMT_NOCAP100;
    let mut bytes = 0u32;
    let mut itens = 0u32;
    // SAFETY: primeira chamada com buffer nulo: devolve PDH_MORE_DATA e o tamanho.
    let st = unsafe {
        PdhGetFormattedCounterArrayW(
            contador,
            formato,
            &mut bytes,
            &mut itens,
            std::ptr::null_mut(),
        )
    };
    if st != PDH_MORE_DATA || bytes == 0 {
        return None;
    }
    for _ in 0..3 {
        // u64 garante o alinhamento de 8 bytes da struct.
        let mut buf = vec![0u64; (bytes as usize).div_ceil(8) + 1];
        let mut tam = bytes;
        // SAFETY: `buf` tem pelo menos `tam` bytes.
        let st = unsafe {
            PdhGetFormattedCounterArrayW(
                contador,
                formato,
                &mut tam,
                &mut itens,
                buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(),
            )
        };
        if st == PDH_MORE_DATA {
            bytes = tam;
            continue;
        }
        if st != 0 {
            return None;
        }
        // SAFETY: o PDH preencheu `itens` structs no início de `buf`, com os nomes logo depois
        // no mesmo buffer, que continua vivo até o fim do laço.
        let lista = unsafe {
            std::slice::from_raw_parts(
                buf.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(),
                itens as usize,
            )
        };
        let mut r = Vec::with_capacity(lista.len());
        for i in lista {
            let s = i.FmtValue.CStatus;
            if (s == STATUS_VALIDO || s == STATUS_NOVO) && !i.szName.is_null() {
                // SAFETY: `szName` aponta para texto terminado em NUL dentro de `buf`.
                let nome = unsafe { nome_largo(i.szName) };
                // SAFETY: com `PDH_FMT_DOUBLE` e status válido, a união guarda um f64.
                let v = unsafe { i.FmtValue.Anonymous.doubleValue };
                r.push((nome, v));
            }
        }
        return Some(r);
    }
    None
}

/// # Safety
/// `p` aponta para texto UTF-16 terminado em NUL.
unsafe fn nome_largo(p: *const u16) -> String {
    let mut n = 0;
    // SAFETY: garantido pelo chamador.
    while unsafe { *p.add(n) } != 0 {
        n += 1;
    }
    // SAFETY: `n` unidades válidas, contadas acima.
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, n) })
}
