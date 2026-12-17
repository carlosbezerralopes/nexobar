//! Modo `central` do NexoBar Telemetria (`docs/SERVICO-TELEMETRIA.md`, seção 11; plano N4).
//!
//! ```text
//! nexobar central [--config <arquivo>] [--uma-vez]
//! nexobar central --saude [--config <arquivo>]
//! nexobar central --versao
//! ```
//!
//! Roda no NAS. Busca a telemetria de cada máquina pelo perfil SSH `telemetria` (verbos `atual`,
//! `lote` e `confirmar` do script de entrega), guarda a última leitura no `work` e o histórico
//! no `storage`, e serve uma API HTTP só de leitura.
//!
//! Só em Unix: usa `ControlMaster` do OpenSSH, `rsync` e caminhos POSIX. O crate compila no
//! Windows (o `cargo clippy --workspace` o cobre), mas o `nexobar` do Windows não o inclui e os
//! testes de `config`, `ssh` e da gravação do lote são só Unix.
//!
//! Threads: por máquina, uma do `atual` e uma do `lote` (independentes entre si e das outras
//! máquinas); o accept do HTTP e um pool fixo; o cão de guarda. Todas batem no cão de guarda;
//! 60 s sem batida de qualquer uma encerra o processo com o código 70.
//!
//! `--saude` é o `healthcheck` do container: pede `GET /v1/saude` ao central já no ar (módulo
//! [`saude`]). `--versao` imprime a versão do binário (a tag da imagem do NAS é a mesma).
//!
//! Códigos de saída: 0 ok (`--uma-vez`: todas as máquinas responderam; `--saude`: `200` com
//! `"ok":true`), 1 falha de E/S, máquina sem resposta no `--uma-vez` ou central sem saúde no
//! `--saude`, 2 uso ou configuração inválida, 70 cão de guarda.

#![forbid(unsafe_code)]

pub mod cidr;
mod coleta;
pub mod config;
pub mod envelope;
pub mod guarda;
pub mod http;
mod log;
mod lote;
pub mod painel;
pub mod saude;
mod ssh;
pub mod work;

use crate::coleta::{Contexto, Maq};
use crate::config::{Config, Tempos};
use crate::guarda::{Guarda, SAIDA_TRAVADO};
use crate::painel::{Painel, Situacao};
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

const USO: &str = "uso: nexobar central [--config <arquivo>] [--uma-vez]
       nexobar central --saude [--config <arquivo>]
       nexobar central --versao";

/// Versão do binário. O build de release injeta `NEXOBAR_VERSAO` (a mesma do `nexobar`); sem
/// ela, vale a do crate (`0.0.0`, build de desenvolvimento).
pub const VERSAO: &str = match option_env!("NEXOBAR_VERSAO") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

/// Pilha das threads do central (o JSON mais fundo cabe com folga).
const PILHA: usize = 512 * 1024;

/// O que o binário e os testes ajustam fora da configuração.
pub struct Ajustes {
    pub tempos: Tempos,
    /// Loopback sempre passa no HTTP. Só os testes desligam.
    pub loopback: bool,
    /// Só teste: o laço `atual` desta máquina para de bater.
    pub travar: Option<String>,
    /// Chamado pelo cão de guarda com o nome do laço parado. O binário registra e sai com 70.
    pub ao_vencer: Arc<dyn Fn(&str) + Send + Sync>,
}

impl std::fmt::Debug for Ajustes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ajustes")
            .field("tempos", &self.tempos)
            .field("loopback", &self.loopback)
            .field("travar", &self.travar)
            .finish_non_exhaustive()
    }
}

impl Ajustes {
    /// Os ajustes de produção para `cfg`.
    pub fn de(cfg: &Config) -> Self {
        Self {
            tempos: Tempos::de(cfg),
            loopback: true,
            travar: None,
            ao_vencer: Arc::new(|nome: &str| {
                log::registrar(&format!(
                    "cão de guarda: o laço {nome} parou de bater; saindo com {SAIDA_TRAVADO}"
                ));
                std::process::exit(SAIDA_TRAVADO);
            }),
        }
    }
}

/// O central em andamento.
#[derive(Debug)]
pub struct Central {
    endereco: SocketAddr,
    parar: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    painel: Arc<Painel>,
}

fn preparar(cfg: Config, aj: &Ajustes) -> std::io::Result<(Arc<Contexto>, Vec<Arc<Maq>>)> {
    let agora = log::agora();
    nexobar_armazem::pastas::criar_pasta(&cfg.work)?;
    nexobar_armazem::pastas::criar_pasta(&cfg.storage)?;
    nexobar_armazem::pastas::criar_pasta(&cfg.sockets)?;
    let mut iniciais = Vec::new();
    for m in &cfg.maquinas {
        let s =
            work::carregar(&cfg.work, &m.nome, agora).unwrap_or_else(|| Situacao::inicial(agora));
        if s.antigo {
            log::registrar(&format!(
                "{}: última leitura carregada do work (antiga)",
                m.nome
            ));
        }
        iniciais.push((m.nome.clone(), s));
    }
    let painel = Arc::new(Painel::novo(agora, &iniciais));
    let maqs = cfg
        .maquinas
        .iter()
        .zip(iniciais)
        .map(|(m, (_, s))| Arc::new(Maq::nova(m.clone(), s)))
        .collect();
    let ctx = Arc::new(Contexto {
        cfg,
        t: aj.tempos,
        painel,
        parar: Arc::new(AtomicBool::new(false)),
        travar: aj.travar.clone(),
    });
    Ok((ctx, maqs))
}

fn lancar(nome: String, f: impl FnOnce() + Send + 'static) -> std::io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name(nome)
        .stack_size(PILHA)
        .spawn(f)
}

impl Central {
    /// Carrega o `work`, abre o HTTP e sobe as threads.
    pub fn iniciar(cfg: Config, aj: Ajustes) -> std::io::Result<Self> {
        let escuta = cfg.escuta;
        let acesso = http::Acesso {
            faixas: cfg.clientes.clone(),
            loopback: aj.loopback,
        };
        let (ctx, maqs) = preparar(cfg, &aj)?;
        let listener = TcpListener::bind(escuta)?;
        let endereco = listener.local_addr()?;
        let guarda = Arc::new(Guarda::nova());
        let mut threads = http::iniciar(
            listener,
            Arc::clone(&ctx.painel),
            acesso,
            &guarda,
            Arc::clone(&ctx.parar),
        )?;
        for maq in maqs {
            let nome = maq.cfg.nome.clone();
            let (c, m) = (Arc::clone(&ctx), Arc::clone(&maq));
            let b = guarda.registrar(&format!("atual-{nome}"));
            threads.push(lancar(format!("atual-{nome}"), move || {
                coleta::laco(&c, &m, &b, false);
            })?);
            if maq.cfg.lote {
                let (c, m) = (Arc::clone(&ctx), Arc::clone(&maq));
                let b = guarda.registrar(&format!("lote-{nome}"));
                threads.push(lancar(format!("lote-{nome}"), move || {
                    lote::laco(&c, &m, &b, false);
                })?);
            }
        }
        threads.push(guarda.vigiar(
            aj.tempos.guarda,
            Arc::clone(&ctx.parar),
            Arc::clone(&aj.ao_vencer),
        )?);
        log::registrar(&format!(
            "no ar em {endereco}, {} máquinas",
            ctx.cfg.maquinas.len()
        ));
        Ok(Self {
            endereco,
            parar: Arc::clone(&ctx.parar),
            threads,
            painel: Arc::clone(&ctx.painel),
        })
    }

    /// Endereço real do HTTP (útil com a porta 0).
    pub fn endereco(&self) -> SocketAddr {
        self.endereco
    }

    /// As respostas da API, para os testes.
    pub fn painel(&self) -> &Painel {
        &self.painel
    }

    /// Para tudo e espera as threads.
    pub fn parar(mut self) {
        self.parar.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// Uma rodada: um `atual` e um `lote` (se a máquina respondeu) por máquina, em paralelo, com a
/// última leitura gravada no `work`; no fim, derruba os masters do `ssh`. Devolve se todas responderam e o corpo de `/v1/maquinas`.
pub fn uma_vez(cfg: Config, aj: Ajustes) -> std::io::Result<(bool, Vec<u8>)> {
    let (ctx, maqs) = preparar(cfg, &aj)?;
    let guarda = Arc::new(Guarda::nova());
    let mut threads = Vec::new();
    for maq in &maqs {
        let nome = maq.cfg.nome.clone();
        let (c, m) = (Arc::clone(&ctx), Arc::clone(maq));
        let b = guarda.registrar(&format!("maquina-{nome}"));
        threads.push(lancar(format!("maquina-{nome}"), move || {
            coleta::laco(&c, &m, &b, true);
            if m.cfg.lote {
                lote::laco(&c, &m, &b, true);
            }
        })?);
    }
    let vigia = guarda.vigiar(
        aj.tempos.guarda,
        Arc::clone(&ctx.parar),
        Arc::clone(&aj.ao_vencer),
    )?;
    for t in threads {
        let _ = t.join();
    }
    // O master do `ControlPersist` não deve sobrar depois de uma rodada avulsa.
    let b = guarda.registrar("encerrar");
    for m in &maqs {
        coleta::encerrar_master(&ctx, &m.cfg, &b);
    }
    drop(b);
    ctx.parar.store(true, Ordering::Relaxed);
    let _ = vigia.join();
    let todas = maqs.iter().all(|m| m.estado() == painel::Estado::Conectado);
    Ok((todas, ctx.painel.lista().corpo.clone()))
}

/// Caminho padrão da configuração: `<pasta de configuração do NexoBar>/central.json`.
fn config_padrao() -> Option<PathBuf> {
    nexobar_armazem::pastas::Pastas::do_ambiente().map(|p| p.config.join("central.json"))
}

/// `nexobar central`. Não lê variável de ambiente: o binário de produção só se ajusta pela
/// configuração.
pub fn executar(args: &[String]) -> ExitCode {
    executar_com(args, |_| {})
}

/// [`executar`] com um retoque dos [`Ajustes`] antes de subir. Só os binários de teste do crate
/// o usam (`tests/auxiliar/central_teste.rs`, para o prazo curto do cão de guarda e o laço
/// travado de propósito); o `nexobar` chama [`executar`].
pub fn executar_com(args: &[String], retocar: impl FnOnce(&mut Ajustes)) -> ExitCode {
    if args.len() == 1 && args[0] == "--versao" {
        println!("nexobar {VERSAO}");
        return ExitCode::SUCCESS;
    }
    let (mut caminho, mut so_uma, mut so_saude) = (None, false, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--uma-vez" => so_uma = true,
            "--saude" => so_saude = true,
            "--config" => match it.next() {
                Some(c) => caminho = Some(PathBuf::from(c)),
                None => {
                    eprintln!("{USO}");
                    return ExitCode::from(2);
                }
            },
            _ => {
                eprintln!("{USO}");
                return ExitCode::from(2);
            }
        }
    }
    if so_uma && so_saude {
        eprintln!("{USO}");
        return ExitCode::from(2);
    }
    let Some(caminho) = caminho.or_else(config_padrao) else {
        eprintln!("nexobar central: sem --config e sem pasta de configuração (defina HOME)");
        return ExitCode::from(2);
    };
    let bytes = match nexobar_armazem::atomico::ler_limitado(&caminho, config::TAM_CONFIG as usize)
    {
        Ok(b) => b,
        Err(e) => {
            eprintln!(
                "nexobar central: {} ilegível ({:?})",
                caminho.display(),
                e.kind()
            );
            return ExitCode::from(2);
        }
    };
    let cfg = match config::ler(&bytes) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("nexobar central: {}: {e}", caminho.display());
            return ExitCode::from(2);
        }
    };
    if so_saude {
        return match saude::consultar(cfg.escuta, saude::PRAZO) {
            Ok(corpo) => {
                use std::io::Write;
                let _ = std::io::stdout().write_all(&corpo);
                ExitCode::SUCCESS
            }
            Err(motivo) => {
                eprintln!("nexobar central --saude: {motivo}");
                ExitCode::FAILURE
            }
        };
    }
    // Panic em qualquer thread derruba o processo inteiro: o container reinicia, em vez de
    // seguir com um laço morto. O build da imagem usa ainda o perfil `central` (panic = "abort").
    let padrao = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        padrao(info);
        std::process::abort();
    }));
    let mut aj = Ajustes::de(&cfg);
    retocar(&mut aj);
    if so_uma {
        return match uma_vez(cfg, aj) {
            Ok((todas, lista)) => {
                use std::io::Write;
                let _ = std::io::stdout().write_all(&lista);
                if todas {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                }
            }
            Err(e) => {
                eprintln!("nexobar central: {:?}", e.kind());
                ExitCode::FAILURE
            }
        };
    }
    match Central::iniciar(cfg, aj) {
        Ok(c) => {
            // Roda até o processo ser encerrado (sinal) ou o cão de guarda sair com 70.
            loop {
                std::thread::park();
                if c.parar.load(Ordering::Relaxed) {
                    break;
                }
            }
            c.parar();
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("nexobar central: não subiu ({e})");
            ExitCode::FAILURE
        }
    }
}
