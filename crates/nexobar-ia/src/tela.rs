//! Emulador do quadro atual do terminal. Só o que está na tela conta: cota apagada ou
//! rolada para fora não sobrevive a um redesenho. Porta de `ClaudeTerminalScreen` (Swift e C#).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Estado {
    Texto,
    Escape,
    Csi,
    Cadeia,
    TextoEscape,
    Charset,
}

/// Quadro de terminal com limites fixos (no máximo 512 colunas e 256 linhas).
#[derive(Debug, Clone)]
pub struct Tela {
    colunas: usize,
    linhas: usize,
    celulas: Vec<Vec<char>>,
    x: usize,
    y: usize,
    salvo: (usize, usize),
    estado: Estado,
    parametros: String,
    utf8: Vec<u8>,
    utf8_total: usize,
}

impl Default for Tela {
    fn default() -> Self {
        Self::nova(160, 80)
    }
}

fn em_branco(colunas: usize, linhas: usize) -> Vec<Vec<char>> {
    vec![vec![' '; colunas]; linhas]
}

impl Tela {
    /// Tela com `colunas` (1 a 512) e `linhas` (1 a 256), fora da faixa ajustadas.
    pub fn nova(colunas: usize, linhas: usize) -> Self {
        let colunas = colunas.clamp(1, 512);
        let linhas = linhas.clamp(1, 256);
        Tela {
            colunas,
            linhas,
            celulas: em_branco(colunas, linhas),
            x: 0,
            y: 0,
            salvo: (0, 0),
            estado: Estado::Texto,
            parametros: String::new(),
            utf8: Vec::new(),
            utf8_total: 0,
        }
    }

    /// Texto do quadro: espaço final de cada linha cortado, linhas vazias das pontas fora.
    pub fn texto(&self) -> String {
        let linhas: Vec<String> = self
            .celulas
            .iter()
            .map(|l| l.iter().collect::<String>().trim_end().to_string())
            .collect();
        linhas
            .join("\n")
            .trim_matches(crate::texto::e_quebra)
            .to_string()
    }

    /// Apaga o quadro e leva o cursor ao início.
    pub fn apagar(&mut self) {
        self.limpar();
        self.x = 0;
        self.y = 0;
    }

    /// Alimenta a tela com bytes do terminal, em qualquer corte.
    pub fn alimentar(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.consumir(b);
        }
    }

    fn limpar(&mut self) {
        self.celulas = em_branco(self.colunas, self.linhas);
    }

    fn consumir(&mut self, b: u8) {
        match self.estado {
            Estado::Cadeia => {
                if b == 7 {
                    self.estado = Estado::Texto;
                } else if b == 27 {
                    self.estado = Estado::TextoEscape;
                }
                return;
            }
            Estado::TextoEscape => {
                self.estado = match b {
                    92 => Estado::Texto,
                    27 => Estado::TextoEscape,
                    _ => Estado::Cadeia,
                };
                return;
            }
            Estado::Charset => {
                self.estado = Estado::Texto;
                return;
            }
            Estado::Escape => {
                self.estado = Estado::Texto;
                match b {
                    b'[' => {
                        self.estado = Estado::Csi;
                        self.parametros.clear();
                    }
                    b']' | b'P' | b'^' | b'_' => self.estado = Estado::Cadeia,
                    b'(' | b')' | b'*' | b'+' => self.estado = Estado::Charset,
                    b'7' => self.salvo = (self.x, self.y),
                    b'8' => (self.x, self.y) = self.salvo,
                    b'D' => self.avancar_linha(),
                    b'E' => {
                        self.x = 0;
                        self.avancar_linha();
                    }
                    b'c' => self.apagar(),
                    _ => {}
                }
                return;
            }
            Estado::Csi => {
                if (0x40..=0x7e).contains(&b) {
                    self.executar_csi(b);
                    self.parametros.clear();
                    self.estado = Estado::Texto;
                } else if b == 27 {
                    self.estado = Estado::Escape;
                    self.parametros.clear();
                } else if self.parametros.len() < 64 && (0x20..=0x3f).contains(&b) {
                    self.parametros.push(char::from(b));
                } else {
                    self.parametros = "?".to_string();
                }
                return;
            }
            Estado::Texto => {}
        }

        if !self.utf8.is_empty() {
            if (0x80..=0xbf).contains(&b) {
                self.utf8.push(b);
                if self.utf8.len() == self.utf8_total {
                    let c = std::str::from_utf8(&self.utf8)
                        .ok()
                        .and_then(|s| s.chars().next())
                        .unwrap_or('\u{fffd}');
                    self.escrever(c);
                    self.utf8.clear();
                }
                return;
            }
            self.escrever('\u{fffd}');
            self.utf8.clear();
        }
        match b {
            27 => self.estado = Estado::Escape,
            13 => self.x = 0,
            10 => self.avancar_linha(),
            8 => self.x = self.x.saturating_sub(1),
            9 => self.x = (self.colunas - 1).min((self.x / 8 + 1) * 8),
            0..=31 | 127 => {}
            0xc2..=0xdf => self.iniciar_utf8(b, 2),
            0xe0..=0xef => self.iniciar_utf8(b, 3),
            0xf0..=0xf4 => self.iniciar_utf8(b, 4),
            0x80..=0xff => self.escrever('\u{fffd}'),
            _ => self.escrever(char::from(b)),
        }
    }

    fn iniciar_utf8(&mut self, b: u8, total: usize) {
        self.utf8 = vec![b];
        self.utf8_total = total;
    }

    fn escrever(&mut self, c: char) {
        if self.x >= self.colunas {
            self.x = 0;
            self.avancar_linha();
        }
        self.celulas[self.y][self.x] = c;
        self.x += 1;
    }

    fn avancar_linha(&mut self) {
        if self.y < self.linhas - 1 {
            self.y += 1;
        } else {
            self.celulas.remove(0);
            self.celulas.push(vec![' '; self.colunas]);
        }
    }

    fn executar_csi(&mut self, final_: u8) {
        if !self
            .parametros
            .bytes()
            .all(|c| c.is_ascii_digit() || c == b';')
        {
            return;
        }
        // Número que não cabe em `i64` vale 0, como o `Int($0) ?? 0` do Swift.
        let args: Vec<i64> = self
            .parametros
            .split(';')
            .map(|s| s.parse::<i64>().unwrap_or(0))
            .collect();
        let primeiro = args[0];
        let quantidade = primeiro.clamp(1, 4096) as usize;
        let modo = primeiro;
        let (maxx, maxy) = (self.colunas - 1, self.linhas - 1);
        match final_ {
            b'A' => self.y = self.y.saturating_sub(quantidade),
            b'B' => self.y = maxy.min(self.y + quantidade),
            b'C' => self.x = maxx.min(self.x + quantidade),
            b'D' => self.x = self.x.saturating_sub(quantidade),
            b'G' => self.x = maxx.min(quantidade - 1),
            b'H' | b'f' => {
                self.y = maxy.min(quantidade - 1);
                let coluna = args.get(1).copied().unwrap_or(1).max(1) as u64 - 1;
                self.x = maxx.min(usize::try_from(coluna).unwrap_or(usize::MAX));
            }
            b'K' => {
                let cursor = maxx.min(self.x);
                let (de, ate) = match modo {
                    1 => (0, cursor),
                    2 => (0, maxx),
                    _ => (cursor, maxx),
                };
                self.celulas[self.y][de..=ate].fill(' ');
            }
            b'J' => match modo {
                2 | 3 => self.limpar(),
                1 => {
                    for linha in &mut self.celulas[..self.y] {
                        linha.fill(' ');
                    }
                    self.celulas[self.y][..=maxx.min(self.x)].fill(' ');
                }
                _ => {
                    self.celulas[self.y][maxx.min(self.x)..].fill(' ');
                    for linha in &mut self.celulas[self.y + 1..] {
                        linha.fill(' ');
                    }
                }
            },
            b's' => self.salvo = (self.x, self.y),
            b'u' => (self.x, self.y) = self.salvo,
            _ => {}
        }
    }
}
