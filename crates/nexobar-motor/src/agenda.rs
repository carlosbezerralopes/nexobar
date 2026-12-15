//! Agenda de IA: regras puras de quando consultar de novo (seção 5 do contrato).
//!
//! Sem relógio, sem disco e sem estado: entram números, sai um número ou um booleano.

use crate::provedor::TipoFalha;

/// Primeira espera depois de uma falha de Codex, Kiro, Antigravity ou Copilot, em segundos.
pub const ESPERA_INICIAL_S: i64 = 60;
/// Teto da espera crescente, em segundos.
pub const ESPERA_MAXIMA_S: i64 = 1800;
/// Espera depois de um limite de taxa, em segundos.
pub const ESPERA_LIMITE_DE_TAXA_S: i64 = 900;
/// Intervalo mínimo entre a última tentativa e uma consulta pedida, em segundos.
pub const INTERVALO_MINIMO_PEDIDO_S: i64 = 30;

/// `proximo` depois de uma leitura boa: `tentado + ia_s`.
pub fn proximo_apos_leitura(tentado: i64, ia_s: i64) -> i64 {
    tentado + ia_s
}

/// Espera, em segundos, depois da falha número `falhas_seguidas` (a primeira é 1).
///
/// - Claude: `ia_s`, qualquer que seja a falha.
/// - Limite de taxa nos outros clientes: 900 s.
/// - Outras falhas nos outros clientes: 60 s, dobrando a cada falha seguida até 1800 s.
pub fn espera_apos_falha(cliente: &str, tipo: TipoFalha, falhas_seguidas: u32, ia_s: i64) -> i64 {
    if cliente == "claude" {
        return ia_s;
    }
    if tipo == TipoFalha::LimiteDeTaxa {
        return ESPERA_LIMITE_DE_TAXA_S;
    }
    // 60 << 5 = 1920 já passa do teto; limitar o expoente evita o estouro do deslocamento.
    let expoente = falhas_seguidas.saturating_sub(1).min(5);
    (ESPERA_INICIAL_S << expoente).min(ESPERA_MAXIMA_S)
}

/// A conta já pode ser consultada: nunca tentou, ou `agora` chegou em `proximo`.
pub fn devida(proximo: Option<i64>, agora: i64) -> bool {
    proximo.is_none_or(|p| agora >= p)
}

/// Um pedido vale se passaram ao menos 30 s desde a última tentativa. Pedido que não vale é
/// descartado, não adiado. Conta sem tentativa aceita o pedido.
pub fn pedido_vale(tentado: Option<i64>, agora: i64) -> bool {
    tentado.is_none_or(|t| agora - t >= INTERVALO_MINIMO_PEDIDO_S)
}

/// `proximo` de uma conta que leu bem, depois de `ia_s` mudar: nunca passa de `tentado + ia_s`.
pub fn proximo_apos_mudanca_de_cadencia(proximo: Option<i64>, tentado: i64, ia_s: i64) -> i64 {
    let limite = proximo_apos_leitura(tentado, ia_s);
    proximo.map_or(limite, |p| p.min(limite))
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn espera_dobra_de_60_ate_1800() {
        let esperas: Vec<i64> = (1..=9)
            .map(|n| espera_apos_falha("codex", TipoFalha::Indisponivel, n, 300))
            .collect();
        assert_eq!(esperas, [60, 120, 240, 480, 960, 1800, 1800, 1800, 1800]);
        // Contagem absurda não estoura.
        assert_eq!(
            espera_apos_falha("kiro", TipoFalha::Indisponivel, u32::MAX, 300),
            1800
        );
        assert_eq!(
            espera_apos_falha("kiro", TipoFalha::Indisponivel, 0, 300),
            60
        );
    }

    #[test]
    fn limite_de_taxa_espera_900_nos_outros_clientes() {
        for cli in ["codex", "kiro", "antigravity", "copilot"] {
            for n in [1, 2, 7] {
                assert_eq!(espera_apos_falha(cli, TipoFalha::LimiteDeTaxa, n, 300), 900);
            }
        }
    }

    #[test]
    fn claude_sempre_espera_ia_s() {
        for tipo in [TipoFalha::Indisponivel, TipoFalha::LimiteDeTaxa] {
            for n in [1, 3, 20] {
                assert_eq!(espera_apos_falha("claude", tipo, n, 420), 420);
            }
        }
    }

    #[test]
    fn devida_so_quando_proximo_chega() {
        assert!(devida(None, 100));
        assert!(!devida(Some(101), 100));
        assert!(devida(Some(100), 100));
        assert!(devida(Some(99), 100));
    }

    #[test]
    fn pedido_vale_depois_de_30_s() {
        assert!(pedido_vale(None, 100));
        assert!(!pedido_vale(Some(100), 100));
        assert!(!pedido_vale(Some(71), 100));
        assert!(pedido_vale(Some(70), 100));
        // Relógio que voltou: a tentativa "no futuro" não vale como 30 s.
        assert!(!pedido_vale(Some(130), 100));
    }

    #[test]
    fn mudanca_de_cadencia_so_encurta() {
        assert_eq!(
            proximo_apos_mudanca_de_cadencia(Some(1300), 1000, 120),
            1120
        );
        assert_eq!(
            proximo_apos_mudanca_de_cadencia(Some(1100), 1000, 300),
            1100
        );
        assert_eq!(proximo_apos_mudanca_de_cadencia(None, 1000, 300), 1300);
    }
}
