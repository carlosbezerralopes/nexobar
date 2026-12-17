//! Testes do armazém: pastas isoladas em `temp_dir`, sem tocar a telemetria real.

use nexobar_armazem::atomico::{
    Troca, acrescentar_historico, caminho_historico, caminho_log, criar_se_ausente, gravar_atomico,
    gravar_atomico_volatil, ler_limitado, limpar_temporarios, registrar_log,
};
use nexobar_armazem::complementos::{self, Motivo};
use nexobar_armazem::data::Data;
use nexobar_armazem::pedidos;
use nexobar_armazem::retencao::apagar_vencidos;
use nexobar_armazem::trava::{ErroTrava, Trava};
use nexobar_armazem::{CODIGO_JA_EM_EXECUCAO, pastas::Pastas};
use nexobar_contrato::Pedido;
use nexobar_contrato::leitura::{Codificacao, para_linha};
use nexobar_contrato::regras::ErroComplemento;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

struct Pasta(PathBuf);

impl Pasta {
    fn nova() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "nexobar-armazem-teste-{}-{}",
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

fn nomes(pasta: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(pasta)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

fn dia(a: i32, m: u32, d: u32) -> Data {
    Data::nova(a, m, d).unwrap()
}

// ---- troca atômica ----

#[test]
fn troca_atomica_substitui_e_nao_deixa_temporario() {
    let p = Pasta::nova();
    let alvo = p.0.join("atual.json");
    assert_eq!(
        gravar_atomico(&alvo, b"{\"v\":1}\n").unwrap(),
        Troca::Gravado
    );
    assert_eq!(
        gravar_atomico(&alvo, b"{\"v\":2}\n").unwrap(),
        Troca::Gravado
    );
    assert_eq!(fs::read(&alvo).unwrap(), b"{\"v\":2}\n");
    assert_eq!(nomes(&p.0), ["atual.json"]);
}

#[test]
fn troca_atomica_em_pasta_ausente_e_erro_sem_sobra() {
    let p = Pasta::nova();
    assert!(gravar_atomico(&p.0.join("nao/existe/atual.json"), b"x\n").is_err());
    assert!(nomes(&p.0).is_empty());
}

#[test]
fn leitor_aberto_com_compartilhamento_padrao_nao_derruba_o_escritor() {
    let p = Pasta::nova();
    let alvo = p.0.join("atual.json");
    gravar_atomico(&alvo, b"{\"v\":1,\"n\":0}\n").unwrap();
    let mut leitor = File::open(&alvo).unwrap();
    for n in 1..=20 {
        let doc = format!("{{\"v\":1,\"n\":{n}}}\n");
        assert_eq!(
            gravar_atomico(&alvo, doc.as_bytes()).unwrap(),
            Troca::Gravado
        );
    }
    let mut lido = String::new();
    leitor.read_to_string(&mut lido).unwrap();
    assert_eq!(
        lido, "{\"v\":1,\"n\":0}\n",
        "o leitor aberto segue com o documento inteiro que abriu"
    );
    assert_eq!(fs::read(&alvo).unwrap(), b"{\"v\":1,\"n\":20}\n");
    assert_eq!(nomes(&p.0), ["atual.json"]);
}

/// Leitor que não compartilha `DELETE` (como .NET e Python no Windows): a troca pode ser
/// recusada. Aceita `Gravado` ou `Adiado`; nunca erro, nunca pedaço de arquivo, nunca temporário.
#[cfg(windows)]
#[test]
fn leitor_sem_compartilhar_delete_adia_sem_corromper() {
    use std::os::windows::fs::OpenOptionsExt;
    let p = Pasta::nova();
    let alvo = p.0.join("atual.json");
    gravar_atomico(&alvo, b"{\"v\":1,\"n\":0}\n").unwrap();
    let mut leitor = fs::OpenOptions::new()
        .read(true)
        .share_mode(1) // FILE_SHARE_READ
        .open(&alvo)
        .unwrap();
    let r = gravar_atomico(&alvo, b"{\"v\":1,\"n\":1}\n").unwrap();
    eprintln!("troca com leitor sem DELETE: {r:?}");
    let mut lido = String::new();
    leitor.read_to_string(&mut lido).unwrap();
    assert!(lido == "{\"v\":1,\"n\":0}\n" || lido == "{\"v\":1,\"n\":1}\n");
    let esperado: &[u8] = if r == Troca::Adiado {
        b"{\"v\":1,\"n\":0}\n"
    } else {
        b"{\"v\":1,\"n\":1}\n"
    };
    assert_eq!(fs::read(&alvo).unwrap(), esperado);
    assert_eq!(nomes(&p.0), ["atual.json"], "sem temporário");
    drop(leitor);
    assert_eq!(
        gravar_atomico(&alvo, b"{\"v\":1,\"n\":2}\n").unwrap(),
        Troca::Gravado
    );
    assert_eq!(fs::read(&alvo).unwrap(), b"{\"v\":1,\"n\":2}\n");
}

/// Destino somente leitura ou pasta dá ERROR_ACCESS_DENIED no Windows, mas não é leitor aberto:
/// é falha permanente e precisa voltar como erro, não como `Adiado`.
#[cfg(windows)]
#[test]
// `set_readonly(false)` só vale no Windows, onde limpa o atributo; no Unix o teste nem compila.
#[allow(clippy::permissions_set_readonly_false)]
fn destino_somente_leitura_ou_pasta_e_erro_no_windows() {
    let p = Pasta::nova();
    let alvo = p.0.join("atual.json");
    gravar_atomico(&alvo, b"{\"v\":1}\n").unwrap();
    let mut perm = fs::metadata(&alvo).unwrap().permissions();
    perm.set_readonly(true);
    fs::set_permissions(&alvo, perm).unwrap();
    let r = gravar_atomico(&alvo, b"{\"v\":2}\n");
    // Tira o atributo antes de o `Drop` apagar a pasta.
    let mut perm = fs::metadata(&alvo).unwrap().permissions();
    perm.set_readonly(false);
    fs::set_permissions(&alvo, perm).unwrap();
    assert!(r.is_err(), "somente leitura deve ser erro, veio {r:?}");
    assert_eq!(fs::read(&alvo).unwrap(), b"{\"v\":1}\n");
    assert_eq!(nomes(&p.0), ["atual.json"], "sem temporário");

    let pasta_destino = p.0.join("ia.json");
    fs::create_dir(&pasta_destino).unwrap();
    let r = gravar_atomico(&pasta_destino, b"{\"v\":1}\n");
    assert!(r.is_err(), "destino pasta deve ser erro, veio {r:?}");
    assert_eq!(nomes(&p.0), ["atual.json", "ia.json"], "sem temporário");
}

#[test]
fn troca_volatil_substitui_inteira_e_nao_deixa_temporario() {
    let p = Pasta::nova();
    let alvo = p.0.join("estado.json");
    for n in 0..3 {
        let doc = format!("{{\"v\":1,\"n\":{n}}}\n");
        assert_eq!(
            gravar_atomico_volatil(&alvo, doc.as_bytes()).unwrap(),
            Troca::Gravado
        );
        assert_eq!(fs::read(&alvo).unwrap(), doc.as_bytes());
    }
    assert_eq!(nomes(&p.0), ["estado.json"]);
    assert!(gravar_atomico_volatil(&p.0.join("nao/existe/x.json"), b"x\n").is_err());
}

#[test]
fn criar_se_ausente_nao_substitui() {
    let p = Pasta::nova();
    let alvo = p.0.join("servico.json");
    assert!(criar_se_ausente(&alvo, b"{\"v\":1}\n").unwrap());
    assert_eq!(fs::read(&alvo).unwrap(), b"{\"v\":1}\n");
    // Alguém criou o arquivo antes: o conteúdo dele fica.
    fs::write(&alvo, b"{\"v\":1,\"remotos\":[]}\n").unwrap();
    assert!(!criar_se_ausente(&alvo, b"{\"v\":1}\n").unwrap());
    assert_eq!(fs::read(&alvo).unwrap(), b"{\"v\":1,\"remotos\":[]}\n");
    assert_eq!(nomes(&p.0), ["servico.json"], "sem temporário");
    assert!(criar_se_ausente(&p.0.join("nao/existe/x.json"), b"x\n").is_err());
}

#[test]
fn criar_se_ausente_na_corrida_tem_um_vencedor() {
    let p = Pasta::nova();
    let alvo = p.0.join("servico.json");
    let vencedores: usize = std::thread::scope(|s| {
        let tarefas: Vec<_> = (0..8)
            .map(|i| {
                let alvo = &alvo;
                s.spawn(move || {
                    let doc = format!("{{\"v\":1,\"n\":{i}}}\n");
                    usize::from(criar_se_ausente(alvo, doc.as_bytes()).unwrap())
                })
            })
            .collect();
        tarefas.into_iter().map(|t| t.join().unwrap()).sum()
    });
    assert_eq!(vencedores, 1);
    let texto = fs::read_to_string(&alvo).unwrap();
    assert!(texto.starts_with("{\"v\":1,\"n\":") && texto.ends_with("}\n"));
    assert_eq!(nomes(&p.0), ["servico.json"], "sem temporário");
}

#[test]
fn limpar_temporarios_apaga_so_os_do_proprio_nome() {
    let p = Pasta::nova();
    for n in [
        ".atual.json.123.0.tmp",
        ".atual.json.9.41.tmp",
        ".ia.json.123.0.tmp",
        ".atual.json.tmp",
        ".atual.json.12.tmp",
        ".atual.json.a.1.tmp",
        ".atual.json.1.2.3.tmp",
        "atual.json.1.2.tmp",
        ".atual.jsonx.1.2.tmp",
        "atual.json",
        "2026-12-14.jsonl",
    ] {
        fs::write(p.0.join(n), b"x").unwrap();
    }
    assert_eq!(limpar_temporarios(&p.0, "atual.json", Duration::ZERO), 2);
    assert_eq!(
        nomes(&p.0),
        [
            ".atual.json.1.2.3.tmp",
            ".atual.json.12.tmp",
            ".atual.json.a.1.tmp",
            ".atual.json.tmp",
            ".atual.jsonx.1.2.tmp",
            ".ia.json.123.0.tmp",
            "2026-12-14.jsonl",
            "atual.json",
            "atual.json.1.2.tmp",
        ]
    );
    assert_eq!(
        limpar_temporarios(&p.0.join("nao-existe"), "atual.json", Duration::ZERO),
        0
    );
}

#[test]
fn limpar_temporarios_poupa_o_recente_quando_pede_idade() {
    let p = Pasta::nova();
    let novo = p.0.join(".servico.json.1.1.tmp");
    let velho = p.0.join(".servico.json.1.2.tmp");
    fs::write(&novo, b"x").unwrap();
    fs::write(&velho, b"x").unwrap();
    let antes = SystemTime::now() - Duration::from_secs(3600);
    File::options()
        .write(true)
        .open(&velho)
        .unwrap()
        .set_modified(antes)
        .unwrap();
    assert_eq!(
        limpar_temporarios(&p.0, "servico.json", Duration::from_secs(60)),
        1
    );
    assert!(novo.exists() && !velho.exists());
}

// ---- trava ----

/// Filho do teste de trava. Fora do modo filho, não faz nada.
#[test]
fn filho_trava() {
    let Ok(modo) = std::env::var("NEXOBAR_TESTE_FILHO") else {
        return;
    };
    let pasta = PathBuf::from(std::env::var("NEXOBAR_TESTE_PASTA").unwrap());
    let lock = pasta.join("servico.lock");
    match Trava::tentar(&lock) {
        Err(ErroTrava::EmUso) => {
            println!("EM-USO");
            std::process::exit(CODIGO_JA_EM_EXECUCAO);
        }
        Err(e) => panic!("{e}"),
        Ok(_trava) => {
            println!("PRONTO");
            if modo == "segurar" {
                for _ in 0..600 {
                    if pasta.join("solta").exists() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
    }
}

struct Filho(Child);

impl Drop for Filho {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn lancar(modo: &str, pasta: &Path) -> Filho {
    let filho = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "filho_trava", "--nocapture", "--test-threads=1"])
        .env("NEXOBAR_TESTE_FILHO", modo)
        .env("NEXOBAR_TESTE_PASTA", pasta)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    Filho(filho)
}

fn esperar_linha(filho: &mut Filho, alvo: &str) {
    let saida = filho.0.stdout.take().unwrap();
    let achou = BufReader::new(saida)
        .lines()
        .map_while(Result::ok)
        .any(|l| l.contains(alvo));
    assert!(achou, "o filho não imprimiu {alvo}");
}

#[test]
fn dois_processos_disputam_so_um_fica_e_o_outro_sai_com_3() {
    let p = Pasta::nova();
    let mut dono = lancar("segurar", &p.0);
    esperar_linha(&mut dono, "PRONTO");

    // O pai também não consegue.
    assert!(matches!(
        Trava::tentar(&p.0.join("servico.lock")),
        Err(ErroTrava::EmUso)
    ));
    assert!(matches!(
        Trava::esperar(&p.0.join("servico.lock"), Duration::from_millis(100)),
        Err(ErroTrava::EmUso)
    ));

    // Um segundo processo sai com o código 3.
    let mut segundo = lancar("disputar", &p.0);
    let status = segundo.0.wait().unwrap();
    assert_eq!(status.code(), Some(CODIGO_JA_EM_EXECUCAO));
    assert_eq!(CODIGO_JA_EM_EXECUCAO, 3);

    // O dono morre sem soltar: o sistema libera a trava.
    dono.0.kill().unwrap();
    dono.0.wait().unwrap();
    let t = Trava::esperar(&p.0.join("servico.lock"), Duration::from_secs(10))
        .expect("trava solta após a morte");
    drop(t);
    assert!(
        p.0.join("servico.lock").exists(),
        "o arquivo de trava não é apagado"
    );
}

#[test]
fn trava_solta_ao_cair_e_travas_de_cliente_sao_independentes() {
    let p = Pasta::nova();
    let a = Trava::tentar(&p.0.join("ia.claude.lock")).unwrap();
    let outro = Trava::tentar(&p.0.join("ia.codex.lock")).unwrap();
    assert!(matches!(
        Trava::tentar(&p.0.join("ia.claude.lock")),
        Err(ErroTrava::EmUso)
    ));
    drop(a);
    Trava::tentar(&p.0.join("ia.claude.lock")).unwrap();
    drop(outro);
}

#[test]
fn trava_em_pasta_ausente_e_erro_de_io_nao_em_uso() {
    let p = Pasta::nova();
    assert!(matches!(
        Trava::tentar(&p.0.join("nao/existe/servico.lock")),
        Err(ErroTrava::Io(_))
    ));
}

#[test]
fn esperar_pega_a_trava_quando_o_dono_solta() {
    let p = Pasta::nova();
    let lock = p.0.join("ia.claude.lock");
    let dono = Trava::tentar(&lock).unwrap();
    let lock2 = lock.clone();
    let esperando =
        std::thread::spawn(move || Trava::esperar(&lock2, Duration::from_secs(10)).is_ok());
    std::thread::sleep(Duration::from_millis(150));
    drop(dono);
    assert!(esperando.join().unwrap());
}

// ---- histórico e log ----

#[test]
fn historico_acrescenta_uma_linha_por_chamada_na_codificacao_pedida() {
    let p = Pasta::nova();
    let d = dia(2026, 12, 14);
    let doc = serde_json::json!({"v": 1, "host": "máquina-é"});
    for cod in [Codificacao::Utf8, Codificacao::AsciiEscapado] {
        let linha = para_linha(&doc, cod, None).unwrap();
        acrescentar_historico(&p.0, &d, &linha).unwrap();
    }
    let texto = fs::read(caminho_historico(&p.0, &d)).unwrap();
    let linhas: Vec<&[u8]> = texto.split_inclusive(|&b| b == b'\n').collect();
    assert_eq!(linhas.len(), 2);
    assert!(linhas[0].windows(2).any(|w| w == "é".as_bytes()));
    assert!(linhas[1].is_ascii());
    assert!(linhas[1].windows(6).any(|w| w == b"\\u00e9"));
    assert!(acrescentar_historico(&p.0, &d, b"sem fim").is_err());
    assert!(acrescentar_historico(&p.0, &d, b"a\nb\n").is_err());
    assert_eq!(nomes(&p.0), ["2026-12-14.jsonl"]);
}

#[test]
fn log_vira_uma_linha_sem_controles() {
    let p = Pasta::nova();
    let logs = p.0.join("logs");
    fs::create_dir(&logs).unwrap();
    let d = dia(2026, 12, 14);
    registrar_log(&logs, &d, "tique ok").unwrap();
    registrar_log(&logs, &d, "falha\r\nlinha dois\tfim").unwrap();
    let txt = fs::read_to_string(caminho_log(&logs, &d)).unwrap();
    assert_eq!(txt, "tique ok\nfalha  linha dois fim\n");
}

// ---- complementos ----

fn gravar(p: &Path, nome: &str, bytes: &[u8]) -> PathBuf {
    let c = p.join(nome);
    fs::write(&c, bytes).unwrap();
    c
}

fn velho(caminho: &Path, segundos: u64) {
    let f = fs::OpenOptions::new().write(true).open(caminho).unwrap();
    f.set_modified(SystemTime::now() - Duration::from_secs(segundos))
        .unwrap();
}

#[test]
fn complemento_valido_entra_e_cada_recusa_vai_ao_relatorio() {
    let p = Pasta::nova();
    gravar(&p.0, "fila.json", b"{\"n\":3}\n");
    gravar(&p.0, "ltx.json", b"{\"x\":1}\n");
    velho(&p.0.join("ltx.json"), 31);
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/telemetria/complemento-reservado.json");
    fs::copy(fixture, p.0.join("cpu.json")).unwrap();
    gravar(&p.0, "Maiusculo.json", b"{}\n");
    gravar(
        &p.0,
        "grande.json",
        format!("{{\"d\":\"{}\"}}\n", "a".repeat(17 * 1024)).as_bytes(),
    );
    gravar(&p.0, "bom_bom.json", b"{}\n\xEF\xBB\xBF"); // lixo depois do objeto
    gravar(&p.0, "lista.json", b"[1]\n");
    gravar(&p.0, "bom.json", b"\xEF\xBB\xBF{}\n");
    gravar(&p.0, ".fila.json.123.0.tmp", b"{}\n");
    gravar(&p.0, "leia-me.txt", b"x");
    fs::create_dir(p.0.join("pasta.json")).unwrap();

    let r = complementos::ler(&p.0, 5, SystemTime::now()).unwrap();
    assert_eq!(
        r.validos,
        vec![("fila".to_string(), serde_json::json!({"n": 3}))]
    );
    let motivo = |nome: &str| {
        r.recusados
            .iter()
            .find(|x| x.nome == nome)
            .map(|x| x.motivo.clone())
    };
    assert_eq!(motivo("ltx"), Some(Motivo::Velho));
    assert_eq!(
        motivo("cpu"),
        Some(Motivo::Invalido(ErroComplemento::NomeReservado))
    );
    assert_eq!(
        motivo("Maiusculo"),
        Some(Motivo::Invalido(ErroComplemento::NomeInvalido))
    );
    for nome in ["grande", "bom_bom", "lista", "bom"] {
        assert!(
            matches!(
                motivo(nome),
                Some(Motivo::Invalido(ErroComplemento::Conteudo(_)))
            ),
            "{nome}: {:?}",
            motivo(nome)
        );
    }
    assert_eq!(r.recusados.len(), 7, "{:?}", r.recusados);
}

#[test]
fn limite_de_idade_do_complemento_e_3_vezes_a_maquina_com_minimo_de_30() {
    let p = Pasta::nova();
    let c = gravar(&p.0, "fila.json", b"{}\n");
    velho(&c, 44);
    // maquina_s 15: limite 45 s; 44 s ainda vale.
    assert_eq!(
        complementos::ler(&p.0, 15, SystemTime::now())
            .unwrap()
            .validos
            .len(),
        1
    );
    velho(&c, 47);
    assert_eq!(
        complementos::ler(&p.0, 15, SystemTime::now())
            .unwrap()
            .validos
            .len(),
        0
    );
    // maquina_s 2: o mínimo de 30 s vale (não 6 s).
    velho(&c, 20);
    assert_eq!(
        complementos::ler(&p.0, 2, SystemTime::now())
            .unwrap()
            .validos
            .len(),
        1
    );
    // mtime no futuro conta como idade zero.
    let f = fs::OpenOptions::new().write(true).open(&c).unwrap();
    f.set_modified(SystemTime::now() + Duration::from_secs(3600))
        .unwrap();
    assert_eq!(
        complementos::ler(&p.0, 2, SystemTime::now())
            .unwrap()
            .validos
            .len(),
        1
    );
}

#[test]
fn pasta_de_complementos_ausente_e_vazia() {
    let p = Pasta::nova();
    let r = complementos::ler(&p.0.join("complementos"), 5, SystemTime::now()).unwrap();
    assert!(r.validos.is_empty() && r.recusados.is_empty());
}

#[test]
fn leitura_limitada_nao_carrega_o_arquivo_inteiro() {
    let p = Pasta::nova();
    let c = gravar(&p.0, "g.json", &vec![b'a'; 1_000_000]);
    assert_eq!(ler_limitado(&c, 16 * 1024).unwrap().len(), 16 * 1024 + 1);
    assert_eq!(ler_limitado(&c, 2_000_000).unwrap().len(), 1_000_000);
}

// ---- pedidos ----

#[test]
fn pedidos_validos_sao_consumidos_e_os_desconhecidos_ficam() {
    let p = Pasta::nova();
    let pasta = p.0.join("pedidos");
    pedidos::pedir(&pasta, &Pedido::Cliente("claude".into())).unwrap();
    pedidos::pedir(&pasta, &Pedido::Todos).unwrap();
    pedidos::pedir(&pasta, &Pedido::Cliente("claude".into())).unwrap();
    for nome in ["ia-outro.pedido", "ia-claude.pedido.bak", "qualquer.txt"] {
        fs::write(pasta.join(nome), b"").unwrap();
    }
    fs::create_dir(pasta.join("ia-codex.pedido")).unwrap();

    let lidos = pedidos::consumir(&pasta).unwrap();
    let so_pedidos: Vec<Pedido> = lidos.iter().map(|l| l.pedido.clone()).collect();
    assert_eq!(
        so_pedidos,
        [Pedido::Cliente("claude".into()), Pedido::Todos]
    );
    assert!(lidos.iter().all(|l| l.feito_em.is_some()));
    assert_eq!(
        nomes(&pasta),
        [
            "ia-claude.pedido.bak",
            "ia-codex.pedido",
            "ia-outro.pedido",
            "qualquer.txt"
        ]
    );
    assert!(
        pedidos::consumir(&pasta).unwrap().is_empty(),
        "consumido uma vez só"
    );
    assert!(
        pedidos::consumir(&p.0.join("nao-existe"))
            .unwrap()
            .is_empty()
    );
}

#[cfg(windows)]
#[test]
fn pedido_que_nao_se_apaga_fica_para_o_proximo_tique_sem_perder_os_outros() {
    use std::os::windows::fs::OpenOptionsExt;
    let p = Pasta::nova();
    let pasta = p.0.join("pedidos");
    pedidos::pedir(&pasta, &Pedido::Todos).unwrap();
    pedidos::pedir(&pasta, &Pedido::Cliente("claude".into())).unwrap();
    let segurando = fs::OpenOptions::new()
        .read(true)
        .share_mode(1) // FILE_SHARE_READ, sem DELETE
        .open(pasta.join("ia-todos.pedido"))
        .unwrap();
    let lidos = pedidos::consumir(&pasta).unwrap();
    let pedidos_lidos: Vec<Pedido> = lidos.into_iter().map(|l| l.pedido).collect();
    assert_eq!(pedidos_lidos, [Pedido::Cliente("claude".into())]);
    assert_eq!(nomes(&pasta), ["ia-todos.pedido"]);
    drop(segurando);
    let lidos = pedidos::consumir(&pasta).unwrap();
    assert_eq!(lidos.len(), 1);
    assert_eq!(lidos[0].pedido, Pedido::Todos);
    assert!(nomes(&pasta).is_empty());
}

#[test]
fn pid_do_servico_vem_do_estado_json() {
    use nexobar_armazem::trava::pid_do_servico;
    let p = Pasta::nova();
    let e = p.0.join("estado.json");
    assert_eq!(pid_do_servico(&e), None);
    fs::write(
        &e,
        b"{\"v\":1,\"pid\":4242,\"produtor\":\"nexobar/0.0.0 (linux)\"}\n",
    )
    .unwrap();
    assert_eq!(pid_do_servico(&e), Some(4242));
    fs::write(&e, b"{\"v\":1,\"pid\":0,\"produtor\":\"x\"}\n").unwrap();
    assert_eq!(pid_do_servico(&e), None);
    fs::write(&e, b"lixo\n").unwrap();
    assert_eq!(pid_do_servico(&e), None);
}

// ---- retenção ----

#[test]
fn retencao_apaga_so_o_vencido_nas_tres_pastas() {
    let p = Pasta::nova();
    let t = &p.0;
    fs::create_dir_all(t.join("logs")).unwrap();
    fs::create_dir_all(t.join("remotos/m1")).unwrap();
    fs::create_dir_all(t.join("remotos/m2")).unwrap();
    let hoje = dia(2026, 12, 14);
    // 14 dias de retenção: 30/11 (14 dias) fica; 29/11 (15 dias) sai.
    let mut sai_esperado = Vec::new();
    for (rel, sai) in [
        ("2026-11-29.jsonl", true),
        ("2026-11-30.jsonl", false),
        ("2026-12-14.jsonl", false),
        ("2027-01-01.jsonl", false),
        ("logs/servico-2026-11-29.log", true),
        ("logs/servico-2026-11-30.log", false),
        ("remotos/m1/2026-01-01.jsonl", true),
        ("remotos/m2/2026-12-10.jsonl", false),
        // nomes que não entram, mesmo velhos
        ("atual.json", false),
        ("ia.json", false),
        ("estado.json", false),
        ("servico.lock", false),
        ("ia.claude.lock", false),
        ("2020-01-01.jsonl.bak", false),
        ("2020-01-01.json", false),
        ("2020-1-1.jsonl", false),
        ("x2020-01-01.jsonl", false),
        ("2020-02-30.jsonl", false),
        ("logs/servico-2020-01-01.log.1", false),
        ("logs/outro-2020-01-01.log", false),
        ("logs/2020-01-01.log", false),
        ("remotos/m1.json", false),
        ("remotos/m1.estado.json", false),
    ] {
        fs::write(t.join(rel), b"x\n").unwrap();
        sai_esperado.push((rel, sai));
    }
    // jsonl em subpasta de remotos fundo e em complementos não entra.
    fs::create_dir_all(t.join("remotos/m1/fundo")).unwrap();
    fs::write(t.join("remotos/m1/fundo/2020-01-01.jsonl"), b"x\n").unwrap();
    fs::create_dir_all(t.join("complementos")).unwrap();
    fs::write(t.join("complementos/2020-01-01.jsonl"), b"x\n").unwrap();

    let r = apagar_vencidos(t, &hoje, 14).unwrap();
    assert_eq!((r.arquivos, r.falhas), (3, 0));
    for (rel, sai) in sai_esperado {
        assert_eq!(!t.join(rel).exists(), sai, "{rel}");
    }
    assert_eq!(
        nomes(t),
        [
            "2020-01-01.json",
            "2020-01-01.jsonl.bak",
            "2020-02-30.jsonl",
            "2020-1-1.jsonl",
            "2026-11-30.jsonl",
            "2026-12-14.jsonl",
            "2027-01-01.jsonl",
            "atual.json",
            "complementos",
            "estado.json",
            "ia.claude.lock",
            "ia.json",
            "logs",
            "remotos",
            "servico.lock",
            "x2020-01-01.jsonl",
        ]
    );
    assert_eq!(
        nomes(&t.join("logs")),
        [
            "2020-01-01.log",
            "outro-2020-01-01.log",
            "servico-2020-01-01.log.1",
            "servico-2026-11-30.log"
        ]
    );
    assert_eq!(nomes(&t.join("remotos/m1")), ["fundo"]);
    assert_eq!(nomes(&t.join("remotos/m2")), ["2026-12-10.jsonl"]);
    assert_eq!(
        nomes(&t.join("remotos")),
        ["m1", "m1.estado.json", "m1.json", "m2"]
    );
    assert!(t.join("complementos/2020-01-01.jsonl").exists());
    // Segunda passada: nada a apagar.
    assert_eq!(apagar_vencidos(t, &hoje, 14).unwrap().arquivos, 0);
}

#[test]
fn retencao_em_pasta_ausente_ou_sem_subpastas_nao_falha() {
    let p = Pasta::nova();
    assert_eq!(
        apagar_vencidos(&p.0.join("nada"), &dia(2026, 12, 14), 1)
            .unwrap()
            .arquivos,
        0
    );
    assert_eq!(
        apagar_vencidos(&p.0, &dia(2026, 12, 14), 1)
            .unwrap()
            .arquivos,
        0
    );
}

// ---- pastas ----

#[test]
fn criar_pastas_de_estado_e_idempotente() {
    let p = Pasta::nova();
    let pastas = Pastas {
        telemetria: p.0.join("a/b/telemetria"),
        vivo: p.0.join("vivo"),
        config: p.0.join("cfg"),
    };
    pastas.criar().unwrap();
    pastas.criar().unwrap();
    assert_eq!(
        nomes(&pastas.telemetria),
        ["complementos", "logs", "pedidos"]
    );
    assert!(!pastas.config.exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let modo = fs::metadata(&pastas.telemetria)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(modo, 0o700);
    }
}

// ---- pasta ativa (saida_conforme_servico) ----

/// Espelhado em `windows/tests/ServiceTests.cs` (`Folders`): mesma regra, mesmos casos.
mod pasta_ativa {
    use super::*;

    fn pastas(p: &Pasta) -> Pastas {
        let pastas = Pastas {
            telemetria: p.0.join("tel"),
            vivo: p.0.join("tel-vivo"),
            config: p.0.join("cfg"),
        };
        fs::create_dir_all(&pastas.telemetria).unwrap();
        fs::create_dir_all(&pastas.vivo).unwrap();
        fs::create_dir_all(&pastas.config).unwrap();
        pastas
    }

    fn servico(pastas: &Pastas, texto: &str) {
        fs::write(pastas.servico_json(), texto).unwrap();
    }

    fn estado(pasta: &Path, tique: i64, publicar: Option<bool>, produtor: &str) {
        let publicar = publicar.map_or(String::new(), |b| format!(",\"publicar\":{b}"));
        fs::write(
            pasta.join("estado.json"),
            format!(
                "{{\"v\":1,\"pid\":7,\"produtor\":\"{produtor}\",\"ultimo_tique\":{tique}{publicar}}}\n"
            ),
        )
        .unwrap();
    }

    #[test]
    fn servico_json_legivel_vence_o_estado() {
        let p = Pasta::nova();
        let pastas = pastas(&p);
        // O estado diz "privada", mas o `servico.json` legível manda.
        estado(&pastas.vivo, 100, Some(false), "nexobar/0.8.0 (windows)");
        servico(&pastas, r#"{"v":1,"publicar":true}"#);
        assert_eq!(pastas.saida_conforme_servico(), pastas.telemetria);
        servico(&pastas, r#"{"v":1}"#);
        assert_eq!(pastas.saida_conforme_servico(), pastas.telemetria);
        servico(&pastas, r#"{"v":1,"publicar":false}"#);
        assert_eq!(pastas.saida_conforme_servico(), pastas.vivo);
    }

    #[test]
    fn servico_json_ilegivel_ou_ausente_segue_o_estado_da_pasta_ativa() {
        let p = Pasta::nova();
        let pastas = pastas(&p);
        let privada = |pastas: &Pastas| {
            estado(&pastas.vivo, 100, Some(false), "nexobar/0.8.0 (windows)");
            let _ = fs::remove_file(pastas.telemetria.join("estado.json"));
        };
        // Ausente, sem nenhum estado: a canônica (padrão).
        assert_eq!(pastas.saida_conforme_servico(), pastas.telemetria);
        privada(&pastas);
        // Ausente com o serviço gravando na privada.
        assert_eq!(pastas.saida_conforme_servico(), pastas.vivo);
        for ilegivel in [
            "{\"v\":1,",
            "[]",
            r#"{"v":2,"publicar":true}"#,
            r#"{"publicar":true}"#,
            r#"{"v":1,"publicar":"nao"}"#,
            "",
        ] {
            servico(&pastas, ilegivel);
            assert_eq!(pastas.saida_conforme_servico(), pastas.vivo, "{ilegivel}");
        }
        // Grande demais (acima de 1 MiB).
        servico(
            &pastas,
            &format!("{{\"v\":1,\"x\":\"{}\"}}", "a".repeat(1 << 20)),
        );
        assert_eq!(pastas.saida_conforme_servico(), pastas.vivo);
        // O serviço volta a publicar: o estado passa à canônica.
        servico(&pastas, "{\"v\":1,");
        estado(
            &pastas.telemetria,
            200,
            Some(true),
            "nexobar/0.8.0 (windows)",
        );
        let _ = fs::remove_file(pastas.vivo.join("estado.json"));
        assert_eq!(pastas.saida_conforme_servico(), pastas.telemetria);
    }

    /// Casos do `servico.json` que o serviço recusa inteiro (`ler::<Servico>`): ele fica nos
    /// padrões (`publicar` true) e grava o marcador na canônica. O leitor não pode seguir o
    /// `publicar` falso do arquivo. Mesma lista em `windows/setup/tests/Program.cs`.
    const SERVICO_RECUSADO: &[&str] = &[
        r#"{"v":1,"publicar":false,"maquina_s":"5"}"#,
        r#"{"v":1,"publicar":false,"maquina_s":5.0}"#,
        r#"{"v":1,"publicar":false,"ia_s":9223372036854775808}"#,
        r#"{"v":1,"publicar":false,"provedores":{"claude":"sim"}}"#,
        r#"{"v":1,"publicar":false,"provedores":[]}"#,
        r#"{"v":1,"publicar":false,"claude":{"contas":[{}]}}"#,
        r#"{"v":1,"publicar":false,"claude":{"contas":[{"id":"claude","principal":1}]}}"#,
        r#"{"v":1,"publicar":false,"claude":{"ignoradas":[null]}}"#,
        r#"{"v":1,"publicar":false,"claude":{"pasta_trabalho":7}}"#,
        r#"{"v":1,"publicar":false,"codex":{"pasta_trabalho":false}}"#,
        r#"{"v":1,"publicar":false,"remotos":[{"nome":"x"}]}"#,
        r#"{"v":1,"publicar":false,"remotos":[{"nome":"x","sistema":"linux","tentativas":[["a",1]]}]}"#,
        r#"{"v":1,"publicar":false,"remotos":[{"nome":"x","sistema":"linux","tentativas":[],"acordar":"wol"}]}"#,
        "\u{feff}{\"v\":1,\"publicar\":false}",
    ];

    /// Casos que o serviço aceita: o leitor segue o `publicar` falso do arquivo.
    const SERVICO_ACEITO: &[&str] = &[
        r#"{"v":1,"publicar":false,"maquina_s":null,"provedores":null,"desconhecida":[1,"x"]}"#,
        r#"{"v":1,"publicar":false,"maquina_s":-3,"provedores":{"claude":true,"novo":"x"}}"#,
        r#"{"v":1,"publicar":false,"claude":{"pasta_trabalho":null,"contas":[{"id":"claude","pasta":null}],"ignoradas":[]}}"#,
        r#"{"v":1,"publicar":false,"remotos":[{"nome":"x","sistema":"linux","tentativas":[["-p","22"]],"acordar":null}]}"#,
        "{\n  \"v\": 1,\n  \"publicar\": false\n}\n",
    ];

    #[test]
    fn servico_json_que_o_servico_recusa_segue_o_estado_e_nao_o_publicar() {
        let p = Pasta::nova();
        let pastas = pastas(&p);
        // O serviço recusou o arquivo e roda nos padrões: marcador na canônica.
        estado(
            &pastas.telemetria,
            100,
            Some(true),
            "nexobar/0.8.0 (windows)",
        );
        for recusado in SERVICO_RECUSADO {
            servico(&pastas, recusado);
            assert_eq!(
                pastas.saida_conforme_servico(),
                pastas.telemetria,
                "{recusado}"
            );
        }
        for aceito in SERVICO_ACEITO {
            servico(&pastas, aceito);
            assert_eq!(pastas.saida_conforme_servico(), pastas.vivo, "{aceito}");
        }
    }

    #[test]
    fn com_os_dois_estados_vence_o_tique_mais_novo_e_o_empate_vai_a_privada() {
        let p = Pasta::nova();
        let pastas = pastas(&p);
        servico(&pastas, "{\"v\":1,");
        let produtor = "nexobar/0.8.0 (windows)";
        estado(&pastas.telemetria, 100, Some(true), produtor);
        estado(&pastas.vivo, 101, Some(false), produtor);
        assert_eq!(pastas.saida_conforme_servico(), pastas.vivo);
        estado(&pastas.telemetria, 102, Some(true), produtor);
        assert_eq!(pastas.saida_conforme_servico(), pastas.telemetria);
        estado(&pastas.telemetria, 101, Some(true), produtor);
        assert_eq!(pastas.saida_conforme_servico(), pastas.vivo);
    }

    #[test]
    fn estado_que_nao_condiz_com_a_pasta_nao_vale_como_marcador() {
        let p = Pasta::nova();
        let pastas = pastas(&p);
        servico(&pastas, "{\"v\":1,");
        let produtor = "nexobar/0.8.0 (windows)";
        // `publicar` true na privada, ou false na canônica: sobra de outra época.
        estado(&pastas.vivo, 500, Some(true), produtor);
        assert_eq!(pastas.saida_conforme_servico(), pastas.telemetria);
        let _ = fs::remove_file(pastas.vivo.join("estado.json"));
        estado(&pastas.telemetria, 500, Some(false), produtor);
        estado(&pastas.vivo, 1, Some(false), produtor);
        assert_eq!(pastas.saida_conforme_servico(), pastas.vivo);
        // Sem `produtor`, ou JSON quebrado: não vale.
        estado(&pastas.vivo, 600, Some(false), "");
        fs::write(pastas.telemetria.join("estado.json"), "{\"v\":1,").unwrap();
        assert_eq!(pastas.saida_conforme_servico(), pastas.telemetria);
        // Produtor antigo na canônica, sem a chave `publicar`, vale.
        estado(&pastas.telemetria, 5, None, "nexobar-windows/0.7.0");
        assert_eq!(pastas.saida_conforme_servico(), pastas.telemetria);
    }
}
