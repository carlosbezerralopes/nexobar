//! Enumeração de adaptadores de vídeo pelo D3DKMT (gdi32), sem elevação.
//!
//! Tamanhos exatos medidos no S2: o driver devolve `STATUS_INVALID_PARAMETER` para qualquer
//! outro tamanho. As asserções abaixo travam as structs.

use crate::gpu::{Adaptador, EnderecoPci};
use std::ffi::c_void;
use std::mem::size_of;
use windows_sys::Wdk::Graphics::Direct3D::{
    D3DKMT_ADAPTER_PERFDATA, D3DKMT_ADAPTERADDRESS, D3DKMT_ADAPTERINFO, D3DKMT_ADAPTERREGISTRYINFO,
    D3DKMT_CLOSEADAPTER, D3DKMT_ENUMADAPTERS2, D3DKMT_QUERYADAPTERINFO, D3DKMT_SEGMENTSIZEINFO,
    D3DKMTCloseAdapter, D3DKMTEnumAdapters2, D3DKMTQueryAdapterInfo, KMTQAITYPE_ADAPTERADDRESS,
    KMTQAITYPE_ADAPTERPERFDATA, KMTQAITYPE_GETSEGMENTSIZE, KMTQAITYPE_PHYSICALADAPTERDEVICEIDS,
};

const KMTQAITYPE_ADAPTERTYPE_VALOR: i32 = 15;
const KMTQAITYPE_ADAPTERREGISTRYINFO_VALOR: i32 = 8;

/// `D3DKMT_PHYSICAL_ADAPTER_DEVICE_IDS` (tipo 31): índice, fabricante, dispositivo,
/// subfabricante, subsistema, revisão, barramento.
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct IdsFisicos {
    indice: u32,
    fabricante: u32,
    dispositivo: u32,
    sub_fabricante: u32,
    subsistema: u32,
    revisao: u32,
    barramento: u32,
}

const _: () = assert!(size_of::<D3DKMT_ADAPTERADDRESS>() == 12);
const _: () = assert!(size_of::<IdsFisicos>() == 28);
const _: () = assert!(size_of::<D3DKMT_SEGMENTSIZEINFO>() == 24);
const _: () = assert!(size_of::<D3DKMT_ADAPTER_PERFDATA>() == 64);
const _: () = assert!(size_of::<D3DKMT_ADAPTERINFO>() == 20);
const _: () = assert!(size_of::<D3DKMT_ADAPTERREGISTRYINFO>() == 2080);

fn consulta<T>(h: u32, tipo: i32, dado: &mut T) -> bool {
    let mut q = D3DKMT_QUERYADAPTERINFO {
        hAdapter: h,
        Type: tipo,
        pPrivateDriverData: (dado as *mut T).cast::<c_void>(),
        PrivateDriverDataSize: size_of::<T>() as u32,
    };
    // SAFETY: `dado` aponta para `size_of::<T>()` bytes graváveis durante a chamada, e o
    // tamanho informado é exatamente o da struct.
    unsafe { D3DKMTQueryAdapterInfo(&mut q) == 0 }
}

fn texto(w: &[u16]) -> Option<String> {
    let n = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    let s = String::from_utf16_lossy(&w[..n]);
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
}

fn ler_adaptador(info: &D3DKMT_ADAPTERINFO) -> Adaptador {
    let h = info.hAdapter;
    let luid =
        (u64::from(info.AdapterLuid.HighPart as u32) << 32) | u64::from(info.AdapterLuid.LowPart);
    let mut a = Adaptador {
        luid,
        ..Adaptador::default()
    };
    let mut endereco = D3DKMT_ADAPTERADDRESS::default();
    if consulta(h, KMTQAITYPE_ADAPTERADDRESS, &mut endereco) {
        a.pci = Some(EnderecoPci {
            bus: endereco.BusNumber,
            dispositivo: endereco.DeviceNumber,
            funcao: endereco.FunctionNumber,
        });
    }
    let mut tipo = 0u32;
    if consulta(h, KMTQAITYPE_ADAPTERTYPE_VALOR, &mut tipo) {
        a.tipo = tipo;
    }
    if a.software() {
        return a;
    }
    let mut ids = IdsFisicos::default();
    if consulta(h, KMTQAITYPE_PHYSICALADAPTERDEVICEIDS, &mut ids) {
        a.fabricante = u16::try_from(ids.fabricante).ok().filter(|&v| v != 0);
        a.dispositivo = u16::try_from(ids.dispositivo).ok().filter(|&v| v != 0);
    }
    let mut reg = D3DKMT_ADAPTERREGISTRYINFO::default();
    if consulta(h, KMTQAITYPE_ADAPTERREGISTRYINFO_VALOR, &mut reg) {
        a.nome = texto(&reg.AdapterString);
    }
    let mut seg = D3DKMT_SEGMENTSIZEINFO::default();
    if consulta(h, KMTQAITYPE_GETSEGMENTSIZE, &mut seg) {
        a.dedicada_bytes = Some(seg.DedicatedVideoMemorySize);
    }
    let mut perf = D3DKMT_ADAPTER_PERFDATA::default();
    if consulta(h, KMTQAITYPE_ADAPTERPERFDATA, &mut perf) && perf.Temperature != 0 {
        // Décimos de °C. Tudo zero é "sem dados" (iGPU Intel), nunca 0 °C.
        a.temp_perfdata =
            Some(f64::from(perf.Temperature) / 10.0).filter(|t| *t > -20.0 && *t < 150.0);
    }
    a
}

/// Todos os adaptadores que o `EnumAdapters2` lista, inclusive o Basic Render. Quem filtra é
/// [`crate::gpu::filtrar_e_ordenar`].
pub(crate) fn enumerar() -> Vec<Adaptador> {
    for _ in 0..3 {
        let mut e = D3DKMT_ENUMADAPTERS2 {
            NumAdapters: 0,
            pAdapters: std::ptr::null_mut(),
        };
        // SAFETY: primeira chamada com `pAdapters` nulo: só devolve a contagem.
        unsafe { D3DKMTEnumAdapters2(&mut e) };
        if e.NumAdapters == 0 {
            return Vec::new();
        }
        let mut infos = vec![D3DKMT_ADAPTERINFO::default(); e.NumAdapters as usize];
        e.pAdapters = infos.as_mut_ptr();
        // SAFETY: `infos` tem `NumAdapters` elementos de 20 bytes.
        let st = unsafe { D3DKMTEnumAdapters2(&mut e) };
        if st != 0 {
            // A contagem mudou entre as chamadas (STATUS_BUFFER_TOO_SMALL): tenta de novo.
            continue;
        }
        infos.truncate(e.NumAdapters as usize);
        let r: Vec<Adaptador> = infos.iter().map(ler_adaptador).collect();
        for i in &infos {
            let c = D3DKMT_CLOSEADAPTER {
                hAdapter: i.hAdapter,
            };
            // SAFETY: handle devolvido pelo `EnumAdapters2`, fechado uma vez.
            unsafe { D3DKMTCloseAdapter(&c) };
        }
        return r;
    }
    Vec::new()
}
