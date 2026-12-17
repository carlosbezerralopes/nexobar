//! `central.json` (`v: 1`): leitura estrita e validação.
//!
//! Chave desconhecida, tipo errado ou valor fora da faixa recusam o arquivo inteiro: o central
//! não sobe com uma configuração que não entendeu. As faixas e os padrões estão no contrato
//! (`docs/SERVICO-TELEMETRIA.md`, seção 11).

use crate::cidr::Faixa;
use nexobar_remotos::nome_valido;
use serde::Deserialize;
use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Teto do arquivo.
pub const TAM_CONFIG: u64 = 256 * 1024;

/// Teto do caminho da pasta dos sockets do `ControlMaster`. O socket fica em
/// `<pasta>/<%C, 40 hex>` e o `ssh` cria antes `<socket>.<16 caracteres>`; o limite do
/// `sun_path` é 104 bytes no macOS e 108 no Linux.
pub const SOCKETS_MAX: usize = 40;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bruto {
    v: i64,
    escuta: String,
    clientes: Vec<String>,
    work: PathBuf,
    storage: PathBuf,
    #[serde(default)]
    sockets: Option<PathBuf>,
    #[serde(default)]
    ssh: Option<PathBuf>,
    #[serde(default)]
    rsync: Option<PathBuf>,
    #[serde(default)]
    intervalos: Intervalos,
    #[serde(default)]
    prazos: Prazos,
    #[serde(default)]
    limites: LimitesMib,
    #[serde(default = "retencao_padrao")]
    retencao_dias: i64,
    maquinas: Vec<MaquinaBruta>,
}

fn retencao_padrao() -> i64 {
    400
}

/// Intervalos, em segundos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Intervalos {
    /// Entre duas leituras do `atual`. Padrão 5, de 2 a 60.
    pub atual_s: i64,
    /// Depois de uma falha. Padrão 60, de 5 a 3600.
    pub nova_tentativa_s: i64,
    /// Entre dois `lote`. Padrão 3600, de 60 a 86400.
    pub lote_s: i64,
}

impl Default for Intervalos {
    fn default() -> Self {
        Self {
            atual_s: 5,
            nova_tentativa_s: 60,
            lote_s: 3600,
        }
    }
}

/// Prazos, em segundos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Prazos {
    /// `ConnectTimeout` do `ssh`. Padrão 10, de 1 a 60.
    pub conexao_s: i64,
    /// Uma leitura do `atual` inteira (conexão incluída). Padrão 20, de 2 a 120.
    pub atual_s: i64,
    /// Um `lote` inteiro: `rsync`, gravação e `confirmar`. Padrão 1800, de 30 a 86400.
    pub lote_s: i64,
}

impl Default for Prazos {
    fn default() -> Self {
        Self {
            conexao_s: 10,
            atual_s: 20,
            lote_s: 1800,
        }
    }
}

/// Limites do `lote`, em MiB.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LimitesMib {
    /// Maior arquivo aceito (`--max-size`). Padrão 256, de 1 a 4096.
    pub arquivo_mib: i64,
    /// Total recebido por rodada e por máquina. Padrão 1024, de 1 a 1048576, e não menor que
    /// `arquivo_mib`: assim todo arquivo aceito cabe numa rodada vazia e a fila sempre anda.
    pub rodada_mib: i64,
}

impl Default for LimitesMib {
    fn default() -> Self {
        Self {
            arquivo_mib: 256,
            rodada_mib: 1024,
        }
    }
}

/// Os limites do `lote`, em bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limites {
    pub arquivo: u64,
    pub rodada: u64,
}

pub(crate) const MIB: u64 = 1024 * 1024;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MaquinaBruta {
    nome: String,
    destino: String,
    #[serde(default = "porta_padrao")]
    porta: i64,
    chave: PathBuf,
    known_hosts: PathBuf,
    #[serde(default = "verdadeiro")]
    lote: bool,
}

fn porta_padrao() -> i64 {
    22
}

fn verdadeiro() -> bool {
    true
}

/// Uma máquina coletada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Maquina {
    /// Nome na API e nas pastas (`^[A-Za-z0-9][A-Za-z0-9._-]{0,62}$`).
    pub nome: String,
    /// `usuario@host` do `ssh`.
    pub destino: String,
    pub porta: u16,
    /// Chave privada do perfil `telemetria`.
    pub chave: PathBuf,
    /// `known_hosts` com a chave de host da máquina (`StrictHostKeyChecking=yes`).
    pub known_hosts: PathBuf,
    /// Busca o histórico (`lote` e `confirmar`).
    pub lote: bool,
}

/// Configuração validada.
#[derive(Debug, Clone)]
pub struct Config {
    pub escuta: SocketAddr,
    pub clientes: Vec<Faixa>,
    pub work: PathBuf,
    pub storage: PathBuf,
    pub sockets: PathBuf,
    pub ssh: PathBuf,
    pub rsync: PathBuf,
    pub intervalos: Intervalos,
    pub prazos: Prazos,
    pub limites: Limites,
    pub retencao_dias: i64,
    pub maquinas: Vec<Maquina>,
}

fn faixa(campo: &str, v: i64, min: i64, max: i64) -> Result<(), String> {
    if (min..=max).contains(&v) {
        Ok(())
    } else {
        Err(format!("{campo}: {v} fora da faixa {min} a {max}"))
    }
}

/// Caminho absoluto, sem espaço, aspas, `\` nem controle: o `rsync` divide o `-e` em espaços.
fn caminho_simples(campo: &str, p: &Path) -> Result<(), String> {
    let s = p.to_string_lossy();
    if !p.is_absolute() {
        return Err(format!("{campo}: precisa ser caminho absoluto"));
    }
    if s.chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '\\' | '`'))
    {
        return Err(format!(
            "{campo}: sem espaço, aspas, barra invertida nem controle"
        ));
    }
    Ok(())
}

/// Programa: nome simples (procurado no `PATH`) ou caminho absoluto, com as mesmas restrições.
fn programa(campo: &str, p: &Path) -> Result<(), String> {
    if p.is_absolute() {
        return caminho_simples(campo, p);
    }
    let s = p.to_string_lossy();
    if s.is_empty()
        || !s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err(format!("{campo}: nome simples ou caminho absoluto"));
    }
    Ok(())
}

/// `usuario@host` ou `host`: ASCII, sem começar com `-`; host com letras, dígitos, `.`, `-`,
/// `_` e `:` (IPv6 sem colchetes não serve ao `rsync`, que usa `:` como separador).
fn destino_valido(d: &str) -> bool {
    let (usuario, host) = match d.split_once('@') {
        Some((u, h)) => (Some(u), h),
        None => (None, d),
    };
    let ok_usuario = usuario.is_none_or(|u| {
        !u.is_empty()
            && u.len() <= 32
            && !u.starts_with('-')
            && u.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    });
    let ok_host = !host.is_empty()
        && host.len() <= 253
        && !host.starts_with('-')
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    ok_usuario && ok_host
}

/// Lê e valida `central.json`. Erro: texto para o usuário, já com o campo.
pub fn ler(bytes: &[u8]) -> Result<Config, String> {
    if bytes.len() as u64 > TAM_CONFIG {
        return Err(format!("arquivo acima de {TAM_CONFIG} bytes"));
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err("arquivo com BOM; use UTF-8 sem BOM".to_string());
    }
    let b: Bruto =
        serde_json::from_slice(bytes).map_err(|e| format!("JSON fora do esquema: {e}"))?;
    if b.v != 1 {
        return Err(format!("v: {} (só a versão 1 existe)", b.v));
    }
    let escuta: SocketAddr = b
        .escuta
        .parse()
        .map_err(|_| "escuta: use <ip>:<porta>, como 0.0.0.0:8790".to_string())?;
    if b.clientes.is_empty() || b.clientes.len() > 64 {
        return Err("clientes: de 1 a 64 faixas".to_string());
    }
    let clientes = b
        .clientes
        .iter()
        .map(|c| Faixa::ler(c).ok_or_else(|| format!("clientes: faixa inválida: {c}")))
        .collect::<Result<Vec<_>, _>>()?;
    caminho_simples("work", &b.work)?;
    caminho_simples("storage", &b.storage)?;
    if b.work == b.storage || b.work.starts_with(&b.storage) || b.storage.starts_with(&b.work) {
        return Err("work e storage precisam ser pastas separadas".to_string());
    }
    let sockets = b
        .sockets
        .unwrap_or_else(|| PathBuf::from("/tmp/nexobar-central"));
    caminho_simples("sockets", &sockets)?;
    if sockets.as_os_str().len() > SOCKETS_MAX {
        return Err(format!(
            "sockets: até {SOCKETS_MAX} bytes (limite do socket do ControlMaster)"
        ));
    }
    let ssh = b.ssh.unwrap_or_else(|| PathBuf::from("ssh"));
    programa("ssh", &ssh)?;
    let rsync = b.rsync.unwrap_or_else(|| PathBuf::from("rsync"));
    programa("rsync", &rsync)?;
    let i = b.intervalos;
    faixa("intervalos.atual_s", i.atual_s, 2, 60)?;
    faixa("intervalos.nova_tentativa_s", i.nova_tentativa_s, 5, 3600)?;
    faixa("intervalos.lote_s", i.lote_s, 60, 86_400)?;
    let p = b.prazos;
    faixa("prazos.conexao_s", p.conexao_s, 1, 60)?;
    faixa("prazos.atual_s", p.atual_s, 2, 120)?;
    faixa("prazos.lote_s", p.lote_s, 30, 86_400)?;
    if p.atual_s <= p.conexao_s {
        return Err("prazos.atual_s precisa ser maior que prazos.conexao_s".to_string());
    }
    let l = b.limites;
    faixa("limites.arquivo_mib", l.arquivo_mib, 1, 4096)?;
    faixa("limites.rodada_mib", l.rodada_mib, 1, 1_048_576)?;
    if l.rodada_mib < l.arquivo_mib {
        return Err("limites.rodada_mib não pode ser menor que limites.arquivo_mib".to_string());
    }
    let limites = Limites {
        arquivo: u64::try_from(l.arquivo_mib).unwrap_or(1) * MIB,
        rodada: u64::try_from(l.rodada_mib).unwrap_or(1) * MIB,
    };
    faixa("retencao_dias", b.retencao_dias, 1, 3650)?;
    if b.maquinas.len() > 64 {
        return Err("maquinas: até 64".to_string());
    }
    let mut nomes = BTreeSet::new();
    let mut maquinas = Vec::with_capacity(b.maquinas.len());
    for (n, m) in b.maquinas.into_iter().enumerate() {
        let campo = format!("maquinas[{n}]");
        if !nome_valido(&m.nome) {
            return Err(format!(
                "{campo}.nome: fora de ^[A-Za-z0-9][A-Za-z0-9._-]{{0,62}}$ ou reservado"
            ));
        }
        if !nomes.insert(m.nome.to_ascii_lowercase()) {
            return Err(format!("{campo}.nome: repetido ({})", m.nome));
        }
        if !destino_valido(&m.destino) {
            return Err(format!("{campo}.destino: use usuario@host"));
        }
        faixa(&format!("{campo}.porta"), m.porta, 1, 65_535)?;
        caminho_simples(&format!("{campo}.chave"), &m.chave)?;
        caminho_simples(&format!("{campo}.known_hosts"), &m.known_hosts)?;
        maquinas.push(Maquina {
            nome: m.nome,
            destino: m.destino,
            porta: u16::try_from(m.porta).unwrap_or(22),
            chave: m.chave,
            known_hosts: m.known_hosts,
            lote: m.lote,
        });
    }
    Ok(Config {
        escuta,
        clientes,
        work: b.work,
        storage: b.storage,
        sockets,
        ssh,
        rsync,
        intervalos: i,
        prazos: p,
        limites,
        retencao_dias: b.retencao_dias,
        maquinas,
    })
}

fn segundos(s: i64) -> Duration {
    Duration::from_secs(u64::try_from(s).unwrap_or(1))
}

/// Tempos em vigor. Vêm da configuração; os testes os encurtam.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tempos {
    pub atual: Duration,
    pub nova_tentativa: Duration,
    pub lote: Duration,
    pub conexao: Duration,
    pub prazo_atual: Duration,
    pub prazo_lote: Duration,
    /// Intervalo mínimo entre duas gravações da última leitura no `work`.
    pub persistir: Duration,
    /// Sem batimento por este tempo, o cão de guarda encerra o processo (código 70).
    pub guarda: Duration,
    /// Espera antes do primeiro `lote` de uma máquina conectada.
    pub primeiro_lote: Duration,
}

impl Tempos {
    /// Os tempos de uma configuração.
    pub fn de(c: &Config) -> Self {
        Self {
            atual: segundos(c.intervalos.atual_s),
            nova_tentativa: segundos(c.intervalos.nova_tentativa_s),
            lote: segundos(c.intervalos.lote_s),
            conexao: segundos(c.prazos.conexao_s),
            prazo_atual: segundos(c.prazos.atual_s),
            prazo_lote: segundos(c.prazos.lote_s),
            persistir: Duration::from_secs(30),
            guarda: Duration::from_secs(60),
            primeiro_lote: Duration::from_secs(30),
        }
    }
}

// Fixtures POSIX (`/dados/work`): no Windows `Path::is_absolute` as recusa, e o central é só Unix.
#[cfg(all(test, unix))]
mod testes {
    use super::*;

    fn base() -> serde_json::Value {
        serde_json::json!({
            "v": 1,
            "escuta": "0.0.0.0:8790",
            "clientes": ["192.168.0.0/16", "10.0.0.0/8"],
            "work": "/dados/work",
            "storage": "/dados/storage",
            "maquinas": [{
                "nome": "host-exemplo",
                "destino": "telemetria@192.0.2.10",
                "chave": "/chaves/id_ed25519",
                "known_hosts": "/chaves/known_hosts"
            }]
        })
    }

    fn com(f: impl FnOnce(&mut serde_json::Value)) -> Result<Config, String> {
        let mut v = base();
        f(&mut v);
        ler(&serde_json::to_vec(&v).unwrap())
    }

    #[test]
    fn padroes() {
        let c = com(|_| {}).unwrap();
        assert_eq!(c.intervalos, Intervalos::default());
        assert_eq!(c.prazos, Prazos::default());
        assert_eq!(
            c.limites,
            Limites {
                arquivo: 256 * MIB,
                rodada: 1024 * MIB
            }
        );
        assert_eq!(c.retencao_dias, 400);
        assert_eq!(c.maquinas[0].porta, 22);
        assert!(c.maquinas[0].lote);
        assert_eq!(c.sockets, Path::new("/tmp/nexobar-central"));
        let t = Tempos::de(&c);
        assert_eq!(t.atual, Duration::from_secs(5));
        assert_eq!(t.nova_tentativa, Duration::from_secs(60));
        assert_eq!(t.lote, Duration::from_secs(3600));
        assert_eq!(t.guarda, Duration::from_secs(60));
    }

    type Mudanca = Box<dyn FnOnce(&mut serde_json::Value)>;

    #[test]
    fn recusas() {
        let casos: Vec<(&str, Mudanca)> = vec![
            ("v", Box::new(|v| v["v"] = 2.into())),
            ("desconhecida", Box::new(|v| v["extra"] = 1.into())),
            ("escuta", Box::new(|v| v["escuta"] = "8790".into())),
            (
                "clientes vazio",
                Box::new(|v| v["clientes"] = serde_json::json!([])),
            ),
            (
                "faixa",
                Box::new(|v| v["clientes"] = serde_json::json!(["10.0.0.0/33"])),
            ),
            ("work relativo", Box::new(|v| v["work"] = "dados".into())),
            ("work com espaço", Box::new(|v| v["work"] = "/a b".into())),
            (
                "work = storage",
                Box::new(|v| v["work"] = "/dados/storage".into()),
            ),
            (
                "work dentro",
                Box::new(|v| v["work"] = "/dados/storage/w".into()),
            ),
            (
                "sockets longo",
                Box::new(|v| v["sockets"] = format!("/{}", "s".repeat(40)).into()),
            ),
            ("ssh", Box::new(|v| v["ssh"] = "ssh -v".into())),
            (
                "atual_s",
                Box::new(|v| v["intervalos"] = serde_json::json!({"atual_s": 1})),
            ),
            (
                "lote_s",
                Box::new(|v| v["intervalos"] = serde_json::json!({"lote_s": 10})),
            ),
            (
                "prazos",
                Box::new(|v| v["prazos"] = serde_json::json!({"conexao_s": 20, "atual_s": 20})),
            ),
            (
                "arquivo_mib zero",
                Box::new(|v| v["limites"] = serde_json::json!({"arquivo_mib": 0})),
            ),
            (
                "arquivo_mib alto",
                Box::new(|v| v["limites"] = serde_json::json!({"arquivo_mib": 4097})),
            ),
            (
                "rodada_mib zero",
                Box::new(|v| v["limites"] = serde_json::json!({"rodada_mib": 0})),
            ),
            (
                "rodada menor que o arquivo",
                Box::new(|v| {
                    v["limites"] = serde_json::json!({"arquivo_mib": 512, "rodada_mib": 256})
                }),
            ),
            (
                "limites desconhecido",
                Box::new(|v| v["limites"] = serde_json::json!({"total": 1})),
            ),
            ("retencao", Box::new(|v| v["retencao_dias"] = 0.into())),
            (
                "nome",
                Box::new(|v| v["maquinas"][0]["nome"] = "a/b".into()),
            ),
            (
                "destino -",
                Box::new(|v| v["maquinas"][0]["destino"] = "-oProxyCommand=x".into()),
            ),
            (
                "destino espaço",
                Box::new(|v| v["maquinas"][0]["destino"] = "a b".into()),
            ),
            ("porta", Box::new(|v| v["maquinas"][0]["porta"] = 0.into())),
            (
                "chave relativa",
                Box::new(|v| v["maquinas"][0]["chave"] = "id".into()),
            ),
            (
                "tipo",
                Box::new(|v| v["maquinas"][0]["porta"] = "22".into()),
            ),
            (
                "chave extra",
                Box::new(|v| v["maquinas"][0]["x"] = 1.into()),
            ),
        ];
        for (nome, f) in casos {
            assert!(com(f).is_err(), "{nome}");
        }
    }

    #[test]
    fn limites_validos() {
        let c =
            com(|v| v["limites"] = serde_json::json!({"arquivo_mib": 1, "rodada_mib": 1})).unwrap();
        assert_eq!(
            c.limites,
            Limites {
                arquivo: MIB,
                rodada: MIB
            }
        );
        // Só um dos dois: o outro fica no padrão, e a regra rodada >= arquivo vale com ele.
        let c = com(|v| v["limites"] = serde_json::json!({"rodada_mib": 300})).unwrap();
        assert_eq!(c.limites.arquivo, 256 * MIB);
        assert_eq!(c.limites.rodada, 300 * MIB);
        assert!(com(|v| v["limites"] = serde_json::json!({"arquivo_mib": 2000})).is_err());
    }

    #[test]
    fn nome_repetido_sem_caixa() {
        let r = com(|v| {
            let m = v["maquinas"][0].clone();
            let mut m2 = m.clone();
            m2["nome"] = "HOST-EXEMPLO".into();
            v["maquinas"] = serde_json::json!([m, m2]);
        });
        assert!(r.unwrap_err().contains("repetido"));
    }

    #[test]
    fn bom_e_tamanho() {
        let mut b = vec![0xEF, 0xBB, 0xBF];
        b.extend(serde_json::to_vec(&base()).unwrap());
        assert!(ler(&b).is_err());
        assert!(ler(&vec![b' '; TAM_CONFIG as usize + 1]).is_err());
    }

    #[test]
    fn destinos() {
        for bom in ["telemetria@192.0.2.10", "host-exemplo", "u_1@h.example.com"] {
            assert!(destino_valido(bom), "{bom}");
        }
        for ruim in [
            "", "@h", "u@", "-h", "u@-h", "u@h:1", "u@h/x", "u@h;x", "ü@h",
        ] {
            assert!(!destino_valido(ruim), "{ruim}");
        }
    }
}
