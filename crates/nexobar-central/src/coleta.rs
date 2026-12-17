//! O laço do `atual` de uma máquina: uma thread por máquina, independente das outras.
//!
//! A cada `intervalos.atual_s`, `ssh <destino> atual` com prazo; envelope bom vira a leitura
//! da máquina (estado `conectado`). Falha (conexão recusada, prazo, envelope fora do formato) deixa a
//! máquina `desconectado` com o motivo curto, mantém a última leitura e tenta de novo: logo
//! depois, se ela estava conectada (falha passageira), ou em `nova_tentativa_s`. Nada acorda a
//! máquina.

use crate::config::{Config, Maquina, Tempos};
use crate::envelope::{self, Envelope, TAM_ENVELOPE};
use crate::guarda::Batida;
use crate::log::{agora, curto, registrar};
use crate::painel::{Estado, Painel, Situacao};
use crate::{ssh, work};
use nexobar_remotos::unico;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Prazo do `ssh -O exit`.
const PRAZO_ENCERRAR: Duration = Duration::from_secs(5);

/// O que todas as threads compartilham.
#[derive(Debug)]
pub(crate) struct Contexto {
    pub(crate) cfg: Config,
    pub(crate) t: Tempos,
    pub(crate) painel: Arc<Painel>,
    pub(crate) parar: Arc<AtomicBool>,
    /// Só teste: o laço `atual` desta máquina para de bater (cão de guarda).
    pub(crate) travar: Option<String>,
}

impl Contexto {
    pub(crate) fn parando(&self) -> bool {
        self.parar.load(Ordering::Relaxed)
    }

    /// Espera `total` em fatias que batem; `false` se pediram para parar.
    pub(crate) fn dormir(&self, batida: &Batida, total: Duration) -> bool {
        let fim = Instant::now() + total;
        loop {
            batida.bater();
            if self.parando() {
                return false;
            }
            let resta = fim.saturating_duration_since(Instant::now());
            if resta.is_zero() {
                return true;
            }
            std::thread::sleep(resta.min(Duration::from_millis(100)));
        }
    }
}

/// Uma máquina: a configuração e a situação que a coleta e o lote atualizam.
#[derive(Debug)]
pub(crate) struct Maq {
    pub(crate) cfg: Maquina,
    pub(crate) situacao: Mutex<Situacao>,
}

impl Maq {
    pub(crate) fn nova(cfg: Maquina, s: Situacao) -> Self {
        Self {
            cfg,
            situacao: Mutex::new(s),
        }
    }

    /// Aplica `f` à situação. Se `f` disser que mudou, sobe a versão e publica no painel.
    /// Devolve a cópia publicada.
    pub(crate) fn mudar(
        &self,
        painel: &Painel,
        f: impl FnOnce(&mut Situacao) -> bool,
    ) -> Option<Situacao> {
        let copia = {
            let mut s = self.situacao.lock().ok()?;
            if !f(&mut s) {
                return None;
            }
            s.versao += 1;
            s.clone()
        };
        painel.publicar(&self.cfg.nome, &copia);
        Some(copia)
    }

    pub(crate) fn estado(&self) -> Estado {
        self.situacao
            .lock()
            .map_or(Estado::Desconectado, |s| s.estado)
    }
}

/// Uma leitura do `atual`.
pub(crate) fn ler_atual(ctx: &Contexto, m: &Maquina, batida: &Batida) -> Result<Envelope, String> {
    let mut c = ssh::comando(&ctx.cfg, m, ctx.t.conexao, ctx.t.atual, "atual");
    let s = unico::executar(
        &mut c,
        None,
        TAM_ENVELOPE,
        ctx.t.prazo_atual,
        &envelope::completo,
        &mut || batida.bater(),
    )
    .map_err(|e| format!("ssh não iniciou ({:?})", e.kind()))?;
    if s.prazo_esgotado {
        return Err(format!(
            "sem resposta em {} s",
            ctx.t.prazo_atual.as_secs_f32()
        ));
    }
    if s.excedeu {
        return Err("resposta acima do limite do envelope".to_string());
    }
    if s.stdout.is_empty() {
        return Err(curto(&s.motivo()));
    }
    envelope::ler(&s.stdout).map_err(|e| {
        if s.codigo == Some(0) {
            e.texto().to_string()
        } else {
            curto(&format!("{} ({})", e.texto(), s.motivo()))
        }
    })
}

/// Derruba o master da máquina (ele pode estar preso numa conexão morta).
pub(crate) fn encerrar_master(ctx: &Contexto, m: &Maquina, batida: &Batida) {
    let mut c = ssh::encerrar_master(&ctx.cfg, m, ctx.t.conexao, ctx.t.atual);
    let _ = unico::executar(&mut c, None, 4096, PRAZO_ENCERRAR, &|_| false, &mut || {
        batida.bater();
    });
}

/// Aplica uma leitura boa. Devolve se o conteúdo mudou.
fn receber(ctx: &Contexto, maq: &Maq, env: Envelope) -> Option<Situacao> {
    let agora = agora();
    let nome = &maq.cfg.nome;
    let mut conectou = false;
    let mut conteudo_novo = false;
    let r = maq.mudar(&ctx.painel, |s| {
        let mut mudou = false;
        if s.estado != Estado::Conectado {
            s.estado = Estado::Conectado;
            s.desde = agora;
            conectou = true;
            mudou = true;
        }
        if s.erro.take().is_some() {
            mudou = true;
        }
        if s.antigo || s.pasta != Some(env.pasta) || s.arquivos.as_ref() != Some(&env.arquivos) {
            s.pasta = Some(env.pasta);
            s.arquivos = Some(env.arquivos);
            s.recebido = Some(agora);
            s.antigo = false;
            conteudo_novo = true;
            mudou = true;
        }
        mudou
    });
    if conectou {
        registrar(&format!("{nome}: conectado"));
    }
    if conteudo_novo { r } else { None }
}

/// Aplica uma falha. Devolve se a máquina estava conectada.
fn falhar(ctx: &Contexto, maq: &Maq, motivo: String) -> bool {
    let agora = agora();
    let mut estava = false;
    let mut caiu = false;
    maq.mudar(&ctx.painel, |s| {
        let mut mudou = false;
        if s.estado != Estado::Desconectado {
            estava = s.estado == Estado::Conectado;
            s.estado = Estado::Desconectado;
            s.desde = agora;
            caiu = true;
            mudou = true;
        }
        if s.erro.as_deref() != Some(motivo.as_str()) {
            s.erro = Some(motivo.clone());
            mudou = true;
        }
        mudou
    });
    if caiu {
        registrar(&format!("{}: desconectado: {motivo}", maq.cfg.nome));
    }
    estava
}

/// Grava a última leitura no `work`. Falha vira `gravacao` na situação e uma linha de log só
/// na mudança (disco cheio não enche o log a cada 5 s).
pub(crate) fn persistir(ctx: &Contexto, maq: &Maq, s: &Situacao) {
    let r = work::gravar(&ctx.cfg.work, &maq.cfg.nome, s)
        .map_err(|e| curto(&format!("work: {:?}", e.kind())));
    let erro = r.err();
    let mut mudou_erro = false;
    maq.mudar(&ctx.painel, |s| {
        if s.gravacao == erro {
            return false;
        }
        s.gravacao = erro.clone();
        mudou_erro = true;
        true
    });
    if mudou_erro {
        match &erro {
            Some(e) => registrar(&format!(
                "{}: falha ao gravar a última leitura: {e}",
                maq.cfg.nome
            )),
            None => registrar(&format!("{}: última leitura gravada de novo", maq.cfg.nome)),
        }
    }
}

/// O laço do `atual` da máquina. `uma_vez`: uma leitura (com gravação no `work`) e sai.
pub(crate) fn laco(ctx: &Contexto, maq: &Maq, batida: &Batida, uma_vez: bool) {
    if ctx.travar.as_deref() == Some(maq.cfg.nome.as_str()) {
        registrar(&format!(
            "{}: laço travado de propósito (teste)",
            maq.cfg.nome
        ));
        loop {
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    let mut ultima_gravacao: Option<Instant> = None;
    while !ctx.parando() {
        batida.bater();
        let inicio = Instant::now();
        let espera = match ler_atual(ctx, &maq.cfg, batida) {
            Ok(env) => {
                if let Some(s) = receber(ctx, maq, env)
                    && (uma_vez || ultima_gravacao.is_none_or(|t| t.elapsed() >= ctx.t.persistir))
                {
                    ultima_gravacao = Some(Instant::now());
                    persistir(ctx, maq, &s);
                }
                ctx.t.atual
            }
            Err(motivo) => {
                let estava = falhar(ctx, maq, motivo);
                encerrar_master(ctx, &maq.cfg, batida);
                if estava {
                    ctx.t.atual
                } else {
                    ctx.t.nova_tentativa
                }
            }
        };
        if uma_vez {
            return;
        }
        if !ctx.dormir(batida, espera.saturating_sub(inicio.elapsed())) {
            return;
        }
    }
}
