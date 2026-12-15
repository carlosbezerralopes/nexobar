//! Remoção de sequências ANSI de saída de CLI (CSI e OSC; opcionalmente seleção de charset).

/// Tira `ESC [ ... final` e `ESC ] ... (BEL | ESC \)`. Com `charset`, também `ESC ( X` e
/// `ESC ) X`. Sequência incompleta fica como veio.
pub(crate) fn limpar(texto: &str, charset: bool) -> String {
    let b = texto.as_bytes();
    let mut saida = String::with_capacity(texto.len());
    let mut i = 0;
    let mut inicio_livre = 0;
    while i < b.len() {
        if b[i] != 0x1b {
            i += 1;
            continue;
        }
        let fim = sequencia(b, i, charset);
        if let Some(fim) = fim {
            saida.push_str(&texto[inicio_livre..i]);
            i = fim;
            inicio_livre = fim;
        } else {
            i += 1;
        }
    }
    saida.push_str(&texto[inicio_livre..]);
    saida
}

fn sequencia(b: &[u8], esc: usize, charset: bool) -> Option<usize> {
    let mut i = esc + 1;
    match *b.get(i)? {
        b'[' => {
            i += 1;
            while b
                .get(i)
                .is_some_and(|c| matches!(c, b'0'..=b'9' | b';' | b':' | b'?'))
            {
                i += 1;
            }
            while b.get(i).is_some_and(|c| (0x20..=0x2f).contains(c)) {
                i += 1;
            }
            b.get(i)
                .filter(|c| (0x40..=0x7e).contains(*c))
                .map(|_| i + 1)
        }
        b']' => {
            i += 1;
            while b.get(i).is_some_and(|c| *c != 0x07 && *c != 0x1b) {
                i += 1;
            }
            match *b.get(i)? {
                0x07 => Some(i + 1),
                _ if b.get(i + 1) == Some(&b'\\') => Some(i + 2),
                _ => None,
            }
        }
        b'(' | b')' if charset => b
            .get(i + 1)
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|_| i + 2),
        _ => None,
    }
}
