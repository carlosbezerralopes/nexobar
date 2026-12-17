//! CPUID, afinidade por processador lógico e leitura dos registradores pelo PawnIO.

use super::pawnio::PawnIo;
use super::{Alca, largo};
use crate::registradores::{
    Bruto, Fabricante, IA32_PACKAGE_THERM_STATUS, IA32_TEMPERATURE_TARGET, IA32_THERM_STATUS,
    Identificacao, SMN_THM_TCON_CUR_TMP,
};
use windows_sys::Win32::Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0};
use windows_sys::Win32::System::SystemInformation::GROUP_AFFINITY;
use windows_sys::Win32::System::Threading::{
    CreateMutexExW, GetActiveProcessorCount, GetActiveProcessorGroupCount, GetCurrentThread,
    MUTEX_MODIFY_STATE, ReleaseMutex, SYNCHRONIZATION_SYNCHRONIZE, SetThreadGroupAffinity,
    WaitForSingleObject,
};

/// Mutex global que o LHM, o HWiNFO e outros usam para o acesso ao espaço de configuração PCI;
/// o módulo `AMDFamily17` pede que ele seja tomado antes de `ioctl_read_smn`.
const MUTEX_PCI: &str = r"Global\Access_PCI";
const ESPERA_MUTEX_MS: u32 = 100;

/// Identificação da CPU em que o processo roda.
pub(crate) fn identificar() -> Identificacao {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::__cpuid;
        let f0 = __cpuid(0);
        let mut fabricante = [0u8; 12];
        fabricante[..4].copy_from_slice(&f0.ebx.to_le_bytes());
        fabricante[4..8].copy_from_slice(&f0.edx.to_le_bytes());
        fabricante[8..].copy_from_slice(&f0.ecx.to_le_bytes());
        let assinatura = if f0.eax >= 1 { __cpuid(1).eax } else { 0 };
        let termica = (f0.eax >= 6).then(|| __cpuid(6).eax);
        Identificacao::de_cpuid(&fabricante, assinatura, termica)
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        Identificacao {
            fabricante: Fabricante::Outro,
            familia: 0,
            modelo: 0,
            sensor_pacote: false,
        }
    }
}

/// Lê os registradores que a CPU precisa. Os MSR de núcleo só são lidos sem o do pacote.
pub(crate) fn ler(id: Identificacao, pawnio: &PawnIo) -> Bruto {
    let mut b = Bruto {
        cpu: id,
        msr_temperature_target: None,
        msr_package_therm_status: None,
        msr_therm_status: Vec::new(),
        smn_thm_tcon_cur_tmp: None,
    };
    let msr = |indice: u32| pawnio.executar_1("ioctl_read_msr", u64::from(indice));
    match id.fabricante {
        Fabricante::Intel => {
            b.msr_temperature_target = msr(IA32_TEMPERATURE_TARGET);
            if id.sensor_pacote {
                b.msr_package_therm_status = msr(IA32_PACKAGE_THERM_STATUS);
            }
            if b.msr_package_therm_status.is_none() {
                b.msr_therm_status = em_cada_processador(|| msr(IA32_THERM_STATUS));
            }
        }
        Fabricante::Amd => {
            b.smn_thm_tcon_cur_tmp = com_mutex_pci(|| {
                pawnio
                    .executar_1("ioctl_read_smn", u64::from(SMN_THM_TCON_CUR_TMP))
                    .map(|v| v as u32)
            })
            .flatten();
        }
        Fabricante::Outro => {}
    }
    b
}

/// Roda `f` preso a cada processador lógico ativo, em todos os grupos, e devolve a afinidade.
fn em_cada_processador<T>(mut f: impl FnMut() -> Option<T>) -> Vec<Option<T>> {
    let mut r = Vec::new();
    let mut original = GROUP_AFFINITY::default();
    let mut guardou = false;
    // SAFETY: sem argumentos.
    let grupos = unsafe { GetActiveProcessorGroupCount() };
    for grupo in 0..grupos {
        // SAFETY: grupo dentro do total.
        let n = unsafe { GetActiveProcessorCount(grupo) }.min(usize::BITS);
        for p in 0..n {
            let alvo = GROUP_AFFINITY {
                Mask: 1usize << p,
                Group: grupo,
                Reserved: [0; 3],
            };
            let anterior = if guardou {
                std::ptr::null_mut()
            } else {
                &mut original as *mut GROUP_AFFINITY
            };
            // SAFETY: pseudo-handle da thread atual; estruturas válidas durante a chamada.
            let ok = unsafe { SetThreadGroupAffinity(GetCurrentThread(), &alvo, anterior) } != 0;
            guardou |= ok;
            r.push(if ok { f() } else { None });
        }
    }
    if guardou {
        // SAFETY: devolve a afinidade guardada na primeira troca.
        unsafe { SetThreadGroupAffinity(GetCurrentThread(), &original, std::ptr::null_mut()) };
    }
    r
}

/// Roda `f` com o mutex `Global\Access_PCI`. `None` se o mutex não veio a tempo.
fn com_mutex_pci<T>(f: impl FnOnce() -> T) -> Option<T> {
    let nome = largo(MUTEX_PCI);
    // Pede só esperar e liberar: o mutex criado por um serviço SYSTEM dá aos Administradores
    // só leitura e execução, e `CreateMutexW` (MUTEX_ALL_ACCESS) receberia acesso negado.
    // SAFETY: nome terminado em NUL; sem atributos. Abre o existente ou cria.
    let mutex = Alca::valida(unsafe {
        CreateMutexExW(
            std::ptr::null(),
            nome.as_ptr(),
            0,
            SYNCHRONIZATION_SYNCHRONIZE | MUTEX_MODIFY_STATE,
        )
    })?;
    // SAFETY: handle de mutex válido.
    let espera = unsafe { WaitForSingleObject(mutex.0, ESPERA_MUTEX_MS) };
    if espera != WAIT_OBJECT_0 && espera != WAIT_ABANDONED {
        return None;
    }
    let r = f();
    // SAFETY: o mutex é desta thread desde a espera acima.
    unsafe { ReleaseMutex(mutex.0) };
    Some(r)
}
