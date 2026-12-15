//! Retenção: apaga só o histórico e o log vencidos (seção 5, passo 6).
//!
//! Vale o dia que está no nome do arquivo, não o `mtime`: copiar ou restaurar um arquivo não o
//! rejuvenesce. Vence o arquivo cuja data está a mais de `retencao_dias` dias de `hoje`: com 14
//! dias e hoje 14/12, `30-11` fica e `29-11` sai. Só nomes que casam exatamente com
//! `AAAA-MM-DD.jsonl` e `servico-AAAA-MM-DD.log` entram; `atual.json`, `servico.lock` e
//! qualquer outro nome ficam intactos.

use crate::data::Data;
use std::fs;
use std::io;
use std::path::Path;

/// Quantos arquivos saíram, por pasta varrida.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Apagados {
    /// Arquivos `*.jsonl` e `*.log` removidos.
    pub arquivos: usize,
    /// Falhas ao apagar (arquivo em uso no Windows, por exemplo). A próxima hora tenta de novo.
    pub falhas: usize,
}

impl std::ops::AddAssign for Apagados {
    fn add_assign(&mut self, o: Self) {
        self.arquivos += o.arquivos;
        self.falhas += o.falhas;
    }
}

fn data_do_nome(nome: &str, prefixo: &str, sufixo: &str) -> Option<Data> {
    Data::de_texto(nome.strip_prefix(prefixo)?.strip_suffix(sufixo)?)
}

fn varrer(
    pasta: &Path,
    prefixo: &str,
    sufixo: &str,
    hoje: &Data,
    retencao_dias: i64,
) -> io::Result<Apagados> {
    let entradas = match fs::read_dir(pasta) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Apagados::default()),
        Err(e) => return Err(e),
    };
    let mut r = Apagados::default();
    for entrada in entradas {
        let Ok(entrada) = entrada else { continue };
        let Some(dia) = entrada
            .file_name()
            .to_str()
            .and_then(|n| data_do_nome(n, prefixo, sufixo))
        else {
            continue;
        };
        if hoje.dias() - dia.dias() <= retencao_dias
            || !entrada.file_type().is_ok_and(|t| t.is_file())
        {
            continue;
        }
        match fs::remove_file(entrada.path()) {
            Ok(()) => r.arquivos += 1,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => r.falhas += 1,
        }
    }
    Ok(r)
}

/// Apaga `*.jsonl` de `telemetria/` e de `remotos/<nome>/`, e `logs/servico-*.log`.
/// Pasta ausente conta como vazia. Não segue links.
pub fn apagar_vencidos(telemetria: &Path, hoje: &Data, retencao_dias: i64) -> io::Result<Apagados> {
    let mut total = varrer(telemetria, "", ".jsonl", hoje, retencao_dias)?;
    total += varrer(
        &telemetria.join("logs"),
        "servico-",
        ".log",
        hoje,
        retencao_dias,
    )?;
    let remotos = telemetria.join("remotos");
    match fs::read_dir(&remotos) {
        Ok(entradas) => {
            for entrada in entradas {
                let Ok(entrada) = entrada else { continue };
                if entrada.file_type().is_ok_and(|t| t.is_dir()) {
                    total += varrer(&entrada.path(), "", ".jsonl", hoje, retencao_dias)?;
                }
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    Ok(total)
}
