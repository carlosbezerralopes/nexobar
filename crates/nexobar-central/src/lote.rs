//! O laço do `lote` de uma máquina: histórico e OTel fechados para o `storage`.
//!
//! 0. `ssh <destino> lote` lista `<nome> <bytes>` do que está pendente. O plano escolhe, do dia
//!    mais antigo ao mais novo, o que cabe em `limites.rodada_mib`; o que passa de
//!    `limites.arquivo_mib` fica na máquina (nunca é recebido nem confirmado) e vai ao estado.
//!    O resto do que passa do teto fica para a próxima rodada: o teto não é falha.
//! 1. `rsync -rt --max-size=<bytes> --rsync-path=lote -e "<ssh>" --include-from=- --exclude=*
//!    <destino>: <storage>/.recebendo/<máquina>/`, com os nomes do plano (`/<nome>`) no stdin.
//!    O disco só recebe o que o plano permitiu. Saída 24 (arquivo que sumiu na origem) conta
//!    como sucesso.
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
//! `nova_tentativa_s`. A retenção do `storage` roda a cada hora e só vale com o relógio do
//! central plausível ([`aplicar_retencao`]).

use crate::coleta::{Contexto, Maq};
use crate::config::{Limites, MIB};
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

/// Teto da lista do verbo `lote` (uma linha `<nome> <bytes>` por arquivo).
const LISTA_MAX: usize = 1024 * 1024;

/// Nomes de arquivos acima do limite que o estado mostra.
const GRANDES_MOSTRADOS: usize = 8;

/// Quantos dias o `hoje` do central pode passar do arquivo mais novo do `storage` sem a retenção
/// parar. Os nomes usam a data da máquina (fuso dela) e o arquivo fechado é o de antes de hoje,
/// então um `storage` em dia fica entre 0 e 2 dias atrás.
const FOLGA_RELOGIO_DIAS: i64 = 2;

/// Texto fixo do estado quando a retenção está suspensa (o `ETag` não muda a cada hora).
pub(crate) const RETENCAO_SUSPENSA: &str = "suspensa: data do central fora do esperado";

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
    /// Arquivos que o teto da rodada deixou para a próxima.
    pub(crate) adiados: usize,
    /// Arquivos acima de `limites.arquivo_mib`, que ficam na máquina.
    pub(crate) grandes: Vec<String>,
}

/// O que uma rodada vai buscar.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Plano {
    /// Nomes a receber, do dia mais antigo ao mais novo.
    pub(crate) enviar: Vec<String>,
    /// Acima de `limites.arquivo`: nunca recebidos.
    pub(crate) grandes: Vec<String>,
    /// Fora do teto da rodada: ficam para a próxima.
    pub(crate) adiados: usize,
}

/// Lê a saída do verbo `lote`: uma linha `<nome> <bytes>` por arquivo. Linha com nome que não
/// é de telemetria ou OTel, ou sem tamanho, é ignorada.
pub(crate) fn ler_lista(saida: &[u8]) -> Vec<(String, u64)> {
    String::from_utf8_lossy(saida)
        .lines()
        .filter_map(|l| {
            let (nome, bytes) = l.split_once(' ')?;
            classificar(nome)?;
            Some((nome.to_string(), bytes.trim().parse().ok()?))
        })
        .collect()
}

/// Escolhe o que a rodada recebe. Do dia mais antigo ao mais novo: o arquivo acima de
/// `l.arquivo` vira `grandes`; o primeiro que estoura `l.rodada` e todos depois dele viram
/// `adiados` (a rodada para: a ordem do histórico se mantém). Como `l.rodada >= l.arquivo`
/// (a configuração garante), todo arquivo aceito cabe numa rodada vazia e a fila sempre anda.
pub(crate) fn planejar(lista: &[(String, u64)], l: Limites) -> Plano {
    let mut v: Vec<(i64, &str, u64)> = lista
        .iter()
        .filter_map(|(n, b)| classificar(n).map(|(_, d)| (d.dias(), n.as_str(), *b)))
        .collect();
    v.sort_unstable();
    v.dedup_by_key(|x| x.1);
    let mut p = Plano::default();
    let (mut soma, mut cheio) = (0u64, false);
    for (_, nome, bytes) in v {
        if bytes > l.arquivo {
            p.grandes.push(nome.to_string());
        } else if cheio || soma.saturating_add(bytes) > l.rodada {
            cheio = true;
            p.adiados += 1;
        } else {
            soma += bytes;
            p.enviar.push(nome.to_string());
        }
    }
    p
}

/// Stdin do `--include-from=-`: `/<nome>` por linha (ancorado na raiz da transferência). Os
/// nomes passaram por [`classificar`]: só dígitos, letras minúsculas, `-` e `.`, sem curinga.
pub(crate) fn filtro_include(enviar: &[String]) -> Vec<u8> {
    let mut b = Vec::with_capacity(enviar.len() * 30);
    for n in enviar {
        b.push(b'/');
        b.extend_from_slice(n.as_bytes());
        b.push(b'\n');
    }
    b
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

fn listar(
    ctx: &Contexto,
    maq: &Maq,
    prazo: Duration,
    batida: &Batida,
) -> Result<Vec<(String, u64)>, String> {
    let mut c = ssh::comando(&ctx.cfg, &maq.cfg, ctx.t.conexao, ctx.t.atual, "lote");
    let s = unico::executar(
        &mut c,
        None,
        LISTA_MAX,
        prazo.max(Duration::from_secs(5)),
        &|_| false,
        &mut || batida.bater(),
    )
    .map_err(|e| format!("ssh não iniciou ({:?})", e.kind()))?;
    if s.prazo_esgotado || s.excedeu || s.codigo != Some(0) {
        return Err(curto(&format!("lote: {}", s.motivo())));
    }
    Ok(ler_lista(&s.stdout))
}

fn rsync(
    ctx: &Contexto,
    maq: &Maq,
    recebendo: &Path,
    enviar: &[String],
    prazo: Duration,
    batida: &Batida,
) -> Result<(), String> {
    let m = &maq.cfg;
    let mut c = Command::new(&ctx.cfg.rsync);
    // `--max-size` em bytes (o sufixo `M` do rsync tem outra semântica) é a segunda guarda: o
    // plano já deixou de fora o que passa dele. O filtro (`--include-from=-` e `--exclude=*`)
    // viaja pelo protocolo, então o `rrsync -ro` da máquina não o vê como opção.
    c.arg("-rt")
        .arg("--timeout=120")
        .arg(format!("--max-size={}", ctx.cfg.limites.arquivo))
        .arg("--rsync-path=lote")
        .arg("-e")
        .arg(ssh::texto_e(&ctx.cfg, m, ctx.t.conexao, ctx.t.atual))
        .arg("--include-from=-")
        .arg("--exclude=*")
        .arg(format!("{}:", m.destino))
        .arg(format!("{}/", recebendo.to_string_lossy()))
        .env("WORKER_NAO_ACORDAR", "1");
    let s = unico::executar(
        &mut c,
        Some(filtro_include(enviar)),
        1024 * 1024,
        prazo,
        &|_| false,
        &mut || batida.bater(),
    )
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
    let lista = listar(ctx, maq, resta(), batida)?;
    let Plano {
        enviar,
        grandes,
        adiados,
    } = planejar(&lista, ctx.cfg.limites);
    let mut rodada = Rodada {
        adiados,
        grandes,
        ..Rodada::default()
    };
    if enviar.is_empty() {
        return Ok(rodada);
    }
    let recebendo = pasta_recebendo(&ctx.cfg.storage, &maq.cfg.nome);
    let _ = fs::remove_dir_all(&recebendo);
    criar_pasta(&recebendo).map_err(|e| format!("storage: {:?}", e.kind()))?;
    let r = (|| -> Result<_, String> {
        rsync(ctx, maq, &recebendo, &enviar, resta(), batida)?;
        let (gravados, mut falhas) =
            gravar_recebidos(&recebendo, &ctx.cfg.storage.join(&maq.cfg.nome), batida)
                .map_err(|e| format!("storage: {:?}", e.kind()))?;
        let confirmados = if gravados.is_empty() {
            0
        } else {
            confirmar(ctx, maq, &gravados, resta(), batida, &mut falhas)?
        };
        Ok((gravados, falhas, confirmados))
    })();
    let _ = fs::remove_dir_all(&recebendo);
    let (gravados, falhas, confirmados) = r?;
    rodada.gravados = gravados;
    rodada.falhas = falhas;
    rodada.confirmados = confirmados;
    Ok(rodada)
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

/// O dia mais novo entre os nomes de `telemetria/` e `otel/` de TODAS as máquinas do `storage`.
pub(crate) fn dia_mais_novo(storage: &Path, maquinas: &[&str]) -> Option<Data> {
    let mut novo: Option<Data> = None;
    for m in maquinas {
        for sub in ["telemetria", "otel"] {
            let Ok(entradas) = fs::read_dir(storage.join(m).join(sub)) else {
                continue;
            };
            for e in entradas.flatten() {
                let Ok(nome) = e.file_name().into_string() else {
                    continue;
                };
                if let Some((s, dia)) = classificar(&nome)
                    && s == sub
                    && novo.is_none_or(|n| dia > n)
                {
                    novo = Some(dia);
                }
            }
        }
    }
    novo
}

/// A retenção só roda com o relógio do central plausível: `hoje` no máximo
/// [`FOLGA_RELOGIO_DIAS`] dias depois do arquivo mais novo recebido de qualquer máquina, e nunca
/// antes dele. Um relógio adiantado (ou um `hoje` de 1970 ou de 2099) apagaria o histórico
/// inteiro; sem arquivo no `storage` não há o que apagar. Suspensa: `Err` com o motivo para o log.
pub(crate) fn aplicar_retencao(
    storage: &Path,
    maquinas: &[&str],
    nome: &str,
    hoje: &Data,
    dias: i64,
) -> Result<usize, String> {
    let Some(novo) = dia_mais_novo(storage, maquinas) else {
        return Ok(0);
    };
    let atraso = hoje.dias() - novo.dias();
    if !(0..=FOLGA_RELOGIO_DIAS).contains(&atraso) {
        return Err(format!(
            "hoje é {hoje} e o arquivo mais novo do storage é de {novo}"
        ));
    }
    Ok(reter(&storage.join(nome), hoje, dias))
}

/// A retenção da hora de uma máquina, com o estado e o log.
fn retencao_da_hora(ctx: &Contexto, maq: &Maq, hoje: &Data) {
    let nome = &maq.cfg.nome;
    let todas: Vec<&str> = ctx.cfg.maquinas.iter().map(|m| m.nome.as_str()).collect();
    let r = aplicar_retencao(&ctx.cfg.storage, &todas, nome, hoje, ctx.cfg.retencao_dias);
    let estado = r.is_err().then_some(RETENCAO_SUSPENSA);
    let mudou = maq
        .mudar(&ctx.painel, |s| {
            if s.retencao == estado {
                return false;
            }
            s.retencao = estado;
            true
        })
        .is_some();
    match r {
        Ok(n) if n > 0 => registrar(&format!("{nome}: retenção apagou {n} arquivos do storage")),
        Ok(_) if mudou => registrar(&format!("{nome}: retenção retomada")),
        Ok(_) => {}
        Err(motivo) if mudou => registrar(&format!(
            "{nome}: retenção suspensa, relógio fora do esperado: {motivo}"
        )),
        Err(_) => {}
    }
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
            retencao_da_hora(ctx, maq, &Data::de_epoch_utc(agora()));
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
                let mut partes = Vec::new();
                if !x.grandes.is_empty() {
                    partes.push(format!(
                        "{} arquivo(s) acima de {} MiB ficaram na máquina",
                        x.grandes.len(),
                        ctx.cfg.limites.arquivo / MIB
                    ));
                }
                partes.extend(x.falhas.iter().cloned());
                let erro = (!partes.is_empty()).then(|| curto(&partes.join("; ")));
                let adiados = if x.adiados > 0 {
                    format!(
                        "; teto da rodada ({} MiB): {} ficam para a próxima",
                        ctx.cfg.limites.rodada / MIB,
                        x.adiados
                    )
                } else {
                    String::new()
                };
                let grandes = if x.grandes.is_empty() {
                    String::new()
                } else {
                    format!("; acima do limite por arquivo: {}", x.grandes.join(", "))
                };
                registrar(&format!(
                    "{nome}: lote gravou {}, confirmou {}{adiados}{grandes}{}",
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
                    adiados: x.adiados,
                    grandes: x.grandes.iter().take(GRANDES_MOSTRADOS).cloned().collect(),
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
                    adiados: 0,
                    grandes: Vec::new(),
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

    fn lim(arquivo: u64, rodada: u64) -> Limites {
        Limites { arquivo, rodada }
    }

    fn l(v: &[(&str, u64)]) -> Vec<(String, u64)> {
        v.iter().map(|(n, b)| ((*n).to_string(), *b)).collect()
    }

    #[test]
    fn lista_do_verbo_lote() {
        let r = ler_lista(
            b"2026-12-01.jsonl 10\notel-2026-12-01.jsonl 20\nlixo.txt 5\n2026-12-02.jsonl\n../2026-12-03.jsonl 1\n2026-12-04.jsonl x\n",
        );
        assert_eq!(
            r,
            l(&[("2026-12-01.jsonl", 10), ("otel-2026-12-01.jsonl", 20)])
        );
        assert!(ler_lista(b"").is_empty());
    }

    #[test]
    fn plano_do_mais_antigo_ao_mais_novo_ate_o_teto() {
        // Fora de ordem de propósito; o OTel do mesmo dia vem depois da telemetria.
        let lista = l(&[
            ("2026-12-03.jsonl", 100),
            ("otel-2026-12-01.jsonl", 50),
            ("2026-12-01.jsonl", 100),
            ("2026-12-02.jsonl", 100),
        ]);
        let p = planejar(&lista, lim(100, 250));
        assert_eq!(
            p.enviar,
            [
                "2026-12-01.jsonl",
                "otel-2026-12-01.jsonl",
                "2026-12-02.jsonl"
            ]
        );
        assert_eq!(p.adiados, 1);
        assert!(p.grandes.is_empty());
        // Teto exato cabe; um byte a mais, não.
        assert_eq!(planejar(&lista, lim(100, 350)).adiados, 0);
        assert_eq!(planejar(&lista, lim(100, 349)).adiados, 1);
    }

    #[test]
    fn plano_para_no_primeiro_que_nao_cabe_e_separa_os_grandes() {
        let lista = l(&[
            ("2026-12-01.jsonl", 60),
            ("2026-12-02.jsonl", 90),
            ("2026-12-03.jsonl", 5),
            ("2026-12-04.jsonl", 101),
            ("2026-12-05.jsonl", 1),
        ]);
        let p = planejar(&lista, lim(100, 100));
        // 12-02 estoura o teto: a rodada para (12-03 e 12-05 esperam, mesmo pequenos).
        assert_eq!(p.enviar, ["2026-12-01.jsonl"]);
        assert_eq!(p.adiados, 3);
        // Acima de `arquivo`: nunca vai, e não conta no teto nem nos adiados.
        assert_eq!(p.grandes, ["2026-12-04.jsonl"]);
    }

    #[test]
    fn plano_sempre_anda_com_rodada_igual_ao_arquivo() {
        // `rodada >= arquivo` (a configuração garante): todo aceito cabe numa rodada vazia.
        let lista = l(&[("2026-12-01.jsonl", 100), ("2026-12-02.jsonl", 100)]);
        for _ in 0..2 {
            let p = planejar(&lista, lim(100, 100));
            assert_eq!(p.enviar, ["2026-12-01.jsonl"]);
            assert_eq!(p.adiados, 1);
        }
        let p = planejar(&l(&[("2026-12-01.jsonl", 0)]), lim(1, 1));
        assert_eq!(p.enviar, ["2026-12-01.jsonl"]);
        // Nome repetido na lista conta uma vez; nome inválido some.
        let p = planejar(
            &l(&[("2026-12-01.jsonl", 5), ("2026-12-01.jsonl", 5), ("x", 1)]),
            lim(10, 10),
        );
        assert_eq!(p.enviar, ["2026-12-01.jsonl"]);
        assert_eq!(planejar(&[], lim(10, 10)), Plano::default());
    }

    #[test]
    fn filtro_ancorado_na_raiz() {
        let f = filtro_include(&[
            "2026-12-01.jsonl".to_string(),
            "otel-2026-12-01.jsonl".to_string(),
        ]);
        assert_eq!(f, b"/2026-12-01.jsonl\n/otel-2026-12-01.jsonl\n");
        assert!(filtro_include(&[]).is_empty());
    }

    fn montar_storage(nome: &str, arquivos: &[(&str, &str, &str)]) -> PathBuf {
        let raiz =
            std::env::temp_dir().join(format!("nexobar-central-rel-{nome}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&raiz);
        for (maq, sub, arq) in arquivos {
            fs::create_dir_all(raiz.join(maq).join(sub)).unwrap();
            fs::write(raiz.join(maq).join(sub).join(arq), b"x").unwrap();
        }
        raiz
    }

    fn d(a: i32, m: u32, dia: u32) -> Data {
        Data::nova(a, m, dia).unwrap()
    }

    #[test]
    fn retencao_com_relogio_simulado() {
        // `a` só tem arquivo velho; `b` tem o de ontem. O mais novo vale para TODAS as máquinas.
        let raiz = montar_storage(
            "simulado",
            &[
                ("a", "telemetria", "2025-01-01.jsonl"),
                ("a", "otel", "otel-2025-01-02.jsonl"),
                ("b", "telemetria", "2026-12-13.jsonl"),
            ],
        );
        let todas = ["a", "b"];
        assert_eq!(dia_mais_novo(&raiz, &todas), Some(d(2026, 12, 13)));
        assert_eq!(dia_mais_novo(&raiz, &["a"]), Some(d(2025, 1, 2)));
        assert_eq!(dia_mais_novo(&raiz, &["nenhuma"]), None);
        // Olhando só `a`, o relógio de 2026 parece adiantado e a retenção para; olhando todas as
        // máquinas, ele está em dia (hoje 14 = mais novo + 1) e a retenção apaga os 2 velhos de `a`.
        assert!(aplicar_retencao(&raiz, &["a"], "a", &d(2026, 12, 14), 30).is_err());
        assert!(raiz.join("a/telemetria/2025-01-01.jsonl").exists());
        assert_eq!(
            aplicar_retencao(&raiz, &todas, "a", &d(2026, 12, 14), 30),
            Ok(2)
        );
        assert!(raiz.join("b/telemetria/2026-12-13.jsonl").exists());
        let _ = fs::remove_dir_all(&raiz);
    }

    #[test]
    fn retencao_recusa_relogio_fora_do_esperado() {
        let raiz = montar_storage(
            "fora",
            &[
                ("a", "telemetria", "2025-01-01.jsonl"),
                ("a", "telemetria", "2026-12-13.jsonl"),
            ],
        );
        let velho = raiz.join("a/telemetria/2025-01-01.jsonl");
        for (hoje, ok) in [
            (d(2026, 12, 13), true), // mesmo dia (fuso à frente): em dia
            (d(2026, 12, 14), true),
            (d(2026, 12, 15), true),  // 2 dias: o limite
            (d(2026, 12, 16), false), // 3 dias: parado ou relógio adiantado
            (d(2026, 12, 12), false), // antes do arquivo mais novo
            (d(2099, 1, 1), false),   // relógio adiantado: apagaria tudo
            (d(1970, 1, 1), false),   // epoch zero
        ] {
            fs::write(&velho, b"x").unwrap();
            let r = aplicar_retencao(&raiz, &["a"], "a", &hoje, 30);
            assert_eq!(r.is_ok(), ok, "{hoje}: {r:?}");
            // Suspensa: nada foi apagado; em dia: o velho saiu.
            assert_eq!(velho.exists(), !ok, "{hoje}");
        }
        let motivo = aplicar_retencao(&raiz, &["a"], "a", &d(2099, 1, 1), 30).unwrap_err();
        assert!(
            motivo.contains("2099-01-01") && motivo.contains("2026-12-13"),
            "{motivo}"
        );
        let _ = fs::remove_dir_all(&raiz);
    }

    #[test]
    fn retencao_sem_arquivo_nenhum_nao_faz_nada() {
        let raiz =
            std::env::temp_dir().join(format!("nexobar-central-rel-vazio-{}", std::process::id()));
        let _ = fs::remove_dir_all(&raiz);
        assert_eq!(
            aplicar_retencao(&raiz, &["a"], "a", &d(2026, 12, 14), 30),
            Ok(0)
        );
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
