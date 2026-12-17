//! Última leitura de cada máquina no `work`: `<work>/ultima/<nome>.leitura`.
//!
//! Formato (linhas terminadas em `\n`): a primeira é o cabeçalho JSON
//! `{"v":1,"nome":…,"recebido":…,"pasta":…,"arquivos":{"atual.json":"ok",…}}`; depois, uma linha
//! por arquivo `ok`, na ordem `atual.json`, `ia.json`, `estado.json`, com o JSON como veio da
//! máquina (os bytes não mudam). Escrita por temporário, `fsync` e troca atômica, com `0600` no
//! arquivo e `0700` nas pastas. Na partida o central lê o arquivo e marca a leitura como antiga
//! até a coleta seguinte; arquivo ilegível é ignorado.

use crate::envelope::{ARQUIVOS, Arquivo, Pasta};
use crate::painel::Situacao;
use nexobar_armazem::atomico::{gravar_atomico, ler_limitado};
use nexobar_armazem::pastas::criar_pasta;
use nexobar_contrato::leitura::{TAM_ATUAL, ler_valor, versao_e_1};
use serde_json::{Value, json};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Teto do arquivo: três arquivos no teto do contrato e o cabeçalho.
const TAM_LEITURA: usize = 3 * (TAM_ATUAL + 1) + 4096;

pub fn caminho(work: &Path, nome: &str) -> PathBuf {
    work.join("ultima").join(format!("{nome}.leitura"))
}

/// Grava a leitura de `s`. Sem conteúdo recebido, não grava nada.
pub fn gravar(work: &Path, nome: &str, s: &Situacao) -> io::Result<()> {
    let (Some(arquivos), Some(pasta)) = (&s.arquivos, s.pasta) else {
        return Ok(());
    };
    let situacoes: serde_json::Map<String, Value> = ARQUIVOS
        .iter()
        .zip(arquivos.iter())
        .map(|(n, a)| ((*n).to_string(), Value::from(a.situacao())))
        .collect();
    let mut b = serde_json::to_vec(&json!({
        "v": 1,
        "nome": nome,
        "recebido": s.recebido,
        "pasta": pasta.texto(),
        "arquivos": situacoes,
    }))
    .map_err(io::Error::other)?;
    b.push(b'\n');
    for a in arquivos {
        if let Some(j) = a.json() {
            b.extend_from_slice(j);
            b.push(b'\n');
        }
    }
    let destino = caminho(work, nome);
    if let Some(pai) = destino.parent() {
        criar_pasta(pai)?;
    }
    gravar_atomico(&destino, &b).map(|_| ())
}

/// Lê a leitura gravada de `nome`, como situação antiga (`conectando`).
pub fn carregar(work: &Path, nome: &str, agora: i64) -> Option<Situacao> {
    let b = ler_limitado(&caminho(work, nome), TAM_LEITURA).ok()?;
    let mut linhas = b.split_inclusive(|&c| c == b'\n');
    let cab = ler_valor(linhas.next()?, true, None).ok()?;
    if !versao_e_1(&cab) || cab["nome"].as_str() != Some(nome) {
        return None;
    }
    let pasta = Pasta::de_texto(cab["pasta"].as_str()?)?;
    let recebido = cab["recebido"].as_i64();
    let mut arquivos = [Arquivo::Ausente, Arquivo::Ausente, Arquivo::Ausente];
    for (i, n) in ARQUIVOS.iter().enumerate() {
        let sit = cab["arquivos"][n].as_str()?;
        arquivos[i] = if sit == "ok" {
            let l = linhas.next()?;
            let v = ler_valor(l, true, Some(TAM_ATUAL)).ok()?;
            if !versao_e_1(&v) {
                return None;
            }
            Arquivo::Ok(Arc::from(&l[..l.len() - 1]))
        } else {
            Arquivo::de_situacao(sit)?
        };
    }
    if linhas.next().is_some() {
        return None;
    }
    let mut s = Situacao::inicial(agora);
    s.recebido = recebido;
    s.antigo = true;
    s.pasta = Some(pasta);
    s.arquivos = Some(arquivos);
    Some(s)
}

#[cfg(test)]
mod testes {
    use super::*;

    fn pasta(nome: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "nexobar-central-work-{nome}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&p);
        p
    }

    #[test]
    fn grava_e_carrega_os_mesmos_bytes() {
        let w = pasta("ida");
        let mut s = Situacao::inicial(1);
        s.recebido = Some(77);
        s.pasta = Some(Pasta::Privada);
        s.arquivos = Some([
            Arquivo::Ok(Arc::from(&b"{\"v\":1,\"z\":1,\"a\":2}"[..])),
            Arquivo::Grande,
            Arquivo::Ok(Arc::from(&b"{\"v\":1,\"pid\":3}"[..])),
        ]);
        gravar(&w, "note", &s).unwrap();
        let c = carregar(&w, "note", 500).unwrap();
        assert!(c.antigo);
        assert_eq!(c.desde, 500);
        assert_eq!(c.recebido, Some(77));
        assert_eq!(c.pasta, Some(Pasta::Privada));
        assert_eq!(c.arquivos, s.arquivos);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let f = std::fs::metadata(caminho(&w, "note")).unwrap();
            assert_eq!(f.permissions().mode() & 0o777, 0o600);
            let d = std::fs::metadata(w.join("ultima")).unwrap();
            assert_eq!(d.permissions().mode() & 0o777, 0o700);
        }
        assert!(carregar(&w, "outra", 1).is_none());
        let _ = std::fs::remove_dir_all(&w);
    }

    #[test]
    fn ilegivel_e_ignorado() {
        let w = pasta("ruim");
        criar_pasta(&w.join("ultima")).unwrap();
        for ruim in [
            &b""[..],
            b"lixo\n",
            b"{\"v\":1,\"nome\":\"note\",\"pasta\":\"canonica\",\"arquivos\":{\"atual.json\":\"ok\",\"ia.json\":\"ausente\",\"estado.json\":\"ausente\"}}\n",
            b"{\"v\":1,\"nome\":\"outro\",\"pasta\":\"canonica\",\"arquivos\":{\"atual.json\":\"ausente\",\"ia.json\":\"ausente\",\"estado.json\":\"ausente\"}}\n",
            b"{\"v\":1,\"nome\":\"note\",\"pasta\":\"canonica\",\"arquivos\":{\"atual.json\":\"ausente\",\"ia.json\":\"ausente\",\"estado.json\":\"ausente\"}}\nextra\n",
        ] {
            std::fs::write(caminho(&w, "note"), ruim).unwrap();
            assert!(carregar(&w, "note", 1).is_none(), "{:?}", String::from_utf8_lossy(ruim));
        }
        let _ = std::fs::remove_dir_all(&w);
    }
}
