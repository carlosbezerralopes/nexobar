//! `sessoes` por conta: a contagem do Claude, do Codex, do Kiro e do Antigravity sobre processos
//! e pastas sintéticos, a classificação por argumentos, a lista do Windows, o `/proc` sintético
//! e o `ia.json` diante do motor e do conferidor do contrato.
//!
//! Todo texto de prompt, nome de pasta e caminho dos arquivos sintéticos leva a marca `private`:
//! nenhum resultado pode conter essa marca.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use nexobar_armazem::pastas::{Pastas, So};
use nexobar_contrato::conta::chave_conta;
use nexobar_ia::claude_atividade::ClaudeComAtividade;
use nexobar_ia::clientes::{Cliente, ProvedorCli};
use nexobar_ia::contagem::{
    CacheCodex, ClasseConversa, ClienteContado, ContaClaude, EntradaCodex, EstadoClaude,
    PapelCodex, classe_da_session_meta, papel_codex, primeiro_posicional, sessoes_claude,
    sessoes_cli, sessoes_codex,
};
use nexobar_ia::contas::{AmbienteDesktop, candidatos_do_desktop, identidade_do_desktop};
use nexobar_ia::localizar::LocalizadorFixo;
use nexobar_ia::sessoes::{
    Proc, Processos, ProcessosFixos, SCRIPT_CIM, completar_com_proc, contar_claude,
    dividir_linha_windows, e_coleta, e_sessao_claude, interpretar_cim, interpretar_ps, mapa_de,
};
use nexobar_motor::relogio::Falso;
use nexobar_motor::sintetico::{ProvedorSintetico, SensoresSinteticos};
use nexobar_motor::{
    ContaAlvo, Dependencias, Execucao, Falha, Identidade, LeituraIa, Motor, Provedor,
};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, UNIX_EPOCH};

const AGORA: i64 = 1_792_584_000;
const SERVICO: u32 = 4_000_000;

struct Pasta(PathBuf);

impl Pasta {
    fn nova() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "nexobar-ia-contagem-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn escrever(&self, relativo: &str, texto: &str, mtime: i64) -> PathBuf {
        let caminho = self.0.join(relativo);
        fs::create_dir_all(caminho.parent().unwrap()).unwrap();
        fs::write(&caminho, texto).unwrap();
        let f = fs::OpenOptions::new().write(true).open(&caminho).unwrap();
        f.set_modified(UNIX_EPOCH + Duration::from_secs(u64::try_from(mtime).unwrap()))
            .unwrap();
        caminho
    }
}

impl Drop for Pasta {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| (*s).to_string()).collect()
}

/// Processo do usuário, com argumentos exatos (como no Linux).
fn proc_(pid: u32, exe: &str, a: &[&str], inicio: i64) -> Proc {
    Proc {
        inicio: Some(inicio),
        meu: Some(true),
        argumentos: Some(args(a)),
        ..Proc::simples(pid, exe)
    }
}

fn filho_de(mut p: Proc, pai: u32) -> Proc {
    p.pai = Some(pai);
    p
}

// ---- argumentos ----

#[test]
fn primeiro_posicional_pula_opcoes_com_valor_e_respeita_igual_e_traco_traco() {
    let com = ["-c", "--model"];
    let pos = |a: &[&str]| primeiro_posicional(&args(a), &com).map(str::to_string);
    assert_eq!(pos(&[]), None);
    assert_eq!(pos(&["app-server"]), Some("app-server".into()));
    assert_eq!(pos(&["-c", "a b", "app-server"]), Some("app-server".into()));
    assert_eq!(pos(&["--model=x", "exec"]), Some("exec".into()));
    assert_eq!(pos(&["--model", "x", "exec"]), Some("exec".into()));
    assert_eq!(pos(&["--flag", "exec"]), Some("exec".into()));
    assert_eq!(pos(&["--", "exec"]), Some("exec".into()));
    assert_eq!(pos(&["-x", "--", "-y"]), Some("-y".into()));
    assert_eq!(pos(&["--"]), None);
    assert_eq!(pos(&["-c"]), None);
    assert_eq!(pos(&["-", "x"]), Some("-".into()));
}

#[test]
fn papel_do_codex_pelos_subcomandos_e_opcoes() {
    let papel = |a: &[&str]| papel_codex(&args(a));
    assert_eq!(papel(&[]), PapelCodex::Terminal);
    for t in ["exec", "e", "review", "resume", "fork", "agents"] {
        assert_eq!(papel(&[t]), PapelCodex::Terminal, "{t}");
    }
    for s in [
        "app-server",
        "exec-server",
        "mcp-server",
        "mcp",
        "remote-control",
    ] {
        assert_eq!(papel(&[s]), PapelCodex::Servidor, "{s}");
    }
    for i in [
        "login",
        "logout",
        "plugin",
        "doctor",
        "cloud",
        "apply",
        "help",
        "completion",
    ] {
        assert_eq!(papel(&[i]), PapelCodex::Ignorado, "{i}");
    }
    assert_eq!(papel(&["-c", "a b", "app-server"]), PapelCodex::Servidor);
    assert_eq!(papel(&["-m", "gpt", "fix the bug"]), PapelCodex::Terminal);
    for a in [["-h"], ["--help"], ["-V"], ["--version"]] {
        assert_eq!(papel(&a), PapelCodex::Ignorado, "{a:?}");
    }
    assert_eq!(papel(&["--version", "exec"]), PapelCodex::Ignorado);
}

#[test]
fn classe_da_conversa_do_codex_pela_session_meta() {
    let meta = |payload: &str| format!(r#"{{"type":"session_meta","payload":{payload}}}"#);
    let c = |payload: &str| classe_da_session_meta(meta(payload).as_bytes());
    assert_eq!(
        c(r#"{"originator":"codex-tui","source":"vscode"}"#),
        ClasseConversa::Terminal
    );
    assert_eq!(
        c(r#"{"originator":"codex_exec","source":"exec"}"#),
        ClasseConversa::Terminal
    );
    assert_eq!(
        c(r#"{"originator":"codex_cli_rs"}"#),
        ClasseConversa::Terminal
    );
    assert_eq!(c(r#"{"source":"cli"}"#), ClasseConversa::Terminal);
    assert_eq!(c(r#"{"source":"exec"}"#), ClasseConversa::Terminal);
    assert_eq!(
        c(r#"{"originator":"codex-tui","source":{"subagent":{"x":1}},"thread_source":"subagent"}"#),
        ClasseConversa::Subagente
    );
    assert_eq!(
        c(r#"{"thread_source":"subagent"}"#),
        ClasseConversa::Subagente
    );
    assert_eq!(
        c(r#"{"originator":"Codex Desktop","source":"vscode"}"#),
        ClasseConversa::Servidor
    );
    assert_eq!(c("{}"), ClasseConversa::Servidor);
    // ilegível, vazio ou de outro tipo vale como servidor
    assert_eq!(
        classe_da_session_meta(b"nao e json"),
        ClasseConversa::Servidor
    );
    assert_eq!(classe_da_session_meta(b""), ClasseConversa::Servidor);
    assert_eq!(
        classe_da_session_meta(br#"{"type":"event_msg","payload":{"originator":"codex-tui"}}"#),
        ClasseConversa::Servidor
    );
}

// ---- Debug, lista do Windows e árvore de processos ----

#[test]
fn debug_do_proc_nao_leva_linha_argumentos_nem_imagem() {
    let p = Proc {
        imagem: Some(r"C:\Users\private-user\claude.exe".into()),
        argumentos: Some(args(&["private-prompt-fixture"])),
        ..Proc::simples(7, "/home/private-user/bin/claude private-prompt-fixture")
    };
    let texto = format!("{p:?}");
    assert!(!texto.to_lowercase().contains("private"), "{texto}");
    assert!(texto.contains("claude") && texto.contains('7'), "{texto}");
    // a lista inteira também
    let lista = format!("{:?}", ProcessosFixos(vec![p]));
    assert!(!lista.to_lowercase().contains("private"), "{lista}");
}

#[test]
fn linha_de_comando_do_windows_separa_como_o_command_line_to_argv() {
    let d = |t: &str| dividir_linha_windows(t);
    assert_eq!(
        d(r#""C:\Program Files\x\claude.exe" --resume "a b" c\"d "e\\" f\\g"#),
        [
            r"C:\Program Files\x\claude.exe",
            "--resume",
            "a b",
            "c\"d",
            r"e\",
            r"f\\g"
        ]
    );
    // o programa sem aspas vai até o espaço, e barra invertida não escapa nada nele
    assert_eq!(
        d(r"C:\x\agy.exe  acp --worker"),
        [r"C:\x\agy.exe", "acp", "--worker"]
    );
    assert_eq!(
        d(r#"codex.exe -c "a b" app-server"#),
        ["codex.exe", "-c", "a b", "app-server"]
    );
    assert_eq!(d(r#"x "" y"#), ["x", "", "y"]);
    assert_eq!(d(r#"x "a ""b"" c""#), ["x", "a \"b\" c"]);
    assert_eq!(d("   "), Vec::<String>::new());
    assert_eq!(d("so.exe"), ["so.exe"]);
}

/// Linha do script do Windows: `pid, nome, início em ms, caminho, pai, linha de comando`.
fn cim(pid: u32, nome: &str, pai: u32, comando: &str) -> String {
    let caminho = if comando.is_empty() {
        String::new()
    } else {
        format!(r"C:\x\{nome}")
    };
    format!("{pid}\t{nome}\t1797289575000\t{caminho}\t{pai}\t{comando}\r\n")
}

#[test]
fn lista_do_windows_marca_meu_so_com_linha_legivel_e_separa_argumentos() {
    let saida = [
        cim(
            10,
            "claude.exe",
            4000,
            r#""C:\x\claude.exe" "fix remote-control""#,
        ),
        cim(
            11,
            "claude.exe",
            4000,
            r#""C:\x\claude.exe" remote-control --port 1"#,
        ),
        // elevado do mesmo usuário (ou de outro): sem caminho nem linha de comando
        cim(12, "claude.exe", 4000, ""),
        // não candidato: nunca leva linha de comando
        cim(
            13,
            "node.exe",
            4000,
            r#""C:\x\node.exe" private-prompt-fixture"#,
        ),
        // o Desktop tem outro nome (maiúscula): não é candidato
        cim(14, "Claude.exe", 4000, r#""C:\x\Claude.exe" --x"#),
        "15\tcodex.exe\t1797289575000\t\t4000\r\n".to_string(),
    ]
    .concat();
    let procs = interpretar_cim(&saida);
    assert_eq!(procs.len(), 6);
    assert_eq!(procs[0].meu, Some(true));
    assert_eq!(procs[0].argumentos, Some(args(&["fix remote-control"])));
    assert_eq!(
        procs[1].argumentos,
        Some(args(&["remote-control", "--port", "1"]))
    );
    assert_eq!(procs[2].meu, None);
    assert_eq!(procs[2].argumentos, None);
    assert!(procs[3].meu.is_none() && procs[3].argumentos.is_none());
    assert!(procs[4].meu.is_none() && procs[4].argumentos.is_none());
    assert_eq!(procs[5].meu, None);
    // prompt com a palavra não descarta a sessão; `claude remote-control` de verdade descarta
    assert!(e_sessao_claude(&procs[0]));
    assert!(!e_sessao_claude(&procs[1]));
    // o elevado conta no `claude_sessoes` (como antes); o app Desktop e o node não
    assert_eq!(contar_claude(&procs), 2);
    assert_eq!(procs[0].pai, Some(4000));
}

#[test]
fn proc_sintetico_completa_argumentos_conteiner_e_marca_de_coleta() {
    let p = Pasta::nova();
    let escrever = |pid: u32, cmdline: &[&str], status: &str, ambiente: &[&str]| {
        let b = format!("proc/{pid}");
        p.escrever(&format!("{b}/cmdline"), &(cmdline.join("\0") + "\0"), AGORA);
        p.escrever(&format!("{b}/status"), status, AGORA);
        p.escrever(
            &format!("{b}/environ"),
            &(ambiente.join("\0") + "\0"),
            AGORA,
        );
    };
    let raiz = p.0.join("proc");
    escrever(
        10,
        &["claude", "-c", "fix remote-control", "--x"],
        "Name:\tclaude\nNSpid:\t10\n",
        &["HOME=/home/private-user"],
    );
    escrever(11, &["claude"], "Name:\tclaude\nNSpid:\t11\t1\n", &[]);
    escrever(
        12,
        &["claude"],
        "NSpid:\t12\n",
        &["A=1", "IA_CONTAS_COLETA=1"],
    );
    let mut p10 = proc_(10, "claude", &[], AGORA);
    p10.argumentos = None;
    completar_com_proc(&raiz, &mut p10);
    assert_eq!(
        p10.argumentos,
        Some(args(&["-c", "fix remote-control", "--x"]))
    );
    assert_eq!(p10.meu, Some(true));
    assert!(!p10.coleta);
    // pid namespace filho: contêiner com o MESMO uid
    let mut p11 = proc_(11, "claude", &[], AGORA);
    completar_com_proc(&raiz, &mut p11);
    assert_eq!(p11.meu, Some(false));
    assert!(!e_sessao_claude(&p11));
    // marca de coleta em qualquer candidato, não só no claude
    let mut p12 = proc_(12, "kiro-cli", &[], AGORA);
    completar_com_proc(&raiz, &mut p12);
    assert!(p12.coleta);
    // processo que sumiu: nada muda
    let mut p13 = proc_(13, "claude", &["a"], AGORA);
    completar_com_proc(&raiz, &mut p13);
    assert_eq!(
        (p13.meu, p13.argumentos.clone(), p13.coleta),
        (Some(true), Some(args(&["a"])), false)
    );
}

#[test]
fn coleta_pela_marca_pelo_servico_e_por_ancestral_nexobar() {
    let inicio = AGORA - 100;
    let claude = |pid: u32, pai: u32, ini: i64| filho_de(proc_(pid, "claude", &[], ini), pai);
    let nexobar = |pid: u32, pai: u32, ini: i64| {
        filho_de(
            proc_(
                pid,
                "/Applications/NexoBar.app/Contents/MacOS/NexoBar",
                &[],
                ini,
            ),
            pai,
        )
    };
    let coleta = |procs: &[Proc], pid: u32| {
        let m = mapa_de(procs);
        e_coleta(procs.iter().find(|p| p.pid == pid).unwrap(), &m, SERVICO)
    };
    // filho direto do serviço
    assert!(coleta(&[claude(10, SERVICO, inicio)], 10));
    // neto de um processo `nexobar*`
    let arvore = [
        nexobar(5, 1, inicio - 50),
        proc_(6, "node", &[], inicio - 40),
        claude(10, 6, inicio),
    ];
    let mut arvore = arvore.to_vec();
    arvore[1].pai = Some(5);
    assert!(coleta(&arvore, 10));
    // sem ancestral nexobar: sessão do usuário
    let livre = [proc_(5, "bash", &[], inicio - 50), claude(10, 5, inicio)];
    assert!(!coleta(&livre, 10));
    // pid do pai reciclado: o "nexobar" começou depois do filho, então não é o pai de verdade
    let reciclado = [nexobar(5, 1, inicio + 30), claude(10, 5, inicio)];
    assert!(!coleta(&reciclado, 10));
    // laço na árvore não trava
    let mut laco = [claude(10, 11, inicio), claude(11, 10, inicio)];
    laco[0].inicio = None;
    laco[1].inicio = None;
    assert!(!coleta(&laco, 10));
    // marca de ambiente
    let mut marcado = claude(10, 1, inicio);
    marcado.coleta = true;
    assert!(coleta(&[marcado], 10));
    // o limite de 32 níveis: o nexobar está no 40.º
    let mut cadeia = vec![nexobar(1, 0, 1)];
    for i in 2..=40_u32 {
        cadeia.push(filho_de(proc_(i, "bash", &[], i64::from(i)), i - 1));
    }
    cadeia.push(filho_de(proc_(100, "claude", &[], 500), 40));
    assert!(!coleta(&cadeia, 100));
}

// ---- Claude ----

const INICIO: i64 = AGORA - 500;

/// Arquivo de sessão do Claude em `<pasta>/sessions/<nome>.json`.
fn sessao(p: &Pasta, pasta: &str, nome: &str, pid: u32, iniciou_ms: i64, extra: &str) {
    let json = format!(
        r#"{{"pid":{pid},"cwd":"/home/private-user/private-project","status":"busy","startedAt":{iniciou_ms},"prompt":"private-prompt-fixture"{extra}}}"#
    );
    p.escrever(&format!("{pasta}/sessions/{nome}.json"), &json, AGORA - 3);
}

/// `startedAt` 1 s depois do início, como o Claude grava.
fn sessao_ok(p: &Pasta, pasta: &str, pid: u32, extra: &str) {
    sessao(p, pasta, &pid.to_string(), pid, (INICIO + 1) * 1000, extra);
}

fn claude(pid: u32) -> Proc {
    proc_(pid, "/usr/bin/claude", &["--resume"], INICIO)
}

fn conta(p: &Pasta, id: &str, pasta: &str, chave: Option<&str>) -> ContaClaude {
    ContaClaude {
        id: id.into(),
        pasta: p.0.join(pasta),
        chave: chave.map(str::to_string),
    }
}

fn estado(contas: Vec<ContaClaude>) -> EstadoClaude {
    EstadoClaude {
        contas,
        ..EstadoClaude::default()
    }
}

fn mapa_de_contagem(r: Vec<(String, i64)>) -> std::collections::BTreeMap<String, i64> {
    r.into_iter().collect()
}

fn uma(p: &Pasta) -> EstadoClaude {
    estado(vec![conta(p, "claude", "a", Some("k1"))])
}

fn n(r: Vec<(String, i64)>, id: &str) -> Option<i64> {
    mapa_de_contagem(r).get(id).copied()
}

#[test]
fn claude_sem_sessao_e_zero_e_lista_vazia_e_ausente() {
    let p = Pasta::nova();
    fs::create_dir_all(p.0.join("a/sessions")).unwrap();
    assert_eq!(
        n(
            sessoes_claude(&uma(&p), &[Proc::simples(1, "bash")]),
            "claude"
        ),
        Some(0)
    );
    // lista de processos vazia = falha da lista = ausente
    assert_eq!(n(sessoes_claude(&uma(&p), &[]), "claude"), None);
    // pasta `sessions` inexistente: 0 se nenhum claude vivo; ausente se há sessão do usuário viva
    let p = Pasta::nova();
    assert_eq!(
        n(
            sessoes_claude(&uma(&p), &[Proc::simples(1, "bash")]),
            "claude"
        ),
        Some(0)
    );
    assert_eq!(n(sessoes_claude(&uma(&p), &[claude(10)]), "claude"), None);
    // a coleta e o `remote-control` não são sessão do usuário
    let mut coleta = claude(10);
    coleta.coleta = true;
    assert_eq!(
        n(
            sessoes_claude(
                &uma(&p),
                &[coleta, proc_(11, "claude", &["remote-control"], INICIO)]
            ),
            "claude"
        ),
        Some(0)
    );
}

#[test]
fn claude_conta_sessao_viva_status_desconhecido_e_start_ate_3_4_s_depois() {
    let p = Pasta::nova();
    sessao_ok(&p, "a", 10, "");
    // status desconhecido ou ausente é sessão aberta
    p.escrever(
        "a/sessions/11.json",
        &format!(
            r#"{{"pid":11,"cwd":"/x","status":"qualquer-coisa","startedAt":{}}}"#,
            (INICIO + 1) * 1000
        ),
        AGORA,
    );
    p.escrever(
        "a/sessions/12.json",
        &format!(
            r#"{{"pid":12,"cwd":"/x","startedAt":{}}}"#,
            (INICIO + 1) * 1000
        ),
        AGORA,
    );
    // 3,4 s depois do início do processo: a tolerância antiga de 3 s perdia esta
    sessao(&p, "a", "13", 13, INICIO * 1000 + 3400, "");
    // 2 s antes do início ainda vale (o `ps` arredonda); 5 s antes não
    sessao(&p, "a", "14", 14, INICIO * 1000 - 2000, "");
    sessao(&p, "a", "15", 15, INICIO * 1000 - 5000, "");
    let procs: Vec<Proc> = (10..=15).map(claude).collect();
    assert_eq!(n(sessoes_claude(&uma(&p), &procs), "claude"), Some(5));
    // `idle` também conta, e o limite do lado positivo é 60 s
    sessao(&p, "a", "16", 16, INICIO * 1000 + 61_000, "");
    sessao(&p, "a", "17", 17, INICIO * 1000 + 59_000, "");
    let procs: Vec<Proc> = (10..=17).map(claude).collect();
    assert_eq!(n(sessoes_claude(&uma(&p), &procs), "claude"), Some(6));
}

#[test]
fn claude_pid_reciclado_e_contagem_sem_inicio_do_processo() {
    let p = Pasta::nova();
    sessao_ok(&p, "a", 10, "");
    // o pid 10 hoje é outro processo, que começou depois do arquivo
    let mut novo = claude(10);
    novo.inicio = Some(INICIO + 300);
    assert_eq!(n(sessoes_claude(&uma(&p), &[novo]), "claude"), Some(0));
    // sem o início do processo a contagem não tem prova: ausente (a atividade segue pelo nome)
    let mut sem = claude(10);
    sem.inicio = None;
    assert_eq!(
        n(
            sessoes_claude(&uma(&p), std::slice::from_ref(&sem)),
            "claude"
        ),
        None
    );
    assert!(
        nexobar_ia::atividade::ler_claude(&p.0.join("a"), &[sem], AGORA).is_some(),
        "a atividade mantém a regra do nome"
    );
}

#[test]
fn claude_de_conteiner_com_outro_uid_ou_com_o_mesmo_uid_nao_conta() {
    let p = Pasta::nova();
    sessao_ok(&p, "a", 10, "");
    sessao_ok(&p, "a", 11, "");
    sessao_ok(&p, "a", 12, "");
    let mut outro_uid = claude(10);
    outro_uid.meu = Some(false);
    // mesmo uid, mas `NSpid` com dois números: `completar_com_proc` já pôs `meu = false`
    let mut mesmo_uid = claude(11);
    mesmo_uid.meu = Some(false);
    let normal = claude(12);
    assert_eq!(
        n(
            sessoes_claude(&uma(&p), &[outro_uid, mesmo_uid, normal.clone()]),
            "claude"
        ),
        Some(1)
    );
    // `meu` desconhecido (Windows elevado por SSH) conta: o arquivo está no perfil do usuário
    let mut elevado = normal;
    elevado.meu = None;
    assert_eq!(n(sessoes_claude(&uma(&p), &[elevado]), "claude"), Some(1));
}

#[test]
fn claude_coleta_por_ancestral_nexobar_e_pasta_da_coleta_nao_contam() {
    let p = Pasta::nova();
    sessao_ok(&p, "a", 10, "");
    sessao_ok(&p, "a", 11, "");
    p.escrever(
        "a/sessions/12.json",
        &format!(
            r#"{{"pid":12,"cwd":"/x/.ia-contas/claude","status":"busy","startedAt":{}}}"#,
            (INICIO + 1) * 1000
        ),
        AGORA,
    );
    let procs = vec![
        proc_(
            5,
            "/Applications/NexoBar.app/Contents/MacOS/NexoBar",
            &[],
            INICIO - 100,
        ),
        filho_de(claude(10), 5),
        filho_de(claude(11), 1),
        claude(12),
    ];
    assert_eq!(n(sessoes_claude(&uma(&p), &procs), "claude"), Some(1));
}

#[test]
fn claude_remote_control_so_como_primeiro_argumento() {
    // Linux: argv exato
    let prompt = proc_(1, "claude", &["--resume", "fix remote-control"], INICIO);
    let so_palavra = proc_(2, "claude", &["fix remote-control"], INICIO);
    let remoto = proc_(3, "claude", &["remote-control", "--port", "1"], INICIO);
    assert!(e_sessao_claude(&prompt) && e_sessao_claude(&so_palavra) && !e_sessao_claude(&remoto));
    // o teste antigo `claude --x remote-control` passa a contar (regra do app do Mac)
    assert!(e_sessao_claude(&Proc::simples(
        4,
        "claude --x remote-control"
    )));
    assert!(!e_sessao_claude(&Proc::simples(
        5,
        "claude remote-control --port 1"
    )));
    assert!(e_sessao_claude(&Proc::simples(
        6,
        "claude fix remote-control"
    )));
    // contagem: `claude remote-control` de verdade fica fora, o prompt não
    let p = Pasta::nova();
    sessao_ok(&p, "a", 1, "");
    sessao_ok(&p, "a", 2, "");
    sessao_ok(&p, "a", 3, "");
    // o arquivo do `remote-control` existe, mas ele é o servidor, não uma sessão: fica fora
    let procs = [prompt.clone(), so_palavra.clone(), remoto];
    assert_eq!(n(sessoes_claude(&uma(&p), &procs), "claude"), Some(2));
    // sem o `remote-control` vivo o arquivo dele não conta (pid morto)
    let procs = [prompt, so_palavra];
    assert_eq!(n(sessoes_claude(&uma(&p), &procs), "claude"), Some(2));
}

#[test]
fn claude_em_duas_pastas_e_conta_escondida_contam_uma_vez_na_dona() {
    let p = Pasta::nova();
    // a mesma sessão por duas pastas (junção, link): conta na primeira
    sessao_ok(&p, "a", 10, "");
    sessao_ok(&p, "b", 10, "");
    sessao_ok(&p, "b", 11, "");
    // conta escondida por identidade repetida: soma na dona
    sessao_ok(&p, "oculta", 12, "");
    let e = EstadoClaude {
        contas: vec![
            conta(&p, "claude", "a", Some("k1")),
            conta(&p, "claude:bbbbbbbb", "b", Some("k2")),
        ],
        escondidas: vec![("claude".into(), p.0.join("oculta"))],
        desktop: None,
    };
    let procs: Vec<Proc> = (10..=12).map(claude).collect();
    let r = mapa_de_contagem(sessoes_claude(&e, &procs));
    assert_eq!(r.get("claude"), Some(&2), "a e a escondida");
    assert_eq!(r.get("claude:bbbbbbbb"), Some(&1));
}

#[test]
fn claude_so_le_o_arquivo_de_pid_vivo_e_um_numerico_ilegivel_deixa_ausente() {
    let p = Pasta::nova();
    sessao_ok(&p, "a", 10, "");
    // pid fora da lista: nem é lido (conteúdo quebrado não atrapalha)
    p.escrever("a/sessions/999.json", "{ nao e json", AGORA);
    // nome não numérico continua sendo lido; quebrado é ignorado
    p.escrever("a/sessions/a.json", "{ nao e json", AGORA);
    p.escrever("a/sessions/leia.txt", "ignorado", AGORA);
    assert_eq!(
        n(sessoes_claude(&uma(&p), &[claude(10)]), "claude"),
        Some(1)
    );
    // nome não numérico válido conta (o pid vem de dentro)
    sessao(&p, "a", "b", 11, (INICIO + 1) * 1000, "");
    assert_eq!(
        n(
            sessoes_claude(&uma(&p), &[claude(10), claude(11)]),
            "claude"
        ),
        Some(2)
    );
    // arquivo de pid vivo quebrado: ausente, nunca 0
    p.escrever("a/sessions/11.json", "{ nao e json", AGORA);
    assert_eq!(
        n(
            sessoes_claude(&uma(&p), &[claude(10), claude(11)]),
            "claude"
        ),
        None
    );
    // arquivo de pid vivo grande demais: ausente
    p.escrever(
        "a/sessions/11.json",
        &format!(r#"{{"pid":11,"x":"{}"}}"#, "a".repeat(70_000)),
        AGORA,
    );
    assert_eq!(
        n(
            sessoes_claude(&uma(&p), &[claude(10), claude(11)]),
            "claude"
        ),
        None
    );
    // pid vivo sem início: sem prova, ausente
    sessao_ok(&p, "a", 11, "");
    let mut sem = claude(11);
    sem.inicio = None;
    assert_eq!(
        n(sessoes_claude(&uma(&p), &[claude(10), sem]), "claude"),
        None
    );
}

#[test]
fn claude_com_mais_arquivos_que_o_teto_ou_pasta_que_nao_e_pasta_fica_ausente() {
    let p = Pasta::nova();
    let procs: Vec<Proc> = (1..=101).map(claude).collect();
    for pid in 1..=101 {
        sessao_ok(&p, "a", pid, "");
    }
    // o teto vale depois do filtro por pid vivo: 101 vivos passam dele
    assert_eq!(n(sessoes_claude(&uma(&p), &procs), "claude"), None);
    assert_eq!(
        n(sessoes_claude(&uma(&p), &procs[..100]), "claude"),
        Some(100)
    );
    // `sessions` existe, mas é arquivo: erro que não é "não existe"
    let p = Pasta::nova();
    p.escrever("a/sessions", "arquivo", AGORA);
    assert_eq!(
        n(
            sessoes_claude(&uma(&p), &[Proc::simples(1, "bash")]),
            "claude"
        ),
        None
    );
}

#[cfg(unix)]
#[test]
fn claude_pasta_sem_permissao_fica_ausente() {
    use std::os::unix::fs::PermissionsExt;
    let p = Pasta::nova();
    sessao_ok(&p, "a", 10, "");
    let dir = p.0.join("a/sessions");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o000)).unwrap();
    let ilegivel = fs::read_dir(&dir).is_err();
    let r = n(sessoes_claude(&uma(&p), &[claude(10)]), "claude");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    if ilegivel {
        assert_eq!(r, None);
    }
}

fn desktop_sessao(p: &Pasta, pasta: &str, pid: u32) {
    sessao_ok(p, pasta, pid, r#","entrypoint":"claude-desktop""#);
}

#[test]
fn claude_desktop_e_terminal_na_mesma_conta_e_em_contas_diferentes() {
    let p = Pasta::nova();
    sessao_ok(&p, "a", 10, r#","entrypoint":"cli""#);
    desktop_sessao(&p, "b", 11);
    desktop_sessao(&p, "b", 12);
    sessao_ok(&p, "b", 13, "");
    let procs: Vec<Proc> = (10..=13).map(claude).collect();
    let contas = vec![
        conta(&p, "claude", "a", Some("k1")),
        conta(&p, "claude:bbbbbbbb", "b", Some("k2")),
    ];
    // o Desktop é da conta `a`: as duas sessões dele (que moram na pasta `b`) vão para ela
    let mut e = EstadoClaude {
        contas: contas.clone(),
        escondidas: vec![],
        desktop: Some("k1".into()),
    };
    let r = mapa_de_contagem(sessoes_claude(&e, &procs));
    assert_eq!((r["claude"], r["claude:bbbbbbbb"]), (3, 1));
    // o Desktop é da conta `b`
    e.desktop = Some("k2".into());
    let r = mapa_de_contagem(sessoes_claude(&e, &procs));
    assert_eq!((r["claude"], r["claude:bbbbbbbb"]), (1, 3));
    // identidade conhecida que não casa com nenhuma conta, todas com chave: nenhuma o recebe
    e.desktop = Some("k9".into());
    let r = mapa_de_contagem(sessoes_claude(&e, &procs));
    assert_eq!((r["claude"], r["claude:bbbbbbbb"]), (1, 1));
}

#[test]
fn claude_desktop_ambiguo_deixa_as_contas_do_claude_ausentes() {
    let p = Pasta::nova();
    sessao_ok(&p, "a", 10, "");
    desktop_sessao(&p, "b", 11);
    let procs: Vec<Proc> = (10..=11).map(claude).collect();
    let mut e = estado(vec![
        conta(&p, "claude", "a", Some("k1")),
        conta(&p, "claude:bbbbbbbb", "b", Some("k2")),
    ]);
    // identidade desconhecida, duas contas, sessão do Desktop viva: ausente nas duas
    assert!(sessoes_claude(&e, &procs).is_empty());
    // sem sessão do Desktop viva não há ambiguidade
    let r = mapa_de_contagem(sessoes_claude(&e, &procs[..1]));
    assert_eq!((r["claude"], r["claude:bbbbbbbb"]), (1, 0));
    // identidade que não casa e uma conta sem chave: ausente nas duas
    e.desktop = Some("k9".into());
    e.contas[1].chave = None;
    assert!(sessoes_claude(&e, &procs).is_empty());
    // com uma conta só, sem chave, a conta recebe a soma
    let um = estado(vec![conta(&p, "claude", "b", None)]);
    assert_eq!(n(sessoes_claude(&um, &procs), "claude"), Some(1));
    let mut um = estado(vec![conta(&p, "claude", "a", None)]);
    um.contas[0].pasta = p.0.join("a");
    desktop_sessao(&p, "a", 12);
    let procs: Vec<Proc> = (10..=12).map(claude).collect();
    assert_eq!(n(sessoes_claude(&um, &procs), "claude"), Some(2));
    // conta única com chave, identidade conhecida e diferente: o Desktop não é dela
    let mut unica = estado(vec![conta(&p, "claude", "a", Some("k1"))]);
    unica.desktop = Some("k9".into());
    assert_eq!(n(sessoes_claude(&unica, &procs), "claude"), Some(1));
}

#[test]
fn claude_segunda_conta_sem_pasta_sessions_vale_zero_se_os_claude_vivos_tem_arquivo() {
    let p = Pasta::nova();
    sessao_ok(&p, "a", 10, r#","entrypoint":"cli""#);
    let mut e = estado(vec![
        conta(&p, "claude", "a", Some("k1")),
        conta(&p, "claude:bbbbbbbb", "b", Some("k2")),
    ]);
    // terminal na principal; a segunda não tem a pasta
    let r = mapa_de_contagem(sessoes_claude(&e, &[claude(10)]));
    assert_eq!((r["claude"], r["claude:bbbbbbbb"]), (1, 0));
    // um `claude` vivo a mais, sem arquivo: a conta sem pasta fica ausente (o Desktop não é de
    // nenhuma delas, então a principal segue certa)
    e.desktop = Some("k9".into());
    let r = mapa_de_contagem(sessoes_claude(&e, &[claude(10), claude(11)]));
    assert_eq!(
        (r.get("claude"), r.get("claude:bbbbbbbb")),
        (Some(&1), None)
    );
    // com o Desktop de identidade conhecida na principal
    let p = Pasta::nova();
    desktop_sessao(&p, "a", 10);
    sessao_ok(&p, "a", 12, "");
    e.contas = vec![
        conta(&p, "claude", "a", Some("k1")),
        conta(&p, "claude:bbbbbbbb", "b", Some("k2")),
    ];
    e.desktop = Some("k1".into());
    let r = mapa_de_contagem(sessoes_claude(&e, &[claude(10), claude(12)]));
    assert_eq!((r["claude"], r["claude:bbbbbbbb"]), (2, 0));
    // com falha, a que recebe o Desktop também fica ausente (pode haver sessão dele não vista)
    assert!(sessoes_claude(&e, &[claude(10), claude(12), claude(13)]).is_empty());
}

#[test]
fn claude_pasta_ilegivel_deixa_ausente_a_dona_e_a_que_recebe_o_desktop() {
    let p = Pasta::nova();
    sessao_ok(&p, "a", 10, "");
    p.escrever("b/sessions", "arquivo", AGORA);
    let mut e = estado(vec![
        conta(&p, "claude", "a", Some("k1")),
        conta(&p, "claude:bbbbbbbb", "b", Some("k2")),
    ]);
    e.desktop = Some("k1".into());
    // a pasta `b` falhou: pode haver sessão do Desktop lá, então `a` também fica ausente
    assert!(sessoes_claude(&e, &[claude(10)]).is_empty());
    // o Desktop é de uma conta que não existe: `a` segue certa
    e.desktop = Some("k9".into());
    let r = mapa_de_contagem(sessoes_claude(&e, &[claude(10)]));
    assert_eq!(r.get("claude"), Some(&1));
    assert_eq!(r.get("claude:bbbbbbbb"), None);
}

// ---- identidade do Desktop ----

#[test]
fn identidade_do_desktop_le_so_a_conta_e_a_organizacao_e_prefere_o_mais_novo() {
    let p = Pasta::nova();
    let json = |uuid: &str, org: &str| {
        format!(
            r#"{{"lastKnownAccountUuid":"{uuid}","lastActiveOrgUuid":"{org}","oauth":{{"tokenCache":"private-token-fixture"}}}}"#
        )
    };
    let velho = p.escrever("claude_a/config.json", &json("u-1", "o-1"), AGORA - 100);
    let novo = p.escrever("claude_b/config.json", &json("u-2", "o-2"), AGORA - 10);
    let sem = p.escrever("claude_c/config.json", r#"{"outra":1}"#, AGORA);
    let quebrado = p.escrever("claude_d/config.json", "{ nao e json", AGORA);
    let esperado = |u: &str, o: &str| chave_conta(Some(u), Some(o), None);
    assert_eq!(
        identidade_do_desktop(std::slice::from_ref(&velho)),
        Some(esperado("u-1", "o-1"))
    );
    assert_eq!(
        identidade_do_desktop(&[
            velho,
            sem.clone(),
            quebrado,
            novo,
            p.0.join("nao-existe.json")
        ]),
        Some(esperado("u-2", "o-2")),
        "com mais de um válido, o de mtime maior"
    );
    assert_eq!(identidade_do_desktop(&[sem]), None);
    assert_eq!(identidade_do_desktop(&[]), None);
    // conta sem organização
    let so_conta = p.escrever(
        "claude_e/config.json",
        r#"{"lastKnownAccountUuid":"u-3"}"#,
        AGORA,
    );
    assert_eq!(
        identidade_do_desktop(&[so_conta]),
        Some(chave_conta(Some("u-3"), None, None))
    );
}

#[test]
fn candidatos_do_desktop_por_sistema() {
    let p = Pasta::nova();
    for d in ["claude_x", "claude_y", "outra"] {
        fs::create_dir_all(p.0.join("local/Claude-Data").join(d)).unwrap();
    }
    fs::create_dir_all(p.0.join("local/Packages/Claude_pkg")).unwrap();
    let ambiente = |so: &'static str| AmbienteDesktop {
        so,
        home: p.0.join("home"),
        local_app_data: Some(p.0.join("local")),
        app_data: Some(p.0.join("roaming")),
        xdg_config: None,
    };
    let win = candidatos_do_desktop(&ambiente("windows"));
    let fim = |c: &PathBuf| {
        c.strip_prefix(&p.0)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/")
    };
    let lista: Vec<String> = win.iter().map(fim).collect();
    assert_eq!(
        lista,
        [
            "local/Claude-Data/claude_x/config.json",
            "local/Claude-Data/claude_y/config.json",
            "roaming/Claude/config.json",
            "local/Packages/Claude_pkg/LocalCache/Roaming/Claude/config.json",
        ]
    );
    let mac = candidatos_do_desktop(&ambiente("macos"));
    assert_eq!(
        fim(&mac[0]),
        "home/Library/Application Support/Claude/config.json"
    );
    let linux = candidatos_do_desktop(&ambiente("linux"));
    assert_eq!(fim(&linux[0]), "home/.config/Claude/config.json");
    let mut com_xdg = ambiente("linux");
    com_xdg.xdg_config = Some(p.0.join("xdg"));
    assert_eq!(
        fim(&candidatos_do_desktop(&com_xdg)[0]),
        "xdg/Claude/config.json"
    );
}

// ---- Kiro e Antigravity ----

fn cli(c: ClienteContado, procs: &[Proc]) -> Option<i64> {
    sessoes_cli(c, procs, SERVICO)
}

#[test]
fn kiro_conta_conversa_e_acp_sem_filhos_nem_subcomandos_que_nao_abrem_sessao() {
    let k = |pid: u32, exe: &str, a: &[&str]| proc_(pid, exe, a, AGORA - 100);
    let kiro = ClienteContado::Kiro;
    // conversa sem subcomando e `chat`
    assert_eq!(
        cli(
            kiro,
            &[k(1, "kiro-cli", &[]), k(2, "kiro-cli", &["chat", "oi"])]
        ),
        Some(2)
    );
    assert_eq!(
        cli(kiro, &[k(1, "kiro-cli", &["--agent", "x", "chat"])]),
        Some(1)
    );
    assert_eq!(
        cli(kiro, &[k(1, "kiro-cli", &["acp", "--agent-engine", "v3"])]),
        Some(1)
    );
    // o lançador abre `kiro-cli-chat` como filho: conta uma vez só
    let pai = k(1, "kiro-cli", &[]);
    let filho = filho_de(k(2, "kiro-cli-chat", &["chat"]), 1);
    assert_eq!(cli(kiro, &[pai.clone(), filho]), Some(1));
    // e o `node` do Kiro nunca é candidato
    let node = filho_de(proc_(3, "node", &["/opt/kiro/x.js"], AGORA - 100), 1);
    assert_eq!(cli(kiro, &[pai, node]), Some(1));
    // `kiro-cli-term` não é sessão
    assert_eq!(cli(kiro, &[k(1, "kiro-cli-term", &[])]), Some(0));
    // não são sessão
    for a in [
        &["login"][..],
        &["whoami"],
        &["agent"],
        &["settings"],
        &["update"],
        &["chat", "--list-models"],
        &["chat", "-l"],
        &["chat", "--list-sessions"],
        &["chat", "-d", "abc"],
        &["chat", "--delete-session", "abc"],
        &["chat", "-h"],
        &["--help"],
        &["--version"],
        &["chat", "--agent-engine", "v2", "--no-interactive", "/usage"],
        &["acp", "--worker"],
    ] {
        assert_eq!(cli(kiro, &[k(1, "kiro-cli", a)]), Some(0), "{a:?}");
    }
    // a coleta do serviço (filho do `nexobar`) e o contêiner ficam de fora
    let nexobar = proc_(9, "/usr/local/bin/nexobar", &[], AGORA - 500);
    let coleta = filho_de(k(1, "kiro-cli", &["acp"]), 9);
    assert_eq!(cli(kiro, &[nexobar, coleta]), Some(0));
    let mut conteiner = k(1, "kiro-cli", &[]);
    conteiner.meu = Some(false);
    assert_eq!(cli(kiro, &[conteiner]), Some(0));
    assert_eq!(cli(kiro, &[]), None);
}

#[test]
fn antigravity_conta_conversa_acp_e_agentview_sem_o_filho_worker() {
    let a = |pid: u32, ar: &[&str]| proc_(pid, "agy", ar, AGORA - 100);
    let agy = ClienteContado::Antigravity;
    assert_eq!(cli(agy, &[a(1, &[])]), Some(1));
    assert_eq!(
        cli(
            agy,
            &[a(1, &["-p", "oi"]), a(2, &["--prompt", "x"]), a(3, &["-i"])]
        ),
        Some(3)
    );
    assert_eq!(cli(agy, &[a(1, &["agentview"])]), Some(1));
    // `agy acp` abre o filho `agy acp --worker`
    let pai = a(1, &["acp"]);
    let filho = filho_de(a(2, &["acp", "--worker"]), 1);
    assert_eq!(cli(agy, &[pai, filho.clone()]), Some(1));
    // o filho sozinho (o pai saiu) também não conta: é `--worker`
    assert_eq!(cli(agy, &[filho]), Some(0));
    for sub in [
        "agent",
        "agents",
        "changelog",
        "conversations",
        "help",
        "install",
        "login",
        "logout",
        "mcp",
        "mic-serve",
        "models",
        "plugin",
        "plugins",
        "remote-control",
        "server",
        "update",
        "usage",
    ] {
        assert_eq!(cli(agy, &[a(1, &[sub])]), Some(0), "{sub}");
    }
    assert_eq!(cli(agy, &[a(1, &["login", "--status"])]), Some(0));
    assert_eq!(cli(agy, &[a(1, &["--print", "/usage"])]), Some(0));
    assert_eq!(cli(agy, &[a(1, &["--help"])]), Some(0));
    // a coleta do app NexoBar
    let nexobar = proc_(9, "NexoBar", &[], AGORA - 500);
    assert_eq!(
        cli(agy, &[nexobar, filho_de(a(1, &["--print", "oi"]), 9)]),
        Some(0)
    );
}

#[test]
fn processo_ilegivel_no_windows_deixa_kiro_e_antigravity_ausentes() {
    let mut elevado = proc_(1, "agy.exe", &[], AGORA - 100);
    elevado.meu = None;
    elevado.argumentos = None;
    assert_eq!(
        cli(ClienteContado::Antigravity, std::slice::from_ref(&elevado)),
        None
    );
    // o elevado que é filho de um `agy` legível é o filho dele: não muda o resultado
    let pai = proc_(2, "agy.exe", &[], AGORA - 200);
    let filho = filho_de(elevado.clone(), 2);
    assert_eq!(cli(ClienteContado::Antigravity, &[pai, filho]), Some(1));
    let mut k = elevado;
    k.linha = "kiro-cli.exe".into();
    assert_eq!(cli(ClienteContado::Kiro, &[k]), None);
    // processo de outro cliente não atrapalha
    let mut outro = proc_(1, "kiro-cli.exe", &[], AGORA - 100);
    outro.meu = None;
    assert_eq!(
        cli(
            ClienteContado::Antigravity,
            &[outro, proc_(2, "bash", &[], 1)]
        ),
        Some(0)
    );
}

// ---- Codex ----

fn codex(pid: u32, a: &[&str]) -> Proc {
    proc_(pid, "codex", a, AGORA - 3000)
}

fn meta(originator: &str, source: &str) -> String {
    format!(
        r#"{{"type":"session_meta","payload":{{"id":"x","cwd":"/home/private-user/private-project","originator":"{originator}","source":{source}}}}}"#
    )
}

fn evento(tipo: &str, ts: i64) -> String {
    format!(
        r#"{{"type":"event_msg","timestamp":"{}","payload":{{"type":"{tipo}"}}}}"#,
        Timestamp::from_second(ts).unwrap()
    )
}

fn pasta_do_dia(epoch: i64) -> String {
    let dt = TimeZone::UTC.to_datetime(Timestamp::from_second(epoch).unwrap());
    format!("{:04}/{:02}/{:02}", dt.year(), dt.month(), dt.day())
}

/// Conversa do Codex em `<home>/.codex/sessions/AAAA/MM/DD/rollout-<nome>.jsonl`.
fn rollout(p: &Pasta, nome: &str, linhas: &[String], mtime: i64) -> PathBuf {
    p.escrever(
        &format!(
            "home/.codex/sessions/{}/rollout-{nome}.jsonl",
            pasta_do_dia(AGORA)
        ),
        &linhas.join("\n"),
        mtime,
    )
}

fn entrada<'a>(home: &'a Path, procs: &'a [Proc], raiz: Option<&'a Path>) -> EntradaCodex<'a> {
    EntradaCodex {
        home,
        procs,
        raiz_proc: raiz,
        agora: AGORA,
        servico: SERVICO,
    }
}

fn conta_codex(p: &Pasta, procs: &[Proc], raiz: Option<&Path>) -> Option<i64> {
    let home = p.0.join("home");
    sessoes_codex(&entrada(&home, procs, raiz), &mut CacheCodex::default())
}

/// `<raiz>/<pid>/fd/<n>` como link para cada conversa aberta.
#[cfg(unix)]
fn abrir_fds(raiz: &Path, pid: u32, abertas: &[&Path]) {
    let fd = raiz.join(pid.to_string()).join("fd");
    let _ = fs::remove_dir_all(&fd);
    fs::create_dir_all(&fd).unwrap();
    for (i, alvo) in abertas.iter().enumerate() {
        std::os::unix::fs::symlink(alvo, fd.join((i + 3).to_string())).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn codex_com_proc_terminal_exec_daemon_sem_conversa_e_subcomandos_que_nao_abrem_sessao() {
    let p = Pasta::nova();
    let raiz = p.0.join("proc");
    // TUI, `codex exec`, prompt posicional: 3 terminais, cada um conta 1
    let procs = [
        codex(1, &[]),
        codex(2, &["exec", "x"]),
        codex(3, &["fix the bug"]),
    ];
    assert_eq!(conta_codex(&p, &procs, Some(&raiz)), Some(3));
    // não são sessão
    let nada = [
        codex(1, &["login"]),
        codex(2, &["--help"]),
        codex(3, &["plugin", "list"]),
        codex(4, &["--version"]),
    ];
    assert_eq!(conta_codex(&p, &nada, Some(&raiz)), Some(0));
    // `-c 'a b' app-server` é servidor; daemon com 0 conversas = 0
    let daemon = codex(5, &["-c", "a b", "app-server"]);
    abrir_fds(&raiz, 5, &[]);
    assert_eq!(
        conta_codex(&p, std::slice::from_ref(&daemon), Some(&raiz)),
        Some(0)
    );
    // contêiner e coleta: fora
    let mut outro = codex(6, &[]);
    outro.meu = Some(false);
    let mut coleta = codex(7, &["app-server"]);
    coleta.coleta = true;
    assert_eq!(conta_codex(&p, &[outro, coleta], Some(&raiz)), Some(0));
    assert_eq!(conta_codex(&p, &[], Some(&raiz)), None);
}

#[cfg(unix)]
#[test]
fn codex_com_proc_daemon_com_conversa_do_desktop_tui_ligado_ao_daemon_e_subagente() {
    let p = Pasta::nova();
    let raiz = p.0.join("proc");
    let desktop = p.escrever(
        "c/rollout-desktop.jsonl",
        &meta("Codex Desktop", r#""vscode""#),
        AGORA,
    );
    let desktop2 = p.escrever(
        "c/rollout-desktop2.jsonl",
        &meta("Codex Desktop", r#""vscode""#),
        AGORA,
    );
    // conversa de TUI ligada ao daemon (originator codex-tui, source vscode)
    let tui_no_daemon = p.escrever(
        "c/rollout-tui.jsonl",
        &meta("codex-tui", r#""vscode""#),
        AGORA,
    );
    let sub = p.escrever(
        "c/rollout-sub.jsonl",
        &meta("codex-tui", r#"{"subagent":{"parent":"x"}}"#),
        AGORA,
    );
    let ilegivel = p.escrever("c/rollout-ruim.jsonl", "nao e json", AGORA);
    let daemon = codex(5, &["app-server"]);
    abrir_fds(&raiz, 5, &[&desktop, &desktop2, &sub, &ilegivel]);
    // duas do desktop + uma ilegível (vale servidor); o subagente fica fora
    assert_eq!(
        conta_codex(&p, std::slice::from_ref(&daemon), Some(&raiz)),
        Some(3)
    );
    // o mesmo rollout aberto em dois servidores conta uma vez
    let daemon2 = codex(6, &["remote-control"]);
    abrir_fds(&raiz, 6, &[&desktop]);
    assert_eq!(
        conta_codex(&p, &[daemon.clone(), daemon2], Some(&raiz)),
        Some(3)
    );
    // TUI ligado ao daemon: T = 1 (sem rollout próprio aberto, T0 = 1) e Ct = 1: não conta duas vezes
    let tui = codex(7, &[]);
    abrir_fds(&raiz, 7, &[]);
    let daemon = codex(5, &["app-server"]);
    abrir_fds(&raiz, 5, &[&tui_no_daemon]);
    assert_eq!(
        conta_codex(&p, &[tui.clone(), daemon.clone()], Some(&raiz)),
        Some(1)
    );
    // dois TUIs ligados ao daemon, só uma conversa de terminal no daemon: 2
    let tui2 = codex(8, &[]);
    abrir_fds(&raiz, 8, &[]);
    assert_eq!(
        conta_codex(&p, &[tui.clone(), tui2, daemon.clone()], Some(&raiz)),
        Some(2)
    );
    // TUI com rollout próprio aberto (T0 = 0): a conversa de terminal do daemon é outra, soma
    let propria = p.escrever(
        "c/rollout-propria.jsonl",
        &meta("codex-tui", r#""cli""#),
        AGORA,
    );
    abrir_fds(&raiz, 7, &[&propria]);
    assert_eq!(conta_codex(&p, &[tui, daemon], Some(&raiz)), Some(2));
}

#[cfg(unix)]
#[test]
fn codex_com_proc_falha_de_leitura_num_servidor_e_ausente_e_processo_que_sumiu_se_ignora() {
    use std::os::unix::fs::PermissionsExt;
    let p = Pasta::nova();
    let raiz = p.0.join("proc");
    let conversa = p.escrever(
        "c/rollout-a.jsonl",
        &meta("Codex Desktop", r#""vscode""#),
        AGORA,
    );
    abrir_fds(&raiz, 5, &[&conversa]);
    let daemon = codex(5, &["app-server"]);
    // o servidor 6 sumiu entre a lista e a leitura: se ignora
    let sumiu = codex(6, &["app-server"]);
    assert_eq!(
        conta_codex(&p, &[daemon.clone(), sumiu], Some(&raiz)),
        Some(1)
    );
    // `fd` do servidor sem permissão: ausente
    let fd = raiz.join("5/fd");
    fs::set_permissions(&fd, fs::Permissions::from_mode(0o000)).unwrap();
    let ilegivel = fs::read_dir(&fd).is_err();
    let r = conta_codex(&p, std::slice::from_ref(&daemon), Some(&raiz));
    fs::set_permissions(&fd, fs::Permissions::from_mode(0o755)).unwrap();
    // num terminal, o mesmo erro (ou o sumiço) só o põe em T0 e não derruba a contagem:
    // T = 2, S = 1, T0 = 2, Ct = 0
    let tui = codex(7, &[]);
    abrir_fds(&raiz, 7, &[]);
    abrir_fds(&raiz, 9, &[&conversa]);
    fs::set_permissions(raiz.join("7/fd"), fs::Permissions::from_mode(0o000)).unwrap();
    let com_terminal = conta_codex(
        &p,
        &[tui, codex(8, &["exec"]), codex(9, &["app-server"])],
        Some(&raiz),
    );
    fs::set_permissions(raiz.join("7/fd"), fs::Permissions::from_mode(0o755)).unwrap();
    if ilegivel {
        assert_eq!(r, None);
        assert_eq!(com_terminal, Some(3));
    }
}

#[test]
fn codex_com_proc_processo_sem_dono_conhecido_deixa_ausente() {
    let p = Pasta::nova();
    let mut desconhecido = codex(1, &[]);
    desconhecido.meu = None;
    assert_eq!(
        conta_codex(&p, &[desconhecido], Some(&p.0.join("proc"))),
        None
    );
}

#[test]
fn codex_sem_proc_so_terminais_nao_le_arquivo_nenhum() {
    let p = Pasta::nova();
    // sem home nem pasta de sessões: a contagem só dos terminais não os lê
    let procs = [
        codex(1, &[]),
        codex(2, &["exec", "x"]),
        codex(3, &["login"]),
    ];
    assert_eq!(conta_codex(&p, &procs, None), Some(2));
    // `exec` terminado há pouco saiu da lista de processos: não conta
    assert_eq!(conta_codex(&p, &procs[..1], None), Some(1));
}

#[test]
fn codex_sem_proc_servidor_conta_turno_em_andamento_evento_recente_e_ignora_o_velho() {
    let p = Pasta::nova();
    let daemon = codex(5, &["app-server"]);
    let agora = AGORA;
    // turno em andamento (task_started), arquivo parado há mais de 10 min: conta
    rollout(
        &p,
        "andamento",
        &[
            meta("Codex Desktop", r#""vscode""#),
            evento("task_started", agora - 900),
        ],
        agora - 900,
    );
    // evento recente (arquivo mexido há 100 s), turno encerrado: conta pela janela
    rollout(
        &p,
        "recente",
        &[
            meta("Codex Desktop", r#""vscode""#),
            evento("task_complete", agora - 100),
        ],
        agora - 100,
    );
    // evento velho e turno encerrado: não conta
    rollout(
        &p,
        "velho",
        &[
            meta("Codex Desktop", r#""vscode""#),
            evento("task_complete", agora - 900),
        ],
        agora - 900,
    );
    // subagente: fora
    rollout(
        &p,
        "sub",
        &[
            meta("codex-tui", r#"{"subagent":{}}"#),
            evento("task_started", agora - 5),
        ],
        agora - 5,
    );
    assert_eq!(
        conta_codex(&p, std::slice::from_ref(&daemon), None),
        Some(2)
    );
    // conversa mais velha que o início do daemon (menos 2 s): outra execução, fora
    let p2 = Pasta::nova();
    rollout(
        &p2,
        "antes",
        &[
            meta("Codex Desktop", r#""vscode""#),
            evento("task_started", agora - 3100),
        ],
        agora - 3100,
    );
    assert_eq!(
        conta_codex(&p2, std::slice::from_ref(&daemon), None),
        Some(0)
    );
    rollout(
        &p2,
        "limite",
        &[
            meta("Codex Desktop", r#""vscode""#),
            evento("task_started", agora - 3001),
        ],
        agora - 3002,
    );
    assert_eq!(
        conta_codex(&p2, &[daemon], None),
        Some(1),
        "início do daemon menos 2 s ainda vale"
    );
}

#[test]
fn codex_sem_proc_tui_ligado_ao_daemon_nao_conta_duas_vezes() {
    let p = Pasta::nova();
    let daemon = codex(5, &["app-server"]);
    let tui = codex(7, &[]);
    // conversa do TUI no daemon, turno em andamento e recente: Ct = 1, T = 1, extra = 0
    rollout(
        &p,
        "tui",
        &[
            meta("codex-tui", r#""vscode""#),
            evento("task_started", agora_menos(30)),
        ],
        agora_menos(30),
    );
    assert_eq!(
        conta_codex(&p, &[tui.clone(), daemon.clone()], None),
        Some(1)
    );
    // dois TUIs, uma só conversa de terminal no daemon: extra = 0, total 2
    assert_eq!(
        conta_codex(&p, &[tui.clone(), codex(8, &[]), daemon.clone()], None),
        Some(2)
    );
    // sem TUI vivo, a conversa de terminal em andamento no daemon conta como extra
    assert_eq!(
        conta_codex(&p, std::slice::from_ref(&daemon), None),
        Some(1)
    );
    // turno encerrado: o terminal da conversa não conta como extra
    rollout(
        &p,
        "tui",
        &[
            meta("codex-tui", r#""vscode""#),
            evento("task_complete", agora_menos(20)),
        ],
        agora_menos(20),
    );
    assert_eq!(conta_codex(&p, &[daemon], None), Some(0));
}

fn agora_menos(s: i64) -> i64 {
    AGORA - s
}

#[test]
fn codex_sem_proc_processo_ilegivel_com_e_sem_turno_em_andamento() {
    let p = Pasta::nova();
    let mut ilegivel = codex(5, &["app-server"]);
    ilegivel.meu = None;
    ilegivel.argumentos = None;
    // sem nenhuma conversa que conte: não dá para saber o que o processo é
    assert_eq!(conta_codex(&p, std::slice::from_ref(&ilegivel), None), None);
    rollout(
        &p,
        "velha",
        &[
            meta("Codex Desktop", r#""vscode""#),
            evento("task_complete", AGORA - 900),
        ],
        AGORA - 900,
    );
    assert_eq!(conta_codex(&p, std::slice::from_ref(&ilegivel), None), None);
    // com turno em andamento, conta
    rollout(
        &p,
        "andando",
        &[
            meta("Codex Desktop", r#""vscode""#),
            evento("task_started", AGORA - 800),
        ],
        AGORA - 800,
    );
    assert_eq!(
        conta_codex(&p, std::slice::from_ref(&ilegivel), None),
        Some(1)
    );
    // sem o início do processo não há limite de mtime: ausente
    let mut sem_inicio = ilegivel;
    sem_inicio.inicio = None;
    assert_eq!(conta_codex(&p, &[sem_inicio], None), None);
}

#[test]
fn codex_sem_proc_cache_guarda_classe_e_turno_e_recarrega_quando_o_arquivo_muda() {
    let p = Pasta::nova();
    let daemon = codex(5, &["app-server"]);
    let arquivo = rollout(
        &p,
        "a",
        &[
            meta("Codex Desktop", r#""vscode""#),
            evento("task_started", AGORA - 900),
        ],
        AGORA - 900,
    );
    let mut cache = CacheCodex::default();
    let home = p.0.join("home");
    let e = entrada(&home, std::slice::from_ref(&daemon), None);
    assert_eq!(sessoes_codex(&e, &mut cache), Some(1));
    // o turno termina: o tamanho e o mtime mudam, e o cache relê a cauda
    let mut dados = fs::read_to_string(&arquivo).unwrap();
    dados.push('\n');
    dados.push_str(&evento("task_complete", AGORA - 800));
    p.escrever(
        &format!(
            "home/.codex/sessions/{}/rollout-a.jsonl",
            pasta_do_dia(AGORA)
        ),
        &dados,
        AGORA - 800,
    );
    assert_eq!(sessoes_codex(&e, &mut cache), Some(0));
}

// ---- ProvedorCli ----

#[test]
fn provedores_reais_contam_pelo_cache_de_processos_e_copilot_fica_ausente() {
    let p = Pasta::nova();
    let procs: Arc<dyn Processos> = Arc::new(ProcessosFixos(vec![
        codex(1, &[]),
        proc_(2, "kiro-cli", &["chat"], AGORA - 100),
        proc_(3, "agy", &[], AGORA - 100),
    ]));
    let novo = |c: Cliente| {
        ProvedorCli::novo(c, Arc::new(LocalizadorFixo::vazio()))
            .com_atividade(p.0.join("home"), Arc::clone(&procs))
            .com_raiz_proc(None)
    };
    assert_eq!(
        novo(Cliente::Codex).sessoes(AGORA),
        vec![("codex".to_string(), 1)]
    );
    assert_eq!(
        novo(Cliente::Kiro).sessoes(AGORA),
        vec![("kiro".to_string(), 1)]
    );
    assert_eq!(
        novo(Cliente::Antigravity).sessoes(AGORA),
        vec![("antigravity".to_string(), 1)]
    );
    assert!(novo(Cliente::Copilot).sessoes(AGORA).is_empty());
    // sem a lista de processos (coleta que falhou), tudo ausente
    let vazia: Arc<dyn Processos> = Arc::new(ProcessosFixos(vec![]));
    let sem = ProvedorCli::novo(Cliente::Kiro, Arc::new(LocalizadorFixo::vazio()))
        .com_atividade(p.0.join("home"), vazia);
    assert!(sem.sessoes(AGORA).is_empty());
    // sem `com_atividade`, o provedor não informa
    let cru = ProvedorCli::novo(Cliente::Kiro, Arc::new(LocalizadorFixo::vazio()));
    assert!(cru.sessoes(AGORA).is_empty());
}

#[test]
fn decorador_do_claude_conta_as_contas_que_contas_ofereceu() {
    let p = Pasta::nova();
    let home = p.0.join("home");
    sessao_ok(&p, "home/.claude", 10, r#","entrypoint":"cli""#);
    desktop_sessao(&p, "home/.claude", 11);
    let procs: Arc<dyn Processos> = Arc::new(ProcessosFixos(vec![claude(10), claude(11)]));
    let dec = ClaudeComAtividade::novo(
        Arc::new(ProvedorSintetico::novo(
            "claude",
            vec![ContaAlvo {
                id: "claude".into(),
                rotulo: Some("Claude".into()),
                principal: true,
            }],
        )),
        home,
        Vec::new(),
        Vec::new(),
        procs,
    );
    // antes de `contas()` não há conta conhecida
    assert!(dec.sessoes(AGORA).is_empty());
    let cfg = nexobar_contrato::Servico::default();
    assert_eq!(dec.contas(&cfg).len(), 1);
    // uma conta só e identidade do Desktop desconhecida: ela recebe a soma
    assert_eq!(dec.sessoes(AGORA), vec![("claude".to_string(), 2)]);
}

// ---- motor, contrato e conferidor ----

/// Provedor que devolve contagens fixas, boas ou fora do contrato, e pode falhar na consulta.
#[derive(Debug)]
struct ComSessoes {
    base: ProvedorSintetico,
    contagem: Vec<(String, i64)>,
    consulta_falha: bool,
    panico: bool,
}

impl Provedor for ComSessoes {
    fn cliente(&self) -> &str {
        self.base.cliente()
    }
    fn contas(&self, cfg: &nexobar_contrato::Servico) -> Vec<ContaAlvo> {
        self.base.contas(cfg)
    }
    fn consultar(&self, conta: &ContaAlvo, agora: i64) -> Result<LeituraIa, Falha> {
        if self.consulta_falha {
            return Err(Falha::indisponivel("indisponível"));
        }
        self.base.consultar(conta, agora)
    }
    fn sessoes(&self, _agora: i64) -> Vec<(String, i64)> {
        assert!(!self.panico, "falha de teste do provedor");
        self.contagem.clone()
    }
}

fn com(contagem: &[(&str, i64)]) -> ComSessoes {
    ComSessoes {
        base: ProvedorSintetico::claude(),
        contagem: contagem
            .iter()
            .map(|(i, n)| ((*i).to_string(), *n))
            .collect(),
        consulta_falha: false,
        panico: false,
    }
}

fn ia_apos_dois_passos(
    raiz: &Path,
    provedor: Arc<dyn Provedor>,
    relogio: &Arc<Falso>,
) -> (Value, PathBuf) {
    let pastas = Pastas {
        telemetria: raiz.join("tel"),
        vivo: raiz.join("vivo"),
        config: raiz.join("cfg"),
    };
    fs::create_dir_all(&pastas.config).unwrap();
    fs::write(pastas.config.join("servico.json"), r#"{"v":1}"#).unwrap();
    let tel = pastas.telemetria.clone();
    let cfg = pastas.config.join("servico.json");
    let deps = Dependencias {
        relogio: relogio.clone(),
        sensores: Box::new(SensoresSinteticos::novo()),
        provedores: vec![provedor],
    };
    let ident = Identidade {
        host: "host-sintetico".into(),
        produtor: "nexobar/0.0.0 (teste)".into(),
        so: So::ATUAL,
    };
    let mut motor = Motor::abrir(pastas, ident, deps, Execucao::Sincrona).unwrap();
    motor.passo();
    relogio.avancar(1);
    motor.passo();
    drop(motor);
    (
        serde_json::from_slice(&fs::read(tel.join("ia.json")).unwrap()).unwrap(),
        cfg,
    )
}

fn ids_do_claude() -> Vec<String> {
    ProvedorSintetico::claude()
        .contas(&nexobar_contrato::Servico::default())
        .into_iter()
        .map(|c| c.id)
        .collect()
}

#[test]
fn motor_grava_omite_descarta_negativo_e_id_desconhecido_e_nao_ressuscita() {
    let ids = ids_do_claude();
    let p = Pasta::nova();
    let relogio = Arc::new(Falso::novo(AGORA));
    // 0 e 3 gravados; id desconhecido descartado
    let (ia, _) = ia_apos_dois_passos(
        &p.0,
        Arc::new(com(&[(&ids[0], 3), (&ids[1], 0), ("claude:ffffffff", 9)])),
        &relogio,
    );
    assert_eq!(ia["contas"][0]["sessoes"], 3);
    assert_eq!(ia["contas"][1]["sessoes"], 0);
    assert_eq!(ia["contas"].as_array().unwrap().len(), 2);
    // reinício sem contagem: o `ia.json` gravado antes não traz o valor de volta
    relogio.avancar(5);
    let (ia, _) = ia_apos_dois_passos(&p.0, Arc::new(com(&[])), &relogio);
    for c in ia["contas"].as_array().unwrap() {
        assert!(c.get("sessoes").is_none(), "voltou: {c}");
    }
    // só uma conta contada: a outra fica sem o campo
    relogio.avancar(5);
    let (ia, _) = ia_apos_dois_passos(&p.0, Arc::new(com(&[(&ids[1], 2)])), &relogio);
    assert!(ia["contas"][0].get("sessoes").is_none());
    assert_eq!(ia["contas"][1]["sessoes"], 2);
    // negativo é descartado
    relogio.avancar(5);
    let (ia, _) = ia_apos_dois_passos(
        &p.0,
        Arc::new(com(&[(&ids[0], -1), (&ids[1], 4)])),
        &relogio,
    );
    assert!(ia["contas"][0].get("sessoes").is_none(), "{ia}");
    assert_eq!(ia["contas"][1]["sessoes"], 4);
    // pânico do provedor vira "sem contagem" e não derruba o serviço
    relogio.avancar(5);
    let mut ruim = com(&[(&ids[0], 5)]);
    ruim.panico = true;
    let (ia, _) = ia_apos_dois_passos(&p.0, Arc::new(ruim), &relogio);
    assert!(ia["contas"][0].get("sessoes").is_none());
}

#[test]
fn motor_grava_sessoes_tambem_na_conta_com_erro() {
    let ids = ids_do_claude();
    let p = Pasta::nova();
    let relogio = Arc::new(Falso::novo(AGORA));
    let mut falha = com(&[(&ids[0], 2)]);
    falha.consulta_falha = true;
    let (ia, _) = ia_apos_dois_passos(&p.0, Arc::new(falha), &relogio);
    let c = &ia["contas"][0];
    assert!(c["erro"].is_string(), "{ia}");
    assert_eq!(c["sessoes"], 2);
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

#[test]
fn ia_json_com_sessoes_nao_leva_caminho_nem_prompt_e_o_conferidor_aceita() {
    let ids = ids_do_claude();
    let p = Pasta::nova();
    let relogio = Arc::new(Falso::novo(AGORA));
    let (ia, cfg) =
        ia_apos_dois_passos(&p.0, Arc::new(com(&[(&ids[0], 3), (&ids[1], 0)])), &relogio);
    let bruto = fs::read_to_string(p.0.join("tel/ia.json")).unwrap();
    assert!(!bruto.to_lowercase().contains("private"), "{bruto}");
    assert!(
        !bruto.contains("/home") && !bruto.contains("sessions"),
        "{bruto}"
    );
    assert_eq!(ia["contas"][0]["sessoes"], 3);
    // o `atual.json` carrega o mesmo bloco `ia`
    let atual: Value =
        serde_json::from_slice(&fs::read(p.0.join("tel/atual.json")).unwrap()).unwrap();
    assert!(
        atual["ia"]["contas"]
            .as_array()
            .is_some_and(|c| c.iter().any(|c| c["sessoes"] == 3)),
        "{atual}"
    );
    let o = Command::new(python())
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/conferir-telemetria.py"))
        .arg("--pasta")
        .arg(p.0.join("tel"))
        .arg("--config")
        .arg(&cfg)
        .arg("--agora")
        .arg((AGORA + 1).to_string())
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

#[test]
fn interpretar_ps_do_linux_marca_conteiner_do_outro_uid_e_o_proprio_pid() {
    // outro uid com `claude` (contêiner rodando como root, visível no `ps` do host)
    let saida = format!(
        "{SERVICO} 1 1000 00:50 /usr/bin/nexobar servico\n20 1 0 00:40 claude --resume\n21 1 1000 00:40 claude --resume\n"
    );
    let procs = interpretar_ps(&saida, AGORA, SERVICO);
    assert_eq!(procs[1].meu, Some(false));
    assert_eq!(procs[2].meu, Some(true));
    assert!(!e_sessao_claude(&procs[1]));
    assert!(e_sessao_claude(&procs[2]));
    assert_eq!(procs[2].pai, Some(1));
}

#[test]
fn script_do_cim_so_leva_aspas_simples_e_seis_campos() {
    // O Windows não compila aqui: a forma do script vai conferida por texto (e, à mão, por
    // `[Parser]::ParseInput` do pwsh, que o leu sem erro).
    assert!(!SCRIPT_CIM.contains('"'), "o -Command usa só aspas simples");
    assert!(SCRIPT_CIM.contains(
        "-Property ProcessId,Name,CreationDate,ExecutablePath,ParentProcessId,CommandLine"
    ));
    assert!(
        SCRIPT_CIM.contains(r"(\.exe)?$'"),
        "o .exe leva a barra da regex"
    );
    assert!(
        SCRIPT_CIM.contains("-cmatch"),
        "Claude.exe do Desktop não é candidato"
    );
    assert!(SCRIPT_CIM.contains(r"-replace '[\t\r\n]', ' '"));
    assert!(SCRIPT_CIM.contains("Substring(0, 2048)"));
    assert!(
        SCRIPT_CIM.contains("$_.ParentProcessId, $c) -join [char]9"),
        "seis campos: pid, nome, início, caminho, pai e linha"
    );
}

#[test]
fn cache_do_codex_nao_guarda_a_classe_de_arquivo_vazio_ou_com_a_primeira_linha_em_gravacao() {
    let p = Pasta::nova();
    let home = p.0.join("home");
    let daemon = codex(5, &["app-server"]);
    let mut cache = CacheCodex::default();
    let caminho = |p: &Pasta, conteudo: &str| {
        p.escrever(
            &format!(
                "home/.codex/sessions/{}/rollout-novo.jsonl",
                pasta_do_dia(AGORA)
            ),
            conteudo,
            AGORA - 5,
        );
    };
    // o servidor segura o arquivo desde a criação: ainda vazio, depois meia linha
    caminho(&p, "");
    let e = entrada(&home, std::slice::from_ref(&daemon), None);
    assert_eq!(
        sessoes_codex(&e, &mut cache),
        Some(1),
        "ilegível vale como servidor"
    );
    caminho(&p, r#"{"type":"session_meta","payl"#);
    assert_eq!(sessoes_codex(&e, &mut cache), Some(1));
    // a `session_meta` chega inteira: a conversa é de terminal, e o servidor não a conta
    let completa = format!("{}\n", meta("codex-tui", r#""vscode""#));
    caminho(&p, &completa);
    assert_eq!(sessoes_codex(&e, &mut cache), Some(0));
}

#[test]
fn codex_sem_proc_exec_terminado_ha_pouco_nao_conta_nem_pelo_arquivo() {
    let p = Pasta::nova();
    let daemon = codex(5, &["app-server"]);
    rollout(
        &p,
        "exec",
        &[
            meta("codex_exec", r#""exec""#),
            evento("task_complete", AGORA - 30),
        ],
        AGORA - 30,
    );
    assert_eq!(conta_codex(&p, &[daemon], None), Some(0));
}

#[test]
fn ia_json_com_provedores_reais_traz_sessoes_e_nenhum_texto_de_prompt_nem_caminho() {
    let p = Pasta::nova();
    let home = p.0.join("home");
    sessao_ok(&p, "home/.claude", 10, r#","entrypoint":"cli""#);
    // Kiro: a linha e os argumentos levam prompt e caminho; nada disso pode sair
    let kiro_proc = Proc {
        linha: "/home/private-user/bin/kiro-cli chat private-prompt-fixture".into(),
        argumentos: Some(args(&["chat", "private-prompt-fixture"])),
        inicio: Some(AGORA - 100),
        meu: Some(true),
        ..Proc::simples(20, "kiro-cli")
    };
    let procs: Arc<dyn Processos> = Arc::new(ProcessosFixos(vec![claude(10), kiro_proc]));
    let claude_dec = ClaudeComAtividade::novo(
        Arc::new(ProvedorSintetico::novo(
            "claude",
            vec![ContaAlvo {
                id: "claude".into(),
                rotulo: Some("Claude".into()),
                principal: true,
            }],
        )),
        home.clone(),
        Vec::new(),
        Vec::new(),
        Arc::clone(&procs),
    );
    let kiro = ProvedorCli::novo(Cliente::Kiro, Arc::new(LocalizadorFixo::vazio()))
        .com_atividade(home, procs);
    let pastas = Pastas {
        telemetria: p.0.join("tel"),
        vivo: p.0.join("vivo"),
        config: p.0.join("cfg"),
    };
    fs::create_dir_all(&pastas.config).unwrap();
    fs::write(pastas.config.join("servico.json"), r#"{"v":1}"#).unwrap();
    let cfg = pastas.config.join("servico.json");
    let tel = pastas.telemetria.clone();
    let relogio = Arc::new(Falso::novo(AGORA));
    let deps = Dependencias {
        relogio: relogio.clone(),
        sensores: Box::new(SensoresSinteticos::novo()),
        provedores: vec![Arc::new(claude_dec), Arc::new(kiro)],
    };
    let ident = Identidade {
        host: "host-sintetico".into(),
        produtor: "nexobar/0.0.0 (teste)".into(),
        so: So::ATUAL,
    };
    let mut motor = Motor::abrir(pastas, ident, deps, Execucao::Sincrona).unwrap();
    motor.passo();
    relogio.avancar(1);
    motor.passo();
    drop(motor);
    for arquivo in ["ia.json", "atual.json"] {
        let bruto = fs::read_to_string(tel.join(arquivo)).unwrap();
        assert!(
            !bruto.to_lowercase().contains("private"),
            "{arquivo}: {bruto}"
        );
        assert!(!bruto.contains("sessions"), "{arquivo}: {bruto}");
    }
    let ia: Value = serde_json::from_slice(&fs::read(tel.join("ia.json")).unwrap()).unwrap();
    let sessoes = |id: &str| {
        ia["contas"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == id)
            .map(|c| c["sessoes"].clone())
    };
    assert_eq!(sessoes("claude"), Some(Value::from(1)));
    assert_eq!(sessoes("kiro"), Some(Value::from(1)));
    let o = Command::new(python())
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/conferir-telemetria.py"))
        .arg("--pasta")
        .arg(&tel)
        .arg("--config")
        .arg(&cfg)
        .arg("--agora")
        .arg((AGORA + 1).to_string())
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
