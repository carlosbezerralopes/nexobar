//! O laço do `lote` de uma máquina: histórico e OTel fechados para o `storage`.
//!
//! 1. `rsync -rt --rsync-path=lote -e "<ssh>" <destino>: <storage>/.recebendo/<máquina>/`
//!    (saída 24, arquivo que sumiu na origem, conta como sucesso).
//! 2. Só arquivo regular com nome `AAAA-MM-DD.jsonl` ou `otel-AAAA-MM-DD.jsonl` segue; o resto é
//!    descartado com a pasta temporária.
//! 3. Cada arquivo vai a `<storage>/<máquina>/telemetria/` ou `.../otel/` por `fsync` e `rename`
//!    (mesmo sistema de arquivos), com `fsync` da pasta. Destino já existente com o mesmo
//!    SHA-256 conta como gravado; com outro SHA-256, fica como está e não é confirmado.
//! 4. O SHA-256 é relido do arquivo já no destino, e só essas linhas vão ao `confirmar`, em
//!    blocos de até 1000. O stdin fecha depois das linhas: o script lê até o EOF antes de
//!    responder (stdin aberto custa 30 s e a resposta `tempo`). A máquina apaga a origem 2 dias
//!    depois da confirmação; por isso nada que não foi gravado é confirmado.
//!
//! O laço só chama a máquina quando o `atual` dela está `conectado` (nada acorda máquina),
//! roda a cada `intervalos.lote_s` e, em falha, tenta de novo com espera dobrando a partir de
//! `nova_tentativa_s`. A retenção do `storage` roda a cada hora.

use crate::coleta::{Contexto, Maq};
use crate::guarda::Batida;
use crate::log::{agora, curto, registrar};
use crate::painel::{Estado, ResumoLote};
use crate::ssh;
use nexobar_armazem::data::Data;
use nexobar_armazem::pastas::criar_pasta;
use nexobar_remotos::unico;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// Linhas por chamada do `confirmar` (o script aceita até 1000 e 128 KiB).
const CONFIRMAR_BLOCO: usize = 1000;

/// Intervalo da retenção.
const RETENCAO_CADA: Duration = Duration::from_secs(3600);

/// Pasta temporária do `rsync`, dentro do `storage` (mesmo sistema de arquivos do destino).
pub(crate) fn pasta_recebendo(storage: &Path, nome: &str) -> PathBuf {
    storage.join(".recebendo").join(nome)
}

/// `AAAA-MM-DD.jsonl` (telemetria) ou `otel-AAAA-MM-DD.jsonl` (OTel). Outro nome: `None`.
pub(crate) fn classificar(nome: &str) -> Option<(&'static str, Data)> {
    let (sub, resto) = match nome.strip_prefix("otel-") {
        Some(r) => ("otel", r),
        None => ("telemetria", nome),
    };
    let dia = Data::de_texto(resto.strip_suffix(".jsonl")?)?;
    Some((sub, dia))
}

fn sha256(caminho: &Path, batida: &Batida) -> io::Result<String> {
    let mut f = File::open(caminho)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        batida.bater();
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(unix)]
fn restringir(caminho: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(caminho, fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn restringir(_: &Path) -> io::Result<()> {
    Ok(())
}

/// `fsync` da pasta, para o `rename` sobreviver a queda de energia (no Windows não há).
fn sincronizar_pasta(pasta: &Path) -> io::Result<()> {
    if cfg!(unix) {
        File::open(pasta)?.sync_all()
    } else {
        Ok(())
    }
}

/// Um arquivo recebido que entrou (ou já estava) no `storage`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Gravado {
    pub(crate) nome: String,
    pub(crate) sha: String,
}

/// Move `origem` para `destino` sem sobrescrever. `Ok(Some)`: gravado ou já presente igual.
/// `Ok(None)`: destino diferente, não confirmar.
fn instalar(
    origem: &Path,
    pasta: &Path,
    nome: &str,
    batida: &Batida,
) -> io::Result<Option<String>> {
    criar_pasta(pasta)?;
    let destino = pasta.join(nome);
    match fs::symlink_metadata(&destino) {
        Ok(m) if m.is_file() => {
            let ja = sha256(&destino, batida)?;
            let novo = sha256(origem, batida)?;
            let _ = fs::remove_file(origem);
            return Ok((ja == novo).then_some(ja));
        }
        Ok(_) => return Err(io::Error::other("destino não é arquivo regular")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    restringir(origem)?;
    File::open(origem)?.sync_all()?;
    fs::rename(origem, &destino)?;
    sincronizar_pasta(pasta)?;
    sha256(&destino, batida).map(Some)
}

/// Resultado de um `lote`.
#[derive(Debug, Default)]
pub(crate) struct Rodada {
    pub(crate) gravados: Vec<Gravado>,
    pub(crate) falhas: Vec<String>,
    pub(crate) confirmados: usize,
}

/// Passo 2 e 3: os arquivos da pasta temporária para o destino definitivo.
pub(crate) fn gravar_recebidos(
    recebendo: &Path,
    maquina: &Path,
    batida: &Batida,
) -> io::Result<(Vec<Gravado>, Vec<String>)> {
    let mut nomes: Vec<String> = Vec::new();
    for e in fs::read_dir(recebendo)? {
        let e = e?;
        let Ok(nome) = e.file_name().into_string() else {
            continue;
        };
        if classificar(&nome).is_some() && e.file_type().is_ok_and(|t| t.is_file()) {
            nomes.push(nome);
        }
    }
    nomes.sort();
    let (mut gravados, mut falhas) = (Vec::new(), Vec::new());
    for nome in nomes {
        batida.bater();
        let Some((sub, _)) = classificar(&nome) else {
            continue;
        };
        match instalar(&recebendo.join(&nome), &maquina.join(sub), &nome, batida) {
            Ok(Some(sha)) => gravados.push(Gravado { nome, sha }),
            Ok(None) => falhas.push(format!("{nome}: já gravado com outro conteúdo")),
            Err(e) => falhas.push(format!("{nome}: {:?}", e.kind())),
        }
    }
    Ok((gravados, falhas))
}

/// Linhas do `confirmar` para os gravados.
pub(crate) fn linhas_confirmar(g: &[Gravado]) -> Vec<u8> {
    let mut b = Vec::with_capacity(g.len() * 90);
    for x in g {
        b.extend_from_slice(format!("{}  {}\n", x.sha, x.nome).as_bytes());
    }
    b
}

/// Conta os `ok` da resposta do `confirmar`; o resto vai a `outros`.
pub(crate) fn ler_resposta(saida: &[u8], outros: &mut Vec<String>) -> usize {
    let mut ok = 0;
    for l in String::from_utf8_lossy(saida).lines() {
        if l.starts_with("ok ") {
            ok += 1;
        } else if !l.is_empty() {
            outros.push(curto(&format!("confirmar: {l}")));
        }
    }
    ok
}

fn rsync(
    ctx: &Contexto,
    maq: &Maq,
    recebendo: &Path,
    prazo: Duration,
    batida: &Batida,
) -> Result<(), String> {
    let m = &maq.cfg;
    let mut c = Command::new(&ctx.cfg.rsync);
    c.arg("-rt")
        .arg("--timeout=120")
        .arg("--rsync-path=lote")
        .arg("-e")
        .arg(ssh::texto_e(&ctx.cfg, m, ctx.t.conexao, ctx.t.atual))
        .arg(format!("{}:", m.destino))
        .arg(format!("{}/", recebendo.to_string_lossy()))
        .env("WORKER_NAO_ACORDAR", "1");
    let s = unico::executar(&mut c, None, 1024 * 1024, prazo, &|_| false, &mut || {
        batida.bater()
    })
    .map_err(|e| format!("rsync não iniciou ({:?})", e.kind()))?;
    if s.prazo_esgotado {
        return Err("rsync sem fim no prazo".to_string());
    }
    match s.codigo {
        Some(0 | 24) => Ok(()),
        _ => Err(curto(&format!("rsync: {}", s.motivo()))),
    }
}

fn confirmar(
    ctx: &Contexto,
    maq: &Maq,
    g: &[Gravado],
    prazo: Duration,
    batida: &Batida,
    outros: &mut Vec<String>,
) -> Result<usize, String> {
    let mut ok = 0;
    for bloco in g.chunks(CONFIRMAR_BLOCO) {
        let mut c = ssh::comando(&ctx.cfg, &maq.cfg, ctx.t.conexao, ctx.t.atual, "confirmar");
        let s = unico::executar(
            &mut c,
            Some(linhas_confirmar(bloco)),
            256 * 1024,
            prazo.max(Duration::from_secs(5)),
            &|_| false,
            &mut || batida.bater(),
        )
        .map_err(|e| format!("ssh não iniciou ({:?})", e.kind()))?;
        if s.prazo_esgotado || s.codigo != Some(0) {
            return Err(curto(&format!("confirmar: {}", s.motivo())));
        }
        ok += ler_resposta(&s.stdout, outros);
    }
    Ok(ok)
}

/// Um `lote` completo da máquina.
pub(crate) fn rodar(ctx: &Contexto, maq: &Maq, batida: &Batida) -> Result<Rodada, String> {
    let inicio = Instant::now();
    let resta = || ctx.t.prazo_lote.saturating_sub(inicio.elapsed());
    let recebendo = pasta_recebendo(&ctx.cfg.storage, &maq.cfg.nome);
    let _ = fs::remove_dir_all(&recebendo);
    criar_pasta(&recebendo).map_err(|e| format!("storage: {:?}", e.kind()))?;
    let r = (|| {
        rsync(ctx, maq, &recebendo, resta(), batida)?;
        let (gravados, mut falhas) =
            gravar_recebidos(&recebendo, &ctx.cfg.storage.join(&maq.cfg.nome), batida)
                .map_err(|e| format!("storage: {:?}", e.kind()))?;
        let confirmados = if gravados.is_empty() {
            0
        } else {
            confirmar(ctx, maq, &gravados, resta(), batida, &mut falhas)?
        };
        Ok(Rodada {
            gravados,
            falhas,
            confirmados,
        })
    })();
    let _ = fs::remove_dir_all(&recebendo);
    r
}

/// Apaga do `storage/<máquina>/` o histórico e o OTel com data no nome a mais de `dias` de
/// `hoje`. Vale o dia do nome, não o `mtime`.
pub(crate) fn reter(maquina: &Path, hoje: &Data, dias: i64) -> usize {
    let mut n = 0;
    for sub in ["telemetria", "otel"] {
        let Ok(entradas) = fs::read_dir(maquina.join(sub)) else {
            continue;
        };
        for e in entradas.flatten() {
            let Ok(nome) = e.file_name().into_string() else {
                continue;
            };
            let Some((s, dia)) = classificar(&nome) else {
                continue;
            };
            if s == sub
                && hoje.dias() - dia.dias() > dias
                && e.file_type().is_ok_and(|t| t.is_file())
                && fs::remove_file(e.path()).is_ok()
            {
                n += 1;
            }
        }
    }
    n
}

/// O laço do `lote`. `uma_vez`: um `lote` se a máquina estiver conectada, e sai.
pub(crate) fn laco(ctx: &Contexto, maq: &Maq, batida: &Batida, uma_vez: bool) {
    let nome = &maq.cfg.nome;
    let mut proximo = Instant::now()
        + if uma_vez {
            Duration::ZERO
        } else {
            ctx.t.primeiro_lote
        };
    let mut falhas_seguidas: u32 = 0;
    let mut ultima_retencao: Option<Instant> = None;
    while !ctx.parando() {
        batida.bater();
        if !uma_vez && ultima_retencao.is_none_or(|t| t.elapsed() >= RETENCAO_CADA) {
            ultima_retencao = Some(Instant::now());
            let n = reter(
                &ctx.cfg.storage.join(nome),
                &Data::de_epoch_utc(agora()),
                ctx.cfg.retencao_dias,
            );
            if n > 0 {
                registrar(&format!("{nome}: retenção apagou {n} arquivos do storage"));
            }
        }
        let espera = proximo.saturating_duration_since(Instant::now());
        if !espera.is_zero() {
            if !ctx.dormir(batida, espera.min(Duration::from_secs(1))) {
                return;
            }
            continue;
        }
        if maq.estado() != Estado::Conectado {
            if uma_vez {
                return;
            }
            proximo = Instant::now() + ctx.t.nova_tentativa;
            continue;
        }
        let r = rodar(ctx, maq, batida);
        let fim = agora();
        let resumo = match &r {
            Ok(x) => {
                falhas_seguidas = 0;
                proximo = Instant::now() + ctx.t.lote;
                let erro = (!x.falhas.is_empty()).then(|| curto(&x.falhas.join("; ")));
                registrar(&format!(
                    "{nome}: lote gravou {}, confirmou {}{}",
                    x.gravados.len(),
                    x.confirmados,
                    erro.as_deref()
                        .map(|e| format!("; {e}"))
                        .unwrap_or_default()
                ));
                ResumoLote {
                    fim,
                    ok: erro.is_none(),
                    gravados: x.gravados.len(),
                    confirmados: x.confirmados,
                    erro,
                }
            }
            Err(e) => {
                falhas_seguidas = falhas_seguidas.saturating_add(1);
                let fator = 1u32 << (falhas_seguidas - 1).min(10);
                proximo = Instant::now() + (ctx.t.nova_tentativa * fator).min(ctx.t.lote);
                registrar(&format!("{nome}: lote falhou: {e}"));
                ResumoLote {
                    fim,
                    ok: false,
                    gravados: 0,
                    confirmados: 0,
                    erro: Some(e.clone()),
                }
            }
        };
        maq.mudar(&ctx.painel, |s| {
            s.lote = Some(resumo);
            true
        });
        if uma_vez {
            return;
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn nomes() {
        assert_eq!(classificar("2026-12-14.jsonl").unwrap().0, "telemetria");
        assert_eq!(classificar("otel-2026-12-14.jsonl").unwrap().0, "otel");
        for ruim in [
            "2026-12-14.json",
            "otel-2026-13-01.jsonl",
            "x2026-12-14.jsonl",
            "../2026-12-14.jsonl",
            "otel-otel-2026-12-14.jsonl",
            ".2026-12-14.jsonl",
        ] {
            assert!(classificar(ruim).is_none(), "{ruim}");
        }
    }

    #[test]
    fn resposta_do_confirmar() {
        let mut outros = Vec::new();
        let n = ler_resposta(
            b"ok 2026-12-01.jsonl\ndiverge 2026-12-02.jsonl\nok otel-2026-12-01.jsonl\ninvalido 4\nlimite\ntempo\n",
            &mut outros,
        );
        assert_eq!(n, 2);
        assert_eq!(outros.len(), 4);
        let g = [Gravado {
            nome: "2026-12-01.jsonl".into(),
            sha: "a".repeat(64),
        }];
        assert_eq!(
            linhas_confirmar(&g),
            format!("{}  2026-12-01.jsonl\n", "a".repeat(64)).into_bytes()
        );
    }

    #[test]
    fn retencao_pelo_nome() {
        let raiz = std::env::temp_dir().join(format!("nexobar-central-ret-{}", std::process::id()));
        let _ = fs::remove_dir_all(&raiz);
        for (sub, nome) in [
            ("telemetria", "2026-01-01.jsonl"),
            ("telemetria", "2026-12-01.jsonl"),
            ("telemetria", "nota.txt"),
            ("otel", "otel-2026-01-01.jsonl"),
            ("otel", "otel-2026-12-10.jsonl"),
            ("otel", "2026-01-01.jsonl"),
        ] {
            fs::create_dir_all(raiz.join(sub)).unwrap();
            fs::write(raiz.join(sub).join(nome), b"x").unwrap();
        }
        let n = reter(&raiz, &Data::nova(2026, 12, 14).unwrap(), 30);
        assert_eq!(n, 2);
        assert!(raiz.join("telemetria/2026-12-01.jsonl").exists());
        assert!(raiz.join("telemetria/nota.txt").exists());
        assert!(raiz.join("otel/otel-2026-12-10.jsonl").exists());
        // Nome de telemetria dentro de otel/ não é desta pasta: fica.
        assert!(raiz.join("otel/2026-01-01.jsonl").exists());
        let _ = fs::remove_dir_all(&raiz);
    }

    // No Windows, `File::open(origem)?.sync_all()` (FlushFileBuffers num handle só de leitura)
    // dá PermissionDenied: o central só roda em Unix, então o teste também.
    #[cfg(unix)]
    #[test]
    fn grava_so_nomes_validos_e_nao_sobrescreve() {
        let raiz =
            std::env::temp_dir().join(format!("nexobar-central-grav-{}", std::process::id()));
        let _ = fs::remove_dir_all(&raiz);
        let rec = raiz.join("rec");
        let maq = raiz.join("maq");
        fs::create_dir_all(rec.join("sub")).unwrap();
        fs::write(rec.join("2026-12-01.jsonl"), b"a\n").unwrap();
        fs::write(rec.join("otel-2026-12-01.jsonl"), b"o\n").unwrap();
        fs::write(rec.join("2026-12-02.jsonl"), b"novo\n").unwrap();
        fs::write(rec.join("lixo.txt"), b"x").unwrap();
        fs::create_dir_all(maq.join("telemetria")).unwrap();
        fs::write(maq.join("telemetria/2026-12-02.jsonl"), b"velho\n").unwrap();
        let g = crate::guarda::Guarda::nova();
        let b = g.registrar("t");
        let (gravados, falhas) = gravar_recebidos(&rec, &maq, &b).unwrap();
        let nomes: Vec<&str> = gravados.iter().map(|x| x.nome.as_str()).collect();
        assert_eq!(nomes, ["2026-12-01.jsonl", "otel-2026-12-01.jsonl"]);
        assert_eq!(
            gravados[0].sha,
            "87428fc522803d31065e7bce3cf03fe475096631e5e07bbd7a0fde60c4cf25c7"
        );
        assert_eq!(falhas.len(), 1);
        assert_eq!(
            fs::read(maq.join("telemetria/2026-12-02.jsonl")).unwrap(),
            b"velho\n"
        );
        assert_eq!(
            fs::read(maq.join("otel/otel-2026-12-01.jsonl")).unwrap(),
            b"o\n"
        );
        assert!(!maq.join("telemetria/lixo.txt").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = fs::metadata(maq.join("telemetria/2026-12-01.jsonl")).unwrap();
            assert_eq!(m.permissions().mode() & 0o777, 0o600);
        }
        let _ = fs::remove_dir_all(&raiz);
    }
}
