//! Testes dos leitores (`--linha`, `--conky`, `--json`), de `estado`, `config` e `pedir`.
//! Processo real, pastas isoladas em `temp_dir` e fixtures do contrato. Nada toca a telemetria
//! real, nenhum provedor é consultado.

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const BIN: &str = env!("CARGO_BIN_EXE_nexobar");
const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/telemetria");

struct Pasta(PathBuf);

impl Pasta {
    fn nova() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "nexobar-leitor-teste-{}-{}",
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

    fn rodar(&self, args: &[&str]) -> Output {
        Command::new(BIN)
            .args(args)
            .env("TELEMETRIA_DIR", self.tel())
            .env("NEXOBAR_CONFIG", self.cfg())
            .output()
            .unwrap()
    }

    /// Grava `atual.json` com o `ts` pedido, com LF e uma linha (regras de bytes do contrato).
    fn gravar_atual(&self, mut doc: Value, ts: i64) {
        doc["ts"] = json!(ts);
        fs::create_dir_all(self.tel()).unwrap();
        let mut bytes = serde_json::to_vec(&doc).unwrap();
        bytes.push(b'\n');
        fs::write(self.tel().join("atual.json"), bytes).unwrap();
    }

    fn gravar_servico(&self, texto: &str) {
        fs::create_dir_all(self.cfg()).unwrap();
        fs::write(self.cfg().join("servico.json"), texto).unwrap();
    }
}

impl Drop for Pasta {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn agora() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn fixture(nome: &str) -> Value {
    let bytes = fs::read(Path::new(FIXTURES).join(nome)).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

fn texto(out: &Output) -> String {
    String::from_utf8(out.stdout.clone()).unwrap()
}

fn codigo(out: &Output) -> i32 {
    out.status.code().unwrap()
}

/// Saída de `--linha` e `--conky` para a fixture rev1 (fresca). Os textos batem com
/// `telemetria.sh` para a mesma leitura (larguras em bytes, como o bash).
#[test]
fn linha_e_conky_seguem_o_telemetria_sh() {
    let p = Pasta::nova();
    p.gravar_atual(fixture("atual-rev1-linux.json"), agora());
    let linha = p.rodar(&["--linha"]);
    assert_eq!(codigo(&linha), 0);
    assert_eq!(
        texto(&linha),
        "CPU 9% 47° · GPU 0% 39° · SSD 2% 36° 310 GB livre · RAM 6,1/15.5 GB\n"
    );
    let conky = p.rodar(&["--conky"]);
    assert_eq!(codigo(&conky), 0);
    assert_eq!(
        texto(&conky),
        "CPU     9%  47 °C\n\
         GPU     0%  39 °C VRAM 0,3/8 GB\n\
         SSD     2%  36 °C 310 GB livre\n\
         RAM    39%  6,1/15.5 GB\n"
    );
}

/// Sem GPU, sem temperatura de CPU e com RAM em empate `2,5` (arredonda para par, como o awk).
#[test]
fn ausencias_viram_traco_e_empate_arredonda_como_o_awk() {
    let p = Pasta::nova();
    let mut doc = fixture("atual-rev1-linux.json");
    doc.as_object_mut().unwrap().remove("gpu");
    doc["cpu"].as_object_mut().unwrap().remove("temp");
    p.gravar_atual(doc, agora());
    assert_eq!(
        texto(&p.rodar(&["--linha"])),
        "CPU 9% · SSD 2% 36° 310 GB livre · RAM 6,1/15.5 GB\n"
    );
    let conky = texto(&p.rodar(&["--conky"]));
    let linhas: Vec<&str> = conky.lines().collect();
    assert_eq!(linhas[0], "CPU     9%  ");
    assert_eq!(linhas[1], "GPU    —");
    assert_eq!(linhas[2], "SSD     2%  36 °C 310 GB livre");
    assert_eq!(linhas[3], "RAM    39%  6,1/15.5 GB");

    // Empate exato: 0,5 / 20 = 2,5%, arredonda para par (2), como o awk.
    let mut tie = fixture("atual-rev1-linux.json");
    tie["ram"] = json!({"usada_gb": 0.5, "total_gb": 20});
    p.gravar_atual(tie, agora());
    assert!(texto(&p.rodar(&["--conky"])).ends_with("RAM     2%  0,5/20 GB\n"));
}

/// Arquivo velho, ausente, fora da versão ou de formato: `indisponível`, sem medir nada.
#[test]
fn sem_leitura_valida_mostra_indisponivel() {
    let p = Pasta::nova();
    assert_eq!(texto(&p.rodar(&["--linha"])), "indisponível\n");
    assert_eq!(texto(&p.rodar(&["--conky"])), "indisponível\n");
    let json = p.rodar(&["--json"]);
    assert_eq!(codigo(&json), 1);
    assert!(json.stdout.is_empty());

    p.gravar_atual(fixture("atual-rev1-linux.json"), agora() - 1000);
    assert_eq!(texto(&p.rodar(&["--linha"])), "indisponível\n");

    let mut v2 = fixture("atual-rev1-linux.json");
    v2["v"] = json!(2);
    p.gravar_atual(v2, agora());
    assert_eq!(texto(&p.rodar(&["--linha"])), "indisponível\n");

    fs::create_dir_all(p.tel()).unwrap();
    fs::write(p.tel().join("atual.json"), b"{\"v\":1}\r\n").unwrap();
    assert_eq!(texto(&p.rodar(&["--linha"])), "indisponível\n");
}

/// `--json` devolve os bytes do arquivo, sem reescrever.
#[test]
fn json_devolve_o_arquivo_como_esta() {
    let p = Pasta::nova();
    p.gravar_atual(fixture("atual-rev2-windows.json"), agora());
    let bytes = fs::read(p.tel().join("atual.json")).unwrap();
    let out = p.rodar(&["--json"]);
    assert_eq!(codigo(&out), 0);
    assert_eq!(out.stdout, bytes);
}

#[test]
fn estado_resume_sem_trava_e_com_trava() {
    let p = Pasta::nova();
    fs::create_dir_all(p.tel()).unwrap();
    let agora_ = agora();
    let estado = json!({
        "v": 1, "pid": 4242, "produtor": "nexobar/0.0.0 (linux)",
        "ultimo_tique": agora_, "consultando": ["claude"], "erros": []
    });
    fs::write(p.tel().join("estado.json"), format!("{estado}\n")).unwrap();
    let sem_lock = texto(&p.rodar(&["estado"]));
    assert!(sem_lock.contains("serviço: parado"), "{sem_lock}");
    assert!(sem_lock.contains("pid: 4242"), "{sem_lock}");
    assert!(sem_lock.contains("consultando: claude"), "{sem_lock}");
    assert!(sem_lock.contains("erros recentes: 0"), "{sem_lock}");

    let _trava = nexobar_armazem::trava::Trava::tentar(&p.tel().join("servico.lock")).unwrap();
    let com_lock = texto(&p.rodar(&["estado"]));
    assert!(com_lock.contains("serviço: em execução"), "{com_lock}");
}

#[test]
fn estado_sem_arquivo_falha() {
    let p = Pasta::nova();
    assert_eq!(codigo(&p.rodar(&["estado"])), 1);
}

#[test]
fn config_grava_so_a_chave_e_preserva_o_resto() {
    let p = Pasta::nova();
    p.gravar_servico("{\"v\":1,\"publicar\":true,\"extra_futuro\":{\"x\":1},\"remotos\":[]}\n");

    let out = p.rodar(&["config", "set", "ia_s", "600"]);
    assert_eq!(codigo(&out), 0, "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(texto(&p.rodar(&["config", "get", "ia_s"])).trim(), "600");

    assert_eq!(
        codigo(&p.rodar(&["config", "set", "provedores.codex", "false"])),
        0
    );
    assert_eq!(
        texto(&p.rodar(&["config", "get", "provedores.codex"])).trim(),
        "false"
    );

    let doc: Value =
        serde_json::from_str(&fs::read_to_string(p.cfg().join("servico.json")).unwrap()).unwrap();
    assert_eq!(doc["extra_futuro"], json!({"x": 1}));
    assert_eq!(doc["remotos"], json!([]));
    assert_eq!(doc["publicar"], json!(true));
}

#[test]
fn config_recusa_fora_da_faixa_e_chave_que_nao_e_da_cli() {
    let p = Pasta::nova();
    p.gravar_servico("{\"v\":1}\n");
    let antes = fs::read(p.cfg().join("servico.json")).unwrap();
    assert_eq!(codigo(&p.rodar(&["config", "set", "maquina_s", "1"])), 2);
    assert_eq!(codigo(&p.rodar(&["config", "set", "remotos", "[]"])), 2);
    assert_eq!(
        codigo(&p.rodar(&["config", "set", "claude.pasta_trabalho", "x"])),
        2
    );
    assert_eq!(
        codigo(&p.rodar(&["config", "set", "publicar", "talvez"])),
        2
    );
    assert_eq!(fs::read(p.cfg().join("servico.json")).unwrap(), antes);
}

#[test]
fn config_nao_sobrescreve_arquivo_fora_do_contrato() {
    let p = Pasta::nova();
    p.gravar_servico("[1]\n");
    assert_eq!(codigo(&p.rodar(&["config", "set", "ia_s", "600"])), 1);
    assert_eq!(
        fs::read_to_string(p.cfg().join("servico.json")).unwrap(),
        "[1]\n"
    );
}

#[test]
fn config_aceita_o_limite_do_servico_e_nao_escapa_no_unix() {
    let p = Pasta::nova();
    // Lista grande de remotos, acima dos 64 KiB antigos e abaixo de 1 MiB, com acento.
    let remotos: Vec<Value> = (0..2500)
        .map(|i| json!({"nome": format!("máquina-{i}"), "host": "exemplo.invalid"}))
        .collect();
    let doc = json!({"v": 1, "remotos": remotos});
    let bruto = serde_json::to_string(&doc).unwrap() + "\n";
    assert!(bruto.len() > 64 * 1024 && bruto.len() < 1024 * 1024);
    p.gravar_servico(&bruto);
    let out = p.rodar(&["config", "set", "ia_s", "600"]);
    assert_eq!(codigo(&out), 0, "{}", String::from_utf8_lossy(&out.stderr));
    let gravado = fs::read_to_string(p.cfg().join("servico.json")).unwrap();
    let relido: Value = serde_json::from_str(&gravado).unwrap();
    assert_eq!(relido["remotos"], doc["remotos"]);
    assert_eq!(relido["ia_s"], json!(600));
    // Windows grava ASCII com \uXXXX; os outros, UTF-8 direto.
    assert_eq!(gravado.is_ascii(), cfg!(windows));
}

#[cfg(windows)]
#[test]
// `set_readonly(false)` só vale no Windows, onde limpa o atributo; no Unix o teste nem compila.
#[allow(clippy::permissions_set_readonly_false)]
fn config_set_em_arquivo_somente_leitura_nao_culpa_um_leitor() {
    let p = Pasta::nova();
    p.gravar_servico("{\"v\":1}\n");
    let alvo = p.cfg().join("servico.json");
    let mut perm = fs::metadata(&alvo).unwrap().permissions();
    perm.set_readonly(true);
    fs::set_permissions(&alvo, perm).unwrap();
    let out = p.rodar(&["config", "set", "ia_s", "600"]);
    let mut perm = fs::metadata(&alvo).unwrap().permissions();
    perm.set_readonly(false);
    fs::set_permissions(&alvo, perm).unwrap();
    assert_eq!(codigo(&out), 1);
    let erro = String::from_utf8_lossy(&out.stderr);
    assert!(!erro.contains("um leitor segura"), "{erro}");
    assert_eq!(fs::read(&alvo).unwrap(), b"{\"v\":1}\n");
}

#[test]
fn pedir_cria_o_arquivo_do_pedido() {
    let p = Pasta::nova();
    assert_eq!(codigo(&p.rodar(&["pedir", "claude"])), 0);
    assert!(p.tel().join("pedidos").join("ia-claude.pedido").exists());
    assert_eq!(codigo(&p.rodar(&["pedir", "todos"])), 0);
    assert!(p.tel().join("pedidos").join("ia-todos.pedido").exists());
    assert_eq!(codigo(&p.rodar(&["pedir", "cursor"])), 2);
    assert_eq!(codigo(&p.rodar(&["pedir"])), 2);
}

#[test]
fn argumentos_desconhecidos_sao_uso() {
    let p = Pasta::nova();
    assert_eq!(codigo(&p.rodar(&[])), 2);
    assert_eq!(codigo(&p.rodar(&["--linha", "extra"])), 2);
    assert_eq!(codigo(&p.rodar(&["config"])), 2);
}

/// Com `TELEMETRIA_DIR`, a privada é `<TELEMETRIA_DIR>-vivo`. `servico.json` ilegível: o leitor
/// segue a pasta cujo `estado.json` o serviço gravou, sem cair na canônica.
#[test]
fn servico_json_ilegivel_segue_a_pasta_que_o_servico_usa() {
    let p = Pasta::nova();
    let vivo = p.0.join("tel-vivo");
    fs::create_dir_all(&vivo).unwrap();
    let mut atual = fixture("atual-rev1-linux.json");
    atual["ts"] = json!(agora());
    let mut bytes = serde_json::to_vec(&atual).unwrap();
    bytes.push(b'\n');
    fs::write(vivo.join("atual.json"), bytes).unwrap();
    let estado = json!({
        "v": 1, "pid": 4242, "produtor": "nexobar/0.8.0 (windows)",
        "ultimo_tique": agora(), "publicar": false
    });
    fs::write(vivo.join("estado.json"), format!("{estado}\n")).unwrap();
    p.gravar_servico("{\"v\":1,");
    let linha = p.rodar(&["--linha"]);
    assert_eq!(codigo(&linha), 0);
    assert!(texto(&linha).starts_with("CPU 9%"), "{}", texto(&linha));
    let resumo = p.rodar(&["estado"]);
    assert_eq!(codigo(&resumo), 0, "{}", texto(&resumo));
    assert!(texto(&resumo).contains("pid: 4242"));
    // `servico.json` legível com `publicar` verdadeiro manda: a canônica está vazia.
    p.gravar_servico("{\"v\":1,\"publicar\":true}");
    assert_ne!(codigo(&p.rodar(&["estado"])), 0);
}
