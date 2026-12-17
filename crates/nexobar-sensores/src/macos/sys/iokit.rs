//! IOKit: serviços do IORegistry (`IOAccelerator`, `IOBlockStorageDriver`) e o transporte do
//! AppleSMC.
//!
//! Só leitura. A porta principal é `0` (`MACH_PORT_NULL`, o valor de `kIOMainPortDefault`).

use core_foundation_sys::base::{CFAllocatorRef, CFTypeRef, kCFAllocatorDefault};
use core_foundation_sys::dictionary::{CFDictionaryRef, CFMutableDictionaryRef};
use core_foundation_sys::string::CFStringRef;
use std::ffi::{CString, c_char, c_void};

use super::cf::{self, Dono};
use crate::macos::registro::{self, Acelerador, Bloco, Dicionario, Valor};
use crate::macos::smc::{ErroSmc, Mensagem, SELETOR, TransporteSmc, comando_permitido};

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(nome: *const c_char) -> CFMutableDictionaryRef;
    fn IOServiceGetMatchingServices(
        porta: u32,
        correspondencia: CFDictionaryRef,
        iterador: *mut u32,
    ) -> i32;
    fn IOServiceGetMatchingService(porta: u32, correspondencia: CFDictionaryRef) -> u32;
    fn IOIteratorNext(iterador: u32) -> u32;
    fn IOObjectRelease(objeto: u32) -> i32;
    fn IORegistryEntryCreateCFProperty(
        entrada: u32,
        chave: CFStringRef,
        alocador: CFAllocatorRef,
        opcoes: u32,
    ) -> CFTypeRef;
    fn IORegistryEntryGetParentEntry(entrada: u32, plano: *const c_char, pai: *mut u32) -> i32;
    fn IOServiceOpen(servico: u32, tarefa: u32, tipo: u32, conexao: *mut u32) -> i32;
    fn IOServiceClose(conexao: u32) -> i32;
    fn IOConnectCallStructMethod(
        conexao: u32,
        seletor: u32,
        entrada: *const c_void,
        tamanho_entrada: usize,
        saida: *mut c_void,
        tamanho_saida: *mut usize,
    ) -> i32;
}

/// Um `io_object_t` do IORegistry, liberado no `Drop`.
#[derive(Debug)]
struct Objeto(u32);

impl Drop for Objeto {
    fn drop(&mut self) {
        // SAFETY: `self.0` é um objeto IOKit que esta struct possui.
        unsafe { IOObjectRelease(self.0) };
    }
}

impl Objeto {
    fn propriedade(&self, chave: &str) -> Option<Valor> {
        let k = cf::cf_string(chave)?;
        // SAFETY: `self.0` é uma entrada válida e `k` uma CFString viva; `Create` devolve +1.
        let p = unsafe {
            IORegistryEntryCreateCFProperty(self.0, k.ptr().cast(), kCFAllocatorDefault, 0)
        };
        // SAFETY: o retorno de `Create` tem contagem +1 ou é nulo.
        let dono = unsafe { Dono::de_posse(p) }?;
        // SAFETY: `dono` mantém o objeto vivo durante a conversão.
        Some(unsafe { cf::valor(dono.ptr(), 0) })
    }

    fn dicionario(&self, chave: &str) -> Option<Dicionario> {
        match self.propriedade(chave)? {
            Valor::Dic(d) => Some(d),
            _ => None,
        }
    }

    fn pai(&self) -> Option<Objeto> {
        let mut pai = 0u32;
        // SAFETY: `c"IOService"` é uma string C válida (`kIOServicePlane`); `pai` é um u32 válido.
        let kr = unsafe { IORegistryEntryGetParentEntry(self.0, c"IOService".as_ptr(), &mut pai) };
        (kr == 0 && pai != 0).then_some(Objeto(pai))
    }
}

/// Todos os serviços da classe `classe`.
fn servicos(classe: &str) -> Vec<Objeto> {
    let Ok(nome) = CString::new(classe) else {
        return Vec::new();
    };
    // SAFETY: `nome` é uma string C válida. `IOServiceGetMatchingServices` consome o dicionário
    // de correspondência (mesmo em falha), então ele não é liberado aqui.
    let (kr, iterador) = unsafe {
        let correspondencia = IOServiceMatching(nome.as_ptr());
        if correspondencia.is_null() {
            return Vec::new();
        }
        let mut it = 0u32;
        let kr = IOServiceGetMatchingServices(0, correspondencia.cast_const(), &mut it);
        (kr, it)
    };
    if kr != 0 {
        return Vec::new();
    }
    let iterador = Objeto(iterador);
    let mut r = Vec::new();
    loop {
        // SAFETY: `iterador` é um iterador válido.
        let s = unsafe { IOIteratorNext(iterador.0) };
        if s == 0 {
            break;
        }
        r.push(Objeto(s));
    }
    r
}

/// Os `IOAccelerator` do sistema: modelo e `PerformanceStatistics`.
pub(crate) fn aceleradores() -> Vec<Acelerador> {
    servicos("IOAccelerator")
        .iter()
        .map(|s| Acelerador {
            modelo: s
                .propriedade("model")
                .and_then(|v| registro::texto_da_propriedade(&v)),
            estatisticas: s.dicionario("PerformanceStatistics").unwrap_or_default(),
        })
        .collect()
}

/// Os `IOBlockStorageDriver` com `Statistics` e as propriedades do dispositivo pai.
pub(crate) fn blocos() -> Vec<Bloco> {
    servicos("IOBlockStorageDriver")
        .iter()
        .filter_map(|s| {
            let estatisticas = s.dicionario("Statistics")?;
            let pai = s.pai()?;
            let protocolo = pai.dicionario("Protocol Characteristics");
            let dispositivo = pai.dicionario("Device Characteristics");
            Some(registro::bloco_de(
                &estatisticas,
                protocolo.as_ref(),
                dispositivo.as_ref(),
            ))
        })
        .collect()
}

/// Conexão com o AppleSMC. Abre sob demanda e reabre depois de uma falha, como o Swift faz a
/// cada varredura.
#[derive(Debug, Default)]
pub(crate) struct TransporteReal {
    conexao: u32,
}

impl TransporteReal {
    fn fechar(&mut self) {
        if self.conexao != 0 {
            // SAFETY: `conexao` foi aberta por `IOServiceOpen` e ainda não foi fechada.
            unsafe { IOServiceClose(self.conexao) };
            self.conexao = 0;
        }
    }
}

impl Drop for TransporteReal {
    fn drop(&mut self) {
        self.fechar();
    }
}

fn codigo(kr: i32) -> String {
    format!("0x{:08x}", kr as u32)
}

impl TransporteSmc for TransporteReal {
    fn abrir(&mut self) -> Result<(), ErroSmc> {
        if self.conexao != 0 {
            return Ok(());
        }
        // SAFETY: `c"AppleSMC"` é uma string C válida; `GetMatchingService` consome o dicionário.
        let servico = unsafe {
            let correspondencia = IOServiceMatching(c"AppleSMC".as_ptr());
            if correspondencia.is_null() {
                0
            } else {
                IOServiceGetMatchingService(0, correspondencia.cast_const())
            }
        };
        if servico == 0 {
            return Err(ErroSmc::Indisponivel(
                "Serviço AppleSMC ausente ou inacessível.".to_string(),
            ));
        }
        let servico = Objeto(servico);
        let mut conexao = 0u32;
        // SAFETY: `servico` é válido; `conexao` é um u32 válido; `mach_task_self` é a tarefa atual.
        // O aviso de uso obsoleto só recomenda o crate `mach2`.
        #[allow(deprecated)]
        let kr = unsafe { IOServiceOpen(servico.0, libc::mach_task_self(), 0, &mut conexao) };
        if kr != 0 {
            return Err(ErroSmc::Indisponivel(format!(
                "AppleSMC IOServiceOpen recusado: {}.",
                codigo(kr)
            )));
        }
        self.conexao = conexao;
        Ok(())
    }

    fn chamar(&mut self, entrada: &Mensagem) -> Result<Mensagem, ErroSmc> {
        if !comando_permitido(entrada) {
            return Err(ErroSmc::Chamada(
                "Comando AppleSMC recusado: só leitura.".to_string(),
            ));
        }
        self.abrir()?;
        let tamanho = size_of::<Mensagem>();
        let mut saida = Mensagem::default();
        let mut recebido = tamanho;
        // SAFETY: `Mensagem` é `repr(C)` de 80 bytes (asserção em `smc`); os dois ponteiros
        // apontam para ela e os tamanhos informados são o dela.
        let kr = unsafe {
            IOConnectCallStructMethod(
                self.conexao,
                SELETOR,
                (entrada as *const Mensagem).cast(),
                tamanho,
                (&raw mut saida).cast(),
                &mut recebido,
            )
        };
        if kr != 0 || recebido != tamanho {
            self.fechar();
            return Err(ErroSmc::Chamada(format!(
                "Falha na leitura AppleSMC: {}, resposta {recebido} bytes.",
                codigo(kr)
            )));
        }
        Ok(saida)
    }
}
