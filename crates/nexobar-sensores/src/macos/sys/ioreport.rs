//! IOReport: energia da GPU (grupo `Energy Model`, canal `GPU Energy`), sem root.
//!
//! A biblioteca é aberta por `dlopen` na partida, como o Swift faz: sem ela (ou sem um dos
//! símbolos), os watts ficam ausentes e o resto dos sensores segue. A assinatura e a amostra
//! anterior ficam no struct; o delta entre duas amostras vira [`Canal`]s para a conta pura em
//! `ioreport::watts_gpu`.

use core_foundation_sys::array::{CFArrayGetCount, CFArrayGetValueAtIndex, CFArrayRef};
use core_foundation_sys::base::{CFTypeRef, kCFAllocatorDefault};
use core_foundation_sys::dictionary::{
    CFDictionaryCreateMutableCopy, CFDictionaryGetValue, CFDictionaryRef, CFMutableDictionaryRef,
};
use core_foundation_sys::string::CFStringRef;
use libloading::Library;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::time::Instant;

use super::cf::{self, Dono};
use crate::macos::ioreport::{Canal, GRUPO_ENERGIA, watts_gpu};

const BIBLIOTECA: &str = "/usr/lib/libIOReport.dylib";

type CopiarGrupo = unsafe extern "C" fn(CFStringRef, CFStringRef, u64, u64, u64) -> CFDictionaryRef;
type CriarAssinatura = unsafe extern "C" fn(
    *const c_void,
    CFMutableDictionaryRef,
    *mut CFMutableDictionaryRef,
    u64,
    CFTypeRef,
) -> *const c_void;
type CriarAmostras =
    unsafe extern "C" fn(*const c_void, CFMutableDictionaryRef, CFTypeRef) -> CFDictionaryRef;
type CriarDelta =
    unsafe extern "C" fn(CFDictionaryRef, CFDictionaryRef, CFTypeRef) -> CFDictionaryRef;
type ValorInteiro = unsafe extern "C" fn(CFDictionaryRef, *mut i32) -> i64;
type ValorTexto = unsafe extern "C" fn(CFDictionaryRef) -> CFStringRef;

/// As funções do IOReport que a leitura usa. Valem enquanto a `Library` do `Energia` viver.
#[derive(Clone, Copy)]
struct Api {
    amostras: CriarAmostras,
    delta: CriarDelta,
    inteiro: ValorInteiro,
    nome: ValorTexto,
    unidade: ValorTexto,
}

/// Leitor de energia da GPU: uma assinatura do grupo `Energy Model` e a amostra anterior.
pub(crate) struct Energia {
    api: Api,
    assinatura: *const c_void,
    canais: Dono,
    anterior: Option<(Dono, Instant)>,
    // Mantém as funções de `api` carregadas.
    _biblioteca: Library,
}

// SAFETY: os ponteiros brutos (assinatura, dicionários CF) só são usados por `&mut self`, ou
// seja, por uma thread de cada vez; nenhum fica preso a uma thread. O IOReport não documenta
// afinidade de thread.
unsafe impl Send for Energia {}

impl std::fmt::Debug for Energia {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Energia")
            .field("amostra_anterior", &self.anterior.is_some())
            .finish_non_exhaustive()
    }
}

/// Resolve um símbolo como ponteiro de função.
///
/// # Safety
/// `T` é o tipo de função exato do símbolo `nome` (terminado em NUL).
unsafe fn simbolo<T: Copy>(lib: &Library, nome: &[u8]) -> Option<T> {
    // SAFETY: contrato desta função; a cópia sobrevive porque a `Library` fica no `Energia`.
    unsafe { lib.get::<T>(nome).ok().map(|s| *s) }
}

impl Energia {
    /// Abre o IOReport e assina o grupo `Energy Model`. `None` se a biblioteca, um símbolo ou a
    /// assinatura faltarem.
    pub(crate) fn abrir() -> Option<Self> {
        // SAFETY: os tipos de função acima são as assinaturas do IOReport (as mesmas do
        // `GPUEnergy.swift` e do macmon). A assinatura devolvida fica viva até o fim do
        // processo: o Swift também não a libera, e a liberação não é documentada.
        unsafe {
            let lib = Library::new(BIBLIOTECA).ok()?;
            let copiar: CopiarGrupo = simbolo(&lib, b"IOReportCopyChannelsInGroup\0")?;
            let assinar: CriarAssinatura = simbolo(&lib, b"IOReportCreateSubscription\0")?;
            let api = Api {
                amostras: simbolo(&lib, b"IOReportCreateSamples\0")?,
                delta: simbolo(&lib, b"IOReportCreateSamplesDelta\0")?,
                inteiro: simbolo(&lib, b"IOReportSimpleGetIntegerValue\0")?,
                nome: simbolo(&lib, b"IOReportChannelGetChannelName\0")?,
                unidade: simbolo(&lib, b"IOReportChannelGetUnitLabel\0")?,
            };
            let grupo = cf::cf_string(GRUPO_ENERGIA)?;
            let todos = Dono::de_posse(copiar(grupo.ptr().cast(), null(), 0, 0, 0).cast())?;
            let copia = Dono::de_posse(
                CFDictionaryCreateMutableCopy(kCFAllocatorDefault, 0, todos.ptr().cast()).cast(),
            )?;
            let mut inscritos: CFMutableDictionaryRef = null_mut();
            let assinatura = assinar(
                null(),
                copia.ptr().cast_mut().cast(),
                &mut inscritos,
                0,
                null(),
            );
            if assinatura.is_null() {
                return None;
            }
            let canais = Dono::de_posse(inscritos.cast_const().cast())?;
            Some(Self {
                api,
                assinatura,
                canais,
                anterior: None,
                _biblioteca: lib,
            })
        }
    }

    /// Watts médios da GPU desde a chamada anterior. `None` na primeira chamada ou se o
    /// IOReport não deu o canal.
    pub(crate) fn watts(&mut self) -> Option<f64> {
        let agora = Instant::now();
        // SAFETY: `assinatura` e `canais` valem desde `abrir`; `Create` devolve +1 ou nulo.
        let amostra = unsafe {
            Dono::de_posse(
                (self.api.amostras)(self.assinatura, self.canais.ptr().cast_mut().cast(), null())
                    .cast(),
            )
        }?;
        let watts = self.anterior.take().and_then(|(antes, t0)| {
            let segundos = agora.duration_since(t0).as_secs_f64();
            // SAFETY: as duas amostras são CFDictionary válidos e vivos.
            let canais = unsafe { self.canais_do_delta(&antes, &amostra) }?;
            watts_gpu(&canais, segundos)
        });
        self.anterior = Some((amostra, agora));
        watts
    }

    /// Os canais do delta entre duas amostras.
    ///
    /// # Safety
    /// `antes` e `depois` são amostras do IOReport vivas.
    unsafe fn canais_do_delta(&self, antes: &Dono, depois: &Dono) -> Option<Vec<Canal>> {
        // SAFETY: contrato desta função; `Create` devolve +1; os objetos que `Get` devolve são
        // emprestados do delta, que vive até o fim da função.
        unsafe {
            let delta = Dono::de_posse(
                (self.api.delta)(antes.ptr().cast(), depois.ptr().cast(), null()).cast(),
            )?;
            let chave = cf::cf_string("IOReportChannels")?;
            let itens = CFDictionaryGetValue(delta.ptr().cast(), chave.ptr()) as CFArrayRef;
            if itens.is_null() {
                return None;
            }
            let mut r = Vec::new();
            for i in 0..CFArrayGetCount(itens) {
                let canal = CFArrayGetValueAtIndex(itens, i) as CFDictionaryRef;
                if canal.is_null() {
                    continue;
                }
                let (Some(nome), Some(unidade)) = (
                    cf::texto_de((self.api.nome)(canal)),
                    cf::texto_de((self.api.unidade)(canal)),
                ) else {
                    continue;
                };
                r.push(Canal {
                    nome,
                    unidade,
                    valor: (self.api.inteiro)(canal, null_mut()),
                });
            }
            Some(r)
        }
    }
}
