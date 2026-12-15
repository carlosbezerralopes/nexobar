//! `nexobar config get|set`: lê e grava as chaves do `servico.json` que o menu edita (contrato,
//! seção 4). `remotos` e `acordar` ficam de fora: só o `~/.agents` os grava.

use nexobar_armazem::atomico::{Troca, gravar_atomico, ler_limitado};
use nexobar_armazem::pastas::{Pastas, So, criar_pasta};
use nexobar_contrato::estado::CLIENTES;
use nexobar_contrato::leitura::{
    Codificacao, TAM_SERVICO, ler_valor, para_texto_indentado, versao_e_1,
};
use nexobar_contrato::servico::{
    FAIXA_IA_S, FAIXA_MAQUINA_S, FAIXA_RETENCAO_DIAS, TETO_HISTORICO_S,
};
use serde_json::{Map, Value, json};
use std::process::ExitCode;

const USO: &str = "uso: nexobar config get [chave] | nexobar config set <chave> <valor>
chaves editáveis: publicar, maquina_s, ia_s, retencao_dias, historico_s, provedores.<cliente>";

/// Ponto de entrada do subcomando.
pub(crate) fn executar(args: &[String]) -> ExitCode {
    let Ok(pastas) = crate::pastas_ou_falha() else {
        return ExitCode::FAILURE;
    };
    match args {
        [acao] if acao == "get" => match carregar(&pastas) {
            Ok(doc) => imprimir(&doc),
            Err(codigo) => codigo,
        },
        [acao, chave] if acao == "get" => ler_chave(&pastas, chave),
        [acao, chave, valor] if acao == "set" => definir(&pastas, chave, valor),
        _ => {
            eprintln!("{USO}");
            ExitCode::from(2)
        }
    }
}

/// `servico.json` atual. Ausente vale `{"v":1}`, como o serviço usa padrões. Fora do contrato,
/// devolve falha: a CLI não sobrescreve um arquivo que não entende.
fn carregar(pastas: &Pastas) -> Result<Value, ExitCode> {
    let bytes = match ler_limitado(&pastas.servico_json(), TAM_SERVICO) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(json!({"v": 1})),
        Err(e) => {
            eprintln!("nexobar config: {e}");
            return Err(ExitCode::FAILURE);
        }
    };
    match ler_valor(&bytes, false, Some(TAM_SERVICO)) {
        Ok(v) if versao_e_1(&v) => Ok(v),
        _ => {
            eprintln!("nexobar config: servico.json fora do contrato (v == 1, objeto JSON)");
            Err(ExitCode::FAILURE)
        }
    }
}

fn imprimir(doc: &Value) -> ExitCode {
    println!("{}", serde_json::to_string_pretty(doc).unwrap_or_default());
    ExitCode::SUCCESS
}

fn ler_chave(pastas: &Pastas, chave: &str) -> ExitCode {
    let doc = match carregar(pastas) {
        Ok(d) => d,
        Err(c) => return c,
    };
    let achado = chave
        .split('.')
        .try_fold(&doc, |atual, parte| atual.get(parte));
    match achado {
        Some(valor) => {
            println!("{valor}");
            ExitCode::SUCCESS
        }
        None => {
            eprintln!(
                "nexobar config: chave ausente no servico.json (o serviço usa o padrão): {chave}"
            );
            ExitCode::FAILURE
        }
    }
}

/// Como um valor entra no arquivo.
enum Tipo {
    Booleano,
    Inteiro(i64, i64),
}

/// Chave editável e seu tipo. Fora desta lista, a CLI recusa.
fn tipo_da_chave(chave: &str) -> Option<Tipo> {
    match chave {
        "publicar" => Some(Tipo::Booleano),
        "maquina_s" => Some(Tipo::Inteiro(FAIXA_MAQUINA_S.0, FAIXA_MAQUINA_S.1)),
        "ia_s" => Some(Tipo::Inteiro(FAIXA_IA_S.0, FAIXA_IA_S.1)),
        "retencao_dias" => Some(Tipo::Inteiro(FAIXA_RETENCAO_DIAS.0, FAIXA_RETENCAO_DIAS.1)),
        "historico_s" => Some(Tipo::Inteiro(FAIXA_MAQUINA_S.0, TETO_HISTORICO_S)),
        _ => chave
            .strip_prefix("provedores.")
            .filter(|c| CLIENTES.contains(c))
            .map(|_| Tipo::Booleano),
    }
}

fn valor_tipado(tipo: &Tipo, texto: &str) -> Option<Value> {
    match tipo {
        Tipo::Booleano => match texto {
            "true" => Some(Value::Bool(true)),
            "false" => Some(Value::Bool(false)),
            _ => None,
        },
        Tipo::Inteiro(lo, hi) => texto
            .parse::<i64>()
            .ok()
            .filter(|n| (lo..=hi).contains(&n))
            .map(|n| json!(n)),
    }
}

fn definir(pastas: &Pastas, chave: &str, texto: &str) -> ExitCode {
    let Some(tipo) = tipo_da_chave(chave) else {
        eprintln!("nexobar config set: chave não editável pela CLI: {chave}\n{USO}");
        return ExitCode::from(2);
    };
    let Some(valor) = valor_tipado(&tipo, texto) else {
        eprintln!("nexobar config set: valor fora da faixa ou do tipo: {chave}={texto}");
        return ExitCode::from(2);
    };
    let mut doc = match carregar(pastas) {
        Ok(d) => d,
        Err(c) => return c,
    };
    inserir(&mut doc, chave, valor);
    // A mesma codificação do serviço: ASCII com `\uXXXX` no Windows, UTF-8 nos outros.
    let cod = if So::ATUAL == So::Windows {
        Codificacao::AsciiEscapado
    } else {
        Codificacao::Utf8
    };
    let bytes = match para_texto_indentado(&doc, cod, Some(TAM_SERVICO)) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("nexobar config set: {e}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = criar_pasta(&pastas.config) {
        eprintln!("nexobar config set: {e}");
        return ExitCode::FAILURE;
    }
    match gravar_atomico(&pastas.servico_json(), &bytes) {
        Ok(Troca::Gravado) => {
            println!("{chave} = {texto}");
            ExitCode::SUCCESS
        }
        Ok(Troca::Adiado) => {
            eprintln!(
                "nexobar config set: gravação adiada, um leitor segura o servico.json; tente de novo \
                 (se persistir, confira as permissões do arquivo)"
            );
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("nexobar config set: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Insere `valor` na chave com pontos (`provedores.codex`), criando o objeto pai se faltar.
fn inserir(doc: &mut Value, chave: &str, valor: Value) {
    let partes: Vec<&str> = chave.split('.').collect();
    let mut atual = doc;
    for parte in &partes[..partes.len() - 1] {
        let obj = atual.as_object_mut().map(|o: &mut Map<String, Value>| {
            o.entry(parte.to_string()).or_insert_with(|| json!({}))
        });
        let Some(filho) = obj else { return };
        atual = filho;
    }
    if let (Some(obj), Some(ultima)) = (atual.as_object_mut(), partes.last()) {
        obj.insert((*ultima).to_string(), valor);
    }
}
