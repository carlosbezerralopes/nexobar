//! O código do serviço nunca cita arquivo de sessão, chaveiro ou cofre do sistema. As contas
//! do Claude saem só do `.claude.json`. Os termos são montados por partes para este arquivo
//! não conter o que proíbe (ele fica em `tests/`, fora da varredura).

use std::fs;
use std::path::{Path, PathBuf};

fn termos() -> Vec<String> {
    let partes: [&[&str]; 9] = [
        &[".creden", "tials"],
        &["key", "chain"],
        &["credential", " manager"],
        &["credential", "_manager"],
        &["credential", "manager"],
        &["Cred", "ReadW"],
        &["Cred", "Enumerate"],
        &["Sec", "Item"],
        &["find-generic", "-password"],
    ];
    partes.iter().map(|p| p.concat().to_lowercase()).collect()
}

fn arquivos_rs(pasta: &Path, saida: &mut Vec<PathBuf>) {
    for entrada in fs::read_dir(pasta).into_iter().flatten().flatten() {
        let caminho = entrada.path();
        if caminho.is_dir() {
            arquivos_rs(&caminho, saida);
        } else if caminho.extension().is_some_and(|e| e == "rs") {
            saida.push(caminho);
        }
    }
}

/// Citações proibidas num texto, sem diferenciar maiúsculas.
fn citacoes(texto: &str) -> Vec<String> {
    let t = texto.to_lowercase();
    termos()
        .into_iter()
        .filter(|termo| t.contains(termo))
        .collect()
}

#[test]
fn varredura_pega_cada_termo() {
    for termo in termos() {
        let achado = citacoes(&format!("// usa {} aqui", termo.to_uppercase()));
        assert_eq!(
            achado,
            vec![termo.clone()],
            "o termo {termo:?} passaria sem aviso"
        );
    }
    assert!(citacoes("let conta = oauth_account();").is_empty());
}

#[test]
fn nenhum_crate_cita_credencial_ou_chaveiro() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut arquivos = Vec::new();
    for c in fs::read_dir(&crates).unwrap().flatten() {
        arquivos_rs(&c.path().join("src"), &mut arquivos);
    }
    let proprios = arquivos
        .iter()
        .filter(|a| a.to_string_lossy().contains("nexobar-ia"))
        .count();
    assert!(
        proprios >= 10,
        "a varredura não achou o código do crate: {proprios} arquivos"
    );
    let mut violacoes = Vec::new();
    for a in &arquivos {
        let texto = fs::read_to_string(a).unwrap();
        for termo in citacoes(&texto) {
            violacoes.push(format!("{}: {termo}", a.display()));
        }
    }
    assert!(
        violacoes.is_empty(),
        "citações proibidas:\n{}",
        violacoes.join("\n")
    );
}
