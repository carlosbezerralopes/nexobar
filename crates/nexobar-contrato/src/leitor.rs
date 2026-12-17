//! Regras de frescor dos leitores (seção 10 do contrato).

use crate::ia::Conta;

/// `cadencia_s` quando o `atual.json` não traz o campo (rev 1).
pub const CADENCIA_PADRAO_S: i64 = 5;
/// `cadencia_s` do `ia.json` quando ausente.
pub const CADENCIA_IA_PADRAO_S: i64 = 300;

/// `atual.json` fresco: `ts` até `max(3 × cadencia_s, 15)` s antes de `agora`.
pub fn atual_fresco(ts: i64, cadencia_s: Option<i64>, agora: i64) -> bool {
    let limite = (3 * cadencia_s.unwrap_or(CADENCIA_PADRAO_S)).max(15);
    agora - ts <= limite
}

/// Conta de IA fresca: sem `erro` e com `lido` até `cadencia_s + 120` s antes de `agora`.
pub fn conta_fresca(conta: &Conta, cadencia_s: Option<i64>, agora: i64) -> bool {
    if conta.tem_erro() {
        return false;
    }
    let Some(lido) = conta.lido.valor() else {
        return false;
    };
    agora - lido <= cadencia_s.unwrap_or(CADENCIA_IA_PADRAO_S) + 120
}
