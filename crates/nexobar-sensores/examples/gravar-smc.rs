//! Grava as trocas AppleSMC de uma varredura real, no formato de
//! `tests/fixtures/macos/smc-m5-pro.json`. Troque a fixture derivada por esta captura para o
//! teste `macos_decodificacao` rodar com bytes do hardware.
//!
//! `cargo run -p nexobar-sensores --example gravar-smc -- [modelo] > captura.json`
//!
//! Sem argumento, o modelo vem de `sysctl -n machdep.cpu.brand_string`. Só lê o AppleSMC; não
//! pede root e não escreve nada.

#[cfg(target_os = "macos")]
fn main() {
    use nexobar_sensores::macos::smc::{
        COMANDO_LER_BYTES, Gravador, LeitorSmc, Mensagem, RESULTADO_OK, decodificar_numero,
        tipo_em_texto, varrer,
    };
    use nexobar_sensores::macos::transporte_smc;
    use serde_json::json;
    use std::process::Command;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    let modelo = std::env::args().nth(1).unwrap_or_else(|| {
        let o = Command::new("sysctl")
            .args(["-n", "machdep.cpu.brand_string"])
            .output()
            .expect("sysctl");
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    });
    let mut leitor = LeitorSmc::novo(Gravador::novo(transporte_smc()));
    let v = varrer(&mut leitor, &modelo, &mut || false);
    eprintln!("estado: {:?}; ventoinhas: {:?}", v.estado, v.ventoinhas);
    let trocas = leitor.transporte().trocas();
    let chaves: Vec<_> = trocas
        .iter()
        .filter_map(|t| {
            let e = Mensagem::de_bytes(&t.entrada);
            let s = Mensagem::de_bytes(&t.saida?);
            if e.comando != COMANDO_LER_BYTES || s.resultado != RESULTADO_OK {
                return None;
            }
            let tipo = tipo_em_texto(s.info.tipo)?;
            let dados = &s.bytes[..(s.info.tamanho as usize).min(s.bytes.len())];
            Some(json!({
                "chave": String::from_utf8_lossy(&e.chave.to_be_bytes()),
                "tipo": tipo,
                "bytes": hex(dados),
                "esperado": decodificar_numero(&tipo, dados),
                "fonte": "gravado: captura do hardware por gravar-smc",
            }))
        })
        .collect();
    let doc = json!({
        "origem": "Captura do hardware por `cargo run -p nexobar-sensores --example gravar-smc`.",
        "modelo": modelo,
        "chaves": chaves,
        "trocas": trocas
            .iter()
            .map(|t| json!({ "entrada": hex(&t.entrada), "saida": t.saida.as_ref().map(|s| hex(s)) }))
            .collect::<Vec<_>>(),
    });
    println!("{}", serde_json::to_string_pretty(&doc).expect("serializa"));
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("só no macOS");
}
