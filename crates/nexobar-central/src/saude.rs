//! `nexobar central --saude`: o `healthcheck` do container (a imagem não tem cliente HTTP).
//!
//! Lê só a `escuta` da configuração e pede `GET /v1/saude` ao próprio central, pelo loopback
//! quando a escuta é `0.0.0.0` ou `[::]` (loopback sempre passa no `403`). Não cria pasta, não
//! sobe thread e não instala o gancho de panic. Saída 0 só com `200` e `"ok":true`.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

/// Prazo total: conexão, pedido e resposta.
pub const PRAZO: Duration = Duration::from_secs(3);

/// A resposta de `/v1/saude` cabe com folga.
const RESPOSTA_MAX: usize = 16 * 1024;

/// Para onde o `--saude` conecta: o loopback da mesma família quando a escuta é "qualquer".
pub fn alvo(escuta: SocketAddr) -> SocketAddr {
    let ip = match escuta.ip() {
        IpAddr::V4(v) if v.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(v) if v.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    SocketAddr::new(ip, escuta.port())
}

/// Pede `/v1/saude` em `escuta`. `Ok` com o corpo, ou o motivo curto da falha.
pub fn consultar(escuta: SocketAddr, prazo: Duration) -> Result<Vec<u8>, String> {
    let alvo = alvo(escuta);
    let fim = Instant::now() + prazo;
    let mut s =
        TcpStream::connect_timeout(&alvo, prazo).map_err(|e| format!("{alvo}: {:?}", e.kind()))?;
    s.set_write_timeout(Some(prazo))
        .map_err(|e| format!("{:?}", e.kind()))?;
    s.write_all(
        format!("GET /v1/saude HTTP/1.1\r\nHost: {alvo}\r\nConnection: close\r\n\r\n").as_bytes(),
    )
    .map_err(|e| format!("pedido: {:?}", e.kind()))?;
    let mut r = Vec::new();
    let mut bloco = [0u8; 4096];
    loop {
        let resta = fim.saturating_duration_since(Instant::now());
        if resta.is_zero() {
            return Err(format!("sem resposta em {} s", prazo.as_secs()));
        }
        s.set_read_timeout(Some(resta))
            .map_err(|e| format!("{:?}", e.kind()))?;
        match s.read(&mut bloco) {
            Ok(0) => break,
            Ok(n) => {
                r.extend_from_slice(&bloco[..n]);
                if r.len() > RESPOSTA_MAX {
                    return Err("resposta grande demais".into());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("resposta: {:?}", e.kind())),
        }
    }
    avaliar(&r)
}

/// Aceita só `HTTP/1.x 200` com corpo JSON `{"ok":true,...}`.
fn avaliar(r: &[u8]) -> Result<Vec<u8>, String> {
    let fim_cab = r
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("resposta sem cabeçalho completo")?;
    let linha = r[..fim_cab].split(|&b| b == b'\r').next().unwrap_or(&[]);
    let linha = String::from_utf8_lossy(linha);
    let mut partes = linha.split(' ');
    let versao_ok = partes.next().is_some_and(|v| v.starts_with("HTTP/1."));
    let codigo = partes.next().unwrap_or("");
    if !versao_ok || codigo != "200" {
        return Err(format!("status {}", linha.trim()));
    }
    let corpo = &r[fim_cab + 4..];
    let v: serde_json::Value =
        serde_json::from_slice(corpo).map_err(|_| "corpo não é JSON".to_string())?;
    if v.get("ok") == Some(&serde_json::Value::Bool(true)) {
        Ok(corpo.to_vec())
    } else {
        Err("ok diferente de true".into())
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn alvo_troca_qualquer_por_loopback() {
        let a = |s: &str| alvo(s.parse().unwrap()).to_string();
        assert_eq!(a("0.0.0.0:8790"), "127.0.0.1:8790");
        assert_eq!(a("[::]:8790"), "[::1]:8790");
        assert_eq!(a("192.0.2.5:8790"), "192.0.2.5:8790");
        assert_eq!(a("127.0.0.1:1"), "127.0.0.1:1");
    }

    #[test]
    fn avaliar_exige_200_e_ok_verdadeiro() {
        let ok = b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\n{\"ok\":true}";
        assert!(avaliar(ok).is_ok());
        assert!(avaliar(b"HTTP/1.1 403 Forbidden\r\n\r\n{\"ok\":true}").is_err());
        assert!(avaliar(b"HTTP/1.1 200 OK\r\n\r\n{\"ok\":false}").is_err());
        assert!(avaliar(b"HTTP/1.1 200 OK\r\n\r\nnada").is_err());
        assert!(avaliar(b"HTTP/1.1 200 OK\r\n").is_err());
        assert!(avaliar(b"SSH-2.0-x\r\n\r\n{\"ok\":true}").is_err());
    }
}
