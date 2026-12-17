//! HTTP/1.1 mínimo, só leitura, na biblioteca padrão.
//!
//! - Uma thread de accept (listener não bloqueante, em fatias que batem no cão de guarda) e um
//!   pool fixo de [`TRABALHADORES`], cada um com fila própria (sem trava entre eles, para que
//!   todos batam); [`FILA`] conexões à espera no total. Filas cheias: `503` e fecha.
//! - Cliente fora das faixas da configuração (loopback sempre passa: o `healthcheck`): a thread
//!   de accept decide pelo IP de origem, antes de ler qualquer byte. Ela escreve um `403` curto
//!   sem esperar e fecha; a conexão nunca ocupa trabalhador nem vaga de fila, e quem abre
//!   conexões e não manda nada (slowloris) não atrasa um cliente permitido.
//! - Uma requisição por conexão (`Connection: close`). Só `GET` e `HEAD`; corpo na requisição
//!   recusa (`400`). Cabeçalho até [`CABECALHO_MAX`] bytes e [`CAMPOS_MAX`] campos (`431`).
//!   Prazo total de leitura de [`PRAZO_CONEXAO`] por conexão (`408`) e prazo total de escrita de
//!   [`PRAZO_CONEXAO`] por resposta: um cliente que lê devagar não prende o trabalhador nem
//!   deixa o cão de guarda sem batida.
//! - Respostas prontas na memória, com `ETag`, `Cache-Control: no-cache` e `304` para
//!   `If-None-Match` que casa.

use crate::cidr::{Faixa, normalizar, permitido};
use crate::guarda::{Batida, Guarda};
use crate::painel::{Painel, Resposta};
use nexobar_remotos::nome_valido;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const TRABALHADORES: usize = 4;
pub const FILA: usize = 16;
pub const CABECALHO_MAX: usize = 8 * 1024;
pub const CAMPOS_MAX: usize = 32;
pub const PRAZO_CONEXAO: Duration = Duration::from_secs(5);

/// Bytes por escrita: cada uma é uma volta do laço de prazo, que bate no cão de guarda.
const BLOCO_ESCRITA: usize = 16 * 1024;

/// Quem pode consultar.
#[derive(Debug, Clone)]
pub struct Acesso {
    pub faixas: Vec<Faixa>,
    /// Loopback sempre passa. Só os testes desligam, para exercitar o `403`.
    pub loopback: bool,
}

impl Acesso {
    pub fn permite(&self, ip: IpAddr) -> bool {
        if self.loopback {
            permitido(&self.faixas, ip)
        } else {
            let ip = normalizar(ip);
            self.faixas.iter().any(|f| f.contem(ip))
        }
    }
}

fn texto_status(codigo: u16) -> &'static str {
    match codigo {
        200 => "OK",
        304 => "Not Modified",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        431 => "Request Header Fields Too Large",
        503 => "Service Unavailable",
        505 => "HTTP Version Not Supported",
        _ => "Error",
    }
}

/// Resposta completa, em bytes.
fn montar(codigo: u16, etag: Option<&str>, corpo: &[u8], com_corpo: bool) -> Vec<u8> {
    let mut r = format!("HTTP/1.1 {codigo} {}\r\n", texto_status(codigo));
    if codigo != 304 {
        r.push_str("Content-Type: application/json; charset=utf-8\r\n");
        r.push_str(&format!("Content-Length: {}\r\n", corpo.len()));
    }
    if let Some(e) = etag {
        r.push_str(&format!("ETag: {e}\r\n"));
    }
    if codigo == 405 {
        r.push_str("Allow: GET, HEAD\r\n");
    }
    r.push_str(
        "Cache-Control: no-cache\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
    );
    let mut b = r.into_bytes();
    if com_corpo && codigo != 304 {
        b.extend_from_slice(corpo);
    }
    b
}

/// Resposta de erro com corpo `{"v":1,"erro":…}`.
pub fn erro(codigo: u16, com_corpo: bool) -> Vec<u8> {
    let corpo = format!(
        "{{\"v\":1,\"erro\":\"{}\"}}\n",
        texto_status(codigo).to_ascii_lowercase()
    );
    montar(codigo, None, corpo.as_bytes(), com_corpo)
}

/// O `If-None-Match` casa com `etag`? Aceita lista, `*` e `W/` (comparação fraca).
pub fn casa(if_none_match: &str, etag: &str) -> bool {
    if_none_match
        .split(',')
        .map(str::trim)
        .any(|t| t == "*" || t.strip_prefix("W/").unwrap_or(t) == etag)
}

/// Requisição já lida.
#[derive(Debug, PartialEq, Eq)]
struct Pedido<'a> {
    head: bool,
    caminho: &'a str,
    if_none_match: Option<String>,
}

/// Lê a linha de pedido e os campos. Erro: o código da resposta.
fn analisar(cab: &[u8]) -> Result<Pedido<'_>, (u16, bool)> {
    let texto = std::str::from_utf8(cab).map_err(|_| (400, true))?;
    let mut linhas = texto.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l));
    let primeira = linhas.next().ok_or((400, true))?;
    let mut partes = primeira.split(' ');
    let (Some(metodo), Some(alvo), Some(versao), None) =
        (partes.next(), partes.next(), partes.next(), partes.next())
    else {
        return Err((400, true));
    };
    let head = metodo == "HEAD";
    if versao != "HTTP/1.1" && versao != "HTTP/1.0" {
        return Err((
            if versao.starts_with("HTTP/") {
                505
            } else {
                400
            },
            !head,
        ));
    }
    if metodo.is_empty() || !metodo.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err((400, true));
    }
    if metodo != "GET" && !head {
        return Err((405, true));
    }
    if !alvo.starts_with('/') {
        return Err((400, !head));
    }
    let mut if_none_match: Option<String> = None;
    let mut campos = 0;
    for l in linhas {
        if l.is_empty() {
            break;
        }
        campos += 1;
        if campos > CAMPOS_MAX {
            return Err((431, !head));
        }
        let (nome, valor) = l.split_once(':').ok_or((400, !head))?;
        if nome.is_empty()
            || nome
                .bytes()
                .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
        {
            return Err((400, !head));
        }
        let valor = valor.trim();
        if nome.eq_ignore_ascii_case("content-length") && valor != "0"
            || nome.eq_ignore_ascii_case("transfer-encoding")
        {
            return Err((400, !head));
        }
        if nome.eq_ignore_ascii_case("if-none-match") {
            match &mut if_none_match {
                Some(v) => {
                    v.push(',');
                    v.push_str(valor);
                }
                None => if_none_match = Some(valor.to_string()),
            }
        }
    }
    let caminho = alvo.split(['?', '#']).next().unwrap_or(alvo);
    Ok(Pedido {
        head,
        caminho,
        if_none_match,
    })
}

/// Resposta para o cabeçalho `cab` (sem o corpo, que não existe).
pub fn responder(painel: &Painel, cab: &[u8]) -> Vec<u8> {
    let p = match analisar(cab) {
        Ok(p) => p,
        Err((c, com_corpo)) => return erro(c, com_corpo),
    };
    let r: Option<Arc<Resposta>> = match p.caminho {
        "/v1/saude" => Some(painel.saude()),
        "/v1/maquinas" | "/v1/maquinas/" => Some(painel.lista()),
        c => c
            .strip_prefix("/v1/maquinas/")
            .filter(|n| nome_valido(n))
            .and_then(|n| painel.maquina(n)),
    };
    let Some(r) = r else {
        return erro(404, !p.head);
    };
    if p.if_none_match.as_deref().is_some_and(|v| casa(v, &r.etag)) {
        return montar(304, Some(&r.etag), &[], false);
    }
    montar(200, Some(&r.etag), &r.corpo, !p.head)
}

/// Fim do cabeçalho: `\r\n\r\n` ou `\n\n`.
fn fim_do_cabecalho(b: &[u8]) -> Option<usize> {
    let crlf = b.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4);
    let lf = b.windows(2).position(|w| w == b"\n\n").map(|i| i + 2);
    match (crlf, lf) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// Lê o cabeçalho com prazo total. Erro: o código (408, 431, 400) ou `None` (cliente fechou).
fn ler_cabecalho(s: &mut TcpStream, batida: &Batida) -> Result<Vec<u8>, Option<u16>> {
    let fim = Instant::now() + PRAZO_CONEXAO;
    let mut buf = Vec::with_capacity(1024);
    let mut bloco = [0u8; 2048];
    loop {
        batida.bater();
        let resta = fim.saturating_duration_since(Instant::now());
        if resta.is_zero() {
            return Err(Some(408));
        }
        let _ = s.set_read_timeout(Some(resta.min(Duration::from_secs(1))));
        match s.read(&mut bloco) {
            Ok(0) => return Err(None),
            Ok(n) => {
                buf.extend_from_slice(&bloco[..n]);
                if let Some(f) = fim_do_cabecalho(&buf) {
                    buf.truncate(f);
                    return Ok(buf);
                }
                if buf.len() > CABECALHO_MAX {
                    return Err(Some(431));
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) => {}
            Err(_) => return Err(None),
        }
    }
}

/// Destino de bytes com prazo de escrita por chamada (o socket; nos testes, um escritor lento).
trait Escritor: Write {
    /// Prazo máximo de uma escrita.
    fn prazo_de_escrita(&mut self, prazo: Duration);
}

impl Escritor for TcpStream {
    fn prazo_de_escrita(&mut self, prazo: Duration) {
        let _ = self.set_write_timeout(Some(prazo));
    }
}

/// Escreve `dados` com prazo TOTAL de `prazo`. O `write_all` com `set_write_timeout` renova o
/// prazo a cada escrita parcial: um cliente que lê um byte por vez prenderia o trabalhador (e
/// deixaria o cão de guarda sem batida) por muito mais que o prazo. Aqui cada volta escreve um
/// bloco, ajusta o prazo da escrita ao que resta (no máximo 1 s) e bate no cão de guarda.
/// Passado o prazo: `TimedOut`.
fn escrever_com_prazo<W: Escritor>(
    w: &mut W,
    dados: &[u8],
    prazo: Duration,
    bater: &mut dyn FnMut(),
) -> io::Result<()> {
    let fim = Instant::now() + prazo;
    let mut feito = 0;
    while feito < dados.len() {
        bater();
        let resta = fim.saturating_duration_since(Instant::now());
        if resta.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        w.prazo_de_escrita(resta.min(Duration::from_secs(1)));
        let ate = dados.len().min(feito + BLOCO_ESCRITA);
        match w.write(&dados[feito..ate]) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => feito += n,
            // Unix: `WouldBlock`; Windows: `TimedOut`.
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) => {}
            Err(e) => return Err(e),
        }
    }
    bater();
    w.flush()
}

fn atender(mut s: TcpStream, painel: &Painel, batida: &Batida) {
    let _ = s.set_nonblocking(false);
    let resposta = match ler_cabecalho(&mut s, batida) {
        Ok(cab) => responder(painel, &cab),
        Err(Some(c)) => erro(c, true),
        Err(None) => return,
    };
    if escrever_com_prazo(&mut s, &resposta, PRAZO_CONEXAO, &mut || batida.bater()).is_err() {
        return;
    }
    let _ = s.shutdown(Shutdown::Write);
    // Esvazia o que o cliente ainda mandou: fechar com dados não lidos vira RST e pode apagar a
    // resposta antes de ele ler.
    let _ = s.set_read_timeout(Some(Duration::from_millis(100)));
    let mut lixo = [0u8; 512];
    for _ in 0..8 {
        batida.bater();
        match s.read(&mut lixo) {
            Ok(n) if n > 0 => {}
            _ => break,
        }
    }
}

fn trabalhador(rx: &Receiver<TcpStream>, painel: &Painel, batida: &Batida, parar: &AtomicBool) {
    while !parar.load(Ordering::Relaxed) {
        batida.bater();
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(s) => atender(s, painel, batida),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Entrega a conexão à primeira fila com vaga, a partir de `vez` (rodízio).
fn despachar(
    filas: &[SyncSender<TcpStream>],
    vez: &mut usize,
    mut item: TcpStream,
) -> Option<TcpStream> {
    for _ in 0..filas.len() {
        let i = *vez % filas.len();
        *vez = vez.wrapping_add(1);
        match filas[i].try_send(item) {
            Ok(()) => return None,
            Err(TrySendError::Full(x) | TrySendError::Disconnected(x)) => item = x,
        }
    }
    Some(item)
}

/// Escreve `resposta` sem esperar, avisa o fim da escrita e fecha. Uma leitura sem espera tira
/// da fila o pedido que já chegou, para o fechamento não virar RST e apagar a resposta.
fn responder_e_fechar(mut s: TcpStream, resposta: &[u8]) {
    let _ = s.set_nonblocking(true);
    let _ = s.write_all(resposta);
    let _ = s.shutdown(Shutdown::Write);
    let mut lixo = [0u8; 2048];
    let _ = s.read(&mut lixo);
}

fn aceitar(
    l: &TcpListener,
    filas: &[SyncSender<TcpStream>],
    permite: &dyn Fn(SocketAddr) -> bool,
    batida: &Batida,
    parar: &AtomicBool,
) {
    let (r403, r503) = (erro(403, true), erro(503, true));
    let mut vez = 0;
    while !parar.load(Ordering::Relaxed) {
        batida.bater();
        match l.accept() {
            Ok((s, par)) => {
                if !permite(par) {
                    responder_e_fechar(s, &r403);
                } else if let Some(s) = despachar(filas, &mut vez, s) {
                    responder_e_fechar(s, &r503);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Sobe o accept e o pool. O listener já está no endereço da configuração.
pub fn iniciar(
    l: TcpListener,
    painel: Arc<Painel>,
    acesso: Acesso,
    guarda: &Guarda,
    parar: Arc<AtomicBool>,
) -> io::Result<Vec<JoinHandle<()>>> {
    iniciar_com(
        l,
        painel,
        Box::new(move |origem| acesso.permite(origem.ip())),
        guarda,
        parar,
    )
}

/// [`iniciar`] com a decisão de acesso dada por `permite` sobre a origem da conexão (os testes
/// escolhem pela porta de origem, porque todos os clientes de teste vêm do mesmo IP).
fn iniciar_com(
    l: TcpListener,
    painel: Arc<Painel>,
    permite: Box<dyn Fn(SocketAddr) -> bool + Send>,
    guarda: &Guarda,
    parar: Arc<AtomicBool>,
) -> io::Result<Vec<JoinHandle<()>>> {
    l.set_nonblocking(true)?;
    let mut threads = Vec::new();
    let mut filas = Vec::new();
    for i in 0..TRABALHADORES {
        let (tx, rx) = mpsc::sync_channel(FILA / TRABALHADORES);
        filas.push(tx);
        let (painel, parar) = (Arc::clone(&painel), Arc::clone(&parar));
        let batida = guarda.registrar(&format!("http-{i}"));
        threads.push(
            std::thread::Builder::new()
                .name(format!("http-{i}"))
                .stack_size(256 * 1024)
                .spawn(move || trabalhador(&rx, &painel, &batida, &parar))?,
        );
    }
    let batida = guarda.registrar("http-accept");
    threads.push(
        std::thread::Builder::new()
            .name("http-accept".to_string())
            .stack_size(128 * 1024)
            .spawn(move || aceitar(&l, &filas, &*permite, &batida, &parar))?,
    );
    Ok(threads)
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::envelope::{Arquivo, Pasta};
    use crate::painel::{Estado, Situacao};
    use std::sync::atomic::AtomicUsize;

    fn painel() -> Painel {
        let mut s = Situacao::inicial(10);
        s.estado = Estado::Conectado;
        s.pasta = Some(Pasta::Canonica);
        s.arquivos = Some([
            Arquivo::Ok(Arc::from(&b"{\"v\":1}"[..])),
            Arquivo::Ausente,
            Arquivo::Ausente,
        ]);
        Painel::novo(1, &[("note".to_string(), s)])
    }

    fn pedir(p: &Painel, cab: &str) -> String {
        String::from_utf8(responder(p, cab.as_bytes())).unwrap()
    }

    fn status(r: &str) -> &str {
        &r[9..12]
    }

    fn cabecalho<'a>(r: &'a str, nome: &str) -> Option<&'a str> {
        r.split("\r\n\r\n").next()?.lines().find_map(|l| {
            let (n, v) = l.split_once(": ")?;
            n.eq_ignore_ascii_case(nome).then_some(v)
        })
    }

    #[test]
    fn rotas() {
        let p = painel();
        for (alvo, codigo) in [
            ("/v1/saude", "200"),
            ("/v1/maquinas", "200"),
            ("/v1/maquinas?x=1", "200"),
            ("/v1/maquinas/note", "200"),
            ("/v1/maquinas/outra", "404"),
            ("/v1/maquinas/../x", "404"),
            ("/v1/maquinas/note/x", "404"),
            ("/", "404"),
            ("/v2/saude", "404"),
        ] {
            let r = pedir(&p, &format!("GET {alvo} HTTP/1.1\r\nHost: x\r\n\r\n"));
            assert_eq!(status(&r), codigo, "{alvo}: {r}");
            assert_eq!(cabecalho(&r, "Cache-Control"), Some("no-cache"));
            assert_eq!(cabecalho(&r, "Connection"), Some("close"));
        }
        let r = pedir(&p, "GET /v1/maquinas/note HTTP/1.1\r\n\r\n");
        let corpo = r.split("\r\n\r\n").nth(1).unwrap();
        let v: serde_json::Value = serde_json::from_str(corpo).unwrap();
        assert_eq!(v["nome"], "note");
        assert_eq!(
            cabecalho(&r, "Content-Length").unwrap(),
            corpo.len().to_string()
        );
    }

    #[test]
    fn head_tem_o_mesmo_tamanho_e_nenhum_corpo() {
        let p = painel();
        let g = pedir(&p, "GET /v1/maquinas HTTP/1.1\r\n\r\n");
        let h = pedir(&p, "HEAD /v1/maquinas HTTP/1.1\r\n\r\n");
        assert_eq!(status(&h), "200");
        assert_eq!(
            cabecalho(&h, "Content-Length"),
            cabecalho(&g, "Content-Length")
        );
        assert_eq!(cabecalho(&h, "ETag"), cabecalho(&g, "ETag"));
        assert!(h.ends_with("\r\n\r\n"));
    }

    #[test]
    fn etag_e_304() {
        let p = painel();
        let r = pedir(&p, "GET /v1/maquinas/note HTTP/1.1\r\n\r\n");
        let etag = cabecalho(&r, "ETag").unwrap().to_string();
        assert!(etag.starts_with('"') && etag.ends_with('"'));
        for inm in [
            etag.clone(),
            format!("W/{etag}"),
            format!("\"x\", {etag}"),
            "*".to_string(),
        ] {
            let r = pedir(
                &p,
                &format!("GET /v1/maquinas/note HTTP/1.1\r\nIf-None-Match: {inm}\r\n\r\n"),
            );
            assert_eq!(status(&r), "304", "{inm}");
            assert!(r.ends_with("\r\n\r\n"));
            assert_eq!(cabecalho(&r, "ETag"), Some(etag.as_str()));
            assert_eq!(cabecalho(&r, "Content-Length"), None);
        }
        let r = pedir(
            &p,
            "GET /v1/maquinas/note HTTP/1.1\r\nIf-None-Match: \"outro\"\r\n\r\n",
        );
        assert_eq!(status(&r), "200");
        // ETag global diferente do da máquina.
        let l = pedir(&p, "GET /v1/maquinas HTTP/1.1\r\n\r\n");
        assert_ne!(cabecalho(&l, "ETag"), Some(etag.as_str()));
    }

    #[test]
    fn recusas() {
        let p = painel();
        for (cab, codigo) in [
            ("POST /v1/saude HTTP/1.1\r\n\r\n", "405"),
            ("DELETE /v1/saude HTTP/1.1\r\n\r\n", "405"),
            ("GET /v1/saude HTTP/2.0\r\n\r\n", "505"),
            ("GET /v1/saude\r\n\r\n", "400"),
            ("GET  /v1/saude HTTP/1.1\r\n\r\n", "400"),
            ("get /v1/saude HTTP/1.1\r\n\r\n", "400"),
            ("GET v1/saude HTTP/1.1\r\n\r\n", "400"),
            ("GET /v1/saude HTTP/1.1\r\nContent-Length: 5\r\n\r\n", "400"),
            (
                "GET /v1/saude HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n",
                "400",
            ),
            ("GET /v1/saude HTTP/1.1\r\nsem dois pontos\r\n\r\n", "400"),
            ("\u{1}\r\n\r\n", "400"),
        ] {
            let r = pedir(&p, cab);
            assert_eq!(status(&r), codigo, "{cab:?}");
        }
        let r = pedir(&p, "PUT /v1/saude HTTP/1.1\r\n\r\n");
        assert_eq!(cabecalho(&r, "Allow"), Some("GET, HEAD"));
        let muitos: String = (0..=CAMPOS_MAX).map(|i| format!("X-{i}: a\r\n")).collect();
        let r = pedir(&p, &format!("GET /v1/saude HTTP/1.1\r\n{muitos}\r\n"));
        assert_eq!(status(&r), "431");
        assert_eq!(
            status(&String::from_utf8(responder(&p, &[0xff, 0xfe])).unwrap()),
            "400"
        );
    }

    #[test]
    fn acesso() {
        let a = Acesso {
            faixas: vec![Faixa::ler("10.0.0.0/8").unwrap()],
            loopback: true,
        };
        assert!(a.permite("127.0.0.1".parse().unwrap()));
        assert!(a.permite("10.9.9.9".parse().unwrap()));
        assert!(!a.permite("192.168.1.1".parse().unwrap()));
        let sem = Acesso {
            loopback: false,
            ..a
        };
        assert!(!sem.permite("127.0.0.1".parse().unwrap()));
    }

    /// Escritor de teste: cada escrita espera `espera` e aceita até `aceita` bytes (0: recusa com
    /// `WouldBlock`, como um socket cujo cliente não lê).
    struct Lento {
        espera: Duration,
        aceita: usize,
        escritos: usize,
    }

    impl Write for Lento {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            std::thread::sleep(self.espera);
            if self.aceita == 0 {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            let n = b.len().min(self.aceita);
            self.escritos += n;
            Ok(n)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Escritor for Lento {
        fn prazo_de_escrita(&mut self, _: Duration) {}
    }

    #[test]
    fn escrita_tem_prazo_total_e_bate() {
        let dados = vec![7u8; 4 * 1024 * 1024];
        // Cliente que não lê: toda escrita estoura; o prazo total corta.
        // Cliente que lê um byte por vez: cada escrita "progride", e o prazo total corta do mesmo jeito.
        for aceita in [0usize, 1] {
            let mut w = Lento {
                espera: Duration::from_millis(40),
                aceita,
                escritos: 0,
            };
            let mut batidas = 0;
            let t = Instant::now();
            let r = escrever_com_prazo(&mut w, &dados, Duration::from_millis(400), &mut || {
                batidas += 1;
            });
            let gasto = t.elapsed();
            assert_eq!(r.unwrap_err().kind(), io::ErrorKind::TimedOut, "{aceita}");
            assert!(gasto >= Duration::from_millis(400), "{gasto:?}");
            assert!(gasto < Duration::from_millis(900), "{gasto:?}");
            assert!(w.escritos < dados.len());
            // Uma batida por volta: o cão de guarda não fica 400 ms sem sinal.
            assert!(batidas >= 5, "{batidas}");
        }
    }

    #[test]
    fn escrita_rapida_completa_em_blocos() {
        let dados = vec![1u8; BLOCO_ESCRITA * 3 + 5];
        let mut w = Lento {
            espera: Duration::ZERO,
            aceita: usize::MAX,
            escritos: 0,
        };
        let mut batidas = 0;
        escrever_com_prazo(&mut w, &dados, Duration::from_secs(5), &mut || batidas += 1).unwrap();
        assert_eq!(w.escritos, dados.len());
        // 4 blocos, mais a batida final.
        assert_eq!(batidas, 5);
    }

    #[test]
    fn escrita_que_devolve_zero_falha() {
        struct Zero;
        impl Write for Zero {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Ok(0)
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        impl Escritor for Zero {
            fn prazo_de_escrita(&mut self, _: Duration) {}
        }
        let r = escrever_com_prazo(&mut Zero, b"x", Duration::from_secs(1), &mut || {});
        assert_eq!(r.unwrap_err().kind(), io::ErrorKind::WriteZero);
    }

    fn lido_ate_fechar(s: &mut TcpStream) -> Vec<u8> {
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut b = Vec::new();
        let _ = s.read_to_end(&mut b);
        b
    }

    /// Conexões ociosas de fora das faixas não ocupam trabalhador nem fila: o `403` sai no
    /// accept, antes de ler o cabeçalho. Todos os clientes de teste vêm do mesmo IP, e o Linux
    /// escolhe portas de origem pares para `connect`, então nem o IP nem a porta separam os dois
    /// grupos: a decisão é pela ordem de chegada (a fila do accept é FIFO). As `RECUSADAS`
    /// primeiras ficam fora das faixas; a seguinte, dentro.
    #[test]
    fn ociosas_de_fora_nao_causam_503_a_um_cliente_permitido() {
        const RECUSADAS: usize = 3 * (TRABALHADORES + FILA);
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let parar = Arc::new(AtomicBool::new(false));
        let guarda = Guarda::nova();
        let vistas = Arc::new(AtomicUsize::new(0));
        let contador = Arc::clone(&vistas);
        let threads = iniciar_com(
            l,
            Arc::new(painel()),
            Box::new(move |_| contador.fetch_add(1, Ordering::Relaxed) >= RECUSADAS),
            &guarda,
            Arc::clone(&parar),
        )
        .unwrap();
        // Bem mais que TRABALHADORES + FILA, só abertas e mudas.
        let mut recusadas: Vec<TcpStream> = (0..RECUSADAS)
            .map(|_| TcpStream::connect(addr).unwrap())
            .collect();
        // Cliente permitido: 200, e depressa.
        let inicio = Instant::now();
        let mut permitido = TcpStream::connect(addr).unwrap();
        permitido
            .write_all(b"GET /v1/saude HTTP/1.1\r\nHost: x\r\n\r\n")
            .unwrap();
        let r = String::from_utf8(lido_ate_fechar(&mut permitido)).unwrap();
        assert_eq!(status(&r), "200", "{r}");
        assert!(
            inicio.elapsed() < Duration::from_secs(1),
            "{:?}",
            inicio.elapsed()
        );
        // As recusadas receberam o 403 sem mandar nada, e o servidor as fechou.
        for s in &mut recusadas {
            let r = String::from_utf8(lido_ate_fechar(s)).unwrap();
            assert_eq!(status(&r), "403", "{r}");
        }
        assert_eq!(vistas.load(Ordering::Relaxed), RECUSADAS + 1);
        parar.store(true, Ordering::Relaxed);
        for t in threads {
            t.join().unwrap();
        }
    }

    #[test]
    fn fim_do_cabecalho_crlf_e_lf() {
        assert_eq!(fim_do_cabecalho(b"GET / HTTP/1.1\r\n\r\nx"), Some(18));
        assert_eq!(fim_do_cabecalho(b"GET / HTTP/1.1\n\nx"), Some(16));
        assert_eq!(fim_do_cabecalho(b"GET / HTTP/1.1\r\n"), None);
    }
}
