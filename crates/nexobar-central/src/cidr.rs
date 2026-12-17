//! Faixas de clientes (`a.b.c.d/n`, `x:y::/n`, ou um endereço só).

use std::net::IpAddr;

/// Uma faixa de endereços.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Faixa {
    rede: IpAddr,
    prefixo: u8,
}

/// `::ffff:a.b.c.d` vira `a.b.c.d`: o listener em `[::]` entrega IPv4 assim.
pub fn normalizar(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 => v4,
    }
}

fn bits(ip: IpAddr) -> (u128, u8) {
    match ip {
        IpAddr::V4(a) => (u128::from(u32::from(a)), 32),
        IpAddr::V6(a) => (u128::from(a), 128),
    }
}

fn mascara(prefixo: u8, largura: u8) -> u128 {
    if prefixo == 0 {
        0
    } else {
        (u128::MAX << (128 - u32::from(prefixo))) >> (128 - u32::from(largura))
    }
}

impl Faixa {
    /// Lê `ip/prefixo` ou `ip`. Bits de host ligados na rede (`10.0.0.1/8`) recusam: o mais
    /// provável é engano de digitação.
    pub fn ler(texto: &str) -> Option<Self> {
        let (ip, prefixo) = match texto.split_once('/') {
            Some((ip, p)) => (ip, Some(p)),
            None => (texto, None),
        };
        let rede = normalizar(ip.parse::<IpAddr>().ok()?);
        let (valor, largura) = bits(rede);
        let prefixo = match prefixo {
            Some(p) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && p.len() <= 3 => {
                p.parse::<u8>().ok()?
            }
            Some(_) => return None,
            None => largura,
        };
        if prefixo > largura || valor & !mascara(prefixo, largura) != 0 {
            return None;
        }
        Some(Self { rede, prefixo })
    }

    /// O endereço está na faixa? IPv4 só casa com faixa IPv4, IPv6 com IPv6.
    pub fn contem(&self, ip: IpAddr) -> bool {
        let ip = normalizar(ip);
        let (a, la) = bits(ip);
        let (r, lr) = bits(self.rede);
        la == lr && (a & mascara(self.prefixo, la)) == r
    }
}

/// Cliente aceito: loopback sempre (o healthcheck vem de dentro); os outros, pelas faixas.
pub fn permitido(faixas: &[Faixa], ip: IpAddr) -> bool {
    let ip = normalizar(ip);
    ip.is_loopback() || faixas.iter().any(|f| f.contem(ip))
}

#[cfg(test)]
mod testes {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn ipv4() {
        let f = Faixa::ler("192.168.0.0/16").unwrap();
        assert!(f.contem(ip("192.168.68.10")));
        assert!(!f.contem(ip("192.169.0.1")));
        assert!(f.contem(ip("::ffff:192.168.1.1")));
        assert!(!f.contem(ip("fe80::1")));
        let um = Faixa::ler("192.0.2.7").unwrap();
        assert!(um.contem(ip("192.0.2.7")) && !um.contem(ip("192.0.2.8")));
        let todos = Faixa::ler("0.0.0.0/0").unwrap();
        assert!(todos.contem(ip("203.0.113.1")));
    }

    #[test]
    fn ipv6() {
        let f = Faixa::ler("fd00::/8").unwrap();
        assert!(f.contem(ip("fd12:3456::1")));
        assert!(!f.contem(ip("fe80::1")));
        assert!(!f.contem(ip("10.0.0.1")));
        assert!(Faixa::ler("::/0").unwrap().contem(ip("2001:db8::1")));
    }

    #[test]
    fn invalidas() {
        for t in [
            "",
            "10.0.0.0/",
            "10.0.0.0/33",
            "10.0.0.1/8",
            "10.0.0.0/+8",
            "x/8",
            "fd00::/129",
            "10.0.0.0/8/1",
            " 10.0.0.0/8",
        ] {
            assert!(Faixa::ler(t).is_none(), "{t}");
        }
    }

    #[test]
    fn loopback_sempre() {
        let f = [Faixa::ler("10.0.0.0/8").unwrap()];
        assert!(permitido(&f, ip("127.0.0.1")));
        assert!(permitido(&f, ip("::1")));
        assert!(permitido(&f, ip("::ffff:127.0.0.1")));
        assert!(permitido(&f, ip("10.1.2.3")));
        assert!(!permitido(&f, ip("192.168.0.1")));
        assert!(!permitido(&[], ip("192.168.0.1")));
    }
}
