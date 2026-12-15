//! Testes do módulo de remotos com o `ssh` falso (`tests/auxiliar/ssh_falso.rs`): nenhuma
//! conexão real, pastas isoladas, nenhum processo morto por nome.

use nexobar_contrato::nulavel::Nulavel;
use nexobar_contrato::servico::Remoto;
use nexobar_remotos::{Opcoes, Remotos, comando_remoto};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const SSH_FALSO: &str = env!("CARGO_BIN_EXE_nexobar-ssh-falso");
const UMA_HORA: Duration = Duration::from_secs(3600);

struct Cenario {
    raiz: PathBuf,
    remotos: PathBuf,
    controle: PathBuf,
    registro: PathBuf,
}

impl Cenario {
    fn novo(nome: &str) -> Self {
        let raiz =
            std::env::temp_dir().join(format!("nexobar-remotos-{nome}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&raiz);
        let controle = raiz.join("controle");
        fs::create_dir_all(&controle).unwrap();
        Self {
            remotos: raiz.join("telemetria").join("remotos"),
            registro: raiz.join("registro.txt"),
            controle,
            raiz,
        }
    }

    fn linhas(&self, conteudo: &[u8]) {
        fs::write(self.controle.join("linhas.txt"), conteudo).unwrap();
    }

    fn marca(&self, nome: &str, existe: bool) {
        let f = self.controle.join(nome);
        if existe {
            fs::write(f, b"").unwrap();
        } else {
            let _ = fs::remove_file(f);
        }
    }

    fn opcoes(&self, repetir_ms: Option<u64>, nova_tentativa_ms: u64) -> Opcoes {
        let mut ambiente = vec![
            (
                "SSH_FALSO_CONTROLE".into(),
                self.controle.clone().into_os_string(),
            ),
            (
                "SSH_FALSO_REGISTRO".into(),
                self.registro.clone().into_os_string(),
            ),
        ];
        if let Some(r) = repetir_ms {
            ambiente.push(("SSH_FALSO_REPETIR_MS".into(), r.to_string().into()));
        }
        Opcoes {
            ssh: PathBuf::from(SSH_FALSO),
            ambiente,
            nova_tentativa: Duration::from_millis(nova_tentativa_ms),
        }
    }

    /// Lançamentos registrados: `(pid, WORKER_NAO_ACORDAR, argumentos)`.
    fn lancamentos(&self) -> Vec<(u32, String, Vec<String>)> {
        fs::read_to_string(&self.registro)
            .unwrap_or_default()
            .lines()
            .map(|l| {
                let mut p = l.split('\u{1f}');
                let pid = p.next().unwrap().parse().unwrap();
                let nao_acordar = p.next().unwrap().to_string();
                (pid, nao_acordar, p.map(str::to_string).collect())
            })
            .collect()
    }

    fn json(&self, arquivo: &str) -> Option<Value> {
        let b = fs::read(self.remotos.join(arquivo)).ok()?;
        serde_json::from_slice(&b).ok()
    }

    fn estado(&self, nome: &str) -> Option<Value> {
        self.json(&format!("{nome}.estado.json"))
    }

    fn esta(&self, nome: &str, estado: &str) -> bool {
        self.estado(nome).is_some_and(|e| e["estado"] == estado)
    }

    /// O `ssh` falso de `pid` parou de escrever o sinal de vida.
    fn morreu(&self, pid: u32) -> bool {
        let vivo = self.controle.join(format!("vivo-{pid}"));
        let antes = fs::metadata(&vivo).map(|m| m.len()).unwrap_or(0);
        std::thread::sleep(Duration::from_millis(400));
        antes == fs::metadata(&vivo).map(|m| m.len()).unwrap_or(0)
    }

    fn vivo(&self, pid: u32) -> bool {
        !self.morreu(pid)
    }
}

impl Drop for Cenario {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.raiz);
    }
}

fn esperar(motivo: &str, mut cond: impl FnMut() -> bool) {
    let fim = Instant::now() + Duration::from_secs(15);
    while Instant::now() < fim {
        if cond() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("tempo esgotado: {motivo}");
}

fn entrada(nome: &str, sistema: &str, tentativas: &[&[&str]]) -> Remoto {
    Remoto {
        nome: nome.to_string(),
        sistema: sistema.to_string(),
        tentativas: tentativas
            .iter()
            .map(|t| t.iter().map(ToString::to_string).collect())
            .collect(),
        ..Remoto::default()
    }
}

fn fixture(nome: &str) -> Vec<u8> {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/telemetria")
        .join(nome);
    fs::read(p).unwrap()
}

fn linhas_do_arquivo(p: &Path) -> usize {
    fs::read_to_string(p).map_or(0, |t| t.lines().count())
}

#[test]
fn o_ssh_recebe_opcoes_depois_tentativa_depois_comando_e_o_ambiente() {
    let c = Cenario::novo("argv");
    c.linhas(&fixture("atual-rev2-windows.json"));
    let mut r = Remotos::novo(c.remotos.clone(), c.opcoes(None, 60_000));
    let recusas = r.aplicar(
        &[entrada("host-a", "linux", &[&["-l", "u", "alfa"]])],
        5,
        UMA_HORA,
    );
    assert!(recusas.is_empty());
    esperar("conectado", || c.esta("host-a", "conectado"));
    let l = c.lancamentos();
    assert_eq!(l.len(), 1);
    let (_, nao_acordar, args) = &l[0];
    assert_eq!(nao_acordar, "1");
    assert_eq!(
        args[..12],
        [
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=10",
            "-o",
            "ServerAliveInterval=15",
            "-o",
            "ServerAliveCountMax=3",
            "-o",
            "ControlMaster=no",
            "-o",
            "ControlPath=none",
        ]
    );
    assert_eq!(args[12..15], ["-l", "u", "alfa"]);
    assert_eq!(args.len(), 16, "o comando é um argumento só");
    assert_eq!(args[15], comando_remoto("linux", 5).unwrap());
    assert!(args[15].contains("telemetria/atual.json; while"));
}

#[test]
fn comando_windows_e_o_do_contrato_para_sistema_windows() {
    let c = Cenario::novo("win");
    c.linhas(&fixture("atual-rev2-windows.json"));
    let mut r = Remotos::novo(c.remotos.clone(), c.opcoes(None, 60_000));
    r.aplicar(&[entrada("t2", "windows", &[&["t2"]])], 7, UMA_HORA);
    esperar("lançou", || !c.lancamentos().is_empty());
    let args = &c.lancamentos()[0].2;
    assert_eq!(args.last().unwrap(), &comando_remoto("windows", 7).unwrap());
    assert!(
        args.last()
            .unwrap()
            .starts_with("pwsh -NoProfile -Command ")
    );
}

#[test]
fn rota_que_le_encerra_a_rotacao_e_a_que_falha_passa_para_a_proxima() {
    let c = Cenario::novo("rotas");
    c.linhas(&fixture("atual-rev2-windows.json"));
    let tent: &[&[&str]] = &[&["alfa"], &["beta"]];
    let mut r = Remotos::novo(c.remotos.clone(), c.opcoes(None, 60_000));
    r.aplicar(&[entrada("m", "linux", tent)], 5, UMA_HORA);
    esperar("conectado", || c.esta("m", "conectado"));
    assert_eq!(
        c.lancamentos().len(),
        1,
        "a reserva não é usada com a primeira lendo"
    );
    r.parar();

    let c2 = Cenario::novo("rotas2");
    c2.linhas(&fixture("atual-rev2-windows.json"));
    c2.marca("falha-alfa", true);
    let mut r2 = Remotos::novo(c2.remotos.clone(), c2.opcoes(None, 60_000));
    r2.aplicar(&[entrada("m", "linux", tent)], 5, UMA_HORA);
    esperar("conectado pela segunda", || c2.esta("m", "conectado"));
    let l = c2.lancamentos();
    assert_eq!(l.len(), 2);
    assert!(l[0].2.contains(&"alfa".to_string()) && l[1].2.contains(&"beta".to_string()));
    assert!(c2.json("m.json").is_some());
}

#[test]
fn maquina_desligada_fica_desconectada_sem_piscar_e_volta() {
    let c = Cenario::novo("desligada");
    c.linhas(&fixture("atual-rev2-windows.json"));
    c.marca("falha-alfa", true);
    let mut r = Remotos::novo(c.remotos.clone(), c.opcoes(None, 150));
    let mut e = entrada("m", "linux", &[&["alfa"]]);
    e.rotulo = Nulavel::Valor("note".to_string());
    r.aplicar(&[e], 5, UMA_HORA);
    esperar("desconectado", || c.esta("m", "desconectado"));
    let caiu = c.estado("m").unwrap();
    assert!(
        caiu["ultimo_erro"]
            .as_str()
            .unwrap()
            .contains("Connection timed out"),
        "{caiu}"
    );
    assert_eq!(caiu["nome"], "m");
    assert_eq!(caiu["rotulo"], "note");
    assert_eq!(caiu["v"], 1);
    assert!(c.json("m.json").is_none());
    // Várias rodadas depois, continua desconectada, com o mesmo `desde`.
    esperar("três tentativas", || c.lancamentos().len() >= 3);
    let depois = c.estado("m").unwrap();
    assert_eq!(depois["estado"], "desconectado");
    assert_eq!(depois["desde"], caiu["desde"]);

    c.marca("falha-alfa", false);
    esperar("volta", || c.esta("m", "conectado"));
    let volta = c.estado("m").unwrap();
    assert!(volta["ultimo_erro"].is_null());
    assert!(volta["desde"].as_i64() >= caiu["desde"].as_i64());
    let leitura = c.json("m.json").unwrap();
    assert_eq!(leitura["rotulo"], "note");
    assert!(leitura["recebido"].is_i64());
}

#[test]
fn conexao_que_cai_vira_desconectada_com_o_erro_e_depois_volta() {
    let c = Cenario::novo("queda");
    c.linhas(&fixture("atual-rev2-windows.json"));
    let mut r = Remotos::novo(c.remotos.clone(), c.opcoes(None, 200));
    r.aplicar(&[entrada("m", "linux", &[&["alfa"]])], 5, UMA_HORA);
    esperar("conectado", || c.esta("m", "conectado"));
    c.marca("derrubar", true);
    esperar("desconectado", || c.esta("m", "desconectado"));
    assert!(
        c.estado("m").unwrap()["ultimo_erro"]
            .as_str()
            .unwrap()
            .contains("Connection reset")
    );
    assert!(c.json("m.json").is_some(), "a última leitura fica");
    c.marca("derrubar", false);
    esperar("volta", || c.esta("m", "conectado"));
}

#[test]
fn ia_false_tira_o_bloco_rotulo_entra_e_linha_estranha_e_ignorada() {
    let c = Cenario::novo("linhas");
    let boa = fixture("atual-rev2-windows.json");
    assert!(String::from_utf8_lossy(&boa).contains("\"ia\""));
    let mut linhas = b"\naviso do banner\n{\"v\":2,\"host\":\"x\"}\n{nao e json}\n".to_vec();
    linhas.extend_from_slice(&boa);
    c.linhas(&linhas);
    let mut sem = entrada("sem-ia", "linux", &[&["a"]]);
    sem.ia = Some(false);
    sem.rotulo = Nulavel::Valor("Sem IA".to_string());
    let mut com = entrada("com-ia", "linux", &[&["b"]]);
    com.ia = Some(true);
    let mut r = Remotos::novo(c.remotos.clone(), c.opcoes(None, 60_000));
    assert!(r.aplicar(&[sem, com], 5, UMA_HORA).is_empty());
    esperar("as duas lidas", || {
        c.json("sem-ia.json").is_some() && c.json("com-ia.json").is_some()
    });
    let a = c.json("sem-ia.json").unwrap();
    assert!(a.get("ia").is_none(), "ia: false tira o bloco");
    assert_eq!(a["rotulo"], "Sem IA");
    assert!(a["recebido"].as_i64().unwrap() > 1_700_000_000);
    assert_eq!(
        a["host"],
        serde_json::from_slice::<Value>(&boa).unwrap()["host"]
    );
    let b = c.json("com-ia.json").unwrap();
    assert!(b.get("ia").is_some_and(Value::is_object));
    assert!(b.get("rotulo").is_none());
    // A primeira linha, vazia, já basta para `conectado`.
    assert!(c.esta("sem-ia", "conectado"));
    // O arquivo é uma linha só, em UTF-8 (POSIX) ou ASCII (Windows).
    let bytes = fs::read(c.remotos.join("sem-ia.json")).unwrap();
    assert!(bytes.ends_with(b"\n") && bytes.iter().filter(|&&x| x == b'\n').count() == 1);
    if cfg!(windows) {
        assert!(bytes.is_ascii());
    }
}

#[test]
fn linha_acima_do_limite_e_descartada_e_a_seguinte_vale() {
    let c = Cenario::novo("grande");
    let mut linhas = vec![b'x'; 200_000];
    linhas.push(b'\n');
    linhas.extend_from_slice(&fixture("atual-rev2-windows.json"));
    c.linhas(&linhas);
    let mut r = Remotos::novo(c.remotos.clone(), c.opcoes(None, 60_000));
    r.aplicar(&[entrada("m", "linux", &[&["alfa"]])], 5, UMA_HORA);
    esperar("leitura boa", || c.json("m.json").is_some());
}

#[test]
fn historico_so_a_cada_intervalo_e_o_intervalo_muda_sem_reconectar() {
    let c = Cenario::novo("historico");
    c.linhas(&fixture("atual-rev2-windows.json"));
    let lista = [entrada("m", "linux", &[&["alfa"]])];
    let mut r = Remotos::novo(c.remotos.clone(), c.opcoes(Some(50), 60_000));
    r.aplicar(&lista, 5, UMA_HORA);
    let pasta = c.remotos.join("m");
    let arquivo = || {
        fs::read_dir(&pasta)
            .ok()
            .and_then(|mut d| d.next())
            .and_then(Result::ok)
            .map(|e| e.path())
    };
    esperar("primeira linha", || {
        arquivo().is_some_and(|a| linhas_do_arquivo(&a) == 1)
    });
    std::thread::sleep(Duration::from_millis(600));
    let a = arquivo().unwrap();
    assert_eq!(
        linhas_do_arquivo(&a),
        1,
        "uma hora de intervalo: só a primeira leitura"
    );
    let nome = a.file_name().unwrap().to_string_lossy().into_owned();
    assert!(nome.len() == 16 && nome.ends_with(".jsonl"), "{nome}");
    let e = c.estado("m").unwrap();
    assert!(e["recebido"].is_i64());

    // Intervalo menor, mesma lista: não reconecta e passa a gravar.
    r.aplicar(&lista, 5, Duration::from_millis(100));
    esperar("mais linhas", || linhas_do_arquivo(&a) >= 3);
    assert_eq!(c.lancamentos().len(), 1);
    // Cada linha do histórico é a leitura gravada: objeto v 1 com `recebido`.
    for l in fs::read_to_string(&a).unwrap().lines() {
        let v: Value = serde_json::from_str(l).unwrap();
        assert_eq!(v["v"], 1);
        assert!(v["recebido"].is_i64());
    }
}

#[test]
fn aplicar_mantem_reinicia_e_remove_sem_deixar_ssh_vivo() {
    let c = Cenario::novo("aplicar");
    c.linhas(&fixture("atual-rev2-windows.json"));
    let a = entrada("a", "linux", &[&["alfa"]]);
    let b = entrada("b", "linux", &[&["beta"]]);
    let mut r = Remotos::novo(c.remotos.clone(), c.opcoes(None, 60_000));
    r.aplicar(&[a.clone(), b.clone()], 5, UMA_HORA);
    esperar("as duas conectadas", || {
        c.esta("a", "conectado") && c.esta("b", "conectado")
    });
    assert_eq!(r.nomes(), ["a", "b"]);
    let pid_de = |host: &str| {
        c.lancamentos()
            .iter()
            .rev()
            .find(|l| l.2.contains(&host.to_string()))
            .map(|l| l.0)
            .unwrap()
    };
    let (pid_a, pid_b) = (pid_de("alfa"), pid_de("beta"));

    // `b` muda de rota: reinicia; `a` fica como está.
    let b2 = entrada("b", "linux", &[&["gama"]]);
    r.aplicar(&[a.clone(), b2], 5, UMA_HORA);
    esperar("b reiniciada", || {
        c.lancamentos()
            .iter()
            .any(|l| l.2.contains(&"gama".to_string()))
    });
    assert!(c.morreu(pid_b), "o ssh antigo de b morreu");
    assert!(c.vivo(pid_a));
    assert_eq!(
        c.lancamentos()
            .iter()
            .filter(|l| l.2.contains(&"alfa".to_string()))
            .count(),
        1
    );

    // `b` sai da lista: processo morto e arquivos apagados.
    let pid_b2 = pid_de("gama");
    esperar("b2 conectada", || c.esta("b", "conectado"));
    r.aplicar(&[a], 5, UMA_HORA);
    assert_eq!(r.nomes(), ["a"]);
    assert!(c.morreu(pid_b2));
    assert!(c.json("b.json").is_none() && c.estado("b").is_none());
    assert!(c.json("a.json").is_some());

    // `maquina_s` novo muda o comando: reconecta.
    r.aplicar(&[entrada("a", "linux", &[&["alfa"]])], 9, UMA_HORA);
    esperar("a com 9 s", || {
        c.lancamentos()
            .iter()
            .any(|l| l.2.last().is_some_and(|x| x.contains("sleep 9;")))
    });
    assert!(c.morreu(pid_a));

    // Parar mata o que sobrou e deixa os arquivos.
    let pid_a2 = pid_de("alfa");
    r.parar();
    assert!(c.morreu(pid_a2));
    assert!(c.json("a.json").is_some());
    assert!(r.nomes().is_empty());
}

#[test]
fn drop_mata_o_ssh() {
    let c = Cenario::novo("drop");
    c.linhas(&fixture("atual-rev2-windows.json"));
    let pid = {
        let mut r = Remotos::novo(c.remotos.clone(), c.opcoes(None, 60_000));
        r.aplicar(&[entrada("m", "linux", &[&["alfa"]])], 5, UMA_HORA);
        esperar("conectado", || c.esta("m", "conectado"));
        c.lancamentos()[0].0
    };
    assert!(c.morreu(pid));
}

#[test]
fn entradas_invalidas_viram_recusa_e_as_outras_seguem() {
    let c = Cenario::novo("recusas");
    c.linhas(&fixture("atual-rev2-windows.json"));
    let boa = entrada("boa", "macos", &[&["x"]]);
    let lista = vec![
        entrada("../fora", "linux", &[&["x"]]),
        entrada("x.estado", "linux", &[&["x"]]),
        entrada("x.ESTADO", "linux", &[&["x"]]),
        entrada("ponto.", "linux", &[&["x"]]),
        entrada("nul", "linux", &[&["x"]]),
        entrada("sistema", "ubuntu", &[&["x"]]),
        entrada("sem-rota", "linux", &[]),
        entrada("rota-vazia", "linux", &[&[]]),
        entrada("arg-vazio", "linux", &[&["a", ""]]),
        boa.clone(),
        boa,
        entrada("BOA", "linux", &[&["x"]]),
    ];
    let mut r = Remotos::novo(c.remotos.clone(), c.opcoes(None, 60_000));
    let recusas = r.aplicar(&lista, 5, UMA_HORA);
    let nomes: Vec<&str> = recusas.iter().map(|x| x.nome.as_str()).collect();
    assert_eq!(
        nomes,
        [
            "../fora",
            "x.estado",
            "x.ESTADO",
            "ponto.",
            "nul",
            "sistema",
            "sem-rota",
            "rota-vazia",
            "arg-vazio",
            "boa",
            "BOA"
        ]
    );
    assert_eq!(recusas.last().unwrap().motivo, "nome repetido");
    assert_eq!(r.nomes(), ["boa"]);
    esperar("a boa lê", || c.json("boa.json").is_some());
    // Nada vazou para fora de remotos/.
    assert!(!c.raiz.join("telemetria").join("fora.json").exists());
}

#[test]
fn ssh_que_nao_existe_vira_desconectado() {
    let c = Cenario::novo("sem-ssh");
    let mut o = c.opcoes(None, 60_000);
    o.ssh = c.raiz.join("nao-existe-ssh");
    let mut r = Remotos::novo(c.remotos.clone(), o);
    r.aplicar(&[entrada("m", "linux", &[&["alfa"]])], 5, UMA_HORA);
    esperar("desconectado", || c.esta("m", "desconectado"));
    let e = c.estado("m").unwrap();
    assert!(
        e["ultimo_erro"]
            .as_str()
            .unwrap()
            .contains("ssh não iniciou"),
        "{e}"
    );
}

/// O oráculo independente: `scripts/conferir-telemetria.py` lê `remotos/` e não acha erro.
#[test]
fn o_conferidor_python_aceita_a_saida() {
    let c = Cenario::novo("oraculo");
    let boa = fixture("atual-rev2-windows.json");
    c.linhas(&boa);
    let mut sem = entrada("sem-ia", "linux", &[&["a"]]);
    sem.ia = Some(false);
    sem.rotulo = Nulavel::Valor("Sem IA".to_string());
    let mut r = Remotos::novo(c.remotos.clone(), c.opcoes(None, 200));
    r.aplicar(
        &[
            sem,
            entrada("com-ia", "windows", &[&["b"]]),
            entrada("fora", "linux", &[&["c"]]),
        ],
        5,
        Duration::ZERO,
    );
    c.marca("falha-c", true);
    esperar("lidas e uma desconectada", || {
        c.json("sem-ia.json").is_some()
            && c.json("com-ia.json").is_some()
            && c.esta("fora", "desconectado")
    });
    std::thread::sleep(Duration::from_millis(300));
    r.parar();
    let pasta = c.raiz.join("telemetria");
    // Mesma escrita do serviço (0600 no POSIX): o conferidor exige 0600 em todo arquivo.
    nexobar_armazem::atomico::gravar_atomico_volatil(&pasta.join("atual.json"), &boa).unwrap();
    let ts = serde_json::from_slice::<Value>(&boa).unwrap()["ts"]
        .as_i64()
        .unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/conferir-telemetria.py");
    // No Mac e no Linux o executável costuma ser `python3`.
    // O atalho `python3.exe` da Microsoft Store inicia e sai com erro: vale o primeiro que
    // responde `--version` com sucesso.
    let python = ["python3", "python"].iter().find(|py| {
        std::process::Command::new(py)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    });
    let Some(python) = python else {
        eprintln!("PULADO: sem python3 nem python no PATH");
        return;
    };
    let saida = std::process::Command::new(python)
        .arg("-I")
        .arg(&script)
        .arg("--pasta")
        .arg(&pasta)
        .args(["--agora", &ts.to_string()])
        .output()
        .unwrap();
    let texto = String::from_utf8_lossy(&saida.stdout);
    // Só os avisos de `ia.json` e `estado.json` (que este teste não grava) são esperados.
    for l in texto
        .lines()
        .filter(|l| l.starts_with("ERRO") || l.starts_with("AVISO"))
    {
        // Formato: `NIVEL arquivo: [código] mensagem`; o arquivo vem sem prefixo.
        let arquivo = l
            .split_whitespace()
            .nth(1)
            .unwrap_or("")
            .trim_end_matches(':');
        assert!(arquivo == "ia.json" || arquivo == "estado.json", "{texto}");
    }
    assert!(saida.status.success(), "{texto}");
}

/// Contrato (seção 3): pastas 0700 e arquivos 0600 no POSIX.
#[cfg(unix)]
#[test]
fn arquivos_e_pastas_do_modulo_saem_com_0600_e_0700() {
    use std::os::unix::fs::PermissionsExt;
    let modo = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let c = Cenario::novo("modos");
    c.linhas(&fixture("atual-rev2-windows.json"));
    let lista = [entrada("m", "linux", &[&["alfa"]])];
    let mut r = Remotos::novo(c.remotos.clone(), c.opcoes(Some(50), 60_000));
    r.aplicar(&lista, 5, Duration::from_millis(50));
    esperar("leitura, estado e histórico gravados", || {
        c.json("m.json").is_some()
            && c.estado("m").is_some()
            && fs::read_dir(c.remotos.join("m")).is_ok_and(|mut d| d.next().is_some())
    });
    r.parar();
    let historico = fs::read_dir(c.remotos.join("m"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    for p in [
        c.raiz.join("telemetria"),
        c.remotos.clone(),
        c.remotos.join("m"),
    ] {
        assert_eq!(modo(&p), 0o700, "{p:?}");
    }
    for p in [
        c.remotos.join("m.json"),
        c.remotos.join("m.estado.json"),
        historico,
    ] {
        assert_eq!(modo(&p), 0o600, "{p:?}");
    }
}
