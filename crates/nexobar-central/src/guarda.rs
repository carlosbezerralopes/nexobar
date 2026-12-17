//! Cão de guarda: cada laço (coleta, lote, accept e workers do HTTP) bate num relógio próprio.
//! Um relógio parado por mais que o prazo encerra o processo (código 70, `EX_SOFTWARE`): o
//! `restart: always` do container sobe de novo. Um processo travado pela metade não serve a
//! ninguém, e o `healthcheck` do Docker só marca `unhealthy`, sem reiniciar.
//!
//! O batimento vem do próprio laço, nunca de uma thread auxiliar: a espera longa (o `rsync` do
//! lote, o intervalo de 60 s) é feita em fatias que batem.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Código de saída do cão de guarda.
pub const SAIDA_TRAVADO: i32 = 70;

/// Relógio de um laço. Solto (`Drop`), sai da vigilância.
#[derive(Debug)]
pub struct Batida {
    ultimo: Arc<AtomicU64>,
    inicio: Instant,
}

impl Batida {
    /// Registra que o laço está vivo.
    pub fn bater(&self) {
        self.ultimo.store(ms(self.inicio.elapsed()) + 1, Ordering::Relaxed);
    }
}

impl Drop for Batida {
    fn drop(&mut self) {
        self.ultimo.store(0, Ordering::Relaxed);
    }
}

fn ms(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX - 1)
}

/// Os relógios em vigilância.
#[derive(Debug)]
pub struct Guarda {
    inicio: Instant,
    relogios: Mutex<Vec<(String, Arc<AtomicU64>)>>,
}

impl Default for Guarda {
    fn default() -> Self {
        Self::nova()
    }
}

impl Guarda {
    pub fn nova() -> Self {
        Self {
            inicio: Instant::now(),
            relogios: Mutex::new(Vec::new()),
        }
    }

    /// Relógio novo, já batido.
    pub fn registrar(&self, nome: &str) -> Batida {
        let ultimo = Arc::new(AtomicU64::new(0));
        if let Ok(mut r) = self.relogios.lock() {
            r.push((nome.to_string(), Arc::clone(&ultimo)));
        }
        let b = Batida {
            ultimo,
            inicio: self.inicio,
        };
        b.bater();
        b
    }

    /// O primeiro relógio ativo sem batida há mais de `prazo`.
    pub fn vencido(&self, prazo: Duration) -> Option<String> {
        let agora = ms(self.inicio.elapsed()) + 1;
        let limite = ms(prazo);
        let r = self.relogios.lock().ok()?;
        r.iter()
            .find(|(_, u)| {
                let u = u.load(Ordering::Relaxed);
                u != 0 && agora.saturating_sub(u) > limite
            })
            .map(|(n, _)| n.clone())
    }

    /// Thread que confere os relógios e chama `ao_vencer` com o nome do laço parado. Sai
    /// quando `parar` fica verdadeiro.
    pub fn vigiar(
        self: &Arc<Self>,
        prazo: Duration,
        parar: Arc<AtomicBool>,
        ao_vencer: Arc<dyn Fn(&str) + Send + Sync>,
    ) -> std::io::Result<JoinHandle<()>> {
        let g = Arc::clone(self);
        let passo = (prazo / 4).clamp(Duration::from_millis(20), Duration::from_secs(1));
        std::thread::Builder::new()
            .name("guarda".to_string())
            .stack_size(128 * 1024)
            .spawn(move || {
                while !parar.load(Ordering::Relaxed) {
                    if let Some(nome) = g.vencido(prazo) {
                        ao_vencer(&nome);
                        return;
                    }
                    std::thread::sleep(passo);
                }
            })
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn relogio_parado_vence_e_solto_nao_conta() {
        let g = Arc::new(Guarda::nova());
        let a = g.registrar("a");
        let b = g.registrar("b");
        std::thread::sleep(Duration::from_millis(60));
        a.bater();
        assert_eq!(g.vencido(Duration::from_millis(40)).as_deref(), Some("b"));
        drop(b);
        assert_eq!(g.vencido(Duration::from_millis(40)), None);
    }

    #[test]
    fn vigia_chama_ao_vencer() {
        let g = Arc::new(Guarda::nova());
        let _parado = g.registrar("parado");
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = Mutex::new(tx);
        let t = g
            .vigiar(
                Duration::from_millis(50),
                Arc::new(AtomicBool::new(false)),
                Arc::new(move |n: &str| {
                    let _ = tx.lock().unwrap().send(n.to_string());
                }),
            )
            .unwrap();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            "parado"
        );
        t.join().unwrap();
    }
}
