//! Envelope `telemetria-atual 1`, a resposta do verbo `atual` do script de entrega
//! (`~/.agents/scripts/worker/entregar-telemetria.sh`):
//!
//! ```text
//! telemetria-atual 1
//! pasta canonica|privada
//! atual.json <bytes>\n<conteúdo>\n   |   atual.json -   |   atual.json !
//! ia.json ...
//! estado.json ...
//! fim
//! ```
//!
//! A ordem é fixa. `-` é arquivo ausente; `!` é arquivo recusado pela máquina (link, não regular,
//! acima de 1 MiB). O conteúdo vem cru e é validado aqui com as regras de bytes do contrato
//! (uma linha de JSON terminada em LF, objeto, `v == 1`, até 64 KiB). Arquivo inválido ou
//! grande fica de fora sem invalidar os outros; envelope fora do formato é recusado inteiro.

use nexobar_contrato::leitura::{TAM_ATUAL, TAM_IA, ler_valor, versao_e_1};
use std::sync::Arc;

/// Os três arquivos, na ordem do envelope.
pub const ARQUIVOS: [&str; 3] = ["atual.json", "ia.json", "estado.json"];

/// Teto de um arquivo no script de entrega.
pub const LIMITE_SCRIPT: usize = 1024 * 1024;

/// Teto do envelope inteiro: três arquivos no teto do script e as linhas de controle.
pub const TAM_ENVELOPE: usize = 3 * (LIMITE_SCRIPT + 1) + 4096;

/// Teto do contrato para cada arquivo (o `estado.json` não tem teto próprio; vale o do
/// `atual.json`).
const LIMITES: [usize; 3] = [TAM_ATUAL, TAM_IA, TAM_ATUAL];

/// Linha de controle mais longa aceita.
const LINHA_MAX: usize = 64;

/// De qual pasta da máquina vieram os arquivos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pasta {
    Canonica,
    Privada,
}

impl Pasta {
    /// Texto da API.
    pub fn texto(self) -> &'static str {
        match self {
            Self::Canonica => "canonica",
            Self::Privada => "privada",
        }
    }

    /// Lê o texto da API.
    pub fn de_texto(t: &str) -> Option<Self> {
        match t {
            "canonica" => Some(Self::Canonica),
            "privada" => Some(Self::Privada),
            _ => None,
        }
    }
}

/// Um arquivo do envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arquivo {
    /// JSON válido, sem o `\n` final.
    Ok(Arc<[u8]>),
    /// `-`: a máquina não tem o arquivo.
    Ausente,
    /// `!`: a máquina recusou o arquivo.
    Recusado,
    /// Não passa nas regras do contrato.
    Invalido,
    /// Acima do teto do contrato.
    Grande,
}

impl Arquivo {
    /// Texto da API.
    pub fn situacao(&self) -> &'static str {
        match self {
            Self::Ok(_) => "ok",
            Self::Ausente => "ausente",
            Self::Recusado => "recusado",
            Self::Invalido => "invalido",
            Self::Grande => "grande",
        }
    }

    /// Lê o texto da API; `ok` não tem conteúdo e não volta por aqui.
    pub fn de_situacao(t: &str) -> Option<Self> {
        match t {
            "ausente" => Some(Self::Ausente),
            "recusado" => Some(Self::Recusado),
            "invalido" => Some(Self::Invalido),
            "grande" => Some(Self::Grande),
            _ => None,
        }
    }

    /// O JSON, se houver.
    pub fn json(&self) -> Option<&[u8]> {
        match self {
            Self::Ok(b) => Some(b),
            _ => None,
        }
    }
}

/// Envelope lido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    pub pasta: Pasta,
    /// Na ordem de [`ARQUIVOS`].
    pub arquivos: [Arquivo; 3],
}

/// Por que o envelope foi recusado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Erro {
    /// Acabou antes do `fim`.
    Truncado,
    /// Primeira linha diferente de `telemetria-atual 1`.
    Cabecalho,
    /// Segunda linha diferente de `pasta canonica|privada`.
    Pasta,
    /// Linha de arquivo fora do formato ou fora de ordem.
    Linha,
    /// Tamanho acima do teto do script.
    Tamanho,
    /// Falta o `\n` depois do conteúdo.
    Separador,
    /// Falta o `fim`, ou há bytes depois dele.
    Fim,
}

impl Erro {
    /// Texto curto para o estado da coleta.
    pub fn texto(self) -> &'static str {
        match self {
            Self::Truncado => "envelope truncado",
            Self::Cabecalho => "envelope sem o cabeçalho telemetria-atual 1",
            Self::Pasta => "envelope sem a linha pasta",
            Self::Linha => "envelope com linha de arquivo inválida",
            Self::Tamanho => "envelope com tamanho acima de 1 MiB",
            Self::Separador => "envelope sem o separador depois do conteúdo",
            Self::Fim => "envelope sem o fim ou com bytes depois dele",
        }
    }
}

struct Cursor<'a> {
    b: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn linha(&mut self, erro: Erro) -> Result<&'a [u8], Erro> {
        let resto = &self.b[self.pos..];
        match resto.iter().take(LINHA_MAX + 1).position(|&c| c == b'\n') {
            Some(i) => {
                self.pos += i + 1;
                Ok(&resto[..i])
            }
            None if resto.len() <= LINHA_MAX => Err(Erro::Truncado),
            None => Err(erro),
        }
    }
}

fn tamanho(t: &[u8]) -> Option<usize> {
    if t.is_empty() || t.len() > 8 || !t.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(t).ok()?.parse().ok()
}

fn validar(conteudo: &[u8], limite: usize) -> Arquivo {
    if conteudo.len() > limite {
        return Arquivo::Grande;
    }
    match ler_valor(conteudo, true, Some(limite)) {
        Ok(v) if versao_e_1(&v) => {
            Arquivo::Ok(Arc::from(conteudo.strip_suffix(b"\n").unwrap_or(conteudo)))
        }
        _ => Arquivo::Invalido,
    }
}

/// Lê o envelope inteiro. Bytes depois do `fim` recusam.
pub fn ler(b: &[u8]) -> Result<Envelope, Erro> {
    let mut c = Cursor { b, pos: 0 };
    if c.linha(Erro::Cabecalho)? != b"telemetria-atual 1" {
        return Err(Erro::Cabecalho);
    }
    let pasta = match c.linha(Erro::Pasta)? {
        b"pasta canonica" => Pasta::Canonica,
        b"pasta privada" => Pasta::Privada,
        _ => return Err(Erro::Pasta),
    };
    let mut arquivos: [Arquivo; 3] = [Arquivo::Ausente, Arquivo::Ausente, Arquivo::Ausente];
    for (i, nome) in ARQUIVOS.iter().enumerate() {
        let linha = c.linha(Erro::Linha)?;
        let resto = linha
            .strip_prefix(nome.as_bytes())
            .and_then(|r| r.strip_prefix(b" "))
            .ok_or(Erro::Linha)?;
        arquivos[i] = match resto {
            b"-" => Arquivo::Ausente,
            b"!" => Arquivo::Recusado,
            t => {
                let n = tamanho(t).ok_or(Erro::Linha)?;
                if n > LIMITE_SCRIPT {
                    return Err(Erro::Tamanho);
                }
                let fim = c.pos + n;
                if fim >= b.len() {
                    return Err(Erro::Truncado);
                }
                if b[fim] != b'\n' {
                    return Err(Erro::Separador);
                }
                let a = validar(&b[c.pos..fim], LIMITES[i]);
                c.pos = fim + 1;
                a
            }
        };
    }
    if c.linha(Erro::Fim)? != b"fim" || c.pos != b.len() {
        return Err(Erro::Fim);
    }
    Ok(Envelope { pasta, arquivos })
}

/// O envelope já chegou inteiro? Usado para não esperar o fim do stdout.
pub fn completo(b: &[u8]) -> bool {
    b.ends_with(b"fim\n") && ler(b).is_ok()
}

#[cfg(test)]
mod testes {
    use super::*;

    fn arq(nome: &str, conteudo: Option<&[u8]>) -> Vec<u8> {
        match conteudo {
            None => format!("{nome} -\n").into_bytes(),
            Some(c) => {
                let mut v = format!("{nome} {}\n", c.len()).into_bytes();
                v.extend_from_slice(c);
                v.push(b'\n');
                v
            }
        }
    }

    fn env(pasta: &str, a: Option<&[u8]>, i: Option<&[u8]>, e: Option<&[u8]>) -> Vec<u8> {
        let mut v = format!("telemetria-atual 1\npasta {pasta}\n").into_bytes();
        v.extend(arq("atual.json", a));
        v.extend(arq("ia.json", i));
        v.extend(arq("estado.json", e));
        v.extend_from_slice(b"fim\n");
        v
    }

    const ATUAL: &[u8] = b"{\"v\":1,\"host\":\"h\",\"ts\":1}\n";
    const ESTADO: &[u8] = b"{\"v\":1,\"pid\":1,\"produtor\":\"p\"}\n";

    #[test]
    fn valido() {
        let b = env("canonica", Some(ATUAL), None, Some(ESTADO));
        let e = ler(&b).unwrap();
        assert_eq!(e.pasta, Pasta::Canonica);
        assert_eq!(e.arquivos[0].json(), Some(&ATUAL[..ATUAL.len() - 1]));
        assert_eq!(e.arquivos[1], Arquivo::Ausente);
        assert_eq!(e.arquivos[2].situacao(), "ok");
        assert!(completo(&b));
    }

    #[test]
    fn privada_e_recusado() {
        let mut b = b"telemetria-atual 1\npasta privada\natual.json !\n".to_vec();
        b.extend(arq("ia.json", None));
        b.extend(arq("estado.json", Some(ESTADO)));
        b.extend_from_slice(b"fim\n");
        let e = ler(&b).unwrap();
        assert_eq!(e.pasta, Pasta::Privada);
        assert_eq!(e.arquivos[0], Arquivo::Recusado);
    }

    #[test]
    fn conteudo_invalido_fica_de_fora_sem_derrubar_o_resto() {
        for ruim in [
            &b""[..],
            b"lixo\n",
            b"{\"v\":2}\n",
            b"[1]\n",
            b"{\"v\":1}",
            b"{\"v\":1}\r\n",
            b"{\"v\":1}\n{\"v\":1}\n",
        ] {
            let b = env("canonica", Some(ruim), None, Some(ESTADO));
            let e = ler(&b).unwrap_or_else(|x| panic!("{ruim:?}: {x:?}"));
            assert_eq!(e.arquivos[0], Arquivo::Invalido, "{ruim:?}");
            assert_eq!(e.arquivos[2].situacao(), "ok");
        }
    }

    #[test]
    fn grande_e_consumido() {
        let mut g = b"{\"v\":1,\"x\":\"".to_vec();
        g.extend(std::iter::repeat_n(b'a', TAM_ATUAL));
        g.extend_from_slice(b"\"}\n");
        let b = env("canonica", Some(&g), None, Some(ESTADO));
        let e = ler(&b).unwrap();
        assert_eq!(e.arquivos[0], Arquivo::Grande);
        assert_eq!(e.arquivos[2].situacao(), "ok");
    }

    #[test]
    fn gigante_recusa() {
        let b = b"telemetria-atual 1\npasta canonica\natual.json 1048577\n";
        assert_eq!(ler(b), Err(Erro::Tamanho));
        let b = b"telemetria-atual 1\npasta canonica\natual.json 999999999\n";
        assert_eq!(ler(b), Err(Erro::Linha));
    }

    #[test]
    fn truncado_em_cada_ponto() {
        let b = env("canonica", Some(ATUAL), Some(ATUAL), Some(ESTADO));
        for n in 0..b.len() {
            let r = ler(&b[..n]);
            assert!(r.is_err(), "corte em {n}");
            assert!(!completo(&b[..n]));
        }
        assert!(ler(&b).is_ok());
    }

    #[test]
    fn lixo() {
        let ok = env("canonica", Some(ATUAL), None, None);
        let mut depois = ok.clone();
        depois.extend_from_slice(b"x");
        assert_eq!(ler(&depois), Err(Erro::Fim));
        let mut casos: Vec<(Vec<u8>, Erro)> = vec![
            (b"telemetria-atual 2\n".to_vec(), Erro::Cabecalho),
            (b"HTTP/1.1 200 OK\n".to_vec(), Erro::Cabecalho),
            (b"telemetria-atual 1\npasta outra\n".to_vec(), Erro::Pasta),
            (
                b"telemetria-atual 1\npasta canonica\nia.json -\n".to_vec(),
                Erro::Linha,
            ),
            (
                b"telemetria-atual 1\npasta canonica\natual.json +5\n".to_vec(),
                Erro::Linha,
            ),
            (
                b"telemetria-atual 1\npasta canonica\natual.json 2\n{}X".to_vec(),
                Erro::Separador,
            ),
            (vec![b'x'; 1000], Erro::Cabecalho),
        ];
        let mut sem_fim = ok[..ok.len() - 4].to_vec();
        sem_fim.extend_from_slice(b"fin\n");
        casos.push((sem_fim, Erro::Fim));
        for (b, esperado) in casos {
            assert_eq!(ler(&b), Err(esperado), "{:?}", String::from_utf8_lossy(&b));
        }
    }
}
