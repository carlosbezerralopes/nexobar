//! Escrita de arquivo do contrato: troca atômica, JSONL e log por acréscimo, leitura limitada.

use crate::data::Data;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

/// Resultado de uma troca atômica.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Troca {
    /// O destino agora tem o conteúdo novo, inteiro.
    Gravado,
    /// No Windows, um leitor segurava o destino sem compartilhar `DELETE` e a troca foi
    /// recusada. O destino segue com o conteúdo anterior, inteiro, e o temporário foi apagado.
    /// O tique seguinte grava (seção 5 do contrato). Nunca acontece no POSIX.
    Adiado,
}

static CONTADOR: AtomicU64 = AtomicU64::new(0);

fn temporario_ao_lado(destino: &Path) -> PathBuf {
    let nome = destino
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let n = CONTADOR.fetch_add(1, Ordering::Relaxed);
    destino.with_file_name(format!(".{nome}.{}.{n}.tmp", std::process::id()))
}

/// Abre arquivo novo (`create_new`), com `0600` no POSIX.
fn criar_novo(caminho: &Path) -> io::Result<File> {
    let mut o = OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(caminho)
}

/// A recusa do `rename` vem de um leitor que segura o destino? No Windows, o leitor sem
/// `FILE_SHARE_DELETE` dá ERROR_SHARING_VIOLATION (32), ERROR_LOCK_VIOLATION (33) ou
/// ERROR_ACCESS_DENIED (5). O 5 também vem de falha permanente: destino somente leitura,
/// destino que é pasta ou ACL negada. Por isso, com o 5, só um destino que é arquivo gravável
/// conta como leitor; sem poder ler os atributos do destino, ou com destino pasta ou somente
/// leitura, a falha é erro. (ACL negada num arquivo comum ainda cai em `Adiado`: o motor conta
/// os adiamentos seguidos e registra o erro.)
#[cfg(windows)]
fn recusa_por_leitor(e: &io::Error, destino: &Path) -> bool {
    match e.raw_os_error() {
        Some(32 | 33) => true,
        Some(5) => fs::metadata(destino).is_ok_and(|m| m.is_file() && !m.permissions().readonly()),
        _ => false,
    }
}

#[cfg(not(windows))]
fn recusa_por_leitor(_: &io::Error, _: &Path) -> bool {
    false
}

/// Grava `bytes` em `destino` por temporário no mesmo diretório e troca atômica (`rename`),
/// com `fsync` antes da troca: o conteúdo sobrevive a queda de energia. Para o `servico.json`.
///
/// Quem lê vê o conteúdo antigo ou o novo, nunca um pedaço. No Windows, a recusa causada por
/// leitor aberto vira [`Troca::Adiado`]; qualquer outra falha é erro. O temporário nunca sobra.
pub fn gravar_atomico(destino: &Path, bytes: &[u8]) -> io::Result<Troca> {
    trocar(destino, bytes, true)
}

/// Como [`gravar_atomico`], sem `fsync`: para `atual.json`, `ia.json` e `estado.json`, que o
/// serviço regrava a cada tique. A consistência vem do `rename`; depois de uma queda, o
/// arquivo pode voltar com o conteúdo anterior ou vazio, e o serviço regrava no tique seguinte.
/// (No macOS, o `fsync` do std é `F_FULLFSYNC`, caro a cada 5 s; a medição fica para o R5a.)
pub fn gravar_atomico_volatil(destino: &Path, bytes: &[u8]) -> io::Result<Troca> {
    trocar(destino, bytes, false)
}

fn trocar(destino: &Path, bytes: &[u8], duravel: bool) -> io::Result<Troca> {
    let tmp = temporario_ao_lado(destino);
    let escrito = (|| {
        let mut f = criar_novo(&tmp)?;
        f.write_all(bytes)?;
        if duravel { f.sync_data() } else { Ok(()) }
    })();
    if let Err(e) = escrito {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    match fs::rename(&tmp, destino) {
        Ok(()) => Ok(Troca::Gravado),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            if recusa_por_leitor(&e, destino) {
                Ok(Troca::Adiado)
            } else {
                Err(e)
            }
        }
    }
}

/// Cria `destino` com `bytes` só se ele não existir. `Ok(true)`: criou, com o conteúdo inteiro
/// (temporário no mesmo diretório e `hard_link`, que falha com `AlreadyExists` em vez de
/// substituir). `Ok(false)`: o arquivo já existia e ficou como estava. Sistema de arquivos sem
/// hard link: cai em `create_new` direto, exclusivo mas sem a atomicidade do conteúdo.
pub fn criar_se_ausente(destino: &Path, bytes: &[u8]) -> io::Result<bool> {
    let tmp = temporario_ao_lado(destino);
    let escrito = (|| {
        let mut f = criar_novo(&tmp)?;
        f.write_all(bytes)?;
        f.sync_data()
    })();
    if let Err(e) = escrito {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    let r = fs::hard_link(&tmp, destino);
    let _ = fs::remove_file(&tmp);
    match r {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(_) => match criar_novo(destino) {
            Ok(mut f) => match f.write_all(bytes).and_then(|()| f.sync_data()) {
                Ok(()) => Ok(true),
                Err(e) => {
                    let _ = fs::remove_file(destino);
                    Err(e)
                }
            },
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
            Err(e) => Err(e),
        },
    }
}

/// `.<base>.<pid>.<n>.tmp`, o nome de [`gravar_atomico`] para `base`.
fn e_temporario_de(nome: &str, base: &str) -> bool {
    let Some(resto) = nome
        .strip_prefix('.')
        .and_then(|r| r.strip_prefix(base))
        .and_then(|r| r.strip_prefix('.'))
        .and_then(|r| r.strip_suffix(".tmp"))
    else {
        return false;
    };
    let numero = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    resto
        .split_once('.')
        .is_some_and(|(a, b)| numero(a) && numero(b))
}

/// Apaga em `pasta` os temporários que um processo morto deixou para `base` (`atual.json`...).
/// Só apaga o que tem `mtime` anterior a `idade_minima`: com `Duration::ZERO` apaga todos
/// (quem chama tem a trava do serviço); com mais, poupa o temporário de uma gravação em curso.
/// Devolve quantos apagou. Pasta ilegível conta zero.
pub fn limpar_temporarios(pasta: &Path, base: &str, idade_minima: Duration) -> usize {
    let Ok(entradas) = fs::read_dir(pasta) else {
        return 0;
    };
    let agora = SystemTime::now();
    let mut apagados = 0;
    for entrada in entradas.flatten() {
        let Some(nome) = entrada.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !e_temporario_de(&nome, base) || !entrada.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let velho = idade_minima.is_zero()
            || entrada
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|m| agora.duration_since(m).ok())
                .is_some_and(|d| d >= idade_minima);
        if velho && fs::remove_file(entrada.path()).is_ok() {
            apagados += 1;
        }
    }
    apagados
}

fn abrir_acrescimo(caminho: &Path) -> io::Result<File> {
    let mut o = OpenOptions::new();
    o.append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(caminho)
}

/// Acrescenta `linha` (já terminada em `\n`) ao arquivo, numa só chamada de escrita.
pub fn acrescentar_linha(caminho: &Path, linha: &[u8]) -> io::Result<()> {
    if linha.last() != Some(&b'\n') || linha[..linha.len() - 1].contains(&b'\n') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a linha precisa ter um só LF, no fim",
        ));
    }
    abrir_acrescimo(caminho)?.write_all(linha)
}

/// `AAAA-MM-DD.jsonl` dentro de `pasta` (a da máquina ou `remotos/<nome>/`).
pub fn caminho_historico(pasta: &Path, dia: &Data) -> PathBuf {
    pasta.join(format!("{dia}.jsonl"))
}

/// Acrescenta uma linha de histórico (`para_linha` do contrato) ao arquivo do dia.
pub fn acrescentar_historico(pasta: &Path, dia: &Data, linha: &[u8]) -> io::Result<()> {
    acrescentar_linha(&caminho_historico(pasta, dia), linha)
}

/// `servico-AAAA-MM-DD.log` dentro de `logs/`.
pub fn caminho_log(pasta_logs: &Path, dia: &Data) -> PathBuf {
    pasta_logs.join(format!("servico-{dia}.log"))
}

/// Acrescenta uma linha de log. `texto` vira uma linha só: quebras e controles viram espaço.
/// O chamador não passa segredo nem saída de CLI.
pub fn registrar_log(pasta_logs: &Path, dia: &Data, texto: &str) -> io::Result<()> {
    let mut linha: String = texto
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    linha.push('\n');
    acrescentar_linha(&caminho_log(pasta_logs, dia), linha.as_bytes())
}

/// Lê no máximo `limite` bytes. Arquivo maior devolve `limite + 1` bytes: quem valida o tamanho
/// vê o excesso sem que o armazém carregue o arquivo inteiro.
pub fn ler_limitado(caminho: &Path, limite: usize) -> io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    File::open(caminho)?
        .take(u64::try_from(limite).unwrap_or(u64::MAX).saturating_add(1))
        .read_to_end(&mut buf)?;
    Ok(buf)
}

/// `mtime` do arquivo.
pub fn mtime(caminho: &Path) -> io::Result<SystemTime> {
    fs::metadata(caminho)?.modified()
}
