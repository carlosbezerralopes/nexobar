//! Emulador de tela: casos dos testes do Swift (`ClaudeUsageParserTests`).

use nexobar_ia::claude_uso::interpretar;
use nexobar_ia::tela::Tela;
use std::path::PathBuf;

const AGORA: i64 = 1_792_767_600; // 2026-10-23T15:00:00Z

fn painel() -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ia/claude-painel.txt");
    std::fs::read_to_string(p).unwrap()
}

fn usos(texto: &str) -> Vec<f64> {
    interpretar(texto, AGORA)
        .unwrap()
        .janelas
        .iter()
        .map(|j| j.uso.unwrap())
        .collect()
}

#[test]
fn redesenho_troca_valores_antigos_e_o_refreshing() {
    let mut tela = Tela::default();
    let antigo = painel().replace("40%", "39%").replace("42%", "41%") + "\nRefreshing…";
    tela.alimentar(antigo.replace('\n', "\r\n").as_bytes());
    assert!(interpretar(&tela.texto(), AGORA).is_err());
    tela.alimentar(b"\x1b[H\x1b[J");
    tela.alimentar(painel().replace('\n', "\r\n").as_bytes());
    assert_eq!(usos(&tela.texto()), [40.0, 42.0, 0.0]);
    assert!(!tela.texto().contains("39%") && !tela.texto().contains("Refreshing"));
}

#[test]
fn cursor_para_cima_apagar_e_retorno_nao_concatenam_quadros() {
    let mut tela = Tela::nova(40, 4);
    tela.alimentar(b"Current session\r\n39% used\r\nRefreshing");
    tela.alimentar(b"\x1b[2A\r\x1b[KCurrent session\r\n\x1b[2K40% used\r\n\x1b[K");
    assert_eq!(tela.texto(), "Current session\n40% used");
    tela.alimentar(b"\rhello\x08!\tX");
    assert!(tela.texto().contains("hell!   X"), "{}", tela.texto());
}

#[test]
fn qualquer_corte_de_bytes_preserva_utf8_e_escapes() {
    let entrada = format!(
        "\x1b]0;discard this title\x07\x1b[31m{}\x1b[0m",
        painel().replace('\n', "\r\n")
    );
    let mut tela = Tela::default();
    for b in entrada.bytes() {
        tela.alimentar(&[b]);
    }
    assert_eq!(usos(&tela.texto()), [40.0, 42.0, 0.0]);
    assert!(tela.texto().contains("What's contributing"));
    assert!(!tela.texto().contains("discard this title"));
    let mut unicode = Tela::nova(40, 2);
    for b in "Semanal · █░ ação".bytes() {
        unicode.alimentar(&[b]);
    }
    assert_eq!(unicode.texto(), "Semanal · █░ ação");
}

#[test]
fn salvar_restaurar_e_modos_de_apagar() {
    let mut tela = Tela::nova(12, 4);
    tela.alimentar(b"abc\x1b[s\x1b[3;5HX\x1b[uD\x1b[2B\x1b[1GY\x1b[2CZ\x1b[1D!");
    assert_eq!(tela.texto(), "abcD\n\nY  !X");
    tela.alimentar(b"\x1b[1;2H\x1b[1J");
    assert!(tela.texto().starts_with("  cD"), "{:?}", tela.texto());
    tela.alimentar(b"\x1b[2J");
    assert_eq!(tela.texto(), "");
    tela.alimentar(b"\x1b[1;1Habc\x1b[2G\x1b[1K");
    assert_eq!(tela.texto(), "  c");
}

#[test]
fn cadeias_sao_descartadas_e_a_tela_fica_limitada() {
    let mut tela = Tela::nova(20, 3);
    tela.alimentar(b"\x1bPignored\x1b\\\x1b]ignored\x1b\\visible");
    assert_eq!(tela.texto(), "visible");
    tela.alimentar("\r\nxxxxxxxxxx".repeat(10_000).as_bytes());
    assert!(tela.texto().len() <= 62, "{}", tela.texto().len());
    assert!(!tela.texto().contains("visible"));
    let enorme = format!("\x1b[{}H", "9".repeat(80));
    tela.alimentar(enorme.as_bytes());
    assert!(tela.texto().len() <= 62);
}

#[test]
fn limites_de_tamanho_e_bytes_invalidos() {
    let mut tela = Tela::nova(0, 9999);
    tela.alimentar(&[0xc3, 0x28, 0xff, b'a']);
    let t = tela.texto();
    assert!(
        t.contains('\u{fffd}') && t.contains('a') && t.contains('('),
        "{t:?}"
    );
    tela.alimentar(b"\x1bcz");
    assert_eq!(tela.texto(), "z");
}
