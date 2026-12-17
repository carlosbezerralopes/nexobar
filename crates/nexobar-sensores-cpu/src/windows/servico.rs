//! Integração mínima com o Gerenciador de Controle de Serviços: `NexoBarSensors`, processo
//! próprio, aceita parar e desligar. A leitura roda a cada 2 s; o pipe serve a última amostra.
//! Se a thread de leitura morre, o serviço para com erro: servir uma amostra congelada faria os
//! clientes a recusarem por idade, sem motivo visível.

use super::canal::{PRAZO_ESCRITA_MS, servir};
use super::leitor::Leitor;
use super::{Evento, largo};
use crate::amostra::{NOME_CANAL, NOME_SERVICO, serializar};
use crate::registradores::STATUS_AGUARDANDO;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, OnceLock};
use windows_sys::Win32::Foundation::{
    ERROR_CALL_NOT_IMPLEMENTED, ERROR_SERVICE_SPECIFIC_ERROR, NO_ERROR,
};
use windows_sys::Win32::System::Services::{
    RegisterServiceCtrlHandlerExW, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP,
    SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_RUNNING,
    SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STATUS_CURRENT_STATE, SERVICE_STATUS_HANDLE,
    SERVICE_STOP_PENDING, SERVICE_STOPPED, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS,
    SetServiceStatus, StartServiceCtrlDispatcherW,
};

/// Intervalo entre leituras, como o serviço .NET.
const INTERVALO_MS: u32 = 2_000;
/// Código específico do serviço quando a thread de leitura termina sem pedido de parada.
const ERRO_LEITURA: u32 = 1;
/// Código específico do serviço quando o evento de parada não existe.
const ERRO_SEM_EVENTO: u32 = 2;

static PARAR: OnceLock<Evento> = OnceLock::new();
static ESTADO: OnceLock<usize> = OnceLock::new();

/// Entrega o processo ao Gerenciador de Controle de Serviços. Volta quando o serviço para.
/// Fora do SCM (console), falha com `ERROR_FAILED_SERVICE_CONTROLLER_CONNECT` (1063).
pub fn rodar() -> std::io::Result<()> {
    if PARAR.get().is_none() {
        let _ = PARAR.set(Evento::novo()?);
    }
    let mut nome = largo(NOME_SERVICO);
    let tabela = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: nome.as_mut_ptr(),
            lpServiceProc: Some(principal),
        },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    // SAFETY: tabela terminada por entrada nula; `nome` vive até o despachante voltar.
    if unsafe { StartServiceCtrlDispatcherW(tabela.as_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

fn informar(estado: SERVICE_STATUS_CURRENT_STATE, ponto: u32) {
    informar_com(estado, ponto, 0);
}

/// Informa o estado; `especifico` diferente de 0 sai como `ERROR_SERVICE_SPECIFIC_ERROR`.
fn informar_com(estado: SERVICE_STATUS_CURRENT_STATE, ponto: u32, especifico: u32) {
    let Some(&h) = ESTADO.get() else { return };
    let aceita = if estado == SERVICE_RUNNING {
        SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN
    } else {
        0
    };
    let s = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: estado,
        dwControlsAccepted: aceita,
        dwWin32ExitCode: if especifico == 0 {
            NO_ERROR
        } else {
            ERROR_SERVICE_SPECIFIC_ERROR
        },
        dwServiceSpecificExitCode: especifico,
        dwCheckPoint: ponto,
        dwWaitHint: if estado == SERVICE_RUNNING || estado == SERVICE_STOPPED {
            0
        } else {
            5_000
        },
    };
    // SAFETY: handle devolvido por RegisterServiceCtrlHandlerExW; estrutura válida.
    unsafe { SetServiceStatus(h as SERVICE_STATUS_HANDLE, &s) };
}

unsafe extern "system" fn controle(
    codigo: u32,
    _tipo: u32,
    _dados: *mut c_void,
    _contexto: *mut c_void,
) -> u32 {
    match codigo {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            informar(SERVICE_STOP_PENDING, 1);
            if let Some(p) = PARAR.get() {
                p.sinalizar();
            }
            NO_ERROR
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR,
        _ => ERROR_CALL_NOT_IMPLEMENTED,
    }
}

unsafe extern "system" fn principal(_argc: u32, _argv: *mut windows_sys::core::PWSTR) {
    let nome = largo(NOME_SERVICO);
    // SAFETY: nome terminado em NUL; `controle` vive o processo inteiro.
    let h =
        unsafe { RegisterServiceCtrlHandlerExW(nome.as_ptr(), Some(controle), std::ptr::null()) };
    if h.is_null() {
        return;
    }
    let _ = ESTADO.set(h as usize);
    informar(SERVICE_START_PENDING, 1);
    let Some(parar) = PARAR.get() else {
        informar_com(SERVICE_STOPPED, 0, ERRO_SEM_EVENTO);
        return;
    };
    let ultima = Arc::new(Mutex::new(serializar(
        super::agora_ms(),
        None,
        &[],
        Some(STATUS_AGUARDANDO),
    )));
    let escrita = ultima.clone();
    let leitura = std::thread::spawn(move || {
        // Criado antes de tudo: num pânico da leitura, o `drop` para o pipe também.
        let _vigia = Vigia(parar);
        let mut leitor = Leitor::novo();
        loop {
            let amostra = leitor.amostra();
            if let Ok(mut u) = escrita.lock() {
                *u = amostra;
            }
            if parar.esperar(INTERVALO_MS) {
                return;
            }
        }
    });
    informar(SERVICE_RUNNING, 0);
    servir(
        NOME_CANAL,
        &|| ultima.lock().map(|u| u.clone()).unwrap_or_default(),
        parar,
        PRAZO_ESCRITA_MS,
    );
    let especifico = if leitura.join().is_ok() {
        0
    } else {
        ERRO_LEITURA
    };
    informar_com(SERVICE_STOPPED, 0, especifico);
}

/// Sinaliza a parada quando a thread de leitura termina em pânico.
struct Vigia(&'static Evento);

impl Drop for Vigia {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.sinalizar();
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn vigia_sinaliza_a_parada_so_no_panico() {
        let normal: &'static Evento = Box::leak(Box::new(Evento::novo().expect("evento")));
        std::thread::spawn(move || {
            let _vigia = Vigia(normal);
        })
        .join()
        .expect("thread");
        assert!(!normal.esperar(0), "fim normal não sinaliza");

        let panico: &'static Evento = Box::leak(Box::new(Evento::novo().expect("evento")));
        let r = std::thread::spawn(move || {
            let _vigia = Vigia(panico);
            panic!("leitura falhou");
        })
        .join();
        assert!(r.is_err());
        assert!(panico.esperar(0), "pânico sinaliza a parada");
    }
}
