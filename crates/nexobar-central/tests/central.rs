//! Integração do modo central com o `ssh` e o `rsync` falsos (`tests/auxiliar/`): nenhuma
//! conexão real, pastas isoladas, nenhum processo morto por nome.

#![cfg(unix)]

use nexobar_armazem::data::Data;
use nexobar_central::config::{self, Limites, Tempos};
use nexobar_central::{Ajustes, Central};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const SSH: &str = env!("CARGO_BIN_EXE_nexobar-central-ssh-falso");
const RSYNC: &str = env!("CARGO_BIN_EXE_nexobar-central-rsync-falso");
const BIN: &str = env!("CARGO_BIN_EXE_nexobar-central-teste");
const BIN_PRODUCAO: &str = env!("CARGO_BIN_EXE_nexobar-central-producao");

static SEQ: AtomicUsize = AtomicUsize::new(0);

const ATUAL: &[u8] = b"{\"v\":1,\"host\":\"h\",\"ts\":1}\n";
const ESTADO: &[u8] = b"{\"v\":1,\"pid\":1,\"produtor\":\"p\",\"ultimo_tique\":1}\n";

fn envelope(atual: &[u8]) -> Vec<u8> {
    let mut v = b"telemetria-atual 1\npasta canonica\n".to_vec();
    v.extend(format!("atual.json {}\n", atual.len()).as_bytes());
    v.extend_from_slice(atual);
    v.extend_from_slice(b"\nia.json -\n");
    v.extend(format!("estado.json {}\n", ESTADO.len()).as_bytes());
    v.extend_from_slice(ESTADO);
    v.extend_from_slice(b"\nfim\n");
    v
}

fn sha(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

struct Cenario {
    raiz: PathBuf,
    controle: PathBuf,
    sockets: PathBuf,
}

impl Cenario {
    fn novo(nome: &str) -> Self {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let raiz = std::env::temp_dir().join(format!(
            "nexobar-central-it-{nome}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&raiz);
        let controle = raiz.join("controle");
        fs::create_dir_all(&controle).unwrap();
        let sockets = PathBuf::from(format!("/tmp/nbc-{}-{n}", std::process::id()));
        Self {
            raiz,
            controle,
            sockets,
        }
    }

    fn host(&self, h: &str) -> PathBuf {
        let p = self.controle.join(h);
        fs::create_dir_all(p.join("saida")).unwrap();
        p
    }

    fn atual(&self, h: &str, conteudo: &[u8]) {
        fs::write(self.host(h).join("atual"), envelope(conteudo)).unwrap();
    }

    fn marca(&self, h: &str, nome: &str, conteudo: Option<&str>) {
        let f = self.host(h).join(nome);
        match conteudo {
            Some(c) => fs::write(f, c).unwrap(),
            None => {
                let _ = fs::remove_file(f);
            }
        }
    }

    fn work(&self) -> PathBuf {
        self.raiz.join("work")
    }

    fn storage(&self) -> PathBuf {
        self.raiz.join("storage")
    }

    fn json(&self, hosts: &[&str], rsync: &str, clientes: &[&str]) -> String {
        let maquinas: Vec<Value> = hosts
            .iter()
            .map(|h| {
                serde_json::json!({
                    "nome": h,
                    "destino": format!("telemetria@{h}"),
                    "chave": self.controle.join("id"),
                    "known_hosts": self.controle.join("known_hosts"),
                })
            })
            .collect();
        serde_json::json!({
            "v": 1,
            "escuta": "127.0.0.1:0",
            "clientes": clientes,
            "work": self.work(),
            "storage": self.storage(),
            "sockets": self.sockets,
            "ssh": SSH,
            "rsync": rsync,
            "maquinas": maquinas,
        })
        .to_string()
    }

    fn config(&self, hosts: &[&str]) -> config::Config {
        config::ler(self.json(hosts, RSYNC, &["10.0.0.0/8"]).as_bytes()).unwrap()
    }

    /// Chamadas registradas pelo `ssh` falso: `(host, comando)`.
    fn chamadas(&self) -> Vec<(String, String)> {
        fs::read_to_string(self.controle.join("registro.txt"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let (h, c) = l.split_once('\u{1f}')?;
                Some((h.to_string(), c.to_string()))
            })
            .collect()
    }

    fn contar(&self, host: &str, comando: &str) -> usize {
        self.chamadas()
            .iter()
            .filter(|(h, c)| h == host && c == comando)
            .count()
    }
}

impl Drop for Cenario {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.raiz);
        let _ = fs::remove_dir_all(&self.sockets);
    }
}

fn tempos() -> Tempos {
    Tempos {
        atual: Duration::from_millis(150),
        nova_tentativa: Duration::from_millis(300),
        lote: Duration::from_secs(600),
        conexao: Duration::from_secs(1),
        prazo_atual: Duration::from_millis(1500),
        prazo_lote: Duration::from_secs(10),
        persistir: Duration::ZERO,
        guarda: Duration::from_secs(60),
        primeiro_lote: Duration::from_millis(100),
    }
}

fn ajustes() -> Ajustes {
    Ajustes {
        tempos: tempos(),
        loopback: true,
        travar: None,
        ao_vencer: Arc::new(|n: &str| panic!("cão de guarda venceu em {n}")),
    }
}

struct Http {
    codigo: u16,
    cabecalhos: Vec<(String, String)>,
    corpo: Vec<u8>,
}

impl Http {
    fn cab(&self, nome: &str) -> Option<&str> {
        self.cabecalhos
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(nome))
            .map(|(_, v)| v.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&self.corpo).unwrap()
    }
}

fn pedir(addr: SocketAddr, metodo: &str, caminho: &str, inm: Option<&str>) -> Http {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let extra = inm
        .map(|e| format!("If-None-Match: {e}\r\n"))
        .unwrap_or_default();
    write!(
        s,
        "{metodo} {caminho} HTTP/1.1\r\nHost: teste\r\n{extra}\r\n"
    )
    .unwrap();
    ler_resposta(&mut s)
}

/// Lê a resposta até o servidor fechar. Sem pedir nada antes: o `403` do accept sai sem ler o
/// pedido, e um fechamento com dados não lidos viraria RST.
fn ler_resposta(s: &mut TcpStream) -> Http {
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut b = Vec::new();
    s.read_to_end(&mut b).unwrap();
    let fim = b.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let cab = String::from_utf8(b[..fim].to_vec()).unwrap();
    let mut linhas = cab.split("\r\n");
    let codigo = linhas.next().unwrap()[9..12].parse().unwrap();
    let cabecalhos = linhas
        .filter_map(|l| l.split_once(": "))
        .map(|(n, v)| (n.to_string(), v.to_string()))
        .collect();
    Http {
        codigo,
        cabecalhos,
        corpo: b[fim + 4..].to_vec(),
    }
}

fn maquina(c: &Central, nome: &str) -> Value {
    pedir(c.endereco(), "GET", &format!("/v1/maquinas/{nome}"), None).json()
}

fn esperar(prazo_s: u64, mut f: impl FnMut() -> bool) -> bool {
    let fim = Instant::now() + Duration::from_secs(prazo_s);
    while Instant::now() < fim {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[test]
fn coleta_e_serve_com_etag_e_304() {
    let c = Cenario::novo("serve");
    c.atual("a", ATUAL);
    let central = Central::iniciar(c.config(&["a"]), ajustes()).unwrap();
    // O resumo do lote entra no corpo: espera ele terminar antes de guardar o ETag.
    assert!(esperar(10, || !maquina(&central, "a")["coleta"]["lote"].is_null()));
    let r = pedir(central.endereco(), "GET", "/v1/maquinas/a", None);
    assert_eq!(r.codigo, 200);
    assert_eq!(r.json()["coleta"]["estado"], "conectado");
    assert_eq!(r.cab("Cache-Control"), Some("no-cache"));
    assert_eq!(
        r.cab("Content-Type"),
        Some("application/json; charset=utf-8")
    );
    let v = r.json();
    assert_eq!(v["atual"]["ts"], 1);
    assert_eq!(v["estado"]["produtor"], "p");
    assert!(v["ia"].is_null());
    assert_eq!(v["arquivos"]["ia.json"], "ausente");
    assert_eq!(v["pasta"], "canonica");
    assert_eq!(v["coleta"]["antigo"], false);
    let etag = r.cab("ETag").unwrap().to_string();
    // A coleta segue a cada 150 ms com o mesmo conteúdo: o ETag não muda.
    std::thread::sleep(Duration::from_millis(500));
    let r304 = pedir(central.endereco(), "GET", "/v1/maquinas/a", Some(&etag));
    assert_eq!(r304.codigo, 304);
    assert!(r304.corpo.is_empty());
    // Conteúdo novo: ETag novo.
    c.atual("a", b"{\"v\":1,\"host\":\"h\",\"ts\":2}\n");
    assert!(esperar(10, || maquina(&central, "a")["atual"]["ts"] == 2));
    let r2 = pedir(central.endereco(), "GET", "/v1/maquinas/a", Some(&etag));
    assert_eq!(r2.codigo, 200);
    assert_ne!(r2.cab("ETag"), Some(etag.as_str()));
    let lista = pedir(central.endereco(), "GET", "/v1/maquinas", None);
    let l = lista.json();
    assert_eq!(l["maquinas"][0]["nome"], "a");
    assert_eq!(l["maquinas"][0]["estado"], "conectado");
    assert!(l["maquinas"][0]["recebido"].is_i64());
    let le = lista.cab("ETag").unwrap().to_string();
    assert_eq!(
        pedir(central.endereco(), "GET", "/v1/maquinas", Some(&le)).codigo,
        304
    );
    let h = pedir(central.endereco(), "HEAD", "/v1/maquinas", None);
    assert_eq!(h.codigo, 200);
    assert!(h.corpo.is_empty());
    assert_eq!(h.cab("Content-Length"), lista.cab("Content-Length"));
    let s = pedir(central.endereco(), "GET", "/v1/saude", None).json();
    assert_eq!(s["ok"], true);
    assert_eq!(s["conectadas"], 1);
    assert_eq!(
        pedir(central.endereco(), "GET", "/v1/maquinas/zz", None).codigo,
        404
    );
    assert_eq!(
        pedir(central.endereco(), "POST", "/v1/saude", None).codigo,
        405
    );
    // A conexão do ssh vai com as opções do central.
    assert!(c.contar("a", "atual") >= 3);
    central.parar();
}

#[test]
fn maquina_que_cai_e_volta() {
    let c = Cenario::novo("cai");
    c.atual("a", ATUAL);
    let central = Central::iniciar(c.config(&["a"]), ajustes()).unwrap();
    assert!(esperar(10, || maquina(&central, "a")["coleta"]["estado"]
        == "conectado"));
    c.marca("a", "falha", Some(""));
    assert!(esperar(10, || maquina(&central, "a")["coleta"]["estado"]
        == "desconectado"));
    let v = maquina(&central, "a");
    assert!(
        v["coleta"]["erro"]
            .as_str()
            .unwrap()
            .contains("Connection refused"),
        "{v}"
    );
    // A última leitura fica.
    assert_eq!(v["atual"]["ts"], 1);
    let desde = v["coleta"]["desde"].as_i64().unwrap();
    // O master é derrubado na queda.
    assert!(c.contar("a", "-O exit") >= 1);
    // Desligada: novas tentativas no intervalo, sem mudar o `desde`.
    let antes = c.contar("a", "atual");
    std::thread::sleep(Duration::from_millis(1000));
    let tentativas = c.contar("a", "atual") - antes;
    assert!((1..=5).contains(&tentativas), "{tentativas}");
    assert_eq!(maquina(&central, "a")["coleta"]["desde"], desde);
    c.marca("a", "falha", None);
    assert!(esperar(10, || maquina(&central, "a")["coleta"]["estado"]
        == "conectado"));
    assert!(maquina(&central, "a")["coleta"]["erro"].is_null());
    central.parar();
}

#[test]
fn maquina_lenta_nao_atrasa_as_outras_nem_o_http() {
    let c = Cenario::novo("lenta");
    c.atual("a", ATUAL);
    c.atual("b", ATUAL);
    c.marca("b", "lento-ms", Some("30000"));
    let central = Central::iniciar(c.config(&["a", "b"]), ajustes()).unwrap();
    assert!(esperar(10, || maquina(&central, "a")["coleta"]["estado"]
        == "conectado"));
    let inicio = Instant::now();
    let antes = c.contar("a", "atual");
    while inicio.elapsed() < Duration::from_secs(2) {
        let t = Instant::now();
        assert_eq!(
            pedir(central.endereco(), "GET", "/v1/saude", None).codigo,
            200
        );
        assert!(t.elapsed() < Duration::from_millis(500));
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(c.contar("a", "atual") - antes >= 5);
    let b = maquina(&central, "b");
    assert_eq!(b["coleta"]["estado"], "desconectado", "{b}");
    assert!(
        b["coleta"]["erro"]
            .as_str()
            .unwrap()
            .contains("sem resposta")
    );
    assert!(b["atual"].is_null());
    // Máquina sem resposta não recebe lote.
    assert!(
        !fs::read_to_string(c.controle.join("rsync.txt"))
            .unwrap_or_default()
            .contains("telemetria@b:")
    );
    central.parar();
}

#[test]
fn lote_grava_confere_sha_e_confirma() {
    let c = Cenario::novo("lote");
    c.atual("a", ATUAL);
    let saida = c.host("a").join("saida");
    fs::write(saida.join("2026-12-01.jsonl"), b"{\"v\":1}\n").unwrap();
    fs::write(saida.join("otel-2026-12-01.jsonl"), b"{\"o\":1}\n").unwrap();
    fs::write(saida.join("lixo.txt"), b"x").unwrap();
    // O rsync sai com 24 (arquivo sumiu na origem): conta como sucesso.
    c.marca("a", "rsync-codigo", Some("24"));
    let central = Central::iniciar(c.config(&["a"]), ajustes()).unwrap();
    assert!(esperar(
        15,
        || maquina(&central, "a")["coleta"]["lote"]["ok"] == true
    ));
    let l = &maquina(&central, "a")["coleta"]["lote"];
    assert_eq!(l["gravados"], 2);
    assert_eq!(l["confirmados"], 2);
    let st = c.storage().join("a");
    assert_eq!(
        fs::read(st.join("telemetria/2026-12-01.jsonl")).unwrap(),
        b"{\"v\":1}\n"
    );
    assert_eq!(
        fs::read(st.join("otel/otel-2026-12-01.jsonl")).unwrap(),
        b"{\"o\":1}\n"
    );
    assert!(!st.join("telemetria/lixo.txt").exists());
    assert!(!c.storage().join(".recebendo/a").exists());
    {
        use std::os::unix::fs::PermissionsExt;
        let m = fs::metadata(st.join("telemetria/2026-12-01.jsonl")).unwrap();
        assert_eq!(m.permissions().mode() & 0o777, 0o600);
    }
    let conf = fs::read_to_string(c.host("a").join("confirmados.txt")).unwrap();
    assert_eq!(
        conf,
        format!(
            "{}  2026-12-01.jsonl\n{}  otel-2026-12-01.jsonl\n",
            sha(b"{\"v\":1}\n"),
            sha(b"{\"o\":1}\n")
        )
    );
    // O rsync recebeu o -e com o ssh do central e a pasta temporária dentro do storage.
    let args = fs::read_to_string(c.controle.join("rsync.txt")).unwrap();
    assert!(args.contains("--rsync-path=lote"), "{args}");
    assert!(args.contains("telemetria@a:"));
    assert!(args.contains("ControlMaster=auto"));
    central.parar();
}

#[test]
fn falha_de_gravacao_nao_confirma() {
    let c = Cenario::novo("gravacao");
    c.atual("a", ATUAL);
    let saida = c.host("a").join("saida");
    fs::write(saida.join("2026-12-01.jsonl"), b"t\n").unwrap();
    fs::write(saida.join("otel-2026-12-01.jsonl"), b"o\n").unwrap();
    // `telemetria` é arquivo: a pasta de destino não pode ser criada.
    let st = c.storage().join("a");
    fs::create_dir_all(&st).unwrap();
    fs::write(st.join("telemetria"), b"").unwrap();
    let central = Central::iniciar(c.config(&["a"]), ajustes()).unwrap();
    assert!(esperar(15, || !maquina(&central, "a")["coleta"]["lote"].is_null()));
    let l = maquina(&central, "a")["coleta"]["lote"].clone();
    assert_eq!(l["ok"], false, "{l}");
    assert_eq!(l["gravados"], 1);
    assert_eq!(l["confirmados"], 1);
    assert!(l["erro"].as_str().unwrap().contains("2026-12-01.jsonl"));
    let conf = fs::read_to_string(c.host("a").join("confirmados.txt")).unwrap();
    assert_eq!(conf, format!("{}  otel-2026-12-01.jsonl\n", sha(b"o\n")));
    central.parar();

    // Nada gravado: nenhum confirmar.
    let c = Cenario::novo("gravacao-nada");
    c.atual("a", ATUAL);
    fs::write(c.host("a").join("saida/2026-12-01.jsonl"), b"t\n").unwrap();
    let st = c.storage().join("a");
    fs::create_dir_all(&st).unwrap();
    fs::write(st.join("telemetria"), b"").unwrap();
    let central = Central::iniciar(c.config(&["a"]), ajustes()).unwrap();
    assert!(esperar(15, || !maquina(&central, "a")["coleta"]["lote"].is_null()));
    assert_eq!(c.contar("a", "confirmar"), 0);
    assert!(!c.host("a").join("confirmados.txt").exists());
    central.parar();
}

#[test]
fn confirmar_que_falha_deixa_o_lote_em_erro() {
    let c = Cenario::novo("confirmar");
    c.atual("a", ATUAL);
    fs::write(c.host("a").join("saida/2026-12-01.jsonl"), b"t\n").unwrap();
    c.marca("a", "confirmar-falha", Some(""));
    let central = Central::iniciar(c.config(&["a"]), ajustes()).unwrap();
    assert!(esperar(15, || !maquina(&central, "a")["coleta"]["lote"].is_null()));
    let l = maquina(&central, "a")["coleta"]["lote"].clone();
    assert_eq!(l["ok"], false);
    // O arquivo ficou gravado; a máquina o manda de novo no próximo lote e ele é confirmado.
    assert!(c.storage().join("a/telemetria/2026-12-01.jsonl").exists());
    central.parar();
}

#[test]
fn reinicio_recarrega_a_ultima_leitura_do_work() {
    let c = Cenario::novo("reinicio");
    c.atual("a", b"{\"v\":1,\"host\":\"h\",\"ts\":42}\n");
    let central = Central::iniciar(c.config(&["a"]), ajustes()).unwrap();
    assert!(esperar(10, || maquina(&central, "a")["atual"]["ts"] == 42));
    let recebido = maquina(&central, "a")["coleta"]["recebido"].clone();
    central.parar();
    let arq = c.work().join("ultima/a.leitura");
    assert!(arq.exists());
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&arq).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(c.work().join("ultima"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
    }
    // A máquina caiu enquanto o central estava fora.
    c.marca("a", "falha", Some(""));
    let central = Central::iniciar(c.config(&["a"]), ajustes()).unwrap();
    let v = maquina(&central, "a");
    assert_eq!(v["atual"]["ts"], 42);
    assert_eq!(v["coleta"]["antigo"], true);
    assert_eq!(v["coleta"]["recebido"], recebido);
    assert_ne!(v["coleta"]["estado"], "conectado");
    // A coleta seguinte renova e tira a marca.
    c.marca("a", "falha", None);
    c.atual("a", b"{\"v\":1,\"host\":\"h\",\"ts\":43}\n");
    assert!(esperar(10, || {
        let v = maquina(&central, "a");
        v["atual"]["ts"] == 43 && v["coleta"]["antigo"] == false
    }));
    central.parar();
}

#[test]
fn cliente_fora_das_faixas_recebe_403() {
    let c = Cenario::novo("acesso");
    c.atual("a", ATUAL);
    let mut aj = ajustes();
    aj.loopback = false;
    let central = Central::iniciar(c.config(&["a"]), aj).unwrap();
    // O 403 vem do accept, antes de qualquer byte do cliente.
    let inicio = Instant::now();
    let mut s = TcpStream::connect(central.endereco()).unwrap();
    let r = ler_resposta(&mut s);
    assert_eq!(r.codigo, 403);
    assert!(inicio.elapsed() < Duration::from_secs(2));
    central.parar();
    let cfg = config::ler(c.json(&["a"], RSYNC, &["127.0.0.0/8"]).as_bytes()).unwrap();
    let mut aj = ajustes();
    aj.loopback = false;
    let central = Central::iniciar(cfg, aj).unwrap();
    assert_eq!(
        pedir(central.endereco(), "GET", "/v1/saude", None).codigo,
        200
    );
    central.parar();
}

#[test]
fn conexoes_demais_sao_recusadas_e_o_servico_volta() {
    let c = Cenario::novo("conexoes");
    let central = Central::iniciar(c.config(&[]), ajustes()).unwrap();
    let ociosas: Vec<TcpStream> = (0..30)
        .map(|_| TcpStream::connect(central.endereco()).unwrap())
        .collect();
    std::thread::sleep(Duration::from_millis(400));
    // Pool e fila cheios: a nova conexão não é atendida com 200.
    let mut s = TcpStream::connect(central.endereco()).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let _ = s.write_all(b"GET /v1/saude HTTP/1.1\r\n\r\n");
    let mut b = Vec::new();
    let _ = s.read_to_end(&mut b);
    assert!(
        !b.starts_with(b"HTTP/1.1 200"),
        "{}",
        String::from_utf8_lossy(&b)
    );
    drop(ociosas);
    assert!(esperar(15, || {
        TcpStream::connect(central.endereco()).is_ok_and(|mut s| {
            let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = s.write_all(b"GET /v1/saude HTTP/1.1\r\n\r\n");
            let mut b = Vec::new();
            let _ = s.read_to_end(&mut b);
            b.starts_with(b"HTTP/1.1 200")
        })
    }));
    central.parar();
}

fn rsync_real() -> Option<()> {
    let s = Command::new("rsync").arg("--version").output().ok()?;
    let v = String::from_utf8_lossy(&s.stdout);
    (s.status.success() && v.starts_with("rsync  version 3.")).then_some(())
}

#[test]
fn lote_com_o_rsync_do_sistema() {
    if rsync_real().is_none() {
        eprintln!("PULADO: rsync 3.x ausente");
        return;
    }
    let c = Cenario::novo("rsync-real");
    c.atual("a", ATUAL);
    fs::write(
        c.host("a").join("saida/2026-12-02.jsonl"),
        b"{\"v\":1,\"n\":2}\n",
    )
    .unwrap();
    let cfg = config::ler(c.json(&["a"], "rsync", &["10.0.0.0/8"]).as_bytes()).unwrap();
    let central = Central::iniciar(cfg, ajustes()).unwrap();
    assert!(esperar(15, || !maquina(&central, "a")["coleta"]["lote"].is_null()));
    let l = maquina(&central, "a")["coleta"]["lote"].clone();
    assert_eq!(l["ok"], true, "{l}");
    assert_eq!(l["confirmados"], 1);
    assert_eq!(
        fs::read(c.storage().join("a/telemetria/2026-12-02.jsonl")).unwrap(),
        b"{\"v\":1,\"n\":2}\n"
    );
    central.parar();
}

fn escrever_config(c: &Cenario, hosts: &[&str]) -> PathBuf {
    let p = c.raiz.join("central.json");
    fs::write(&p, c.json(hosts, RSYNC, &["10.0.0.0/8"])).unwrap();
    p
}

#[test]
fn binario_uma_vez() {
    let c = Cenario::novo("uma-vez");
    c.atual("a", ATUAL);
    fs::write(c.host("a").join("saida/2026-12-01.jsonl"), b"t\n").unwrap();
    let cfg = escrever_config(&c, &["a"]);
    let o = Command::new(BIN)
        .args(["--config", cfg.to_str().unwrap(), "--uma-vez"])
        .output()
        .unwrap();
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["maquinas"][0]["estado"], "conectado");
    assert!(c.work().join("ultima/a.leitura").exists());
    assert!(c.storage().join("a/telemetria/2026-12-01.jsonl").exists());
    assert_eq!(c.contar("a", "confirmar"), 1);
    // Uma máquina sem resposta: saída 1.
    c.atual("b", ATUAL);
    c.marca("b", "falha", Some(""));
    let cfg = escrever_config(&c, &["a", "b"]);
    let o = Command::new(BIN)
        .args(["--config", cfg.to_str().unwrap(), "--uma-vez"])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1));
}

#[test]
fn binario_recusa_uso_e_configuracao_invalida() {
    let c = Cenario::novo("uso");
    let o = Command::new(BIN).arg("--xyz").output().unwrap();
    assert_eq!(o.status.code(), Some(2));
    let p = c.raiz.join("ruim.json");
    fs::write(&p, b"{\"v\":1}").unwrap();
    let o = Command::new(BIN)
        .args(["--config", p.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("ruim.json"));
    let o = Command::new(BIN)
        .args(["--config", c.raiz.join("nao-existe.json").to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn cao_de_guarda_sai_com_70_quando_um_laco_trava() {
    let c = Cenario::novo("guarda");
    c.atual("a", ATUAL);
    c.atual("b", ATUAL);
    let cfg = escrever_config(&c, &["a", "b"]);
    let inicio = Instant::now();
    let o = Command::new(BIN)
        .args(["--config", cfg.to_str().unwrap()])
        .env("NEXOBAR_CENTRAL_TESTE_GUARDA_MS", "1500")
        .env("NEXOBAR_CENTRAL_TESTE_TRAVAR", "b")
        .output()
        .unwrap();
    assert_eq!(
        o.status.code(),
        Some(70),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(inicio.elapsed() < Duration::from_secs(20));
    let log = String::from_utf8_lossy(&o.stderr);
    assert!(log.contains("atual-b"), "{log}");
    // A máquina saudável foi coletada até o fim.
    assert!(c.contar("a", "atual") >= 1);
}

#[test]
fn cao_de_guarda_nao_dispara_com_tudo_batendo() {
    // Prazo curto, máquina lenta (o ssh espera mais que o prazo do cão): o laço bate durante a
    // espera, e o processo segue até o fim do teste.
    let c = Cenario::novo("guarda-ok");
    c.atual("a", ATUAL);
    c.marca("a", "lento-ms", Some("30000"));
    let cfg = escrever_config(&c, &["a"]);
    let mut filho = Command::new(BIN)
        .args(["--config", cfg.to_str().unwrap()])
        .env("NEXOBAR_CENTRAL_TESTE_GUARDA_MS", "1500")
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_secs(4));
    assert!(
        filho.try_wait().unwrap().is_none(),
        "o processo saiu sem laço travado"
    );
    let _ = filho.kill();
    let _ = filho.wait();
}

fn limites(cfg: &mut config::Config, arquivo: u64, rodada: u64) {
    cfg.limites = Limites { arquivo, rodada };
}

fn incluidos(c: &Cenario) -> Vec<String> {
    fs::read_to_string(c.controle.join("rsync-incluidos.txt"))
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

fn tamanhos(saida: &std::path::Path, nomes: &[(&str, usize)]) {
    for (n, t) in nomes {
        fs::write(saida.join(n), vec![b'x'; *t]).unwrap();
    }
}

#[test]
fn lote_para_no_teto_da_rodada_e_a_proxima_continua() {
    let c = Cenario::novo("teto");
    c.atual("a", ATUAL);
    tamanhos(
        &c.host("a").join("saida"),
        &[
            ("2026-12-01.jsonl", 100),
            ("2026-12-02.jsonl", 100),
            ("2026-12-03.jsonl", 100),
            ("2026-12-04.jsonl", 100),
            ("otel-2026-12-01.jsonl", 50),
        ],
    );
    let mut cfg = c.config(&["a"]);
    limites(&mut cfg, 100, 250);
    let central = Central::iniciar(cfg.clone(), ajustes()).unwrap();
    assert!(esperar(15, || !maquina(&central, "a")["coleta"]["lote"].is_null()));
    let l = maquina(&central, "a")["coleta"]["lote"].clone();
    // Do mais antigo ao mais novo: 12-01, otel 12-01 e 12-02 somam 250; o resto fica.
    assert_eq!(l["gravados"], 3, "{l}");
    assert_eq!(l["confirmados"], 3);
    assert_eq!(l["adiados"], 2);
    assert_eq!(l["ok"], true, "o teto não é falha: {l}");
    assert!(l["erro"].is_null());
    central.parar();
    assert_eq!(
        incluidos(&c),
        ["2026-12-01.jsonl,otel-2026-12-01.jsonl,2026-12-02.jsonl"]
    );
    let args = fs::read_to_string(c.controle.join("rsync.txt")).unwrap();
    for esperado in ["--max-size=100", "--include-from=-", "--exclude=*"] {
        assert!(args.contains(esperado), "{esperado} em {args:?}");
    }
    let st = c.storage().join("a");
    assert!(st.join("telemetria/2026-12-02.jsonl").exists());
    assert!(!st.join("telemetria/2026-12-03.jsonl").exists());
    let conf = fs::read_to_string(c.host("a").join("confirmados.txt")).unwrap();
    assert_eq!(conf.lines().count(), 3, "{conf}");
    assert!(!conf.contains("2026-12-03"));
    // O adiado continua na máquina e entra na rodada seguinte.
    assert!(c.host("a").join("saida/2026-12-03.jsonl").exists());
    let (todas, _) = nexobar_central::uma_vez(cfg, ajustes()).unwrap();
    assert!(todas);
    assert!(st.join("telemetria/2026-12-03.jsonl").exists());
    assert!(st.join("telemetria/2026-12-04.jsonl").exists());
    assert_eq!(incluidos(&c).len(), 2);
    assert_eq!(
        incluidos(&c)[1],
        "2026-12-03.jsonl,2026-12-04.jsonl",
        "{:?}",
        incluidos(&c)
    );
}

#[test]
fn arquivo_acima_do_limite_fica_na_maquina_e_vai_ao_estado() {
    let c = Cenario::novo("grande");
    c.atual("a", ATUAL);
    let mib = 1024 * 1024;
    tamanhos(
        &c.host("a").join("saida"),
        &[
            ("2026-12-01.jsonl", 10),
            ("2026-12-02.jsonl", mib + 1),
            ("2026-12-03.jsonl", 10),
        ],
    );
    let mut cfg = c.config(&["a"]);
    limites(&mut cfg, mib as u64, 4 * mib as u64);
    let central = Central::iniciar(cfg, ajustes()).unwrap();
    assert!(esperar(15, || !maquina(&central, "a")["coleta"]["lote"].is_null()));
    let l = maquina(&central, "a")["coleta"]["lote"].clone();
    assert_eq!(l["gravados"], 2, "{l}");
    assert_eq!(l["confirmados"], 2);
    assert_eq!(l["adiados"], 0);
    assert_eq!(l["ok"], false);
    assert_eq!(l["grandes"], serde_json::json!(["2026-12-02.jsonl"]));
    assert!(
        l["erro"].as_str().unwrap().contains("acima de 1 MiB"),
        "{l}"
    );
    central.parar();
    assert_eq!(incluidos(&c), ["2026-12-01.jsonl,2026-12-03.jsonl"]);
    assert!(!c.storage().join("a/telemetria/2026-12-02.jsonl").exists());
    let conf = fs::read_to_string(c.host("a").join("confirmados.txt")).unwrap();
    assert!(!conf.contains("2026-12-02"), "{conf}");
    // Nunca confirmado, então a máquina não o limpa.
    assert!(c.host("a").join("saida/2026-12-02.jsonl").exists());
}

#[test]
fn lote_com_o_rsync_do_sistema_so_traz_o_plano_e_respeita_o_max_size() {
    if rsync_real().is_none() {
        eprintln!("PULADO: rsync 3.x ausente");
        return;
    }
    let c = Cenario::novo("rsync-real-plano");
    c.atual("a", ATUAL);
    let saida = c.host("a").join("saida");
    tamanhos(
        &saida,
        &[
            ("2026-12-01.jsonl", 100),
            ("2026-12-02.jsonl", 100),
            // Acima do limite por arquivo (100 B): fora do plano.
            ("2026-12-03.jsonl", 500),
            // A máquina "mente" na lista (diz 10 bytes): entra no plano, e o `--max-size=100`
            // do rsync real o pula (segunda guarda).
            ("2026-12-04.jsonl", 500),
            // Tamanho verdadeiro, mas o teto da rodada (250 B) o adia: só o filtro
            // (`--include-from=-` com `--exclude=*`) o mantém fora, porque ele cabe no
            // `--max-size`.
            ("2026-12-05.jsonl", 100),
        ],
    );
    // Plano: 12-01 (100) + 12-02 (100) + 12-04 (10) = 210; 12-05 passaria de 250 e é adiado.
    fs::write(
        c.host("a").join("lote-lista"),
        "2026-12-01.jsonl 100\n2026-12-02.jsonl 100\n2026-12-03.jsonl 500\n2026-12-04.jsonl 10\n2026-12-05.jsonl 100\n",
    )
    .unwrap();
    let mut cfg = config::ler(c.json(&["a"], "rsync", &["10.0.0.0/8"]).as_bytes()).unwrap();
    limites(&mut cfg, 100, 250);
    let central = Central::iniciar(cfg, ajustes()).unwrap();
    assert!(esperar(15, || !maquina(&central, "a")["coleta"]["lote"].is_null()));
    let l = maquina(&central, "a")["coleta"]["lote"].clone();
    central.parar();
    let st = c.storage().join("a/telemetria");
    assert!(st.join("2026-12-01.jsonl").exists(), "{l}");
    assert!(st.join("2026-12-02.jsonl").exists(), "{l}");
    assert!(!st.join("2026-12-03.jsonl").exists(), "grande: {l}");
    assert!(
        !st.join("2026-12-04.jsonl").exists(),
        "o --max-size do rsync real é a segunda guarda: {l}"
    );
    assert!(
        !st.join("2026-12-05.jsonl").exists(),
        "só o filtro do plano explica a ausência: {l}"
    );
    assert_eq!(l["gravados"], 2, "{l}");
    assert_eq!(l["adiados"], 1, "{l}");
    assert_eq!(l["grandes"], serde_json::json!(["2026-12-03.jsonl"]));
    // Nada que ficou de fora foi confirmado, então a máquina o guarda na caixa de saída.
    for ficou in ["2026-12-03", "2026-12-04", "2026-12-05"] {
        assert!(c.host("a").join(format!("saida/{ficou}.jsonl")).exists());
    }
    assert!(!c.host("a").join("saida/2026-12-01.jsonl").exists());
}

fn nome_do_dia(epoch: i64) -> String {
    format!("{}.jsonl", Data::de_epoch_utc(epoch))
}

fn agora_epoch() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn gravar_storage(c: &Cenario, maquina: &str, nome: &str) -> PathBuf {
    let p = c.storage().join(maquina).join("telemetria");
    fs::create_dir_all(&p).unwrap();
    fs::write(p.join(nome), b"x\n").unwrap();
    p.join(nome)
}

#[test]
fn retencao_roda_com_o_relogio_em_dia_mesmo_se_so_outra_maquina_tem_arquivo_novo() {
    let c = Cenario::novo("retencao-ok");
    c.atual("a", ATUAL);
    c.atual("b", ATUAL);
    // `a` só tem arquivo velho; `b` tem o de ontem: o relógio do central está em dia.
    let velho = gravar_storage(&c, "a", "2020-01-01.jsonl");
    let recente = gravar_storage(&c, "a", "2026-12-01.jsonl");
    let ontem = gravar_storage(&c, "b", &nome_do_dia(agora_epoch() - 86_400));
    let central = Central::iniciar(c.config(&["a", "b"]), ajustes()).unwrap();
    assert!(esperar(10, || !velho.exists()));
    assert!(ontem.exists());
    // 2026-12-01 está dentro dos 400 dias.
    assert!(recente.exists());
    assert!(maquina(&central, "a")["coleta"]["retencao"].is_null());
    central.parar();
}

#[test]
fn retencao_suspensa_com_arquivo_do_futuro_e_o_estado_mostra() {
    let c = Cenario::novo("retencao-futuro");
    c.atual("a", ATUAL);
    c.atual("b", ATUAL);
    // Um arquivo de 2099 (relógio da máquina adiantado) deixa o `hoje` "antes" do mais novo.
    let velho = gravar_storage(&c, "a", "2020-01-01.jsonl");
    let futuro = gravar_storage(&c, "b", "2099-01-01.jsonl");
    let central = Central::iniciar(c.config(&["a", "b"]), ajustes()).unwrap();
    assert!(esperar(10, || {
        maquina(&central, "a")["coleta"]["retencao"].is_string()
            && maquina(&central, "b")["coleta"]["retencao"].is_string()
    }));
    let v = maquina(&central, "a");
    // Texto fixo: o ETag não muda a cada hora.
    assert_eq!(
        v["coleta"]["retencao"],
        "suspensa: data do central fora do esperado"
    );
    // Deixa passar mais uma volta do laço: nada é apagado.
    std::thread::sleep(Duration::from_millis(500));
    assert!(velho.exists());
    assert!(futuro.exists());
    central.parar();
}

#[test]
fn retencao_suspensa_quando_o_storage_ficou_parado_ha_mais_de_dois_dias() {
    let c = Cenario::novo("retencao-parado");
    c.atual("a", ATUAL);
    let velho = gravar_storage(&c, "a", "2020-01-01.jsonl");
    let parado = gravar_storage(&c, "a", &nome_do_dia(agora_epoch() - 5 * 86_400));
    let central = Central::iniciar(c.config(&["a"]), ajustes()).unwrap();
    assert!(esperar(10, || maquina(&central, "a")["coleta"]["retencao"]
        .is_string()));
    assert!(velho.exists() && parado.exists());
    central.parar();
}

#[test]
fn producao_nao_le_as_variaveis_de_teste() {
    // O `nexobar` de produção chama `executar`: as variáveis que armam o cão de guarda e o laço
    // travado só valem no binário de teste. Com elas definidas, o processo segue vivo.
    let c = Cenario::novo("producao");
    c.atual("a", ATUAL);
    c.atual("b", ATUAL);
    let cfg = escrever_config(&c, &["a", "b"]);
    let mut filho = Command::new(BIN_PRODUCAO)
        .args(["--config", cfg.to_str().unwrap()])
        .env("NEXOBAR_CENTRAL_TESTE_GUARDA_MS", "300")
        .env("NEXOBAR_CENTRAL_TESTE_TRAVAR", "b")
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_secs(4));
    let vivo = filho.try_wait().unwrap().is_none();
    let _ = filho.kill();
    let mut log = String::new();
    let _ = filho.stderr.take().unwrap().read_to_string(&mut log);
    let _ = filho.wait();
    assert!(vivo, "a produção leu o gancho de teste: {log}");
    assert!(!log.contains("de propósito"), "{log}");
    // As duas máquinas foram coletadas: nenhum laço travou.
    assert!(c.contar("a", "atual") >= 1 && c.contar("b", "atual") >= 1);
}

#[test]
fn conexoes_ociosas_de_fora_das_faixas_nao_causam_503_a_quem_pode() {
    // Dois IPs de origem sem alias de interface: IPv4 (dentro de 127.0.0.0/8) e IPv6 `::1`
    // (fora das faixas, e sem a regra do loopback). Escuta dupla em `[::]`.
    if TcpListener::bind("[::1]:0").is_err() {
        eprintln!("PULADO: sem IPv6 no loopback");
        return;
    }
    let c = Cenario::novo("ociosas");
    c.atual("a", ATUAL);
    let mut cfg = config::ler(c.json(&["a"], RSYNC, &["127.0.0.0/8"]).as_bytes()).unwrap();
    cfg.escuta = "[::]:0".parse().unwrap();
    let mut aj = ajustes();
    aj.loopback = false;
    let central = match Central::iniciar(cfg, aj) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("PULADO: escuta em [::] indisponível ({e})");
            return;
        }
    };
    let porta = central.endereco().port();
    // Dá o 403 ao `::1`? Só vale se o sistema entrega IPv4 na escuta dupla.
    let v4 = SocketAddr::from(([127, 0, 0, 1], porta));
    let v6: SocketAddr = format!("[::1]:{porta}").parse().unwrap();
    if TcpStream::connect(v4).is_err() {
        eprintln!("PULADO: a escuta em [::] não aceita IPv4");
        central.parar();
        return;
    }
    // Muito mais que 4 trabalhadores + 16 vagas, só abertas e mudas.
    let mut mudas: Vec<TcpStream> = (0..60).map(|_| TcpStream::connect(v6).unwrap()).collect();
    let inicio = Instant::now();
    let r = pedir(v4, "GET", "/v1/saude", None);
    assert_eq!(r.codigo, 200);
    assert!(
        inicio.elapsed() < Duration::from_secs(1),
        "{:?}",
        inicio.elapsed()
    );
    // O servidor fecha as recusadas na hora, com o 403, sem esperar o cabeçalho.
    for s in &mut mudas {
        assert_eq!(ler_resposta(s).codigo, 403);
    }
    assert!(
        inicio.elapsed() < Duration::from_secs(3),
        "{:?}",
        inicio.elapsed()
    );
    central.parar();
}

#[test]
fn saude_responde_com_o_central_no_ar_e_falha_sem_ele() {
    let c = Cenario::novo("saude");
    c.atual("a", ATUAL);
    let central = Central::iniciar(c.config(&["a"]), ajustes()).unwrap();
    let porta = central.endereco().port();
    // Outra configuração, com a escuta "qualquer" (o --saude conecta no loopback) e um work que
    // ainda não existe: o --saude não cria pasta.
    let outro = Cenario::novo("saude-cfg");
    let p = outro.raiz.join("central.json");
    fs::write(
        &p,
        outro
            .json(&["a"], RSYNC, &["10.0.0.0/8"])
            .replace("127.0.0.1:0", &format!("0.0.0.0:{porta}")),
    )
    .unwrap();
    let saude = |extra: &[&str]| {
        Command::new(BIN_PRODUCAO)
            .args(["--saude", "--config", p.to_str().unwrap()])
            .args(extra)
            .output()
            .unwrap()
    };
    let o = saude(&[]);
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["maquinas"], 1);
    assert!(!outro.work().exists() && !outro.storage().exists());
    // Com --uma-vez junto: uso.
    assert_eq!(saude(&["--uma-vez"]).status.code(), Some(2));
    central.parar();
    // Ninguém na porta: 1, com o motivo no stderr.
    let o = saude(&[]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("--saude"));
    // Configuração inválida: 2.
    fs::write(&p, b"{\"v\":1}").unwrap();
    assert_eq!(saude(&[]).status.code(), Some(2));
}

#[test]
fn saude_recusa_resposta_que_nao_e_200() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let porta = l.local_addr().unwrap().port();
    let servidor = std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut b = [0u8; 1024];
        let _ = s.read(&mut b);
        let _ = s.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 11\r\n\r\n{\"ok\":true}");
    });
    let c = Cenario::novo("saude-403");
    let p = c.raiz.join("central.json");
    fs::write(
        &p,
        c.json(&["a"], RSYNC, &["10.0.0.0/8"])
            .replace("127.0.0.1:0", &format!("127.0.0.1:{porta}")),
    )
    .unwrap();
    let o = Command::new(BIN_PRODUCAO)
        .args(["--saude", "--config", p.to_str().unwrap()])
        .output()
        .unwrap();
    servidor.join().unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("403"));
}

#[test]
fn versao_imprime_a_versao_do_binario() {
    let o = Command::new(BIN_PRODUCAO).arg("--versao").output().unwrap();
    assert_eq!(o.status.code(), Some(0));
    let s = String::from_utf8(o.stdout).unwrap();
    assert_eq!(s, format!("nexobar {}\n", nexobar_central::VERSAO));
    let o = Command::new(BIN_PRODUCAO)
        .args(["--versao", "--uma-vez"])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
}
