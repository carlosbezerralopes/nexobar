//! Identidade e descoberta de contas do Claude, em pastas temporárias com dados fictícios.

use nexobar_contrato::conta::{chave_conta, id_conta_claude};
use nexobar_ia::claude_uso::{Protocolo, interpretar};
use nexobar_ia::contas::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

static N: AtomicU32 = AtomicU32::new(0);

struct Home(PathBuf);
impl Home {
    fn nova() -> Self {
        let p = std::env::temp_dir().join(format!(
            "nexobar-ia-teste-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&p).unwrap();
        Home(p)
    }
    fn conta(&self, pasta: &str, uuid: &str, email: &str) -> PathBuf {
        let dir = if pasta.is_empty() {
            self.0.clone()
        } else {
            self.0.join(pasta)
        };
        fs::create_dir_all(&dir).unwrap();
        let json = format!(
            r#"{{"oauthAccount":{{"accountUuid":"{uuid}","emailAddress":"{email}","organizationUuid":"00000000-0000-4000-8000-000000000000","organizationType":"claude_max"}}}}"#
        );
        fs::write(dir.join(".claude.json"), json).unwrap();
        dir
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const A: &str = "11111111-2222-4333-8444-555555555555";
const B: &str = "22222222-2222-4333-8444-555555555555";
const C: &str = "33333333-2222-4333-8444-555555555555";

#[test]
fn identidade_bate_com_o_vetor_do_contrato() {
    let json = br#"{"oauthAccount":{"accountUuid":"11111111-2222-4333-8444-555555555555","organizationUuid":"aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee","emailAddress":"carla@example.com","organizationType":"claude_pro"}}"#;
    let i = identidade_do_json(json).unwrap();
    assert_eq!(i.chave, "b3be10ca3d13aee8");
    assert_eq!(i.mascara.as_deref(), Some("c***@example.com"));
    assert_eq!(i.plano.as_deref(), Some("Pro"));
    let so_email = br#"{"oauthAccount":{"emailAddress":"Outra.Pessoa@example.com"}}"#;
    let i = identidade_do_json(so_email).unwrap();
    assert_eq!(i.chave, "24adca8ee1170f3f");
    assert_eq!(i.mascara.as_deref(), Some("O***@example.com"));
    assert_eq!(i.plano, None);
    assert_eq!(
        i.chave,
        chave_conta(None, None, Some("outra.pessoa@example.com"))
    );
}

#[test]
fn identidade_nunca_guarda_o_email_inteiro() {
    let json = br#"{"oauthAccount":{"accountUuid":"u","emailAddress":"fulano@example.com"}}"#;
    let i = identidade_do_json(json).unwrap();
    assert!(!format!("{i:?}").contains("fulano@"));
}

#[test]
fn identidade_recusa_formatos_sem_conta() {
    assert!(identidade_do_json(b"{}").is_none());
    assert!(identidade_do_json(br#"{"oauthAccount":"x"}"#).is_none());
    assert!(identidade_do_json(br#"{"oauthAccount":{"displayName":"Fulano"}}"#).is_none());
    assert!(identidade_do_json(br#"{"oauthAccount":{"emailAddress":"  "}}"#).is_none());
    assert!(identidade_do_json(b"{").is_none());
    let grande = vec![b' '; MAXIMO_CONFIG_BYTES as usize + 1];
    assert!(identidade_do_json(&grande).is_none());
    let plano = br#"{"oauthAccount":{"accountUuid":"u","organizationType":"claude_novo"}}"#;
    assert_eq!(identidade_do_json(plano).unwrap().plano, None);
}

#[test]
fn chave_duplicada_no_json_vale_a_ultima() {
    let json =
        br#"{"projects":{"D:/x":{"a":1},"D:/x":{"a":2}},"oauthAccount":{"accountUuid":"u"}}"#;
    assert!(identidade_do_json(json).is_some());
}

#[test]
fn descobre_pastas_com_identidade_e_ignora_o_resto() {
    let h = Home::nova();
    h.conta("", A, "a@example.com"); // principal: ~/.claude.json
    let trabalho = h.conta(".claude-trabalho", B, "b@example.com");
    h.conta(".claude-copia", A, "a@example.com"); // mesma conta da principal
    fs::create_dir_all(h.0.join(".claude-vazia")).unwrap();
    let outra = h.conta("claude-outra", C, "c@example.com");
    fs::create_dir_all(h.0.join(".claude")).unwrap();
    fs::write(h.0.join(".claude-arquivo"), "x").unwrap();
    let achadas = descobrir(&h.0, &[], &[], &[]);
    let pastas: Vec<&Path> = achadas.iter().map(|c| c.pasta.as_path()).collect();
    assert_eq!(pastas, [trabalho.as_path(), outra.as_path()]);
    assert_eq!(achadas[0].id, id_conta_claude(&trabalho.to_string_lossy()));
    assert_eq!(
        achadas[0].identidade.mascara.as_deref(),
        Some("b***@example.com")
    );
}

#[test]
fn registradas_e_descobertas_somam_no_maximo_oito() {
    let h = Home::nova();
    h.conta("", A, "a@example.com");
    let mut registradas = Vec::new();
    for i in 0..6 {
        let uuid = format!("{i:08}-2222-4333-8444-555555555555");
        registradas.push(h.conta(
            &format!(".claude-r{i}"),
            &uuid,
            &format!("r{i}@example.com"),
        ));
    }
    for i in 0..5 {
        let uuid = format!("9{i:07}-2222-4333-8444-555555555555");
        h.conta(&format!("claude-d{i}"), &uuid, &format!("d{i}@example.com"));
    }
    let achadas = descobrir(&h.0, &[], &registradas, &[]);
    assert_eq!(achadas.len(), 2);
}

#[test]
fn ignoradas_registradas_e_ambiente() {
    let h = Home::nova();
    h.conta("", A, "a@example.com");
    let b = h.conta(".claude-b", B, "b@example.com");
    let c = h.conta(".claude-c", C, "c@example.com");
    let fora = Home::nova();
    let d = fora.conta(
        "conta-d",
        "44444444-2222-4333-8444-555555555555",
        "d@example.com",
    );
    // Ignorar por pasta e por id.
    let ign = [b.to_string_lossy().to_string()];
    let achadas = descobrir(&h.0, &[], &[], &ign);
    assert_eq!(achadas.len(), 1);
    assert_eq!(achadas[0].pasta, c);
    let ign_id = [id_conta_claude(&c.to_string_lossy())];
    assert_eq!(descobrir(&h.0, &[], &[], &ign_id)[0].pasta, b);
    // Registrada não volta como descoberta; a identidade dela também não.
    let achadas = descobrir(&h.0, &[], std::slice::from_ref(&b), &[]);
    assert_eq!(achadas.iter().map(|x| &x.pasta).collect::<Vec<_>>(), [&c]);
    // Pasta de CLAUDE_CONFIG_DIR fora da home.
    let achadas = descobrir(&h.0, std::slice::from_ref(&d), &[], &[]);
    assert!(achadas.iter().any(|x| x.pasta == d));
    // Principal nunca vira extra, nem pelo ambiente.
    let principal = pasta_principal(&h.0);
    fs::create_dir_all(&principal).unwrap();
    fs::write(
        principal.join(".claude.json"),
        br#"{"oauthAccount":{"accountUuid":"zzz"}}"#,
    )
    .unwrap();
    assert!(
        descobrir(&h.0, &[principal], &[], &[])
            .iter()
            .all(|x| x.pasta.file_name().unwrap() != ".claude")
    );
}

#[test]
fn irmas_das_registradas_entram_e_o_total_e_limitado() {
    let h = Home::nova();
    let area = h.0.join("contas");
    let primeira = {
        let dir = area.join("c0");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(".claude.json"),
            r#"{"oauthAccount":{"accountUuid":"u0"}}"#,
        )
        .unwrap();
        dir
    };
    for i in 1..14 {
        let dir = area.join(format!("c{i:02}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(".claude.json"),
            format!(r#"{{"oauthAccount":{{"accountUuid":"u{i}"}}}}"#),
        )
        .unwrap();
    }
    let achadas = descobrir(&h.0, &[], &[primeira], &[]);
    // Uma registrada: sobram `MAXIMO_CONTAS - 1` vagas para as descobertas.
    assert_eq!(achadas.len(), MAXIMO_CONTAS - 1);
}

#[test]
fn duplicadas_so_une_fontes_com_identidade() {
    let fontes = vec![
        (
            "claude".to_string(),
            "Claude".to_string(),
            Some("k1".to_string()),
        ),
        (
            "claude:aaaaaaaa".to_string(),
            "Segunda".to_string(),
            Some("k1".to_string()),
        ),
        ("claude:bbbbbbbb".to_string(), "Terceira".to_string(), None),
        ("claude:cccccccc".to_string(), "Quarta".to_string(), None),
    ];
    let d = duplicadas(&fontes);
    assert_eq!(d.len(), 1);
    assert_eq!(d["claude:aaaaaaaa"], "Claude");
}

#[test]
fn sanear_tira_repetida_principal_e_excesso() {
    let principal = Path::new("D:\\dados\\.claude");
    let conta = |r: &str, p: &str| ContaRegistrada {
        rotulo: r.into(),
        pasta: PathBuf::from(p),
    };
    let entrada = vec![
        conta("A", "D:\\dados\\.claude-a"),
        conta("Repetida", "d:/dados/.claude-a/"),
        conta("Principal", "D:\\dados\\.claude\\"),
        conta("relativa", ".claude-r"),
        conta("  ", "D:\\dados\\.claude-b"),
    ];
    let s = sanear(&entrada, principal);
    assert_eq!(s.len(), 2);
    assert_eq!(s[0].rotulo, "A");
    assert_eq!(s[1].rotulo, "Claude 3");
    let muitas: Vec<ContaRegistrada> = (0..20).map(|i| conta("x", &format!("D:\\c{i}"))).collect();
    assert_eq!(sanear(&muitas, principal).len(), MAXIMO_CONTAS);
}

#[test]
fn login_e_slug() {
    let e = interpretar_login(
        "aviso\n{\"loggedIn\":true,\"authMethod\":\"claude.ai\",\"subscriptionType\":\"max\"}\nfim",
    )
    .unwrap();
    assert!(e.logado);
    assert_eq!(e.metodo.as_deref(), Some("claude.ai"));
    assert_eq!(e.assinatura.as_deref(), Some("max"));
    assert!(!interpretar_login(r#"{"loggedIn":false}"#).unwrap().logado);
    assert!(interpretar_login(r#"{"loggedIn":"sim"}"#).is_none());
    assert!(interpretar_login("sem json").is_none());
    assert!(interpretar_login("").is_none());
    assert_eq!(slug("Trabalho Çã_Ótimo  2"), "trabalho-ca-otimo-2");
    assert_eq!(slug("--"), "");
    assert_eq!(slug(&"a".repeat(60)).len(), 40);
}

#[test]
fn protocolo_envia_uma_vez_e_espera_o_quadro_estavel() {
    let s = Duration::from_secs;
    let mut p = Protocolo::novo();
    assert_eq!(
        p.observar("Claude Code\nOpus 5.5 · Claude Max", s(0)),
        Ok(false)
    );
    assert_eq!(
        p.observar("Claude Code\nOpus 5.5 · Claude Max\n❯", s(1)),
        Ok(true)
    );
    assert!(p.pedido_enviado());
    assert_eq!(
        p.observar("Claude Code\nOpus 5.5 · Claude Max\n❯", s(2)),
        Ok(false)
    );
    assert!(!p.pronto(s(3)), "quadro não mudou depois do pedido");
    assert_eq!(p.observar("Current session\n40% used", s(3)), Ok(false));
    assert!(!p.pronto(s(3)));
    assert!(p.pronto(s(4)));
    assert!(p.observar("Please sign in", s(5)).is_err());
    let mut q = Protocolo::novo();
    q.observar("Claude Code\nOpus 5.5 · Claude Max\n❯", s(0))
        .unwrap();
    q.observar("Refreshing…", s(1)).unwrap();
    assert!(!q.pronto(s(5)), "ainda carregando");
    assert!(interpretar("Refreshing…", 0).is_err());
}

#[test]
fn plano_vale_mesmo_sem_identidade() {
    let so_plano = br#"{"oauthAccount":{"emailAddress":"  ","organizationType":"claude_team"}}"#;
    assert!(identidade_do_json(so_plano).is_none());
    assert_eq!(plano_do_json(so_plano).as_deref(), Some("Team"));
    assert_eq!(
        plano_do_json(
            br#"{"oauthAccount":{"displayName":"Fulano","organizationType":"claude_novo"}}"#
        ),
        None
    );
    assert_eq!(plano_do_json(br#"{"outro":1}"#), None);
}
