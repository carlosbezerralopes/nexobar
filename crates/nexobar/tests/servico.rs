//! Testes do binário `nexobar servico`: processo real, pastas isoladas em `temp_dir`, sensores
//! e provedores sintéticos. Nada toca a telemetria real nem consulta IA.

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_nexobar");

/// Os cinco provedores do contrato, desligados.
const SEM_PROVEDORES: &str = r#"{"v":1,"provedores":{"claude":false,"codex":false,"kiro":false,"antigravity":false,"copilot":false}}"#;

struct Pasta(PathBuf);

impl Pasta {
    /// Só a raiz existe: o serviço cria `tel` e `cfg`, com as permissões do contrato.
    fn nova() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "nexobar-bin-teste-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn tel(&self) -> PathBuf {
        self.0.join("tel")
    }

    fn cfg(&self) -> PathBuf {
        self.0.join("cfg")
    }

    fn comando(&self, args: &[&str]) -> Command {
        let mut c = Command::new(BIN);
        c.args(args)
            .env("TELEMETRIA_DIR", self.tel())
            .env("NEXOBAR_CONFIG", self.cfg());
        c
    }

    fn rodar(&self, args: &[&str]) -> Output {
        self.comando(args).output().unwrap()
    }

    /// `servico.json` com os cinco provedores desligados: o motor não descobre conta nem consulta
    /// cliente de IA. Todo teste que roda o serviço sem `--sintetico` começa por aqui.
    fn desligar_provedores(&self) {
        fs::create_dir_all(self.cfg()).unwrap();
        fs::write(self.cfg().join("servico.json"), SEM_PROVEDORES).unwrap();
    }

    /// Como [`Self::comando`] para o serviço real: a pasta pessoal é a de teste e a conta do
    /// Claude do ambiente não passa, para que nem um provedor ligado por engano ache uma sessão.
    /// O teste nativo do Windows mantém o ambiente herdado (os sensores dependem dele).
    #[cfg_attr(windows, allow(dead_code))]
    fn comando_real(&self, args: &[&str]) -> Command {
        let mut c = self.comando(args);
        c.env("HOME", &self.0)
            .env("USERPROFILE", &self.0)
            .env_remove("CLAUDE_CONFIG_DIR");
        c
    }

    fn json(&self, arq: &str) -> Value {
        let bytes = fs::read(self.tel().join(arq)).unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }
}

impl Drop for Pasta {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Serviço em segundo plano. Morre com o teste.
struct Daemon(Child);

impl Daemon {
    fn iniciar(p: &Pasta) -> Self {
        let filho = p
            .comando(&["servico", "--sintetico"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        Self(filho)
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn esperar(motivo: &str, prazo: Duration, mut pronto: impl FnMut() -> bool) {
    let limite = Instant::now() + prazo;
    while !pronto() {
        assert!(Instant::now() < limite, "tempo esgotado: {motivo}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn texto(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr)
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

fn conferir(p: &Pasta) -> Output {
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    Command::new(python())
        .arg(raiz.join("scripts/conferir-telemetria.py"))
        .arg("--pasta")
        .arg(p.tel())
        .arg("--config")
        .arg(p.cfg().join("servico.json"))
        .output()
        .unwrap()
}

fn tentados(p: &Pasta) -> Vec<(String, i64)> {
    p.json("ia.json")["contas"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["id"].as_str().unwrap().to_string(),
                c["tentado"].as_i64().unwrap(),
            )
        })
        .collect()
}

/// Windows, Linux e macOS têm sensores reais, e este teste não compila em nenhum dos três. Ele
/// cobre o único caminho que sobra: em outro sistema, o serviço recusa com 2 e não grava nada
/// (o fallback de `dependencias_reais` em `main.rs`). O `servico.json` de teste desliga os
/// provedores como cinto e suspensório; a recusa vem antes de qualquer leitura, e o arquivo
/// continua como estava.
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
#[test]
fn sem_sintetico_recusa_e_nao_grava_nada() {
    let p = Pasta::nova();
    p.desligar_provedores();
    let o = p.comando_real(&["servico", "--uma-vez"]).output().unwrap();
    assert_eq!(o.status.code(), Some(2), "{}", texto(&o));
    assert!(texto(&o).contains("--sintetico"));
    assert!(!p.tel().exists(), "recusou antes de gravar a telemetria");
    let arquivos: Vec<_> = fs::read_dir(p.cfg())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(arquivos, ["servico.json"]);
    assert_eq!(
        fs::read_to_string(p.cfg().join("servico.json")).unwrap(),
        SEM_PROVEDORES
    );
}

/// No Linux o serviço usa os sensores reais (R3a): roda e grava. O teste desliga os cinco
/// provedores no `servico.json` antes da partida e isola a pasta pessoal: nenhuma CLI de IA abre,
/// nenhuma consulta ocorre. Sem `--sintetico` e sem `servico.json`, o padrão ligaria o Claude,
/// o Codex, o Kiro e o Antigravity.
#[cfg(target_os = "linux")]
#[test]
fn sem_sintetico_le_o_hardware_real_sem_consultar_ia() {
    let p = Pasta::nova();
    p.desligar_provedores();
    let o = p.comando_real(&["servico", "--uma-vez"]).output().unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", texto(&o));
    let atual = p.json("atual.json");
    assert_ne!(atual["host"], "host-sintetico");
    assert!(
        atual["produtor"].as_str().unwrap().ends_with("(linux)"),
        "{atual}"
    );
    assert!(atual["cpu"]["uso"].is_number(), "{atual}");
    assert!(atual["ram"]["total_gb"].is_number(), "{atual}");
    assert!(
        p.json("ia.json")["contas"].as_array().unwrap().is_empty(),
        "provedor desligado não tem conta"
    );
    assert!(
        p.json("estado.json")
            .get("consultando")
            .is_none_or(|c| c.as_array().is_none_or(Vec::is_empty))
    );
    // Conflito conhecido entre o sensor e o conferidor: `procfs::cmd_saneado` grava `~/` no lugar
    // da pasta pessoal em `top_cpu[].cmd` e o conferidor recusa `~/` como caminho pessoal. Só esse
    // erro é tolerado (e só se um processo da pasta pessoal lidera a CPU); qualquer outro falha.
    let c = conferir(&p);
    let saida = texto(&c);
    assert!(
        saida.contains("Resultado:"),
        "conferidor sem resultado:\n{saida}"
    );
    let outros: Vec<&str> = saida
        .lines()
        .filter(|l| l.starts_with("ERRO") && !l.contains("[caminho-pessoal] caminho em top_cpu["))
        .collect();
    assert!(outros.is_empty(), "conferidor recusou:\n{saida}");
}

/// No Windows o serviço usa os sensores reais. O teste desliga os cinco provedores no
/// `servico.json` antes da partida: nenhuma CLI de IA abre, nenhuma consulta ocorre. Nativo:
/// `cargo test -p nexobar --test servico -- --ignored`.
#[cfg(windows)]
#[test]
#[ignore = "precisa de Windows com PDH, GPU e pwsh; lê o hardware real"]
fn sem_sintetico_le_o_hardware_real_sem_consultar_ia() {
    let p = Pasta::nova();
    p.desligar_provedores();
    let o = p.rodar(&["servico", "--uma-vez"]);
    assert_eq!(o.status.code(), Some(0), "{}", texto(&o));
    let atual = p.json("atual.json");
    assert_ne!(atual["host"], "host-sintetico");
    assert!(atual["produtor"].as_str().unwrap().ends_with("(windows)"));
    assert!(atual["cpu"]["uso"].is_number(), "{atual}");
    assert!(atual["ram"]["total_gb"].is_number(), "{atual}");
    assert!(atual["ssd"]["ativo"].is_number(), "{atual}");
    assert!(atual["gpus"].is_array(), "{atual}");
    assert!(
        p.json("ia.json")["contas"].as_array().unwrap().is_empty(),
        "provedor desligado não tem conta"
    );
    assert!(
        p.json("estado.json")
            .get("consultando")
            .is_none_or(|c| c.as_array().is_none_or(Vec::is_empty))
    );
}

/// No macOS o serviço usa `SensoresMacos`. O teste desliga os cinco provedores no `servico.json`
/// antes da partida e isola a pasta pessoal: nenhuma CLI de IA abre, nenhuma consulta ocorre.
/// Nativo, num Mac, sem root:
/// `cargo test -p nexobar --test servico -- --ignored`.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "precisa de um Mac real (AppleSMC, IOReport, IOKit); lê o hardware real"]
fn sem_sintetico_le_o_hardware_real_sem_consultar_ia() {
    let p = Pasta::nova();
    p.desligar_provedores();
    let o = p.comando_real(&["servico", "--uma-vez"]).output().unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", texto(&o));
    let atual = p.json("atual.json");
    assert_ne!(atual["host"], "host-sintetico");
    assert!(atual["produtor"].as_str().unwrap().ends_with("(macos)"));
    // O passo único aquece os sensores: CPU, disco e GPU medem por diferença.
    assert!(atual["cpu"]["uso"].is_number(), "{atual}");
    assert!(atual["ram"]["total_gb"].is_number(), "{atual}");
    assert!(atual["ram"]["usada_gb"].is_number(), "{atual}");
    assert!(atual["ssd"]["ativo"].is_number(), "{atual}");
    assert!(atual["gpu"]["nome"].is_string(), "{atual}");
    assert!(!atual["gpus"].as_array().unwrap().is_empty(), "{atual}");
    // Um Mac sem ventoinha (MacBook Air) grava `null`; com ventoinha, só números.
    let ventoinhas = atual.get("ventoinhas_rpm").expect("ventoinhas_rpm ausente");
    assert!(
        ventoinhas.is_null()
            || ventoinhas
                .as_array()
                .is_some_and(|v| !v.is_empty() && v.iter().all(Value::is_number)),
        "{atual}"
    );
    assert!(
        p.json("ia.json")["contas"].as_array().unwrap().is_empty(),
        "provedor desligado não tem conta"
    );
    assert!(
        p.json("estado.json")
            .get("consultando")
            .is_none_or(|c| c.as_array().is_none_or(Vec::is_empty))
    );
    let c = conferir(&p);
    assert!(c.status.success(), "{}", texto(&c));
}

#[test]
fn sintetico_exige_as_duas_pastas_de_teste() {
    let p = Pasta::nova();
    let sem_nada = Command::new(BIN)
        .args(["servico", "--uma-vez", "--sintetico"])
        .env_remove("TELEMETRIA_DIR")
        .env_remove("NEXOBAR_CONFIG")
        .output()
        .unwrap();
    assert_eq!(sem_nada.status.code(), Some(2), "{}", texto(&sem_nada));
    assert!(texto(&sem_nada).contains("TELEMETRIA_DIR"));

    let so_uma = Command::new(BIN)
        .args(["servico", "--uma-vez", "--sintetico"])
        .env("TELEMETRIA_DIR", p.tel())
        .env_remove("NEXOBAR_CONFIG")
        .output()
        .unwrap();
    assert_eq!(so_uma.status.code(), Some(2), "{}", texto(&so_uma));
    assert!(!p.tel().exists(), "recusou antes de gravar");
}

#[test]
fn argumento_desconhecido_e_erro_de_uso() {
    let p = Pasta::nova();
    for args in [&["servico", "--outra"][..], &["outro"], &[]] {
        let o = p.rodar(args);
        assert_eq!(o.status.code(), Some(2), "{args:?}");
        assert!(texto(&o).contains("uso:"));
    }
}

#[test]
fn uma_vez_sintetico_grava_e_o_conferidor_aceita() {
    let p = Pasta::nova();
    let o = p.rodar(&["servico", "--uma-vez", "--sintetico"]);
    assert!(o.status.success(), "{}", texto(&o));
    for arq in ["atual.json", "ia.json", "estado.json"] {
        assert!(p.tel().join(arq).is_file(), "{arq}");
    }
    assert!(p.cfg().join("servico.json").is_file());
    let atual = p.json("atual.json");
    assert_eq!(atual["rev"], 2);
    assert_eq!(atual["host"], "host-sintetico");
    let produtor = atual["produtor"].as_str().unwrap();
    assert!(produtor.starts_with("nexobar/"), "{produtor}");
    assert!(
        ["(windows)", "(linux)", "(macos)"]
            .iter()
            .any(|so| produtor.ends_with(so)),
        "{produtor}"
    );
    assert_eq!(atual["gpus"][1]["pci"], "10de:2684@01:00.0");
    assert_eq!(atual["ia"]["contas"].as_array().unwrap().len(), 3);

    let c = conferir(&p);
    assert!(c.status.success(), "conferidor recusou:\n{}", texto(&c));
    assert!(texto(&c).contains("0 erro(s)"), "{}", texto(&c));
}

#[test]
fn reaberto_dentro_de_proximo_nao_consulta_e_pedido_antes_de_30_s_e_descartado() {
    let p = Pasta::nova();
    assert!(
        p.rodar(&["servico", "--uma-vez", "--sintetico"])
            .status
            .success()
    );
    let antes = tentados(&p);
    assert_eq!(antes.len(), 3);
    let ts_antes = p.json("atual.json")["ts"].as_i64().unwrap();

    // Um `ts` novo prova que a segunda execução rodou; `tentado` igual prova que não consultou.
    std::thread::sleep(Duration::from_millis(1300));
    let pedido = p.tel().join("pedidos").join("ia-todos.pedido");
    fs::write(&pedido, b"").unwrap();
    let o = p.rodar(&["servico", "--uma-vez", "--sintetico"]);
    assert!(o.status.success(), "{}", texto(&o));
    assert!(p.json("atual.json")["ts"].as_i64().unwrap() > ts_antes);
    assert!(!pedido.exists(), "o pedido foi consumido");
    assert_eq!(tentados(&p), antes, "nada foi consultado de novo");
    let c = conferir(&p);
    assert!(c.status.success(), "{}", texto(&c));
}

#[test]
fn segunda_instancia_sai_com_3_e_diz_o_pid() {
    let p = Pasta::nova();
    let daemon = Daemon::iniciar(&p);
    let pid = i64::from(daemon.0.id());
    esperar("estado.json do serviço", Duration::from_secs(20), || {
        fs::read(p.tel().join("estado.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .is_some_and(|v| v["pid"] == pid)
    });
    let o = p.rodar(&["servico", "--uma-vez", "--sintetico"]);
    assert_eq!(o.status.code(), Some(3), "{}", texto(&o));
    assert!(
        texto(&o).contains(&format!("serviço já em execução (pid {pid})")),
        "{}",
        texto(&o)
    );
}

#[test]
fn servico_no_ar_recarrega_a_cadencia_ao_editar_o_servico_json() {
    let p = Pasta::nova();
    fs::create_dir_all(p.cfg()).unwrap();
    fs::write(p.cfg().join("servico.json"), br#"{"v":1,"maquina_s":2}"#).unwrap();
    let _daemon = Daemon::iniciar(&p);
    let ler = |arq: &str| -> Option<Value> {
        fs::read(p.tel().join(arq))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
    };
    esperar("tique a cada 2 s", Duration::from_secs(20), || {
        ler("atual.json").is_some_and(|v| v["cadencia_s"] == 2)
    });
    esperar(
        "ia.json das consultas em thread",
        Duration::from_secs(20),
        || ler("ia.json").is_some_and(|v| v["contas"].as_array().is_some_and(|c| c.len() == 3)),
    );

    // Troca atômica do arquivo, como o menu faz, com serviço lendo a cada segundo.
    let novo = p.cfg().join("novo.tmp");
    fs::write(&novo, br#"{"v":1,"maquina_s":3,"ia_s":300}"#).unwrap();
    let alvo = p.cfg().join("servico.json");
    esperar("troca do servico.json", Duration::from_secs(5), || {
        fs::rename(&novo, &alvo).is_ok()
    });
    let tique_antes = ler("estado.json").unwrap()["ultimo_tique"]
        .as_i64()
        .unwrap();
    esperar(
        "cadência nova no atual.json",
        Duration::from_secs(10),
        || {
            ler("atual.json").is_some_and(|v| v["cadencia_s"] == 3)
                && ler("estado.json").is_some_and(|v| v["maquina_s"] == 3)
        },
    );
    esperar(
        "tiques seguem depois da recarga",
        Duration::from_secs(10),
        || ler("estado.json").is_some_and(|v| v["ultimo_tique"].as_i64().unwrap() > tique_antes),
    );

    // JSON inválido: a cadência anterior continua e o erro vai ao estado.json.
    fs::write(p.cfg().join("novo.tmp"), br#"{"v":1,"maquina_s":"#).unwrap();
    esperar(
        "troca do servico.json inválido",
        Duration::from_secs(5),
        || fs::rename(&novo, &alvo).is_ok(),
    );
    esperar(
        "erro de configuração no estado.json",
        Duration::from_secs(10),
        || {
            ler("estado.json").is_some_and(|v| {
                v["erros"].as_array().is_some_and(|e| {
                    e.iter().any(|x| {
                        x["msg"]
                            .as_str()
                            .is_some_and(|m| m.contains("configuração inválida"))
                    })
                }) && v["maquina_s"] == 3
            })
        },
    );
}
