//! [`SensoresMacos`]: coleta as fontes do sistema (por `sys`) e entrega à montagem pura.
//!
//! Este arquivo não tem `unsafe`. A ordem das leituras e o prazo de 2,5 s do AppleSMC são os do
//! `HardwareSensorSystem.snapshot` do Swift.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use nexobar_motor::{Leitura, Sensores};

use super::chaves::modelo_do_hardware;
use super::montagem::{Coleta, Montador};
use super::registro::escolher;
use super::smc::{LeitorSmc, varrer};
use super::sys::iokit::{self, TransporteReal};
use super::sys::ioreport::Energia;
use super::sys::mach::{self, Host};
use super::sys::{metal, volume};

/// Prazo da varredura do AppleSMC; passado dele, as temperaturas da varredura são descartadas.
const PRAZO_SMC: Duration = Duration::from_millis(2500);
/// Prazo do `ps`. Passado dele, o processo é morto e o `top_cpu` fica ausente.
const PRAZO_PS: Duration = Duration::from_secs(5);

/// Sensores do macOS (CPU, memória, GPU, SSD, ventoinhas, temperaturas e os três processos que
/// mais usam CPU), sem root e sem processo auxiliar além do `ps`.
///
/// O estado entre chamadas (ticks de CPU, contadores do disco, amostra do IOReport) fica aqui:
/// a primeira leitura deixa `cpu.uso`, `ssd.ativo` e `gpu.watts` ausentes.
pub struct SensoresMacos {
    origem: Instant,
    host: Option<Host>,
    smc: LeitorSmc<TransporteReal>,
    energia: Option<Energia>,
    energia_aberta: bool,
    limite_gpu: Option<Option<f64>>,
    nome_cpu: Option<Option<String>>,
    ram_fisica: Option<Option<u64>>,
    montador: Montador,
}

impl std::fmt::Debug for SensoresMacos {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SensoresMacos")
            .field("host", &self.host.is_some())
            .field("ioreport", &self.energia.is_some())
            .finish_non_exhaustive()
    }
}

impl Default for SensoresMacos {
    fn default() -> Self {
        Self::novo()
    }
}

impl SensoresMacos {
    /// Abre as fontes. Nenhuma é obrigatória: o que não abrir deixa os campos ausentes, com
    /// `motivo` quando o contrato o prevê.
    pub fn novo() -> Self {
        Self {
            origem: Instant::now(),
            host: Host::novo(),
            smc: LeitorSmc::novo(TransporteReal::default()),
            energia: None,
            energia_aberta: false,
            limite_gpu: None,
            nome_cpu: None,
            ram_fisica: None,
            montador: Montador::novo(),
        }
    }

    fn coletar(&mut self) -> Coleta {
        let inicio = Instant::now();
        let nome_cpu = self.nome_cpu.get_or_insert_with(mach::nome_cpu).clone();
        let ram_fisica = *self.ram_fisica.get_or_insert_with(mach::memoria_fisica);
        let aceleradores = iokit::aceleradores();
        let modelos: Vec<String> = aceleradores
            .iter()
            .filter_map(|a| a.modelo.clone())
            .collect();
        let modelo = modelo_do_hardware(nome_cpu.as_deref(), &modelos);
        let smc = varrer(&mut self.smc, &modelo, &mut || {
            inicio.elapsed() >= PRAZO_SMC
        });
        if !self.energia_aberta {
            self.energia_aberta = true;
            self.energia = Energia::abrir();
        }
        let watts_gpu = self.energia.as_mut().and_then(Energia::watts);
        let limite_gpu_mib = *self.limite_gpu.get_or_insert_with(metal::limite_mib);
        let memoria = match (&self.host, ram_fisica) {
            (Some(h), Some(total)) => h.memoria(total),
            _ => None,
        };
        Coleta {
            monotono_s: self.origem.elapsed().as_secs_f64(),
            nome_cpu,
            ticks_cpu: self.host.as_ref().and_then(Host::ticks_cpu),
            carga_1min: mach::carga_1min(),
            memoria,
            ram_fisica_bytes: ram_fisica,
            swap_usado_bytes: mach::swap_usado(),
            aceleradores,
            modelo,
            smc,
            watts_gpu,
            limite_gpu_mib,
            disco: escolher(iokit::blocos()),
            livre_bytes: volume::livre_bytes(),
            ps: rodar_ps(),
            uptime_s: mach::uptime_s(),
        }
    }
}

impl Sensores for SensoresMacos {
    fn ler(&mut self) -> Leitura {
        let coleta = self.coletar();
        self.montador.montar(&coleta)
    }
}

/// `ps -Aceo pid=,pcpu=,rss=,comm=`, com prazo. A saída é lida por outra thread para o pipe não
/// encher e travar o `ps`.
fn rodar_ps() -> Option<String> {
    let mut filho = Command::new("/bin/ps")
        .args(["-Aceo", "pid=,pcpu=,rss=,comm="])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut saida = filho.stdout.take()?;
    let leitor = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        saida.read_to_end(&mut bytes).ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    });
    let limite = Instant::now() + PRAZO_PS;
    let status = loop {
        match filho.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() < limite => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = filho.kill();
                let _ = filho.wait();
                return None;
            }
        }
    };
    let texto = leitor.join().ok()??;
    status.success().then_some(texto)
}
