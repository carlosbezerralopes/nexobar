//! Atividade das sessões locais (R2e): os casos do `AIActivityTests` do Mac que não pedem recurso
//! nativo, os leitores do Claude, Kiro, Codex e Antigravity sobre pastas sintéticas, a contagem
//! `claude_sessoes` e o `ia.json` com atividade diante do conferidor do contrato.
//!
//! Todo texto de prompt, nome de pasta e caminho dos arquivos sintéticos leva a marca `private`:
//! nenhum resultado pode conter essa marca.

use jiff::Timestamp;
use nexobar_armazem::pastas::{Pastas, So};
use nexobar_ia::atividade::{
    ClienteNativo, Situacao, agregar, antigravity_estado, binario_confiavel, ler_antigravity,
    ler_claude, ler_codex, ler_kiro,
};
use nexobar_ia::claude_atividade::{ClaudeComAtividade, pasta_da_conta};
use nexobar_ia::clientes::{Cliente, ProvedorCli};
use nexobar_ia::localizar::LocalizadorFixo;
use nexobar_ia::outros::{
    CursorMeta, ProcessoGrok, RegistroGrok, cursor_estado, grok_estado, grok_processo_confere,
    ler_grok, sessao_valida,
};
use nexobar_ia::sessoes::{
    Proc, Processos, ProcessosDoSistema, ProcessosEmCache, ProcessosFixos, SensoresComSessoes,
    contar_claude, e_sessao_claude, interpretar_cim, interpretar_cim_do_servico, interpretar_ps,
    interpretar_tasklist, segundos_de_etime,
};
use nexobar_motor::relogio::Falso;
use nexobar_motor::sintetico::{ProvedorSintetico, SensoresSinteticos};
use nexobar_motor::{
    Atividade, ContaAlvo, Dependencias, Execucao, Falha, Identidade, LeituraIa, Motor, Provedor,
    Sensores,
};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, UNIX_EPOCH};

const AGORA: i64 = 1_792_584_000;

struct Pasta(PathBuf);

impl Pasta {
    fn nova() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "nexobar-ia-atividade-{}-{}",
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

fn iso(epoch: i64) -> String {
    Timestamp::from_second(epoch).unwrap().to_string()
}

fn linhas(l: &[String]) -> Vec<u8> {
    l.join("\n").into_bytes()
}

// ---- Cursor (porte do AIActivityTests) ----

#[test]
fn cursor_exige_instancia_viva_e_checkpoint_desde_o_lancamento() {
    let v = CursorMeta {
        inacabada_em: Some(AGORA - 3600),
        checkpoint: Some(AGORA - 5),
        ..CursorMeta::default()
    };
    assert_eq!(
        cursor_estado(&v, Some(AGORA - 60), AGORA).map(|r| r.situacao),
        Some(Situacao::Ativo)
    );
    assert!(cursor_estado(&v, None, AGORA).is_none());
    assert!(cursor_estado(&v, Some(AGORA), AGORA).is_none());
    let velho = CursorMeta {
        checkpoint: Some(AGORA - 901),
        ..v
    };
    assert!(cursor_estado(&velho, Some(AGORA - 4000), AGORA).is_none());
}

#[test]
fn cursor_espera_explicita_so_na_instancia_atual_e_sem_subagente() {
    let mut e = CursorMeta {
        bloqueada: true,
        atualizada: Some(AGORA - 3600),
        ..CursorMeta::default()
    };
    assert_eq!(
        cursor_estado(&e, Some(AGORA - 7200), AGORA).map(|r| r.situacao),
        Some(Situacao::Aguardando)
    );
    assert!(cursor_estado(&e, Some(AGORA - 60), AGORA).is_none());
    e.subagente = true;
    assert!(cursor_estado(&e, Some(AGORA - 7200), AGORA).is_none());
    e.subagente = false;
    e.arquivada = true;
    assert!(cursor_estado(&e, Some(AGORA - 7200), AGORA).is_none());
}

// ---- Grok (porte do AIActivityTests) ----

fn grok(tipo: &str) -> String {
    format!(
        r#"{{"params":{{"update":{{"sessionUpdate":"{tipo}","content":{{"text":"private-prompt-fixture"}}}}}}}}"#
    )
}

#[test]
fn grok_fim_de_turno_vence_hooks_e_evento_desconhecido_nao_e_trabalho() {
    let em_curso = linhas(&[grok("user_message_chunk"), grok("agent_thought_chunk")]);
    assert_eq!(
        grok_estado(&em_curso, AGORA, AGORA, false).map(|r| r.situacao),
        Some(Situacao::Ativo)
    );
    let fim = linhas(&[
        grok("agent_message_chunk"),
        grok("turn_completed"),
        grok("hook_execution"),
    ]);
    assert_eq!(
        grok_estado(&fim, AGORA, AGORA, true).map(|r| r.situacao),
        Some(Situacao::Ocioso)
    );
    assert!(grok_estado(&linhas(&[grok("new_unknown_event")]), AGORA, AGORA, true).is_none());
    assert!(grok_estado(&linhas(&[grok("hook_execution")]), AGORA, AGORA, true).is_none());
}

#[test]
fn grok_tui_expira_e_headless_nao() {
    let velho = AGORA - 46;
    let d = linhas(&[grok("agent_message_chunk")]);
    assert!(grok_estado(&d, velho, AGORA, false).is_none());
    assert_eq!(
        grok_estado(&d, velho, AGORA, true).map(|r| r.situacao),
        Some(Situacao::Ativo)
    );
    assert!(grok_estado(&d, AGORA + 100, AGORA, true).is_none());
}

#[test]
fn grok_recusa_pid_reaproveitado_e_outra_sessao() {
    let registro = RegistroGrok {
        sessao: "session-1".into(),
        pid: Some(42),
        aberta_em: Some(AGORA),
        cwd: None,
    };
    let atual = ProcessoGrok {
        pid: 42,
        inicio: AGORA,
        sessoes_abertas: vec![],
    };
    assert!(grok_processo_confere(&registro, &atual));
    let reaproveitado = ProcessoGrok {
        inicio: AGORA + 600,
        ..atual.clone()
    };
    assert!(!grok_processo_confere(&registro, &reaproveitado));
    let outra = ProcessoGrok {
        sessoes_abertas: vec![PathBuf::from("/fixture/session-other")],
        ..atual
    };
    assert!(!grok_processo_confere(&registro, &outra));
    assert!(!sessao_valida("../other"));
    assert!(!sessao_valida("/absolute"));
    assert!(!sessao_valida(""));
    assert!(sessao_valida("session-1_ok"));
}

#[test]
fn grok_headless_funciona_sem_registro_e_exclui_subagente() {
    let p = Pasta::nova();
    let sessao = p.0.join(".grok/sessions/project/session-1");
    p.escrever(
        ".grok/sessions/project/session-1/summary.json",
        r#"{"session_kind":"headless","prompt":"private-prompt-fixture"}"#,
        AGORA,
    );
    p.escrever(
        ".grok/sessions/project/session-1/updates.jsonl",
        &grok("user_message_chunk"),
        AGORA,
    );
    let proc_ = ProcessoGrok {
        pid: 42,
        inicio: AGORA - 1,
        sessoes_abertas: vec![sessao.clone()],
    };
    assert_eq!(
        ler_grok(&p.0, std::slice::from_ref(&proc_), AGORA).map(|r| r.situacao),
        Some(Situacao::Ativo)
    );
    p.escrever(
        ".grok/sessions/project/session-1/summary.json",
        r#"{"session_kind":"subagent"}"#,
        AGORA,
    );
    assert!(ler_grok(&p.0, &[proc_], AGORA).is_none());
}

// ---- Antigravity ----

fn agy(tipo: &str, extra: &str, em: i64) -> String {
    format!(r#"{{"type":"{tipo}","created_at":"{}"{extra}}}"#, iso(em))
}

#[test]
fn antigravity_pergunta_e_permissao_explicitas_sem_campos_de_prompt() {
    let pergunta = agy(
        "PLANNER_RESPONSE",
        r#", "tool_calls":[{"name":"ask_question","arguments":{"question":"private-prompt-fixture"}}]"#,
        AGORA,
    );
    let r = antigravity_estado(&linhas(&[pergunta]), AGORA, Some(AGORA - 60), None, AGORA);
    assert_eq!(r.map(|r| r.situacao), Some(Situacao::Aguardando));
    assert_eq!(
        antigravity_estado(
            &linhas(&[agy("USER_INPUT", "", AGORA)]),
            AGORA,
            Some(AGORA - 60),
            Some(2),
            AGORA
        )
        .map(|r| r.situacao),
        Some(Situacao::Aguardando)
    );
}

#[test]
fn antigravity_resposta_final_vence_a_espera_e_recusa_instancia_fechada_ou_antiga() {
    let pergunta = agy(
        "PLANNER_RESPONSE",
        r#", "tool_calls":[{"name":"ask_question"}]"#,
        AGORA,
    );
    let concluido = linhas(&[
        pergunta,
        agy(
            "PLANNER_RESPONSE",
            r#", "tool_calls":[], "text":"private-response-fixture""#,
            AGORA,
        ),
    ]);
    let estado = |lancado, mod_| antigravity_estado(&concluido, mod_, lancado, None, AGORA);
    assert_eq!(
        estado(Some(AGORA - 60), AGORA).map(|r| r.situacao),
        Some(Situacao::Ocioso)
    );
    assert!(estado(None, AGORA).is_none());
    assert!(estado(Some(AGORA + 1), AGORA).is_none());
    let velho = linhas(&[agy("USER_INPUT", "", AGORA - 61)]);
    assert!(antigravity_estado(&velho, AGORA, Some(AGORA - 120), None, AGORA).is_none());
    let novo_esquema = linhas(&[agy("UNSUPPORTED_NEW_SCHEMA", "", AGORA)]);
    assert!(antigravity_estado(&novo_esquema, AGORA, Some(AGORA - 60), None, AGORA).is_none());
}

#[test]
fn antigravity_pede_aprovacao_de_artefato_so_com_request_feedback() {
    let com = agy(
        "PLANNER_RESPONSE",
        r#", "tool_calls":[{"name":"write_to_file","arguments":{"ArtifactMetadata":{"RequestFeedback":true,"Path":"private-file-fixture"}}}]"#,
        AGORA,
    );
    let sem = com.replace("true", "false");
    let estado = |t: &str| {
        antigravity_estado(
            &linhas(&[t.to_string()]),
            AGORA,
            Some(AGORA - 60),
            None,
            AGORA,
        )
        .map(|r| r.situacao)
    };
    assert_eq!(estado(&com), Some(Situacao::Aguardando));
    assert_eq!(estado(&sem), Some(Situacao::Ativo));
}

#[test]
fn antigravity_le_a_trajetoria_so_com_processo_vivo_e_mexida_depois_do_inicio() {
    let p = Pasta::nova();
    let t = ".gemini/antigravity-x/brain/traj-1/.system_generated/logs/transcript.jsonl";
    p.escrever(t, &agy("USER_INPUT", "", AGORA - 5), AGORA - 5);
    let processo = |inicio: Option<i64>, linha: &str| {
        vec![Proc {
            pid: 7,
            inicio,
            linha: linha.into(),
            ..Proc::simples(7, "")
        }]
    };
    let agy_ = Some(Path::new("/opt/agy"));
    let ler = |procs: &[Proc]| ler_antigravity(&p.0, procs, agy_, AGORA).map(|r| r.situacao);
    assert_eq!(
        ler(&processo(Some(AGORA - 60), "/opt/agy --print")),
        Some(Situacao::Ativo)
    );
    assert!(ler(&processo(None, "/opt/agy")).is_none());
    assert!(ler(&processo(Some(AGORA), "/opt/agy")).is_none());
    assert!(ler(&[Proc::simples(8, "outro")]).is_none());
    // no Unix o caminho do binário precisa ser o `agy` instalado; no Windows vale o nome
    assert_eq!(
        ler(&processo(Some(AGORA - 60), "/tmp/agy")).is_some(),
        cfg!(windows)
    );
}

#[test]
fn binario_nativo_so_vale_com_o_caminho_do_cliente() {
    let home = Path::new("/home/fixture");
    let ok = |c, caminho, agy| binario_confiavel(caminho, c, home, agy);
    assert!(ok(
        ClienteNativo::Cursor,
        "/Applications/Cursor.app/Contents/MacOS/Cursor",
        None
    ));
    assert!(!ok(ClienteNativo::Cursor, "/tmp/Cursor", None));
    assert!(ok(
        ClienteNativo::Antigravity,
        "/Applications/Antigravity.app/Contents/MacOS/Antigravity",
        None
    ));
    assert!(!ok(ClienteNativo::Grok, "/tmp/agent", None));
    assert!(ok(
        ClienteNativo::Grok,
        "/home/fixture/.grok/downloads/grok-1/agent",
        None
    ));
    assert!(!ok(
        ClienteNativo::Antigravity,
        "/Applications/Antigravity.app/Contents/Resources/language_server",
        None
    ));
    assert!(ok(ClienteNativo::Antigravity, "/opt/agy", Some("/opt/agy")));
    assert!(!ok(
        ClienteNativo::Antigravity,
        "/tmp/agy",
        Some("/opt/agy")
    ));
}

// ---- Claude ----

/// Parte do `pidDomain` que o Claude Code grava: `plataforma:host` (`win32:maquina`).
fn dominio_real() -> String {
    let so = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        outro => outro,
    };
    format!("{so}:maquina-fixture")
}

fn sessao_claude(p: &Pasta, nome: &str, pid: u32, status: &str, inicio_s: i64, extra: &str) {
    let json = format!(
        r#"{{"pid":{pid},"cwd":"/home/private-user/private-project","status":"{status}","startedAt":{},"statusUpdatedAt":{},"prompt":"private-prompt-fixture"{extra}}}"#,
        inicio_s * 1000,
        (AGORA - 3) * 1000
    );
    p.escrever(&format!("conta/sessions/{nome}.json"), &json, AGORA - 3);
}

fn claude_vivo(pid: u32, inicio_s: i64) -> Proc {
    Proc {
        pid,
        inicio: Some(inicio_s),
        ..Proc::simples(pid, "/usr/bin/claude --resume")
    }
}

#[test]
fn claude_pid_vivo_vira_ativo_ou_aguardando_e_pid_morto_nao_conta() {
    let p = Pasta::nova();
    let conta = p.0.join("conta");
    sessao_claude(&p, "a", 100, "busy", AGORA - 500, "");
    let vivos = [claude_vivo(100, AGORA - 500)];
    assert_eq!(
        ler_claude(&conta, &vivos, AGORA).map(|r| (r.situacao, r.ts)),
        Some((Situacao::Ativo, AGORA - 3))
    );
    // pid morto: o processo sumiu da lista
    assert!(ler_claude(&conta, &[], AGORA).is_none());
    assert!(ler_claude(&conta, &[claude_vivo(999, AGORA - 500)], AGORA).is_none());
    // `waiting` e `blocked` esperam o usuário; `active` trabalha; `idle` não vira campo
    for (bruto, esperado) in [
        ("waiting", Some(Situacao::Aguardando)),
        ("blocked", Some(Situacao::Aguardando)),
        ("active", Some(Situacao::Ativo)),
        ("idle", Some(Situacao::Ocioso)),
        ("desconhecido", None),
    ] {
        sessao_claude(&p, "a", 100, bruto, AGORA - 500, "");
        assert_eq!(
            ler_claude(&conta, &vivos, AGORA).map(|r| r.situacao),
            esperado,
            "{bruto}"
        );
    }
    assert!(
        ler_claude(&conta, &vivos, AGORA)
            .and_then(|r| r.para_contrato())
            .is_none(),
        "idle fica sem campo"
    );
}

#[test]
fn claude_pid_domain_no_formato_real_plataforma_dois_pontos_host_conta() {
    let p = Pasta::nova();
    let conta = p.0.join("conta");
    let vivos = [claude_vivo(100, AGORA - 500)];
    let extra = format!(r#","pidDomain":"{}""#, dominio_real());
    sessao_claude(&p, "a", 100, "busy", AGORA - 500, &extra);
    assert_eq!(
        ler_claude(&conta, &vivos, AGORA).map(|r| r.situacao),
        Some(Situacao::Ativo)
    );
    // outra plataforma, mesmo com host parecido, não conta
    sessao_claude(
        &p,
        "a",
        100,
        "busy",
        AGORA - 500,
        r#","pidDomain":"outro-so:maquina-fixture""#,
    );
    assert!(ler_claude(&conta, &vivos, AGORA).is_none());
}

#[test]
fn claude_pid_reaproveitado_pela_hora_de_inicio_nao_conta() {
    let p = Pasta::nova();
    sessao_claude(&p, "a", 100, "busy", AGORA - 500, "");
    let conta = p.0.join("conta");
    assert!(ler_claude(&conta, &[claude_vivo(100, AGORA - 200)], AGORA).is_none());
    assert!(ler_claude(&conta, &[claude_vivo(100, AGORA - 502)], AGORA).is_some());
    // sem hora de início (Windows), o executável precisa ser claude ou node
    let sem_hora = |linha: &str| Proc {
        ..Proc::simples(100, linha)
    };
    assert!(ler_claude(&conta, &[sem_hora("claude.exe")], AGORA).is_some());
    assert!(ler_claude(&conta, &[sem_hora("node.exe")], AGORA).is_some());
    assert!(ler_claude(&conta, &[sem_hora("chrome.exe")], AGORA).is_none());
    assert!(ler_claude(&conta, &[sem_hora("Claude.exe")], AGORA).is_none());
}

#[test]
fn claude_ignora_a_coleta_dominio_de_outro_so_e_aguardando_vence_ativo() {
    let p = Pasta::nova();
    let conta = p.0.join("conta");
    let a = claude_vivo(100, AGORA - 500);
    sessao_claude(&p, "a", 100, "busy", AGORA - 500, "");
    let mut coleta = a.clone();
    coleta.coleta = true;
    assert!(ler_claude(&conta, &[coleta], AGORA).is_none());
    sessao_claude(
        &p,
        "a",
        100,
        "busy",
        AGORA - 500,
        r#","pidDomain":"outro-so""#,
    );
    assert!(ler_claude(&conta, std::slice::from_ref(&a), AGORA).is_none());
    // pasta da coleta no cwd
    let json = format!(
        r#"{{"pid":100,"cwd":"/x/.ia-contas/claude","status":"busy","startedAt":{}}}"#,
        (AGORA - 500) * 1000
    );
    p.escrever("conta/sessions/a.json", &json, AGORA);
    assert!(ler_claude(&conta, std::slice::from_ref(&a), AGORA).is_none());
    for cwd in [r"C:\Users\x\NexoBar\usage", "/tmp/NexoBar/usage"] {
        let json = format!(
            r#"{{"pid":100,"cwd":{},"status":"busy","startedAt":{}}}"#,
            serde_json::to_string(cwd).unwrap(),
            (AGORA - 500) * 1000
        );
        p.escrever("conta/sessions/a.json", &json, AGORA);
        assert!(
            ler_claude(&conta, std::slice::from_ref(&a), AGORA).is_none(),
            "{cwd}"
        );
    }
    // duas sessões: uma trabalha, outra espera
    sessao_claude(&p, "a", 100, "busy", AGORA - 500, "");
    sessao_claude(&p, "b", 101, "waiting", AGORA - 400, "");
    let duas = [a, claude_vivo(101, AGORA - 400)];
    assert_eq!(
        ler_claude(&conta, &duas, AGORA).map(|r| r.situacao),
        Some(Situacao::Aguardando)
    );
}

#[test]
fn claude_json_gigante_ou_quebrado_e_pasta_ausente_ficam_de_fora() {
    let p = Pasta::nova();
    let conta = p.0.join("conta");
    p.escrever("conta/sessions/a.json", "{ nao e json", AGORA);
    p.escrever(
        "conta/sessions/b.json",
        &format!(r#"{{"pid":100,"x":"{}"}}"#, "a".repeat(70_000)),
        AGORA,
    );
    p.escrever("conta/sessions/c.txt", "ignorado", AGORA);
    assert!(ler_claude(&conta, &[claude_vivo(100, AGORA)], AGORA).is_none());
    assert!(ler_claude(&p.0.join("nao-existe"), &[], AGORA).is_none());
}

#[test]
fn atividade_do_contrato_nao_leva_prompt_pasta_nem_caminho() {
    let p = Pasta::nova();
    sessao_claude(&p, "a", 100, "busy", AGORA - 500, "");
    let r = ler_claude(&p.0.join("conta"), &[claude_vivo(100, AGORA - 500)], AGORA).unwrap();
    let a = r.para_contrato().unwrap();
    assert_eq!(a.fonte, "sessao-local");
    assert_eq!(a.ts, AGORA - 3);
    let texto = format!("{r:?} {a:?}").to_lowercase();
    for proibido in ["private", "home", "conta", "/"] {
        assert!(!texto.contains(proibido), "{proibido}: {texto}");
    }
}

#[test]
fn agregar_prefere_espera_depois_trabalho_depois_o_mais_novo() {
    let r = |s, ts| nexobar_ia::atividade::Resumo { situacao: s, ts };
    let v = [
        r(Situacao::Ativo, 10),
        r(Situacao::Ocioso, 99),
        r(Situacao::Aguardando, 5),
        r(Situacao::Aguardando, 7),
    ];
    assert_eq!(agregar(v), Some(r(Situacao::Aguardando, 7)));
    assert_eq!(agregar([]), None);
}

// ---- Kiro ----

#[test]
fn kiro_usa_estado_explicito_de_sessao_recente_e_ignora_sincronizada() {
    let p = Pasta::nova();
    let sessao = |status: &str, ts: i64, extra: &str| {
        format!(
            r#"{{"status":"{status}","lastModifiedAt":"{}","title":"private-prompt-fixture"{extra}}}"#,
            iso(ts)
        )
    };
    p.escrever(
        ".kiro/sessions/proj/s1/session.json",
        &sessao("waiting_on_user", AGORA - 30, ""),
        AGORA - 30,
    );
    let r = ler_kiro(&p.0, AGORA).unwrap();
    assert_eq!((r.situacao, r.ts), (Situacao::Aguardando, AGORA - 30));
    p.escrever(
        ".kiro/sessions/proj/s1/session.json",
        &sessao("running", AGORA - 119, ""),
        AGORA - 119,
    );
    assert_eq!(
        ler_kiro(&p.0, AGORA).map(|r| r.situacao),
        Some(Situacao::Ativo)
    );
    p.escrever(
        ".kiro/sessions/proj/s1/session.json",
        &sessao("running", AGORA - 120, ""),
        AGORA - 120,
    );
    assert!(
        ler_kiro(&p.0, AGORA).is_none(),
        "2 minutos ou mais não vale"
    );
    p.escrever(
        ".kiro/sessions/proj/s1/session.json",
        &sessao(
            "running",
            AGORA - 5,
            r#","_meta":{"sincronizarConversas":true}"#,
        ),
        AGORA - 5,
    );
    assert!(ler_kiro(&p.0, AGORA).is_none());
    p.escrever(
        ".kiro/sessions/proj/s1/session.json",
        &sessao("idle", AGORA + 50, ""),
        AGORA,
    );
    assert!(ler_kiro(&p.0, AGORA).is_none(), "data no futuro");
}

// ---- Codex ----

fn evento_codex(tipo: &str, ts: i64) -> String {
    format!(
        r#"{{"timestamp":"{}","type":"event_msg","payload":{{"type":"{tipo}","message":"private-prompt-fixture"}}}}"#,
        iso(ts)
    )
}

#[test]
fn codex_ultimo_evento_de_turno_decide_e_inicio_antigo_nao_e_trabalho() {
    let p = Pasta::nova();
    let dia = &iso(AGORA)[..10].replace('-', "/");
    let rollout = format!(".codex/sessions/{dia}/rollout-1.jsonl");
    let escrever = |linhas: &[String]| {
        p.escrever(&rollout, &linhas.join("\n"), AGORA);
    };
    escrever(&[
        evento_codex("task_complete", AGORA - 400),
        evento_codex("task_started", AGORA - 20),
        r#"{"type":"response_item","payload":{"type":"message"}}"#.to_string(),
    ]);
    let r = ler_codex(&p.0, AGORA).unwrap();
    assert_eq!((r.situacao, r.ts), (Situacao::Ativo, AGORA - 20));
    escrever(&[evento_codex("task_started", AGORA - 600)]);
    assert!(ler_codex(&p.0, AGORA).is_none());
    escrever(&[
        evento_codex("task_started", AGORA - 60),
        evento_codex("task_complete", AGORA - 10),
    ]);
    let r = ler_codex(&p.0, AGORA).unwrap();
    assert_eq!(r.situacao, Situacao::Ocioso);
    assert!(r.para_contrato().is_none());
    escrever(&[evento_codex("turn_aborted", AGORA - 10)]);
    assert!(ler_codex(&p.0, AGORA).is_none());
}

// ---- processos e claude_sessoes ----

fn p(pid: u32, linha: &str) -> Proc {
    Proc::simples(pid, linha)
}

#[test]
fn claude_sessoes_conta_como_o_telemetria_sh() {
    let arvore = vec![
        p(1, "/usr/local/bin/claude"),
        p(2, "claude --resume abc"),
        p(3, "/home/x/.local/share/claude/versions/2.1.0 --flag"),
        p(4, "claude remote-control --port 1"),
        p(5, "claude --x remote-control"),
        p(6, "/usr/bin/claudex"),
        p(7, "node /opt/claude/cli.js"),
        p(8, "ia-contas-claude --coleta"),
        Proc {
            coleta: true,
            ..p(9, "claude")
        },
        p(10, "/bin/bash -c claude"),
        p(11, "claude remote-control-extra"),
    ];
    // contam: 1, 2, 3, 5 e 11 (`remote-control` só vale como primeiro argumento); ficam de fora:
    // remote-control (4), claudex, node, coleta (8, 9), bash
    assert_eq!(contar_claude(&arvore), 5);
    assert!(e_sessao_claude(&arvore[0]));
    assert!(!e_sessao_claude(&arvore[3]));
    assert_eq!(contar_claude(&[]), 0);
    assert!(e_sessao_claude(&p(12, r"C:\Users\x\claude.exe")));
    // o aplicativo Claude Desktop e o helper não são sessão (o telemetria.sh compara com `claude`)
    assert!(!e_sessao_claude(&p(13, "Claude.EXE")));
    assert!(!e_sessao_claude(&p(
        14,
        "/Applications/Claude.app/Contents/MacOS/Claude"
    )));
    assert!(!e_sessao_claude(&p(
        15,
        "/Applications/Claude.app/Contents/Frameworks/Claude Helper"
    )));
}

#[test]
fn claude_sessoes_no_windows_exclui_o_claude_desktop_pelo_caminho() {
    let saida = "6148\tClaude.exe\t1797289565205\tC:\\Program Files\\WindowsApps\\Claude_1.0_x64__abc\\app\\Claude.exe\r\n\
15840\tClaude.exe\t1797289565594\tC:\\Program Files\\WindowsApps\\Claude_1.0_x64__abc\\app\\Claude.exe\r\n\
22212\tclaude.exe\t1797289575040\tC:\\Users\\x\\AppData\\Local\\Claude-Data\\c\\claude-code\\2.1.0\\h\\claude.exe\r\n\
12584\tclaude.exe\t1797289913985\tC:\\Users\\x\\AppData\\Local\\Claude-Data\\c\\claude-code\\2.1.0\\h\\claude.exe\r\n\
31\tsystem\t\t\r\n\
lixo\r\n";
    let procs = interpretar_cim(saida);
    assert_eq!(procs.len(), 5);
    assert_eq!(procs[2].inicio, Some(1_797_289_575));
    assert_eq!(procs[4].inicio, None);
    assert_eq!(contar_claude(&procs), 2);
    // mesmo com o nome em minúsculas, a imagem em WindowsApps é o Desktop
    let mut desktop = p(40, "claude.exe");
    desktop.imagem =
        Some(r"C:\Program Files\WindowsApps\Claude_1.0_x64__abc\app\claude.exe".into());
    assert!(!e_sessao_claude(&desktop));
}

#[test]
fn claude_filho_do_servico_nao_conta_como_sessao_nem_como_atividade() {
    // pid 900 é o serviço; o claude.exe 901 é a consulta `/usage` dele (ConPTY); o 902 é do usuário.
    let saida = "901\tclaude.exe\t1797289575040\tC:\\x\\claude.exe\t900\r\n\
902\tclaude.exe\t1797289575041\tC:\\x\\claude.exe\t4000\r\n\
903\tclaude.exe\t1797289575042\tC:\\x\\claude.exe\r\n";
    let procs = interpretar_cim_do_servico(saida, Some(900));
    assert_eq!(procs.len(), 3);
    assert!(procs[0].coleta && !procs[1].coleta && !procs[2].coleta);
    assert_eq!(contar_claude(&procs), 2);
    assert!(interpretar_cim(saida).iter().all(|p| !p.coleta));
}

#[cfg(windows)]
#[test]
#[ignore = "precisa de pwsh e CIM reais; rode com --ignored"]
fn lista_real_do_windows_marca_o_filho_do_processo_e_tem_prazo() {
    use std::process::{Command, Stdio};
    let mut filho = Command::new("ping")
        .args(["-n", "30", "127.0.0.1"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let inicio = std::time::Instant::now();
    let lista = ProcessosDoSistema.listar();
    let marcado = lista.iter().find(|p| p.pid == filho.id()).map(|p| p.coleta);
    let _ = filho.kill();
    let _ = filho.wait();
    assert!(inicio.elapsed() < Duration::from_secs(15));
    assert_eq!(
        marcado,
        Some(true),
        "filho do processo deve vir como coleta"
    );
}

#[test]
fn cache_mantem_a_ultima_lista_boa_quando_a_coleta_falha() {
    #[derive(Debug)]
    struct Falha(std::sync::atomic::AtomicUsize);
    impl Processos for Falha {
        fn listar(&self) -> Vec<Proc> {
            if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
                vec![Proc::simples(1, "claude")]
            } else {
                Vec::new()
            }
        }
    }
    let base = Arc::new(Falha(std::sync::atomic::AtomicUsize::new(0)));
    let cache = ProcessosEmCache::novo(base.clone(), Duration::ZERO);
    assert_eq!(cache.listar().len(), 1);
    assert_eq!(cache.listar().len(), 1, "lista vazia não apaga a anterior");
    assert_eq!(base.0.load(Ordering::SeqCst), 2);
}

#[test]
fn ps_e_tasklist_viram_processos() {
    let saida = "  101     1   501   05:30 /usr/local/bin/claude --resume a b\n\
                 202  101   501 1-02:03:04 /bin/zsh -l\n\
                 ruim linha\n\
                 303  202     0   00:09 claude\n\
                 404 1 501 00:01\n";
    let procs = interpretar_ps(saida, 1_000_000, 202);
    assert_eq!(procs.len(), 4);
    assert_eq!(procs[0].pid, 101);
    assert_eq!(procs[0].pai, Some(1));
    // o uid do serviço (a linha do pid 202) diz quem é "meu"
    assert_eq!(procs[0].meu, Some(true));
    assert_eq!(procs[2].meu, Some(false));
    assert_eq!(procs[3].linha, "");
    assert!(
        interpretar_ps(saida, 1_000_000, 999)
            .iter()
            .all(|p| p.meu.is_none()),
        "sem a linha do serviço, ninguém é 'meu'"
    );
    assert_eq!(procs[0].inicio, Some(1_000_000 - 330));
    assert_eq!(procs[0].linha, "/usr/local/bin/claude --resume a b");
    assert_eq!(procs[1].inicio, Some(1_000_000 - 93_784));
    assert_eq!(procs[2].linha, "claude");
    assert_eq!(segundos_de_etime("12:34:56"), Some(45_296));
    assert_eq!(segundos_de_etime("x"), None);
    assert_eq!(segundos_de_etime("1:2:3:4"), None);

    let csv = "\"claude.exe\",\"4242\",\"Console\",\"1\",\"50.000 K\"\r\n\
               \"System Idle Process\",\"0\",\"Services\",\"0\",\"8 K\"\r\n\
               linha-ruim\r\n";
    let procs = interpretar_tasklist(csv);
    assert_eq!(procs.len(), 2);
    assert_eq!(
        (procs[0].pid, procs[0].linha.as_str()),
        (4242, "claude.exe")
    );
    assert_eq!(contar_claude(&procs), 1);
}

#[test]
fn a_lista_do_sistema_enxerga_o_proprio_processo() {
    let lista = ProcessosDoSistema.listar();
    let eu = lista.iter().find(|x| x.pid == std::process::id());
    assert!(
        eu.is_some(),
        "{} processos, sem o pid do teste",
        lista.len()
    );
    assert!(!eu.unwrap().linha.is_empty());
}

#[test]
fn sensores_preenchem_claude_sessoes_so_quando_o_sensor_nao_informa() {
    let lista = Arc::new(ProcessosFixos(vec![p(1, "claude"), p(2, "claude")]));
    let mut s = SensoresComSessoes::novo(Box::new(Sem), lista.clone());
    assert_eq!(s.ler().claude_sessoes.valor(), Some(&2));
    let mut s = SensoresComSessoes::novo(Box::new(SensoresSinteticos::novo()), lista);
    assert_eq!(s.ler().claude_sessoes.valor(), Some(&1), "o sensor manda");
}

struct Sem;
impl Sensores for Sem {
    fn ler(&mut self) -> nexobar_motor::Leitura {
        nexobar_motor::Leitura::default()
    }
}

// ---- motor e conferidor ----

/// Claude sintético com a atividade lida das pastas de sessão de cada conta.
#[derive(Debug)]
struct ClaudeTeste {
    base: ProvedorSintetico,
    pastas: Vec<(String, PathBuf)>,
    procs: Vec<Proc>,
}

impl Provedor for ClaudeTeste {
    fn cliente(&self) -> &str {
        self.base.cliente()
    }
    fn contas(&self, cfg: &nexobar_contrato::Servico) -> Vec<ContaAlvo> {
        self.base.contas(cfg)
    }
    fn consultar(&self, conta: &ContaAlvo, agora: i64) -> Result<LeituraIa, Falha> {
        self.base.consultar(conta, agora)
    }
    fn atividade(&self, conta: &ContaAlvo, agora: i64) -> Option<Atividade> {
        let (_, pasta) = self.pastas.iter().find(|(id, _)| *id == conta.id)?;
        ler_claude(pasta, &self.procs, agora)?.para_contrato()
    }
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
fn ia_json_traz_atividade_por_conta_sem_vazar_texto_e_o_conferidor_passa() {
    let p = Pasta::nova();
    let claude = ProvedorSintetico::claude();
    let cfg = nexobar_contrato::Servico::default();
    let contas = claude.contas(&cfg);
    assert_eq!(contas.len(), 2);
    let (principal, segunda) = (contas[0].id.clone(), contas[1].id.clone());
    // principal: trabalhando; segunda: aguardando
    p.escrever(
        "principal/sessions/a.json",
        &format!(
            r#"{{"pid":100,"cwd":"/home/private-user","status":"busy","startedAt":{},"statusUpdatedAt":{},"prompt":"private-prompt-fixture"}}"#,
            (AGORA - 500) * 1000,
            (AGORA - 4) * 1000
        ),
        AGORA - 4,
    );
    p.escrever(
        "segunda/sessions/b.json",
        &format!(
            r#"{{"pid":101,"cwd":"/home/private-user","status":"waiting","startedAt":{},"statusUpdatedAt":{}}}"#,
            (AGORA - 400) * 1000,
            (AGORA - 9) * 1000
        ),
        AGORA - 9,
    );
    // Kiro e Codex pelo provedor real, sobre a home sintética
    let home = p.0.join("home");
    p.escrever(
        "home/.kiro/sessions/proj/s/session.json",
        &format!(
            r#"{{"status":"working","lastModifiedAt":"{}"}}"#,
            iso(AGORA - 20)
        ),
        AGORA - 20,
    );
    let provedor_claude = ClaudeTeste {
        base: claude,
        pastas: vec![
            (principal.clone(), p.0.join("principal")),
            (segunda.clone(), p.0.join("segunda")),
        ],
        procs: vec![claude_vivo(100, AGORA - 500), claude_vivo(101, AGORA - 400)],
    };
    let procs: Arc<dyn Processos> = Arc::new(ProcessosFixos(vec![]));
    let kiro = ProvedorCli::novo(Cliente::Kiro, Arc::new(LocalizadorFixo::vazio()))
        .com_atividade(home, procs);

    let pastas = Pastas {
        telemetria: p.0.join("tel"),
        vivo: p.0.join("vivo"),
        config: p.0.join("cfg"),
    };
    fs::create_dir_all(&pastas.config).unwrap();
    fs::write(pastas.config.join("servico.json"), r#"{"v":1}"#).unwrap();
    let relogio = Arc::new(Falso::novo(AGORA));
    let deps = Dependencias {
        relogio: relogio.clone(),
        sensores: Box::new(SensoresSinteticos::novo()),
        provedores: vec![Arc::new(provedor_claude), Arc::new(kiro)],
    };
    let (tel, cfgj) = (
        pastas.telemetria.clone(),
        pastas.config.join("servico.json"),
    );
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

    let bruto = fs::read_to_string(tel.join("ia.json")).unwrap();
    assert!(!bruto.to_lowercase().contains("private"), "{bruto}");
    let ia: Value = serde_json::from_str(&bruto).unwrap();
    let conta = |id: &str| {
        ia["contas"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == id)
            .unwrap_or_else(|| panic!("conta {id} ausente em {bruto}"))
            .clone()
    };
    let c = conta(&principal);
    assert_eq!(
        (
            c["atividade"].as_str(),
            c["atividade_ts"].as_i64(),
            c["fonte"].as_str()
        ),
        (Some("ativo"), Some(AGORA - 4), Some("sessao-local"))
    );
    let c = conta(&segunda);
    assert_eq!(
        (c["atividade"].as_str(), c["atividade_ts"].as_i64()),
        (Some("aguardando"), Some(AGORA - 9))
    );
    let k = conta("kiro");
    assert_eq!(k["atividade"], "ativo");
    assert_eq!(k["atividade_ts"], AGORA - 20);

    let o = Command::new(python())
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/conferir-telemetria.py"))
        .arg("--pasta")
        .arg(&tel)
        .arg("--config")
        .arg(&cfgj)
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

/// Provedor que devolve uma atividade fixa, boa ou fora do contrato.
#[derive(Debug)]
struct Fixo(ProvedorSintetico, Option<Atividade>);

impl Provedor for Fixo {
    fn cliente(&self) -> &str {
        self.0.cliente()
    }
    fn contas(&self, cfg: &nexobar_contrato::Servico) -> Vec<ContaAlvo> {
        self.0.contas(cfg)
    }
    fn consultar(&self, conta: &ContaAlvo, agora: i64) -> Result<LeituraIa, Falha> {
        self.0.consultar(conta, agora)
    }
    fn atividade(&self, _: &ContaAlvo, _: i64) -> Option<Atividade> {
        self.1.clone()
    }
}

fn ia_apos_dois_passos(raiz: &Path, provedor: Arc<dyn Provedor>, relogio: &Arc<Falso>) -> Value {
    let pastas = Pastas {
        telemetria: raiz.join("tel"),
        vivo: raiz.join("vivo"),
        config: raiz.join("cfg"),
    };
    fs::create_dir_all(&pastas.config).unwrap();
    fs::write(pastas.config.join("servico.json"), r#"{"v":1}"#).unwrap();
    let tel = pastas.telemetria.clone();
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
    serde_json::from_slice(&fs::read(tel.join("ia.json")).unwrap()).unwrap()
}

#[test]
fn atividade_fora_do_contrato_e_descartada_e_a_do_ia_json_anterior_nao_volta() {
    use nexobar_motor::EstadoAtividade::Ativo;
    let p = Pasta::nova();
    let relogio = Arc::new(Falso::novo(AGORA));
    let boa = Atividade {
        estado: Ativo,
        ts: AGORA - 2,
        fonte: "sessao-local".into(),
    };
    let ia = ia_apos_dois_passos(
        &p.0,
        Arc::new(Fixo(ProvedorSintetico::claude(), Some(boa.clone()))),
        &relogio,
    );
    assert_eq!(ia["contas"][0]["atividade"], "ativo");
    // reinício sem atividade: o `ia.json` gravado antes não a traz de volta
    relogio.avancar(5);
    let ia = ia_apos_dois_passos(
        &p.0,
        Arc::new(Fixo(ProvedorSintetico::claude(), None)),
        &relogio,
    );
    for c in ia["contas"].as_array().unwrap() {
        for campo in ["atividade", "atividade_ts", "fonte"] {
            assert!(c.get(campo).is_none(), "{campo} voltou: {c}");
        }
    }
    // ts zero, fonte vazia e fonte longa demais são descartadas
    for ruim in [
        Atividade {
            ts: 0,
            ..boa.clone()
        },
        Atividade {
            fonte: String::new(),
            ..boa.clone()
        },
        Atividade {
            fonte: "x".repeat(41),
            ..boa.clone()
        },
    ] {
        relogio.avancar(5);
        let ia = ia_apos_dois_passos(
            &p.0,
            Arc::new(Fixo(ProvedorSintetico::claude(), Some(ruim))),
            &relogio,
        );
        assert!(ia["contas"][0].get("atividade").is_none(), "{ia}");
    }
}

#[derive(Debug)]
struct Contador(std::sync::atomic::AtomicUsize);

impl Processos for Contador {
    fn listar(&self) -> Vec<Proc> {
        self.0.fetch_add(1, Ordering::SeqCst);
        vec![Proc::simples(1, "claude")]
    }
}

#[test]
fn cache_de_processos_lista_o_sistema_uma_vez_por_validade() {
    let base = Arc::new(Contador(std::sync::atomic::AtomicUsize::new(0)));
    let cache = ProcessosEmCache::novo(base.clone(), Duration::from_millis(200));
    for _ in 0..5 {
        assert_eq!(cache.listar().len(), 1);
    }
    assert_eq!(base.0.load(Ordering::SeqCst), 1);
    std::thread::sleep(Duration::from_millis(250));
    cache.listar();
    assert_eq!(base.0.load(Ordering::SeqCst), 2);
    let curto = ProcessosEmCache::novo(base.clone(), Duration::ZERO);
    curto.listar();
    curto.listar();
    assert_eq!(base.0.load(Ordering::SeqCst), 4);
}

#[test]
fn decorador_do_claude_acha_a_pasta_de_cada_conta_pelo_id() {
    let p = Pasta::nova();
    let json = |uuid: &str, email: &str| {
        format!(
            r#"{{"oauthAccount":{{"accountUuid":"{uuid}","emailAddress":"{email}","organizationType":"claude_max"}}}}"#
        )
    };
    // principal: <home>/.claude.json; extra: <home>/.claude-extra/.claude.json
    p.escrever(
        ".claude.json",
        &json("11111111-2222-4333-8444-555555555555", "a@example.com"),
        AGORA,
    );
    p.escrever(
        ".claude-extra/.claude.json",
        &json("22222222-2222-4333-8444-555555555555", "b@example.com"),
        AGORA,
    );
    let sessao = |pid: u32, status: &str| {
        format!(
            r#"{{"pid":{pid},"cwd":"/home/private-user","status":"{status}","startedAt":{},"statusUpdatedAt":{}}}"#,
            (AGORA - 100) * 1000,
            (AGORA - 6) * 1000
        )
    };
    p.escrever(".claude/sessions/a.json", &sessao(100, "busy"), AGORA);
    p.escrever(
        ".claude-extra/sessions/b.json",
        &sessao(101, "waiting"),
        AGORA,
    );

    let base = ProvedorSintetico::claude();
    let contas = base.contas(&nexobar_contrato::Servico::default());
    let extra_id = contas[1].id.clone();
    assert_eq!(
        pasta_da_conta("claude", &p.0, &[], &[]),
        Some(p.0.join(".claude"))
    );
    assert_eq!(
        pasta_da_conta(&extra_id, &p.0, &[], &[]),
        None,
        "o id sintético não é de uma pasta real"
    );
    let real = nexobar_ia::contas::descobrir(&p.0, &[], &[], &[]);
    assert_eq!(real.len(), 1, "{real:?}");
    let id_real = real[0].id.clone();
    assert_eq!(
        pasta_da_conta(&id_real, &p.0, &[], &[]),
        Some(p.0.join(".claude-extra"))
    );

    let procs: Arc<dyn Processos> = Arc::new(ProcessosFixos(vec![
        claude_vivo(100, AGORA - 100),
        claude_vivo(101, AGORA - 100),
    ]));
    let dec = ClaudeComAtividade::novo(Arc::new(base), p.0.clone(), vec![], vec![], procs);
    let alvo = |id: &str| ContaAlvo {
        id: id.to_string(),
        rotulo: None,
        principal: false,
    };
    let a = dec.atividade(&alvo("claude"), AGORA).unwrap();
    assert_eq!((a.estado.como_texto(), a.ts), ("ativo", AGORA - 6));
    let b = dec.atividade(&alvo(&id_real), AGORA).unwrap();
    assert_eq!(b.estado.como_texto(), "aguardando");
    assert!(dec.atividade(&alvo("claude:00000000"), AGORA).is_none());
    assert_eq!(dec.cliente(), "claude");
    assert_eq!(dec.contas(&nexobar_contrato::Servico::default()).len(), 2);
}
