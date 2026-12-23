//! Clientes sem terminal (R2b) contra uma CLI sintética. Nenhum processo real de IA: o
//! `LocalizadorFixo` só conhece `nexobar-cli-sintetica`, e as respostas vêm de
//! `fixtures/ia/casos.json`. O PATH do teste nunca é consultado.

use nexobar_contrato::Servico;
use nexobar_ia::clientes::{Cliente, ProvedorCli, argumentos};
use nexobar_ia::localizar::{Executavel, Localizador, LocalizadorFixo};
use nexobar_motor::{ContaAlvo, Falha, LeituraIa, Provedor, TipoFalha};
use serde_json::Value;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_nexobar-cli-sintetica");
const AGORA: i64 = 1_792_767_600; // 2026-10-23T15:00:00Z
const PRAZO: Duration = Duration::from_secs(10);

struct Pasta(PathBuf);

impl Pasta {
    fn nova() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "nexobar-ia-teste-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn registro(&self) -> PathBuf {
        self.0.join("registro.log")
    }

    fn linhas(&self) -> Vec<String> {
        fs::read_to_string(self.registro())
            .map(|t| t.lines().map(str::to_string).collect())
            .unwrap_or_default()
    }
}

impl Drop for Pasta {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn casos() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/ia/casos.json")
        .to_string_lossy()
        .into_owned()
}

/// A CLI sintética no papel `papel`; `extras` são pares `--opção valor` do script do teste.
fn executavel(p: &Pasta, papel: &str, extras: &[&str]) -> Executavel {
    let mut args: Vec<OsString> = ["--papel", papel, "--casos"]
        .iter()
        .map(OsString::from)
        .collect();
    args.push(casos().into());
    args.push("--registro".into());
    args.push(p.registro().into());
    args.extend(extras.iter().map(OsString::from));
    args.push("--".into());
    Executavel {
        programa: PathBuf::from(BIN),
        args_iniciais: args,
    }
}

fn provedor(p: &Pasta, cliente: Cliente, exe: Executavel, prazo: Duration) -> ProvedorCli {
    let loc = LocalizadorFixo::vazio().com(cliente.binario(), exe);
    ProvedorCli::novo(cliente, Arc::new(loc))
        .com_tempo(prazo)
        .com_pasta_base(p.0.join("trabalho"))
}

fn tudo_ligado() -> Servico {
    serde_json::from_value(serde_json::json!({"v": 1, "provedores": {"copilot": true}})).unwrap()
}

fn consultar(pv: &ProvedorCli) -> Result<LeituraIa, Falha> {
    consultar_em(pv, AGORA)
}

fn consultar_em(pv: &ProvedorCli, agora: i64) -> Result<LeituraIa, Falha> {
    let conta = pv.contas(&tudo_ligado()).pop().expect("uma conta");
    pv.consultar(&conta, agora)
}

fn ids(l: &LeituraIa) -> Vec<&str> {
    l.janelas.iter().map(|j| j.id.as_str()).collect()
}

fn argv(p: &Pasta) -> Vec<String> {
    p.linhas()
        .into_iter()
        .filter_map(|l| l.strip_prefix("ARGV ").map(str::to_string))
        .collect()
}

fn entradas(p: &Pasta) -> Vec<Value> {
    p.linhas()
        .into_iter()
        .filter_map(|l| l.strip_prefix("IN ").map(str::to_string))
        .map(|l| serde_json::from_str(&l).unwrap())
        .collect()
}

/// Quantas vezes o `agy login --status` rodou na pasta.
fn logins(p: &Pasta) -> usize {
    argv(p)
        .iter()
        .filter(|a| a.as_str() == "login --status")
        .count()
}

/// Grava a resposta de `agy login --status` num arquivo e devolve o caminho. A resposta fica
/// fora do argv: o `Debug` do localizador mostra os argumentos.
fn resposta_conta(p: &Pasta, texto: &str) -> String {
    let arq = p.0.join("conta.txt");
    fs::write(&arq, texto).unwrap();
    arq.to_string_lossy().into_owned()
}

/// Localizador cujo `agy` pode ser trocado entre duas consultas do mesmo provedor.
#[derive(Debug)]
struct AgyTrocavel(Mutex<Executavel>);

impl Localizador for AgyTrocavel {
    fn localizar(&self, binario: &str) -> Option<Executavel> {
        (binario == "agy").then(|| self.0.lock().unwrap().clone())
    }
}

fn provedor_trocavel(p: &Pasta, inicial: Executavel) -> (ProvedorCli, Arc<AgyTrocavel>) {
    let troca = Arc::new(AgyTrocavel(Mutex::new(inicial)));
    let pv = ProvedorCli::novo(
        Cliente::Antigravity,
        Arc::clone(&troca) as Arc<dyn Localizador>,
    )
    .com_tempo(PRAZO)
    .com_pasta_base(p.0.join("trabalho"));
    (pv, troca)
}

// ---- Codex ----

#[test]
fn codex_fala_so_o_protocolo_do_s4_e_mata_o_app_server() {
    let p = Pasta::nova();
    let exe = executavel(&p, "codex", &["--caso", "codex.plano"]);
    let pv = provedor(&p, Cliente::Codex, exe, PRAZO);
    let t = Instant::now();
    let l = consultar(&pv).unwrap();
    // O app-server sintético dorme 60 s depois de responder: a consulta o mata.
    assert!(t.elapsed() < Duration::from_secs(8), "{:?}", t.elapsed());
    assert_eq!(l.plano.as_deref(), Some("Plus"));
    assert_eq!(l.origem.as_deref(), Some("cli"));
    assert_eq!(ids(&l), ["session"]);
    assert_eq!(l.chave, None);
    assert_eq!(argv(&p), ["app-server"]);
    let ent = entradas(&p);
    let metodos: Vec<_> = ent.iter().map(|v| v["method"].as_str().unwrap()).collect();
    assert_eq!(
        metodos,
        ["initialize", "initialized", "account/rateLimits/read"]
    );
    assert_eq!(ent[0]["id"], 1);
    assert_eq!(ent[0]["params"]["clientInfo"]["name"], "nexobar");
    assert!(ent[1].get("id").is_none());
    assert_eq!(ent[2]["id"], 2);
    assert!(ent[2]["params"].is_null());
    assert!(ent.iter().all(|v| v.get("jsonrpc").is_none()));
}

#[test]
fn codex_balde_por_modelo_entra_com_escopo_modelo() {
    let p = Pasta::nova();
    let resposta = r#"{"id":2,"result":{"rateLimitsByLimitId":{"codex":{"limitId":"codex","secondary":{"usedPercent":23,"windowDurationMins":10080}},"gpt-5.1-codex":{"secondary":{"usedPercent":9.5,"windowDurationMins":10080}},"spark":{"primary":{"usedPercent":99}}}}}"#;
    let exe = executavel(&p, "codex", &["--resposta", resposta]);
    let l = consultar(&provedor(&p, Cliente::Codex, exe, PRAZO)).unwrap();
    assert_eq!(ids(&l), ["weekly", "weekly_gpt-5.1-codex"]);
    let modelo: Vec<_> = l
        .janelas
        .iter()
        .filter(|j| j.id.starts_with("weekly_"))
        .collect();
    assert!(!modelo.is_empty(), "{:?}", ids(&l));
    assert!(
        modelo
            .iter()
            .all(|j| j.escopo.valor().is_some_and(|e| e == "modelo"))
    );
    assert!(
        l.janelas
            .iter()
            .filter(|j| !j.id.starts_with("weekly_") || j.id == "weekly")
            .all(|j| j.escopo.valor().is_none())
    );
}

#[test]
fn codex_limite_de_consultas_vira_limite_de_taxa() {
    let p = Pasta::nova();
    let exe = executavel(&p, "codex", &["--caso", "codex.erro-429"]);
    let f = consultar(&provedor(&p, Cliente::Codex, exe, PRAZO)).unwrap_err();
    assert_eq!(f.tipo, TipoFalha::LimiteDeTaxa);
    assert!(f.mensagem.chars().count() <= 120);
    assert!(!f.mensagem.contains("private data"));
}

#[test]
fn codex_sem_login_e_falha_comum_sem_o_texto_da_cli() {
    let p = Pasta::nova();
    let exe = executavel(&p, "codex", &["--caso", "codex.erro-401"]);
    let f = consultar(&provedor(&p, Cliente::Codex, exe, PRAZO)).unwrap_err();
    assert_eq!(f.tipo, TipoFalha::Indisponivel);
    assert!(!f.mensagem.to_lowercase().contains("private"));
}

#[test]
fn codex_que_fecha_antes_da_resposta_e_falha_de_es() {
    let p = Pasta::nova();
    let exe = executavel(&p, "codex", &["--caso", "codex.plano", "--acao", "morrer"]);
    let f = consultar(&provedor(&p, Cliente::Codex, exe, PRAZO)).unwrap_err();
    assert_eq!(f.tipo, TipoFalha::Indisponivel);
}

#[test]
fn codex_usa_a_pasta_de_trabalho_do_servico_json_so_se_existir() {
    let p = Pasta::nova();
    let exe = executavel(&p, "codex", &["--caso", "codex.plano"]);
    let pv = provedor(&p, Cliente::Codex, exe, PRAZO);
    let cfg: Servico = serde_json::from_value(
        serde_json::json!({"v": 1, "codex": {"pasta_trabalho": p.0.join("nao-existe")}}),
    )
    .unwrap();
    let conta = pv.contas(&cfg).pop().unwrap();
    let f = pv.consultar(&conta, AGORA).unwrap_err();
    assert!(f.mensagem.contains("Pasta de trabalho"), "{}", f.mensagem);
    assert!(p.linhas().is_empty(), "nenhum processo deveria abrir");
}

// ---- Kiro ----

#[test]
fn kiro_acp_basta_e_nunca_abre_sessao() {
    let p = Pasta::nova();
    let exe = executavel(&p, "kiro", &["--caso", "kiro-acp.creditos-recalculados"]);
    let l = consultar(&provedor(&p, Cliente::Kiro, exe, PRAZO)).unwrap();
    assert!(ids(&l).contains(&"credits"), "{:?}", ids(&l));
    assert_eq!(argv(&p), ["acp --agent-engine v3"]);
    let ent = entradas(&p);
    let metodos: Vec<_> = ent.iter().map(|v| v["method"].as_str().unwrap()).collect();
    assert_eq!(metodos, ["initialize", "_kiro/account/getUsage"]);
    assert!(ent.iter().all(|v| v["jsonrpc"] == "2.0"));
    assert_eq!(ent[0]["params"]["clientCapabilities"]["terminal"], false);
}

#[test]
fn kiro_cai_para_o_v2_em_resposta_sem_cota() {
    let p = Pasta::nova();
    let exe = executavel(
        &p,
        "kiro",
        &[
            "--caso",
            "kiro-acp.falha-qualquer",
            "--caso-v2",
            "kiro.barra-par-bonus",
        ],
    );
    let l = consultar(&provedor(&p, Cliente::Kiro, exe, PRAZO)).unwrap();
    assert_eq!(ids(&l), ["credits", "bonus"]);
    assert_eq!(
        argv(&p),
        [
            "acp --agent-engine v3".to_string(),
            "chat --agent-engine v2 --no-interactive /usage".to_string()
        ]
    );
    assert_eq!(argumentos::KIRO_V2.join(" "), argv(&p)[1]);
}

#[test]
fn kiro_cai_para_o_v2_quando_o_acp_fecha_sem_responder() {
    let p = Pasta::nova();
    let exe = executavel(
        &p,
        "kiro",
        &[
            "--caso",
            "kiro-acp.falha-qualquer",
            "--acao",
            "morrer",
            "--caso-v2",
            "kiro.barra-par-bonus",
        ],
    );
    let l = consultar(&provedor(&p, Cliente::Kiro, exe, PRAZO)).unwrap();
    assert_eq!(ids(&l), ["credits", "bonus"]);
    assert_eq!(argv(&p).len(), 2);
}

#[test]
fn kiro_sem_login_e_limite_nao_acionam_a_queda() {
    for (caso, tipo) in [
        ("kiro-acp.sem-login", TipoFalha::Indisponivel),
        ("kiro-acp.limite", TipoFalha::LimiteDeTaxa),
    ] {
        let p = Pasta::nova();
        let exe = executavel(
            &p,
            "kiro",
            &["--caso", caso, "--caso-v2", "kiro.barra-par-bonus"],
        );
        let f = consultar(&provedor(&p, Cliente::Kiro, exe, PRAZO)).unwrap_err();
        assert_eq!(f.tipo, tipo, "{caso}");
        assert_eq!(argv(&p), ["acp --agent-engine v3"], "{caso}");
    }
}

#[test]
fn kiro_prazo_esgotado_nao_aciona_a_queda() {
    let p = Pasta::nova();
    let exe = executavel(
        &p,
        "kiro",
        &[
            "--caso",
            "kiro-acp.creditos-recalculados",
            "--acao",
            "travar",
            "--caso-v2",
            "kiro.barra-par-bonus",
        ],
    );
    let t = Instant::now();
    let f = consultar(&provedor(
        &p,
        Cliente::Kiro,
        exe,
        // O primeiro processo de um executável recém-compilado pode levar mais de 1 s para
        // iniciar (verificação do antivírus, com os testes em paralelo).
        Duration::from_millis(3000),
    ))
    .unwrap_err();
    assert!(t.elapsed() < Duration::from_secs(8));
    assert_eq!(f.tipo, TipoFalha::Indisponivel);
    assert_eq!(argv(&p), ["acp --agent-engine v3"]);
}

#[test]
fn saida_maior_que_o_teto_e_falha_sem_o_texto() {
    let p = Pasta::nova();
    let exe = executavel(
        &p,
        "agy",
        &["--caso", "antigravity.duas-janelas", "--acao", "excesso"],
    );
    let f = consultar(&provedor(&p, Cliente::Antigravity, exe, PRAZO)).unwrap_err();
    assert!(f.mensagem.contains("maior que o limite"), "{}", f.mensagem);
    assert!(!f.mensagem.contains("yyyy"));
}

// ---- Antigravity e Copilot ----

#[test]
fn antigravity_roda_agy_print_usage() {
    let p = Pasta::nova();
    let arq = resposta_conta(&p, "Signed in as fulano@example.com (Google OAuth).\n");
    let exe = executavel(
        &p,
        "agy",
        &[
            "--caso",
            "antigravity.duas-janelas",
            "--resposta-conta-arquivo",
            arq.as_str(),
        ],
    );
    let l = consultar(&provedor(&p, Cliente::Antigravity, exe, PRAZO)).unwrap();
    assert_eq!(ids(&l), ["session", "weekly"]);
    assert_eq!(l.conta.as_deref(), Some("f***@example.com"));
    assert_eq!(l.chave, None);
    assert_eq!(argv(&p), ["--print /usage", "login --status"]);
}

#[test]
fn conta_mascarada_so_devolve_o_email_mascarado() {
    use nexobar_ia::antigravity::conta_mascarada;
    let casos: [(&str, Option<&str>); 9] = [
        (
            "Signed in as fulano@example.com (Google OAuth).",
            Some("f***@example.com"),
        ),
        (
            "\nSigned in as ana.lima@example.org.\n",
            Some("a***@example.org"),
        ),
        (
            "\u{1b}[0mSigned in as fulano@example.com",
            Some("f***@example.com"),
        ),
        ("", None),
        ("Not signed in", None),
        ("Signed in as someone (Google OAuth)", None),
        ("Signed in as @example.com", None),
        ("novo formato: fulano@example.com", None),
        ("Signed in as a@b@example.com", None),
    ];
    for (bruto, esperado) in casos {
        assert_eq!(conta_mascarada(bruto).as_deref(), esperado, "{bruto:?}");
    }
}

#[test]
fn email_inteiro_nao_aparece_em_debug() {
    let p = Pasta::nova();
    let arq = resposta_conta(&p, "Signed in as fulano@example.com (Google OAuth).\n");
    let exe = executavel(
        &p,
        "agy",
        &[
            "--caso",
            "antigravity.duas-janelas",
            "--resposta-conta-arquivo",
            arq.as_str(),
        ],
    );
    let pv = provedor(&p, Cliente::Antigravity, exe, PRAZO);
    let l = consultar(&pv).unwrap();
    assert!(format!("{l:?}").contains("f***@example.com"));
    assert!(!format!("{l:?}").contains("fulano"));
    assert!(!format!("{pv:?}").contains("fulano"));
}

#[test]
fn conta_achada_vale_uma_hora_no_cache() {
    let p = Pasta::nova();
    let arq = resposta_conta(&p, "Signed in as fulano@example.com (Google OAuth).\n");
    let exe = executavel(
        &p,
        "agy",
        &[
            "--caso",
            "antigravity.duas-janelas",
            "--resposta-conta-arquivo",
            arq.as_str(),
        ],
    );
    let pv = provedor(&p, Cliente::Antigravity, exe, PRAZO);
    let l = consultar_em(&pv, AGORA).unwrap();
    assert_eq!(l.conta.as_deref(), Some("f***@example.com"));
    assert_eq!(logins(&p), 1);
    let l = consultar_em(&pv, AGORA + 3599).unwrap();
    assert_eq!(l.conta.as_deref(), Some("f***@example.com"));
    assert_eq!(logins(&p), 1, "3599 s: a conta vem do cache");
    let l = consultar_em(&pv, AGORA + 3600).unwrap();
    assert_eq!(l.conta.as_deref(), Some("f***@example.com"));
    assert_eq!(logins(&p), 2, "3600 s: a conta é consultada de novo");
}

#[test]
fn conta_ausente_repete_em_cinco_minutos() {
    let p = Pasta::nova();
    // Sem resposta de conta, o `agy login --status` sai com 1.
    let exe = executavel(&p, "agy", &["--caso", "antigravity.duas-janelas"]);
    let pv = provedor(&p, Cliente::Antigravity, exe, PRAZO);
    let l = consultar_em(&pv, AGORA).unwrap();
    assert_eq!(ids(&l), ["session", "weekly"]);
    assert_eq!(l.conta, None);
    assert_eq!(logins(&p), 1);
    consultar_em(&pv, AGORA + 299).unwrap();
    assert_eq!(logins(&p), 1, "299 s: ainda no cache");
    consultar_em(&pv, AGORA + 300).unwrap();
    assert_eq!(logins(&p), 2, "300 s: consulta a conta de novo");
}

#[test]
fn relogio_que_volta_nao_vale_o_cache() {
    let p = Pasta::nova();
    let arq = resposta_conta(&p, "Signed in as fulano@example.com (Google OAuth).\n");
    let exe = executavel(
        &p,
        "agy",
        &[
            "--caso",
            "antigravity.duas-janelas",
            "--resposta-conta-arquivo",
            arq.as_str(),
        ],
    );
    let pv = provedor(&p, Cliente::Antigravity, exe, PRAZO);
    consultar_em(&pv, AGORA).unwrap();
    consultar_em(&pv, AGORA - 10).unwrap();
    assert_eq!(logins(&p), 2, "idade negativa não vale");
}

#[test]
fn conta_com_formato_novo_ou_prazo_mantem_a_cota() {
    let p = Pasta::nova();
    let arq = resposta_conta(&p, "Signed in as someone (Google OAuth)\n");
    let exe = executavel(
        &p,
        "agy",
        &[
            "--caso",
            "antigravity.duas-janelas",
            "--resposta-conta-arquivo",
            arq.as_str(),
        ],
    );
    let l = consultar(&provedor(&p, Cliente::Antigravity, exe, PRAZO)).unwrap();
    assert_eq!(ids(&l), ["session", "weekly"]);
    assert_eq!(l.conta, None);

    // Resposta válida, mas o processo trava: o prazo do `login --status` o mata.
    let p = Pasta::nova();
    let arq = resposta_conta(&p, "Signed in as fulano@example.com (Google OAuth).\n");
    let exe = executavel(
        &p,
        "agy",
        &[
            "--caso",
            "antigravity.duas-janelas",
            "--resposta-conta-arquivo",
            arq.as_str(),
            "--acao-conta",
            "travar",
        ],
    );
    let t = Instant::now();
    let l = consultar(&provedor(
        &p,
        Cliente::Antigravity,
        exe,
        Duration::from_millis(4000),
    ))
    .unwrap();
    let gasto = t.elapsed();
    assert!(
        gasto >= Duration::from_millis(3500),
        "{gasto:?}: o prazo não foi esperado"
    );
    assert!(gasto < Duration::from_secs(9), "{gasto:?}");
    assert_eq!(ids(&l), ["session", "weekly"]);
    assert_eq!(l.conta, None);
}

#[test]
fn conta_que_sai_com_erro_mantem_a_cota() {
    // O texto parece bom, mas a saída é 1: a conta não entra e a cota segue.
    let p = Pasta::nova();
    let arq = resposta_conta(&p, "Signed in as fulano@example.com (Google OAuth).\n");
    let exe = executavel(
        &p,
        "agy",
        &[
            "--caso",
            "antigravity.duas-janelas",
            "--resposta-conta-arquivo",
            arq.as_str(),
            "--acao-conta",
            "falhar",
        ],
    );
    let l = consultar(&provedor(&p, Cliente::Antigravity, exe, PRAZO)).unwrap();
    assert_eq!(ids(&l), ["session", "weekly"]);
    assert_eq!(l.conta, None);
    assert_eq!(logins(&p), 1);
}

#[test]
fn usage_sem_cota_nao_consulta_a_conta() {
    for extras in [
        vec!["--acao", "falhar"],
        vec!["--resposta", "nothing useful"],
    ] {
        let p = Pasta::nova();
        let mut args = vec!["--caso", "antigravity.duas-janelas"];
        args.extend(extras);
        let exe = executavel(&p, "agy", &args);
        assert!(consultar(&provedor(&p, Cliente::Antigravity, exe, PRAZO)).is_err());
        assert_eq!(argv(&p), ["--print /usage"]);
    }
}

#[test]
fn autenticacao_do_usage_apaga_a_conta_guardada() {
    let p = Pasta::nova();
    let arq = resposta_conta(&p, "Signed in as fulano@example.com (Google OAuth).\n");
    let bom = executavel(
        &p,
        "agy",
        &[
            "--caso",
            "antigravity.duas-janelas",
            "--resposta-conta-arquivo",
            arq.as_str(),
        ],
    );
    let sem_login = executavel(&p, "agy", &["--resposta", "Please log in"]);
    let (pv, troca) = provedor_trocavel(&p, bom.clone());
    let l = consultar_em(&pv, AGORA).unwrap();
    assert_eq!(l.conta.as_deref(), Some("f***@example.com"));
    assert_eq!(logins(&p), 1);

    *troca.0.lock().unwrap() = sem_login;
    let f = consultar_em(&pv, AGORA + 10).unwrap_err();
    assert_eq!(f.tipo, TipoFalha::Indisponivel);
    assert_eq!(
        logins(&p),
        1,
        "sem sessão no /usage, o login --status não roda"
    );

    *troca.0.lock().unwrap() = bom;
    let l = consultar_em(&pv, AGORA + 20).unwrap();
    assert_eq!(logins(&p), 2, "a autenticação apagou o cache");
    assert_eq!(l.conta.as_deref(), Some("f***@example.com"));
}

#[test]
fn falha_do_usage_nao_apaga_a_conta_guardada() {
    let p = Pasta::nova();
    let arq = resposta_conta(&p, "Signed in as fulano@example.com (Google OAuth).\n");
    let bom = executavel(
        &p,
        "agy",
        &[
            "--caso",
            "antigravity.duas-janelas",
            "--resposta-conta-arquivo",
            arq.as_str(),
        ],
    );
    let falha = executavel(
        &p,
        "agy",
        &["--caso", "antigravity.duas-janelas", "--acao", "falhar"],
    );
    let (pv, troca) = provedor_trocavel(&p, bom.clone());
    consultar_em(&pv, AGORA).unwrap();
    *troca.0.lock().unwrap() = falha;
    assert!(consultar_em(&pv, AGORA + 10).is_err());
    *troca.0.lock().unwrap() = bom;
    let l = consultar_em(&pv, AGORA + 20).unwrap();
    assert_eq!(logins(&p), 1, "falha sem autenticação mantém o cache");
    assert_eq!(l.conta.as_deref(), Some("f***@example.com"));
}

#[test]
fn so_o_antigravity_consulta_a_conta() {
    for (cliente, papel, caso) in [
        (Cliente::Codex, "codex", "codex.plano"),
        (Cliente::Kiro, "kiro", "kiro-acp.creditos-recalculados"),
        (Cliente::Copilot, "gh", "copilot.plano"),
    ] {
        let p = Pasta::nova();
        let exe = executavel(&p, papel, &["--caso", caso]);
        let l = consultar(&provedor(&p, cliente, exe, PRAZO)).unwrap();
        assert_eq!(l.conta, None, "{cliente:?}");
        assert!(
            argv(&p).iter().all(|a| a != "login --status"),
            "{cliente:?}: {:?}",
            argv(&p)
        );
    }
}

#[test]
fn antigravity_saida_diferente_de_zero_e_falha() {
    let p = Pasta::nova();
    let exe = executavel(
        &p,
        "agy",
        &["--caso", "antigravity.duas-janelas", "--acao", "falhar"],
    );
    let f = consultar(&provedor(&p, Cliente::Antigravity, exe, PRAZO)).unwrap_err();
    assert_eq!(f.mensagem, "Consulta da CLI falhou");
}

#[test]
fn stderr_grande_nao_trava_a_consulta() {
    let p = Pasta::nova();
    let exe = executavel(
        &p,
        "agy",
        &["--caso", "antigravity.duas-janelas", "--acao", "stderr"],
    );
    let t = Instant::now();
    consultar(&provedor(&p, Cliente::Antigravity, exe, PRAZO)).unwrap();
    assert!(t.elapsed() < Duration::from_secs(8));
}

#[test]
fn copilot_roda_gh_api_com_argv_fixo() {
    let p = Pasta::nova();
    let exe = executavel(&p, "gh", &["--caso", "copilot.plano"]);
    let l = consultar(&provedor(&p, Cliente::Copilot, exe, PRAZO)).unwrap();
    assert_eq!(ids(&l), ["chat"]);
    assert_eq!(
        argv(&p),
        [argumentos::COPILOT.join(" ")],
        "argumentos do gh api"
    );
    assert!(argv(&p)[0].starts_with("api --hostname github.com copilot_internal/user"));
}

#[test]
fn copilot_desligado_nao_tem_conta_e_nao_chama_o_gh() {
    let p = Pasta::nova();
    let exe = executavel(&p, "gh", &["--caso", "copilot.plano"]);
    let pv = provedor(&p, Cliente::Copilot, exe, PRAZO);
    // Padrão do contrato: copilot desligado.
    assert!(pv.contas(&Servico::padrao()).is_empty());
    let cfg: Servico =
        serde_json::from_value(serde_json::json!({"v": 1, "provedores": {"copilot": false}}))
            .unwrap();
    assert!(pv.contas(&cfg).is_empty());
    assert!(!p.registro().exists(), "o gh não pode ter sido chamado");
    let ligado: Servico =
        serde_json::from_value(serde_json::json!({"v": 1, "provedores": {"copilot": true}}))
            .unwrap();
    let contas: Vec<ContaAlvo> = pv.contas(&ligado);
    assert_eq!(contas.len(), 1);
    assert_eq!(contas[0].id, "copilot");
    assert!(contas[0].principal);
}

#[test]
fn cada_cliente_desligado_some() {
    let p = Pasta::nova();
    for cliente in [Cliente::Codex, Cliente::Kiro, Cliente::Antigravity] {
        let exe = executavel(&p, "agy", &[]);
        let pv = provedor(&p, cliente, exe, PRAZO);
        assert_eq!(pv.contas(&Servico::padrao()).len(), 1);
        let cfg: Servico = serde_json::from_value(
            serde_json::json!({"v": 1, "provedores": {cliente.nome(): false}}),
        )
        .unwrap();
        assert!(pv.contas(&cfg).is_empty(), "{}", cliente.nome());
    }
}

#[test]
fn cli_ausente_e_falha_sem_abrir_processo() {
    let p = Pasta::nova();
    let pv = ProvedorCli::novo(Cliente::Antigravity, Arc::new(LocalizadorFixo::vazio()))
        .com_pasta_base(p.0.join("trabalho"));
    let f = consultar(&pv).unwrap_err();
    assert_eq!(f.mensagem, "CLI não instalada no PATH");
    assert_eq!(f.tipo, TipoFalha::Indisponivel);
}

// ---- Árvore de processos ----

fn vivo(pid: u32) -> bool {
    #[cfg(windows)]
    {
        let o = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&o.stdout).contains(&format!("\"{pid}\""))
    }
    #[cfg(unix)]
    {
        Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
}

fn matar_se_vivo(pid: u32) {
    if vivo(pid) {
        #[cfg(windows)]
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        #[cfg(unix)]
        let _ = Command::new("kill")
            .args(["-KILL", &pid.to_string()])
            .status();
    }
}

fn confere_que_o_neto_morre(p: &Pasta, exe: Executavel) {
    confere_acao_com_neto(p, exe, "neto");
}

/// A raiz executa `acao` (cria um neto); a consulta estoura o prazo e o neto precisa morrer.
fn confere_acao_com_neto(p: &Pasta, exe: Executavel, acao: &str) {
    let pid_arq = p.0.join("neto.pid");
    let mut exe = exe;
    let pos = exe.args_iniciais.len() - 1; // antes do "--"
    exe.args_iniciais.insert(pos, "--acao".into());
    exe.args_iniciais.insert(pos + 1, acao.into());
    exe.args_iniciais.insert(pos + 2, "--pid-arquivo".into());
    exe.args_iniciais.insert(pos + 3, pid_arq.clone().into());
    let pv = provedor(p, Cliente::Antigravity, exe, Duration::from_millis(4000));
    let f = consultar(&pv).unwrap_err();
    assert!(f.mensagem.contains("prazo"), "{}", f.mensagem);
    let pid: u32 = fs::read_to_string(&pid_arq)
        .expect("o neto gravou o pid")
        .trim()
        .parse()
        .unwrap();
    let limite = Instant::now() + Duration::from_secs(5);
    while vivo(pid) && Instant::now() < limite {
        std::thread::sleep(Duration::from_millis(100));
    }
    let vivo_ainda = vivo(pid);
    matar_se_vivo(pid);
    assert!(!vivo_ainda, "o neto {pid} sobreviveu ao prazo da consulta");
}

#[test]
fn prazo_esgotado_mata_o_processo_e_o_neto() {
    let p = Pasta::nova();
    let exe = executavel(&p, "agy", &["--caso", "antigravity.duas-janelas"]);
    confere_que_o_neto_morre(&p, exe);
}

/// A raiz executa `acao`, cria um neto e sai com sucesso; a consulta devolve a leitura e o neto
/// precisa morrer (no Windows ele herda o pipe e o seguraria até o prazo).
fn confere_sucesso_com_neto(acao: &str) {
    let p = Pasta::nova();
    let pid_arq = p.0.join("neto.pid");
    let pid_txt = pid_arq.to_string_lossy().into_owned();
    let exe = executavel(
        &p,
        "agy",
        &[
            "--caso",
            "antigravity.duas-janelas",
            "--acao",
            acao,
            "--pid-arquivo",
            &pid_txt,
        ],
    );
    let inicio = Instant::now();
    let l = consultar(&provedor(&p, Cliente::Antigravity, exe, PRAZO)).unwrap();
    assert!(
        inicio.elapsed() < PRAZO,
        "a consulta esperou o prazo inteiro"
    );
    assert_eq!(ids(&l), ["session", "weekly"]);
    let pid: u32 = fs::read_to_string(&pid_arq)
        .expect("o neto gravou o pid")
        .trim()
        .parse()
        .unwrap();
    let limite = Instant::now() + Duration::from_secs(5);
    while vivo(pid) && Instant::now() < limite {
        std::thread::sleep(Duration::from_millis(100));
    }
    let vivo_ainda = vivo(pid);
    matar_se_vivo(pid);
    assert!(
        !vivo_ainda,
        "o neto {pid} sobreviveu ao sucesso da consulta"
    );
}

#[test]
fn raiz_que_sai_com_neto_segurando_a_saida_devolve_a_leitura_e_mata_o_neto() {
    confere_sucesso_com_neto("neto-preso");
}

#[test]
fn sucesso_tambem_mata_o_neto_que_sobrou() {
    confere_sucesso_com_neto("neto-solto");
}

#[test]
fn a_cli_leva_a_marca_da_coleta() {
    let p = Pasta::nova();
    let exe = executavel(&p, "agy", &["--caso", "antigravity.duas-janelas"]);
    consultar(&provedor(&p, Cliente::Antigravity, exe, PRAZO)).unwrap();
    assert!(
        p.linhas().contains(&"COLETA 1".to_string()),
        "{:?}",
        p.linhas()
    );
}

#[cfg(windows)]
#[test]
fn prazo_esgotado_mata_a_arvore_do_shim_cmd() {
    let p = Pasta::nova();
    let mut exe = executavel(&p, "agy", &["--caso", "antigravity.duas-janelas"]);
    let shim = p.0.join("agy.cmd");
    fs::write(&shim, format!("@echo off\r\n\"{BIN}\" %*\r\n")).unwrap();
    exe.programa = shim;
    confere_que_o_neto_morre(&p, exe);
}

#[cfg(windows)]
#[test]
fn shim_cmd_roda_e_devolve_a_leitura() {
    let p = Pasta::nova();
    let mut exe = executavel(&p, "agy", &["--caso", "antigravity.duas-janelas"]);
    let shim = p.0.join("agy.cmd");
    fs::write(&shim, format!("@echo off\r\n\"{BIN}\" %*\r\n")).unwrap();
    exe.programa = shim;
    let l = consultar(&provedor(&p, Cliente::Antigravity, exe, PRAZO)).unwrap();
    assert_eq!(ids(&l), ["session", "weekly"]);
    // Sem resposta de conta, o `login --status` roda pelo shim e sai com 1.
    assert_eq!(argv(&p), ["--print /usage", "login --status"]);
}
