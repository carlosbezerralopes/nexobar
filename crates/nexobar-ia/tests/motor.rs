//! Os clientes sem terminal dentro do motor, com CLIs sintéticas e pastas isoladas: o `ia.json`
//! sai com a conta principal do Claude sintético primeiro e o conferidor do contrato aceita.

use nexobar_armazem::pastas::{Pastas, So};
use nexobar_ia::clientes::{Cliente, ProvedorCli, provedores_sem_terminal};
use nexobar_ia::localizar::{Executavel, Localizador, LocalizadorFixo};
use nexobar_motor::relogio::Sistema;
use nexobar_motor::sintetico::{ProvedorSintetico, SensoresSinteticos};
use nexobar_motor::{Dependencias, Execucao, Identidade, Motor, Provedor};
use serde_json::Value;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_nexobar-cli-sintetica");

struct Pasta(PathBuf);

impl Pasta {
    fn nova() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "nexobar-ia-motor-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}

impl Drop for Pasta {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn casos() -> OsString {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/ia/casos.json")
        .into_os_string()
}

fn exe(p: &Pasta, papel: &str, extras: &[&str]) -> Executavel {
    let mut args: Vec<OsString> = vec!["--papel".into(), papel.into(), "--casos".into(), casos()];
    args.push("--registro".into());
    args.push(p.0.join(format!("{papel}.log")).into());
    args.extend(extras.iter().map(OsString::from));
    args.push("--".into());
    Executavel {
        programa: PathBuf::from(BIN),
        args_iniciais: args,
    }
}

fn localizador(p: &Pasta) -> Arc<dyn Localizador> {
    // A resposta de `agy login --status` fica num arquivo, fora do argv (o Debug do localizador o
    // mostra). O e-mail é de exemplo.
    let conta = p.0.join("conta-agy.txt");
    fs::write(&conta, "Signed in as fulano@example.com (Google OAuth).\n").unwrap();
    let conta = conta.to_string_lossy().into_owned();
    Arc::new(
        LocalizadorFixo::vazio()
            .com("codex", exe(p, "codex", &["--caso", "codex.plano"]))
            .com(
                "kiro-cli",
                exe(
                    p,
                    "kiro",
                    &[
                        "--caso",
                        "kiro-acp.falha-qualquer",
                        "--caso-v2",
                        "kiro.barra-par-bonus",
                    ],
                ),
            )
            .com(
                "agy",
                exe(
                    p,
                    "agy",
                    &[
                        "--caso",
                        "antigravity.duas-janelas",
                        "--resposta-conta-arquivo",
                        conta.as_str(),
                    ],
                ),
            )
            .com("gh", exe(p, "gh", &["--caso", "copilot.plano"])),
    )
}

fn python() -> &'static str {
    ["python3", "python"]
        .into_iter()
        .find(|p| {
            Command::new(p)
                .arg("--version")
                .output()
                .is_ok_and(|o| o.status.success())
        })
        .expect("Python 3 ausente: o oráculo do contrato não pode ser dispensado")
}

/// Um passo do motor com o Claude sintético (duas contas) e os quatro clientes reais sobre CLIs
/// sintéticas. Devolve a pasta de telemetria, a pasta de configuração e o `ia.json`.
fn rodar(p: &Pasta, servico_json: &str) -> (PathBuf, PathBuf, Value) {
    let pastas = Pastas {
        telemetria: p.0.join("tel"),
        vivo: p.0.join("vivo"),
        config: p.0.join("cfg"),
    };
    fs::create_dir_all(&pastas.config).unwrap();
    fs::write(pastas.config.join("servico.json"), servico_json).unwrap();
    let ident = Identidade {
        host: "host-sintetico".into(),
        produtor: "nexobar/0.0.0 (teste)".into(),
        so: So::ATUAL,
    };
    let mut provedores: Vec<Arc<dyn Provedor>> = vec![Arc::new(ProvedorSintetico::claude())];
    provedores.extend(provedores_sem_terminal(&localizador(p)));
    let deps = Dependencias {
        relogio: Arc::new(Sistema),
        sensores: Box::new(SensoresSinteticos::novo()),
        provedores,
    };
    let (tel, cfg) = (pastas.telemetria.clone(), pastas.config.clone());
    let mut motor = Motor::abrir(pastas, ident, deps, Execucao::Sincrona).expect("abre");
    assert!(motor.passo().atual_gravado);
    drop(motor);
    let ia: Value = serde_json::from_slice(&fs::read(tel.join("ia.json")).unwrap()).unwrap();
    (tel, cfg, ia)
}

fn conferir(tel: &Path, cfg: &Path) {
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let o = Command::new(python())
        .arg(raiz.join("scripts/conferir-telemetria.py"))
        .arg("--pasta")
        .arg(tel)
        .arg("--config")
        .arg(cfg.join("servico.json"))
        .output()
        .unwrap();
    let t = format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(o.status.success(), "conferidor recusou:\n{t}");
    assert!(t.contains("0 erro(s)"), "{t}");
}

/// Algum arquivo sob `pasta` (em qualquer nível) traz `texto`.
fn contem_texto(pasta: &Path, texto: &str) -> bool {
    fs::read_dir(pasta).is_ok_and(|entradas| {
        entradas.flatten().any(|e| {
            let caminho = e.path();
            if caminho.is_dir() {
                contem_texto(&caminho, texto)
            } else {
                fs::read(&caminho).is_ok_and(|b| String::from_utf8_lossy(&b).contains(texto))
            }
        })
    })
}

fn ids(ia: &Value) -> Vec<String> {
    ia["contas"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_string())
        .collect()
}

fn conta<'a>(ia: &'a Value, id: &str) -> &'a Value {
    ia["contas"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .unwrap_or_else(|| panic!("conta {id} ausente"))
}

#[test]
fn ia_json_com_duas_contas_do_claude_e_os_quatro_clientes_e_o_conferidor_passa() {
    let p = Pasta::nova();
    let (tel, cfg, ia) = rodar(&p, r#"{"v":1,"provedores":{"copilot":true}}"#);
    let ids = ids(&ia);
    assert_eq!(ids.len(), 6, "{ids:?}");
    assert_eq!(ids[0], "claude", "a principal vem primeiro: {ids:?}");
    assert!(ids[1].starts_with("claude:"));
    assert_eq!(&ids[2..], ["codex", "kiro", "antigravity", "copilot"]);
    assert_eq!(conta(&ia, "claude")["principal"], true);
    for c in ["codex", "kiro", "antigravity", "copilot"] {
        let conta = conta(&ia, c);
        assert!(conta.get("erro").is_none_or(Value::is_null), "{c}: {conta}");
        assert!(conta["janelas"].as_array().is_some_and(|j| !j.is_empty()));
    }
    assert_eq!(conta(&ia, "codex")["plano"], "Plus");
    let agy = conta(&ia, "antigravity");
    assert_eq!(agy["conta"], "f***@example.com", "{agy}");
    assert!(agy["chave"].is_null(), "{agy}");
    // Controle: a busca enxerga o ia.json; sem isso, a negativa passaria em pasta vazia.
    assert!(
        contem_texto(&tel, "f***@example.com"),
        "a busca não viu o ia.json"
    );
    assert!(
        !contem_texto(&tel, "fulano@example.com"),
        "e-mail inteiro na telemetria"
    );
    let kiro: Vec<_> = conta(&ia, "kiro")["janelas"]
        .as_array()
        .unwrap()
        .iter()
        .map(|j| j["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(kiro, ["credits", "bonus"]);
    assert!(p.0.join("gh.log").exists());
    conferir(&tel, &cfg);
}

#[test]
fn copilot_desligado_nao_chama_o_gh_e_o_conferidor_passa() {
    let p = Pasta::nova();
    let (tel, cfg, ia) = rodar(&p, r#"{"v":1,"provedores":{"copilot":false}}"#);
    assert!(!ids(&ia).contains(&"copilot".to_string()), "{ia}");
    assert!(!p.0.join("gh.log").exists(), "o gh foi chamado");
    assert!(p.0.join("codex.log").exists());
    conferir(&tel, &cfg);
}

#[test]
fn clientes_desligados_nao_abrem_processo() {
    let p = Pasta::nova();
    let (tel, cfg, ia) = rodar(
        &p,
        r#"{"v":1,"provedores":{"codex":false,"kiro":false,"antigravity":false}}"#,
    );
    assert_eq!(ids(&ia).len(), 2, "{ia}");
    for log in ["codex", "kiro", "agy", "gh"] {
        assert!(!p.0.join(format!("{log}.log")).exists(), "{log}");
    }
    conferir(&tel, &cfg);
}

#[test]
fn cli_ausente_vira_conta_com_erro_curto_e_o_conferidor_passa() {
    let p = Pasta::nova();
    let vazio: Arc<dyn Localizador> = Arc::new(LocalizadorFixo::vazio());
    let pastas = Pastas {
        telemetria: p.0.join("tel"),
        vivo: p.0.join("vivo"),
        config: p.0.join("cfg"),
    };
    let ident = Identidade {
        host: "host-sintetico".into(),
        produtor: "nexobar/0.0.0 (teste)".into(),
        so: So::ATUAL,
    };
    let deps = Dependencias {
        relogio: Arc::new(Sistema),
        sensores: Box::new(SensoresSinteticos::novo()),
        provedores: vec![Arc::new(ProvedorCli::novo(Cliente::Codex, vazio))],
    };
    let (tel, cfg) = (pastas.telemetria.clone(), pastas.config.clone());
    let mut motor = Motor::abrir(pastas, ident, deps, Execucao::Sincrona).unwrap();
    motor.passo();
    drop(motor);
    let ia: Value = serde_json::from_slice(&fs::read(tel.join("ia.json")).unwrap()).unwrap();
    let c = conta(&ia, "codex");
    assert_eq!(c["erro"], "CLI não instalada no PATH");
    assert!(c.get("lido").is_none_or(Value::is_null));
    let o = Command::new(python())
        .arg(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join("scripts/conferir-telemetria.py"),
        )
        .arg("--pasta")
        .arg(&tel)
        .arg("--config")
        .arg(cfg.join("servico.json"))
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
}
