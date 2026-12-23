//! Testes do motor: relógio falso, sensores e provedores sintéticos, pastas isoladas em
//! `temp_dir`. Nada toca a telemetria real nem consulta IA.

use nexobar_armazem::atomico::gravar_atomico;
use nexobar_armazem::pastas::{Pastas, So};
use nexobar_armazem::trava::Trava;
use nexobar_contrato::Pedido;
use nexobar_contrato::atual::Atual;
use nexobar_contrato::ia::{Ia, Janela};
use nexobar_contrato::leitura::{TAM_ATUAL, TAM_IA, ler};
use nexobar_contrato::nulavel::Nulavel;
use nexobar_motor::relogio::{Falso, Relogio};
use nexobar_motor::sintetico::SensoresSinteticos;
use nexobar_motor::{
    ContaAlvo, Dependencias, ErroAbrir, Execucao, Falha, Identidade, LeituraIa, Motor, Provedor,
};
use serde_json::Value;
use std::fmt;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 14/12/2026 16:00 em -03:00, o `ts` das fixtures.
const T0: i64 = 1_797_274_800;

// ---- apoio ----

struct Pasta(PathBuf);

impl Pasta {
    fn nova() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "nexobar-motor-teste-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&p);
        // Só a raiz existe: o serviço cria `tel` e `cfg` (permissões do contrato).
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn pastas(&self) -> Pastas {
        Pastas {
            telemetria: self.0.join("tel"),
            vivo: self.0.join("vivo"),
            config: self.0.join("cfg"),
        }
    }

    fn tel(&self, nome: &str) -> PathBuf {
        self.0.join("tel").join(nome)
    }

    fn vivo(&self, nome: &str) -> PathBuf {
        self.0.join("vivo").join(nome)
    }

    fn servico_json(&self) -> PathBuf {
        self.0.join("cfg").join("servico.json")
    }
}

impl Drop for Pasta {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

type Comportamento = Box<dyn FnMut(&ContaAlvo, i64) -> Result<LeituraIa, Falha> + Send>;

/// Provedor de teste: o teste decide o que cada consulta devolve e vê o que foi chamado.
#[derive(Clone)]
struct Roteiro {
    cliente: &'static str,
    contas: Arc<Mutex<Vec<ContaAlvo>>>,
    comportamento: Arc<Mutex<Comportamento>>,
    chamadas: Arc<Mutex<Vec<(String, i64)>>>,
}

impl fmt::Debug for Roteiro {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Roteiro")
    }
}

fn alvo(id: &str, principal: bool) -> ContaAlvo {
    ContaAlvo {
        id: id.into(),
        rotulo: Some(id.into()),
        principal,
    }
}

fn leitura(agora: i64) -> LeituraIa {
    LeituraIa {
        chave: None,
        conta: None,
        plano: Some("Max".into()),
        origem: Some("teste".into()),
        janelas: vec![
            Janela {
                id: "session".into(),
                uso: Nulavel::Valor(42.0.into()),
                reset: Nulavel::Valor(agora + 3600),
                ..Janela::default()
            },
            Janela {
                id: "weekly".into(),
                uso: Nulavel::Valor(61.0.into()),
                reset: Nulavel::Valor(agora + 7 * 86_400),
                ..Janela::default()
            },
        ],
    }
}

impl Roteiro {
    fn novo(cliente: &'static str, contas: Vec<ContaAlvo>) -> Self {
        Self {
            cliente,
            contas: Arc::new(Mutex::new(contas)),
            comportamento: Arc::new(Mutex::new(Box::new(|_, agora| Ok(leitura(agora))))),
            chamadas: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn claude() -> Self {
        Self::novo("claude", vec![alvo("claude", true)])
    }

    fn codex() -> Self {
        Self::novo("codex", vec![alvo("codex", true)])
    }

    fn definir(&self, f: impl FnMut(&ContaAlvo, i64) -> Result<LeituraIa, Falha> + Send + 'static) {
        *self.comportamento.lock().unwrap() = Box::new(f);
    }

    fn total(&self) -> usize {
        self.chamadas.lock().unwrap().len()
    }
}

impl Provedor for Roteiro {
    fn cliente(&self) -> &str {
        self.cliente
    }

    fn contas(&self, _: &nexobar_contrato::Servico) -> Vec<ContaAlvo> {
        self.contas.lock().unwrap().clone()
    }

    fn consultar(&self, conta: &ContaAlvo, agora: i64) -> Result<LeituraIa, Falha> {
        self.chamadas
            .lock()
            .unwrap()
            .push((conta.id.clone(), agora));
        (self.comportamento.lock().unwrap())(conta, agora)
    }
}

fn identidade(so: So) -> Identidade {
    Identidade {
        host: "host-de-teste".into(),
        produtor: nexobar_contrato::produtor("0.0.0", "linux"),
        so,
    }
}

fn abrir(
    p: &Pasta,
    relogio: &Arc<Falso>,
    provedores: &[&Roteiro],
    execucao: Execucao,
) -> Result<Motor, ErroAbrir> {
    abrir_so(p, relogio, provedores, execucao, So::Linux)
}

fn abrir_so(
    p: &Pasta,
    relogio: &Arc<Falso>,
    provedores: &[&Roteiro],
    execucao: Execucao,
    so: So,
) -> Result<Motor, ErroAbrir> {
    let deps = Dependencias {
        relogio: relogio.clone(),
        sensores: Box::new(SensoresSinteticos::novo()),
        provedores: provedores
            .iter()
            .map(|r| Arc::new((*r).clone()) as Arc<dyn Provedor>)
            .collect(),
    };
    Motor::abrir(p.pastas(), identidade(so), deps, execucao)
}

fn relogio(epoch: i64) -> Arc<Falso> {
    Arc::new(Falso::novo(epoch))
}

/// Avança o relógio `s` segundos, um passo por segundo, como o laço real.
fn rodar(motor: &mut Motor, relogio: &Falso, s: i64) -> Vec<bool> {
    (0..s)
        .map(|_| {
            let tique = motor.passo().tique;
            relogio.dormir(Duration::from_secs(1));
            tique
        })
        .collect()
}

fn ia_json(p: &Pasta) -> Ia {
    ler(&fs::read(p.tel("ia.json")).unwrap(), true, Some(TAM_IA)).unwrap()
}

fn atual_json(p: &Pasta) -> Atual {
    ler(
        &fs::read(p.tel("atual.json")).unwrap(),
        true,
        Some(TAM_ATUAL),
    )
    .unwrap()
}

fn estado_json(p: &Pasta) -> Value {
    let bytes = fs::read(p.tel("estado.json")).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

fn conta<'a>(ia: &'a Ia, id: &str) -> &'a nexobar_contrato::ia::Conta {
    ia.contas
        .iter()
        .find(|c| c.id.as_deref() == Some(id))
        .unwrap_or_else(|| panic!("conta {id} ausente de {:?}", ia.contas.len()))
}

fn escrever_config(p: &Pasta, texto: &str, mtime_s: u64) {
    let destino = p.servico_json();
    gravar_atomico(&destino, texto.as_bytes()).unwrap();
    // O `mtime` do sistema de arquivos pode ser grosseiro: o teste fixa um valor próprio.
    let f = File::options().write(true).open(&destino).unwrap();
    f.set_modified(UNIX_EPOCH + Duration::from_secs(1_700_000_000 + mtime_s))
        .unwrap();
}

fn python() -> Option<&'static str> {
    ["python3", "python"].into_iter().find(|p| {
        Command::new(p)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    })
}

/// Roda o conferidor Python sobre a pasta e o `servico.json`. Devolve (saiu 0, texto).
fn conferir(p: &Pasta, agora: i64) -> (bool, String) {
    conferir_com(p, agora, true)
}

/// Como `conferir`; `com_config` falso deixa o `servico.json` de fora (o teste o estragou de
/// propósito).
fn conferir_com(p: &Pasta, agora: i64, com_config: bool) -> (bool, String) {
    let Some(py) = python() else {
        panic!("Python 3 ausente: o oráculo do contrato não pode ser dispensado");
    };
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut comando = Command::new(py);
    comando
        .arg(raiz.join("scripts/conferir-telemetria.py"))
        .arg("--pasta")
        .arg(p.0.join("tel"))
        .args(["--agora", &agora.to_string()]);
    if com_config {
        comando.arg("--config").arg(p.servico_json());
    }
    let saida = comando.output().unwrap();
    let texto = String::from_utf8_lossy(&saida.stdout).into_owned()
        + &String::from_utf8_lossy(&saida.stderr);
    (saida.status.success(), texto)
}

/// Arquivo que o teste cria na pasta de telemetria, com a permissão do contrato (`0600`): o
/// conferidor recusa outro modo no POSIX.
fn escrever_privado(caminho: &Path, bytes: &[u8]) {
    fs::write(caminho, bytes).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(caminho, fs::Permissions::from_mode(0o600)).unwrap();
    }
}

fn mtime_em(caminho: &Path, epoch: i64) {
    let f = File::options().write(true).open(caminho).unwrap();
    f.set_modified(UNIX_EPOCH + Duration::from_secs(u64::try_from(epoch).unwrap()))
        .unwrap();
}

fn texto_erros(motor: &Motor) -> String {
    motor.erros().join(" | ")
}

// ---- tique e arquivos ----

#[test]
fn passo_grava_os_arquivos_do_contrato_e_o_conferidor_aceita() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let (claude, codex) = (Roteiro::claude(), Roteiro::codex());
    let mut motor = abrir(&p, &r, &[&claude, &codex], Execucao::Sincrona).unwrap();
    let passo = motor.passo();
    assert!(passo.tique && passo.atual_gravado);

    let atual = atual_json(&p);
    assert_eq!((atual.v, atual.rev, atual.ts), (1, Some(2), T0));
    assert_eq!(atual.host, "host-de-teste");
    assert_eq!(atual.cadencia_s, Some(5));
    assert_eq!(atual.hora.as_deref(), Some("2026-12-14T16:00:00-03:00"));
    assert_eq!(atual.produtor.as_deref(), Some("nexobar/0.0.0 (linux)"));
    assert_eq!(atual.gpus.as_ref().map(Vec::len), Some(2));
    assert_eq!(
        atual.gpus.as_ref().unwrap()[1]
            .pci
            .valor()
            .map(String::as_str),
        Some("10de:2684@01:00.0")
    );
    let ia = atual.ia.valor().expect("bloco ia no atual.json").clone();
    assert_eq!(ia.contas.len(), 2, "uma conta por provedor sintético");

    let estado = estado_json(&p);
    assert_eq!(estado["pid"], std::process::id());
    assert_eq!(estado["ultimo_tique"], T0);
    assert_eq!(estado["maquina_s"], 5);
    assert!(estado.get("consultando").is_none());

    assert!(
        p.servico_json().is_file(),
        "servico.json criado nos padrões"
    );
    let (ok, texto) = conferir(&p, T0);
    assert!(ok, "conferidor recusou:\n{texto}");
}

#[test]
fn tique_roda_a_cada_maquina_s() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let mut motor = abrir(&p, &r, &[], Execucao::Sincrona).unwrap();
    let ticks = rodar(&mut motor, &r, 16);
    let quando: Vec<usize> = ticks
        .iter()
        .enumerate()
        .filter_map(|(i, t)| t.then_some(i))
        .collect();
    assert_eq!(quando, [0, 5, 10, 15]);
}

#[test]
fn historico_a_cada_historico_s_sem_o_bloco_ia() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let claude = Roteiro::claude();
    let mut motor = abrir(&p, &r, &[&claude], Execucao::Sincrona).unwrap();
    rodar(&mut motor, &r, 61);
    let texto = fs::read_to_string(p.tel("2026-12-14.jsonl")).unwrap();
    let linhas: Vec<&str> = texto.lines().collect();
    assert_eq!(linhas.len(), 3, "t0, t0+30 e t0+60: {texto}");
    for l in &linhas {
        let v: Value = serde_json::from_str(l).unwrap();
        assert_eq!(v["v"], 1);
        assert!(v.get("ia").is_none(), "o histórico é da máquina");
        assert!(v.get("cpu").is_some());
    }
}

#[test]
fn historico_troca_de_arquivo_na_meia_noite_local() {
    let p = Pasta::nova();
    // 2026-12-15T02:59:55Z = 2026-12-14T23:59:55-03:00.
    let r = relogio(Data15::utc_meia_noite() + 3 * 3600 - 5);
    let mut motor = abrir(&p, &r, &[], Execucao::Sincrona).unwrap();
    rodar(&mut motor, &r, 40);
    assert!(p.tel("2026-12-14.jsonl").is_file());
    assert!(
        p.tel("2026-12-15.jsonl").is_file(),
        "depois da meia-noite local o histórico muda de dia"
    );
}

/// 2026-12-15T00:00:00Z.
struct Data15;
impl Data15 {
    fn utc_meia_noite() -> i64 {
        nexobar_armazem::data::Data::nova(2026, 12, 15)
            .unwrap()
            .dias()
            * 86_400
    }
}

#[test]
fn retencao_apaga_so_o_vencido_a_cada_hora() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let mut motor = abrir(&p, &r, &[], Execucao::Sincrona).unwrap();
    let velho = p.tel("2026-11-01.jsonl");
    let recente = p.tel("2026-12-10.jsonl");
    let log_velho = p.tel("logs/servico-2026-11-01.log");
    for f in [&velho, &recente, &log_velho] {
        fs::write(f, b"{\"v\":1}\n").unwrap();
    }
    motor.passo();
    assert!(
        !velho.exists() && !log_velho.exists(),
        "vencidos saem no primeiro tique"
    );
    assert!(recente.exists());
    // Dentro da mesma hora, o arquivo vencido que reaparece fica até a próxima rodada.
    fs::write(&velho, b"{\"v\":1}\n").unwrap();
    r.avancar(3500);
    motor.passo();
    assert!(velho.exists());
    r.avancar(200);
    motor.passo();
    assert!(!velho.exists());
}

#[test]
fn windows_grava_ascii_e_os_outros_utf8() {
    for (so, ascii) in [(So::Windows, true), (So::Linux, false), (So::Macos, false)] {
        let p = Pasta::nova();
        let r = relogio(T0);
        let (claude, codex) = (Roteiro::claude(), Roteiro::codex());
        claude.definir(|_, agora| {
            Ok(LeituraIa {
                janelas: vec![Janela {
                    id: "session".into(),
                    nome: Nulavel::Valor("Sessão".into()),
                    reset: Nulavel::Valor(agora + 10),
                    ..Janela::default()
                }],
                ..LeituraIa::default()
            })
        });
        let mut motor = abrir_so(&p, &r, &[&claude, &codex], Execucao::Sincrona, so).unwrap();
        motor.passo();
        // O estado.json só tem acento quando há erro com acento; atual e ia levam "Sessão".
        for arq in ["atual.json", "ia.json"] {
            let bytes = fs::read(p.tel(arq)).unwrap();
            assert_eq!(bytes.is_ascii(), ascii, "{arq} em {so:?}");
        }
        assert!(fs::read(p.tel("estado.json")).unwrap().is_ascii() || !ascii);
        let ia = fs::read_to_string(p.tel("ia.json")).unwrap();
        if ascii {
            assert!(ia.contains("Sess\\u00e3o"));
        } else {
            assert!(ia.contains("Sessão"));
        }
        // As duas codificações dizem a mesma coisa.
        assert_eq!(ia_json(&p).contas.len(), 2);
    }
}

// ---- configuração ----

#[test]
fn servico_json_ausente_e_criado_com_os_padroes() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let motor = abrir(&p, &r, &[], Execucao::Sincrona).unwrap();
    let texto = fs::read_to_string(p.servico_json()).unwrap();
    let v: Value = serde_json::from_str(&texto).unwrap();
    assert_eq!(v["maquina_s"], 5);
    assert_eq!(v["ia_s"], 300);
    assert_eq!(v["retencao_dias"], 14);
    assert_eq!(v["historico_s"], 30);
    assert_eq!(v["provedores"]["copilot"], false);
    assert_eq!(motor.config().efetivo.faixas.maquina_s, 5);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let modo = fs::metadata(p.servico_json()).unwrap().permissions().mode() & 0o777;
        assert_eq!(modo, 0o600);
    }
}

#[test]
fn valor_fora_da_faixa_vira_o_limite_e_vai_ao_estado() {
    let p = Pasta::nova();
    let r = relogio(T0);
    fs::create_dir_all(p.0.join("cfg")).unwrap();
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::copy(
        raiz.join("fixtures/telemetria/servico-fora-da-faixa.json"),
        p.servico_json(),
    )
    .unwrap();
    let mut motor = abrir(&p, &r, &[], Execucao::Sincrona).unwrap();
    let faixas = motor.config().efetivo.faixas;
    assert_eq!(
        (
            faixas.maquina_s,
            faixas.ia_s,
            faixas.retencao_dias,
            faixas.historico_s
        ),
        (2, 120, 365, 2)
    );
    motor.passo();
    let ajustes = estado_json(&p)["ajustes"].as_array().unwrap().clone();
    assert_eq!(ajustes.len(), 4, "{ajustes:?}");
    assert_eq!(atual_json(&p).cadencia_s, Some(2));
    assert_eq!(ia_json(&p).cadencia_s, Some(120));
    let (ok, texto) = conferir(&p, T0);
    assert!(ok, "{texto}");
}

#[test]
fn editar_o_servico_json_muda_a_cadencia_com_o_laco_rodando() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let mut motor = abrir(&p, &r, &[], Execucao::Sincrona).unwrap();
    // Cadência padrão: tiques em 0 e 5.
    assert_eq!(rodar(&mut motor, &r, 8).iter().filter(|t| **t).count(), 2);

    // 2 s: o tique devido já passou (5 + 2 = 7 < 8), então roda no passo seguinte.
    escrever_config(&p, r#"{"v":1,"maquina_s":2}"#, 1);
    let ticks = rodar(&mut motor, &r, 7);
    let quando: Vec<usize> = ticks
        .iter()
        .enumerate()
        .filter_map(|(i, t)| t.then_some(i))
        .collect();
    assert_eq!(quando, [0, 2, 4, 6], "de 2 em 2 s a partir da recarga");
    assert_eq!(atual_json(&p).cadencia_s, Some(2));
    assert_eq!(estado_json(&p)["maquina_s"], 2);

    // Aumenta para 10 s: o próximo tique é 10 s depois do último.
    escrever_config(&p, r#"{"v":1,"maquina_s":10}"#, 2);
    let ticks = rodar(&mut motor, &r, 12);
    let quando: Vec<usize> = ticks
        .iter()
        .enumerate()
        .filter_map(|(i, t)| t.then_some(i))
        .collect();
    // O último tique foi em T0+14; o novo passo 0 é T0+15.
    assert_eq!(quando, [9], "um tique só, 10 s depois do último");
    assert_eq!(atual_json(&p).cadencia_s, Some(10));
}

#[test]
fn mtime_diferente_com_o_mesmo_tamanho_tambem_recarrega() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let mut motor = abrir(&p, &r, &[], Execucao::Sincrona).unwrap();
    escrever_config(&p, r#"{"v":1,"maquina_s":11}"#, 10);
    rodar(&mut motor, &r, 2);
    assert_eq!(motor.config().efetivo.faixas.maquina_s, 11);
    // Mesmo tamanho (11 e 12 têm dois dígitos), só o `mtime` muda.
    escrever_config(&p, r#"{"v":1,"maquina_s":12}"#, 20);
    rodar(&mut motor, &r, 2);
    assert_eq!(motor.config().efetivo.faixas.maquina_s, 12);
}

#[test]
fn json_invalido_mantem_a_configuracao_anterior_e_registra_o_erro() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let mut motor = abrir(&p, &r, &[], Execucao::Sincrona).unwrap();
    escrever_config(&p, r#"{"v":1,"maquina_s":3}"#, 1);
    rodar(&mut motor, &r, 2);
    assert_eq!(motor.config().efetivo.faixas.maquina_s, 3);

    escrever_config(&p, r#"{"v":1,"maquina_s":"#, 2);
    rodar(&mut motor, &r, 6);
    assert_eq!(
        motor.config().efetivo.faixas.maquina_s,
        3,
        "a configuração anterior continua"
    );
    assert_eq!(
        motor.erros().len(),
        1,
        "um erro só, sem repetir a cada passo"
    );
    assert!(texto_erros(&motor).contains("configuração inválida"));
    let estado = estado_json(&p);
    assert_eq!(estado["erros"].as_array().unwrap().len(), 1);
    assert_eq!(estado["maquina_s"], 3);

    // v diferente de 1 também não vale.
    escrever_config(&p, r#"{"v":2,"maquina_s":9}"#, 3);
    rodar(&mut motor, &r, 2);
    assert_eq!(motor.config().efetivo.faixas.maquina_s, 3);
    assert_eq!(motor.erros().len(), 2);

    // Arquivo corrigido: a configuração nova vale.
    escrever_config(&p, r#"{"v":1,"maquina_s":4}"#, 4);
    rodar(&mut motor, &r, 2);
    assert_eq!(motor.config().efetivo.faixas.maquina_s, 4);
}

#[test]
fn erro_de_configuracao_nao_leva_o_valor_recusado_para_estado_nem_log() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let mut motor = abrir(&p, &r, &[], Execucao::Sincrona).unwrap();
    // O serde cita o valor recusado no texto do erro: aqui, um e-mail e um caminho.
    escrever_config(
        &p,
        r#"{"v":1,"claude":{"ignoradas":"pessoa@example.com","pasta_trabalho":["C:\\Users\\x"]}}"#,
        1,
    );
    rodar(&mut motor, &r, 3);
    assert_eq!(
        motor.config().efetivo.faixas.maquina_s,
        5,
        "a anterior continua"
    );
    assert!(texto_erros(&motor).contains("configuração inválida"));
    let estado = fs::read_to_string(p.tel("estado.json")).unwrap();
    assert!(
        !estado.contains('@') && !estado.contains("Users"),
        "{estado}"
    );
    let log = fs::read_to_string(p.tel(&format!("logs/servico-{}.log", "2026-12-14"))).unwrap();
    assert!(!log.contains('@') && !log.contains("Users"), "{log}");
    // O conferidor varre estado e log atrás de e-mail inteiro e caminho pessoal.
    let (ok, texto) = conferir_com(&p, T0, false);
    assert!(ok, "{texto}");
}

#[test]
fn servico_json_que_some_com_o_servico_no_ar_mantem_a_configuracao() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let mut motor = abrir(&p, &r, &[], Execucao::Sincrona).unwrap();
    escrever_config(&p, r#"{"v":1,"maquina_s":3}"#, 1);
    rodar(&mut motor, &r, 2);
    fs::remove_file(p.servico_json()).unwrap();
    rodar(&mut motor, &r, 3);
    assert_eq!(motor.config().efetivo.faixas.maquina_s, 3);
    assert!(
        !p.servico_json().exists(),
        "o serviço não recria o arquivo que o usuário apagou"
    );
}

#[test]
fn provedor_desligado_some_do_ia_json_e_volta_ao_ligar() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let (claude, codex) = (Roteiro::claude(), Roteiro::codex());
    let mut motor = abrir(&p, &r, &[&claude, &codex], Execucao::Sincrona).unwrap();
    motor.passo();
    assert_eq!(ia_json(&p).contas.len(), 2);

    escrever_config(&p, r#"{"v":1,"provedores":{"codex":false}}"#, 1);
    rodar(&mut motor, &r, 2);
    let ia = ia_json(&p);
    assert_eq!(ia.contas.len(), 1);
    assert_eq!(ia.contas[0].cliente, "claude");
    let antes = codex.total();

    escrever_config(&p, r#"{"v":1,"provedores":{"codex":true}}"#, 2);
    rodar(&mut motor, &r, 2);
    assert_eq!(ia_json(&p).contas.len(), 2);
    assert_eq!(codex.total(), antes + 1, "volta a ser consultado ao ligar");
}

// ---- agenda de IA ----

#[test]
fn reaberto_dentro_de_proximo_nao_consulta() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let (claude, codex) = (Roteiro::claude(), Roteiro::codex());
    {
        let mut motor = abrir(&p, &r, &[&claude, &codex], Execucao::Sincrona).unwrap();
        motor.passo();
    }
    assert_eq!((claude.total(), codex.total()), (1, 1));
    let antes = ia_json(&p);

    // Reabre 60 s depois, com provedores novos que contam as consultas.
    r.avancar(60);
    let (claude2, codex2) = (Roteiro::claude(), Roteiro::codex());
    let mut motor = abrir(&p, &r, &[&claude2, &codex2], Execucao::Sincrona).unwrap();
    rodar(&mut motor, &r, 10);
    assert_eq!(
        (claude2.total(), codex2.total()),
        (0, 0),
        "dentro de proximo"
    );
    let depois = ia_json(&p);
    for id in ["claude", "codex"] {
        assert_eq!(conta(&antes, id).tentado, conta(&depois, id).tentado);
        assert_eq!(conta(&antes, id).lido, conta(&depois, id).lido);
        assert_eq!(conta(&antes, id).janelas, conta(&depois, id).janelas);
    }
    // O estado.json do processo novo já avisa o `proximo` retomado.
    assert_eq!(estado_json(&p)["proximo"]["claude"], T0 + 300);

    // Chegou o `proximo`: consulta.
    r.definir(T0 + 300);
    motor.passo();
    assert_eq!((claude2.total(), codex2.total()), (1, 1));
    assert_eq!(
        conta(&ia_json(&p), "claude").tentado,
        Nulavel::Valor(T0 + 300)
    );
}

#[test]
fn conta_com_erro_no_ia_json_anterior_e_consultada_na_partida() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let kiro = Roteiro::novo("kiro", vec![alvo("kiro", true)]);
    kiro.definir(|_, _| Err(Falha::indisponivel("consulta indisponível")));
    {
        let mut motor = abrir(&p, &r, &[&kiro], Execucao::Sincrona).unwrap();
        motor.passo();
    }
    assert_eq!(conta(&ia_json(&p), "kiro").proximo, Nulavel::Valor(T0 + 60));
    r.avancar(5);
    let kiro2 = Roteiro::novo("kiro", vec![alvo("kiro", true)]);
    let mut motor = abrir(&p, &r, &[&kiro2], Execucao::Sincrona).unwrap();
    motor.passo();
    assert_eq!(kiro2.total(), 1, "com erro, a partida não espera o proximo");
}

#[test]
fn pedido_antes_de_30_s_e_descartado_e_depois_consulta() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let (claude, codex) = (Roteiro::claude(), Roteiro::codex());
    let mut motor = abrir(&p, &r, &[&claude, &codex], Execucao::Sincrona).unwrap();
    motor.passo();
    let pedidos = p.tel("pedidos");

    // 10 s depois da tentativa: o arquivo some e nada é consultado, nem depois.
    r.avancar(10);
    nexobar_armazem::pedidos::pedir(&pedidos, &Pedido::Cliente("codex".into())).unwrap();
    motor.passo();
    assert!(
        !pedidos.join("ia-codex.pedido").exists(),
        "pedido consumido"
    );
    assert_eq!(codex.total(), 1);
    rodar(&mut motor, &r, 40);
    assert_eq!(codex.total(), 1, "descartado, não adiado");

    // 31 s depois da última tentativa: vale. Só o cliente pedido é consultado.
    let tentado = match conta(&ia_json(&p), "codex").tentado {
        Nulavel::Valor(t) => t,
        ref outro => panic!("{outro:?}"),
    };
    r.definir(tentado + 31);
    nexobar_armazem::pedidos::pedir(&pedidos, &Pedido::Cliente("codex".into())).unwrap();
    motor.passo();
    assert_eq!((claude.total(), codex.total()), (1, 2));
    assert_eq!(
        conta(&ia_json(&p), "codex").tentado,
        Nulavel::Valor(tentado + 31)
    );

    // `ia-todos` consulta todos que passaram de 30 s.
    r.avancar(31);
    nexobar_armazem::pedidos::pedir(&pedidos, &Pedido::Todos).unwrap();
    motor.passo();
    assert_eq!((claude.total(), codex.total()), (2, 3));
}

#[test]
fn pedido_ignora_o_proximo_de_uma_conta_em_espera_crescente() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let kiro = Roteiro::novo("kiro", vec![alvo("kiro", true)]);
    kiro.definir(|_, _| Err(Falha::indisponivel("consulta indisponível")));
    let mut motor = abrir(&p, &r, &[&kiro], Execucao::Sincrona).unwrap();
    motor.passo();
    assert_eq!(conta(&ia_json(&p), "kiro").proximo, Nulavel::Valor(T0 + 60));
    r.avancar(35);
    nexobar_armazem::pedidos::pedir(&p.tel("pedidos"), &Pedido::Todos).unwrap();
    motor.passo();
    assert_eq!(
        kiro.total(),
        2,
        "o pedido passa por cima do proximo (T0 + 60)"
    );
    // Falha seguida: espera de 120 s.
    assert_eq!(
        conta(&ia_json(&p), "kiro").proximo,
        Nulavel::Valor(T0 + 35 + 120)
    );
}

#[test]
fn pedido_de_cliente_desligado_ou_desconhecido_e_so_consumido() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let claude = Roteiro::claude();
    let mut motor = abrir(&p, &r, &[&claude], Execucao::Sincrona).unwrap();
    motor.passo();
    r.avancar(60);
    let pedidos = p.tel("pedidos");
    nexobar_armazem::pedidos::pedir(&pedidos, &Pedido::Cliente("kiro".into())).unwrap();
    fs::write(pedidos.join("qualquer.pedido"), b"").unwrap();
    motor.passo();
    assert!(!pedidos.join("ia-kiro.pedido").exists());
    assert!(
        pedidos.join("qualquer.pedido").exists(),
        "nome fora do contrato fica"
    );
    assert_eq!(claude.total(), 1);
}

#[test]
fn falha_espera_60_dobrando_ate_1800_e_900_no_limite_de_taxa() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let kiro = Roteiro::novo("kiro", vec![alvo("kiro", true)]);
    let falha = Arc::new(Mutex::new(Falha::indisponivel("consulta indisponível")));
    let f = falha.clone();
    kiro.definir(move |_, _| Err(f.lock().unwrap().clone()));
    let mut motor = abrir(&p, &r, &[&kiro], Execucao::Sincrona).unwrap();

    let mut esperas = Vec::new();
    for _ in 0..8 {
        motor.passo();
        let c = conta(&ia_json(&p), "kiro").clone();
        let (Nulavel::Valor(tentado), Nulavel::Valor(proximo)) = (c.tentado, c.proximo) else {
            panic!("sem tentado/proximo");
        };
        esperas.push(proximo - tentado);
        assert_eq!(c.erro, Nulavel::Valor("consulta indisponível".into()));
        assert_eq!(c.lido, Nulavel::Nulo, "nunca leu bem");
        r.definir(proximo);
    }
    assert_eq!(esperas, [60, 120, 240, 480, 960, 1800, 1800, 1800]);

    *falha.lock().unwrap() = Falha::limite_de_taxa("limite de consultas");
    motor.passo();
    let c = conta(&ia_json(&p), "kiro").clone();
    let (Nulavel::Valor(tentado), Nulavel::Valor(proximo)) = (c.tentado, c.proximo) else {
        panic!();
    };
    assert_eq!(proximo - tentado, 900);

    // Leitura boa zera a espera e volta para ia_s.
    kiro.definir(|_, agora| Ok(leitura(agora)));
    r.definir(proximo);
    motor.passo();
    let c = conta(&ia_json(&p), "kiro").clone();
    assert_eq!(c.erro, Nulavel::Nulo);
    let (Nulavel::Valor(tentado), Nulavel::Valor(proximo)) = (c.tentado, c.proximo) else {
        panic!();
    };
    assert_eq!(proximo - tentado, 300);
    assert_eq!(c.lido, Nulavel::Valor(tentado));
    let (ok, texto) = conferir(&p, r.epoch());
    assert!(ok, "{texto}");
}

#[test]
fn claude_com_falha_espera_ia_s_e_guarda_a_ultima_leitura_boa() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let claude = Roteiro::claude();
    let mut motor = abrir(&p, &r, &[&claude], Execucao::Sincrona).unwrap();
    motor.passo();
    let boa = conta(&ia_json(&p), "claude").clone();
    assert_eq!(boa.janelas.len(), 2);

    claude.definir(|_, _| Err(Falha::indisponivel("consulta indisponível")));
    r.definir(T0 + 300);
    motor.passo();
    let c = conta(&ia_json(&p), "claude").clone();
    assert_eq!(c.erro, Nulavel::Valor("consulta indisponível".into()));
    assert_eq!(c.lido, Nulavel::Valor(T0), "lido muda só em leitura boa");
    assert_eq!(c.tentado, Nulavel::Valor(T0 + 300));
    assert_eq!(c.proximo, Nulavel::Valor(T0 + 600), "tentado + ia_s");
    assert_eq!(c.janelas.len(), 2, "janelas da última leitura boa");

    // A janela de sessão (reset em T0 + 3600) vence: some do arquivo; a semanal fica.
    claude.definir(|_, _| Err(Falha::limite_de_taxa("limite de consultas")));
    r.definir(T0 + 3700);
    motor.passo();
    let c = conta(&ia_json(&p), "claude").clone();
    let ids: Vec<&str> = c.janelas.iter().map(|j| j.id.as_str()).collect();
    assert_eq!(ids, ["weekly"]);
    assert_eq!(
        c.proximo,
        Nulavel::Valor(T0 + 3700 + 300),
        "limite de taxa do Claude também é ia_s"
    );
    let erros = estado_json(&p)["erros"].as_array().unwrap().len();
    assert_eq!(erros, 2);
    let (ok, texto) = conferir(&p, r.epoch());
    assert!(ok, "{texto}");
}

#[test]
fn ia_s_menor_encurta_o_proximo_de_quem_leu_bem() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let claude = Roteiro::claude();
    let mut motor = abrir(&p, &r, &[&claude], Execucao::Sincrona).unwrap();
    motor.passo();
    assert_eq!(
        conta(&ia_json(&p), "claude").proximo,
        Nulavel::Valor(T0 + 300)
    );
    escrever_config(&p, r#"{"v":1,"ia_s":120}"#, 1);
    rodar(&mut motor, &r, 3);
    assert_eq!(
        conta(&ia_json(&p), "claude").proximo,
        Nulavel::Valor(T0 + 120)
    );
    assert_eq!(estado_json(&p)["proximo"]["claude"], T0 + 120);
    r.definir(T0 + 120);
    motor.passo();
    assert_eq!(claude.total(), 2);
}

#[test]
fn principal_vai_primeiro_e_email_inteiro_e_mascarado() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let claude = Roteiro::novo(
        "claude",
        vec![alvo("claude:0a1b2c3d", false), alvo("claude", true)],
    );
    claude.definir(|c, agora| {
        Ok(LeituraIa {
            chave: Some(if c.principal {
                "1234567890abcdef".into()
            } else {
                "NAO-E-CHAVE".into()
            }),
            conta: Some(if c.principal {
                "pessoa@example.com".into()
            } else {
                "sem-arroba".into()
            }),
            ..leitura(agora)
        })
    });
    let mut motor = abrir(&p, &r, &[&claude], Execucao::Sincrona).unwrap();
    motor.passo();
    let ia = ia_json(&p);
    assert_eq!(
        ia.contas[0].id.as_deref(),
        Some("claude"),
        "a principal primeiro"
    );
    assert_eq!(
        ia.contas[0].conta,
        Nulavel::Valor("p***@example.com".into())
    );
    assert_eq!(
        ia.contas[0].chave,
        Nulavel::Valor("1234567890abcdef".into())
    );
    assert_eq!(ia.contas[1].conta, Nulavel::Nulo);
    assert_eq!(
        ia.contas[1].chave,
        Nulavel::Nulo,
        "chave fora do formato não vai a arquivo"
    );
    assert!(ia.violacoes().is_empty());
    let (ok, texto) = conferir(&p, T0);
    assert!(ok, "{texto}");
}

#[test]
fn erro_do_provedor_e_truncado_sem_controles() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let codex = Roteiro::codex();
    codex.definir(|_, _| {
        Err(Falha::indisponivel(format!(
            "linha 1\nlinha 2\t{}",
            "x".repeat(300)
        )))
    });
    let mut motor = abrir(&p, &r, &[&codex], Execucao::Sincrona).unwrap();
    motor.passo();
    let Nulavel::Valor(erro) = conta(&ia_json(&p), "codex").erro.clone() else {
        panic!("sem erro");
    };
    assert_eq!(erro.chars().count(), 120);
    assert!(!erro.chars().any(char::is_control));
}

#[test]
fn provedor_que_entra_em_panico_vira_falha_e_o_servico_segue() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let codex = Roteiro::codex();
    codex.definir(|_, _| panic!("falha de teste do provedor"));
    let mut motor = abrir(&p, &r, &[&codex], Execucao::Sincrona).unwrap();
    assert!(motor.passo().atual_gravado);
    let c = conta(&ia_json(&p), "codex").clone();
    assert_eq!(c.erro, Nulavel::Valor("consulta interrompida".into()));
    r.avancar(5);
    assert!(motor.passo().atual_gravado, "o tique continua");
}

#[test]
fn trava_do_cliente_ocupada_adia_sem_contar_como_falha() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let claude = Roteiro::claude();
    let mut motor = abrir(&p, &r, &[&claude], Execucao::Sincrona).unwrap();
    // Outro processo (o `nexobar diagnosticar-claude`) segura a trava do Claude.
    let trava = Trava::tentar(&p.pastas().ia_lock("claude")).unwrap();
    rodar(&mut motor, &r, 3);
    assert_eq!(claude.total(), 0);
    assert!(
        ia_json(&p).contas.is_empty(),
        "sem tentativa, sem conta no arquivo"
    );
    assert!(motor.erros().is_empty());
    drop(trava);
    // Depois de uma trava ocupada, a conta espera 5 s antes de tentar de novo.
    motor.passo();
    assert_eq!(claude.total(), 0);
    r.avancar(5);
    motor.passo();
    assert_eq!(claude.total(), 1);
    assert_eq!(conta(&ia_json(&p), "claude").erro, Nulavel::Nulo);
}

#[test]
fn segunda_instancia_sai_com_3_e_diz_o_pid() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let mut primeira = abrir(&p, &r, &[], Execucao::Sincrona).unwrap();
    primeira.passo();
    let erro = abrir(&p, &r, &[], Execucao::Sincrona).unwrap_err();
    assert_eq!(
        erro,
        ErroAbrir::JaEmExecucao {
            pid: Some(i64::from(std::process::id()))
        }
    );
    assert_eq!(erro.codigo_de_saida(), 3);
    assert_eq!(
        erro.to_string(),
        format!("serviço já em execução (pid {})", std::process::id())
    );
    drop(primeira);
    assert!(
        abrir(&p, &r, &[], Execucao::Sincrona).is_ok(),
        "trava solta ao fechar"
    );
}

// ---- complementos ----

#[test]
fn complemento_valido_entra_e_os_recusados_vao_ao_estado() {
    let p = Pasta::nova();
    let agora = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let agora = i64::try_from(agora).unwrap();
    let r = relogio(agora);
    let mut motor = abrir(&p, &r, &[], Execucao::Sincrona).unwrap();
    let comp = p.tel("complementos");
    escrever_privado(&comp.join("fila.json"), b"{\"jobs\":2}\n");
    fs::write(comp.join("cpu.json"), b"{\"x\":1}\n").unwrap(); // nome reservado
    fs::write(comp.join("velho.json"), b"{\"x\":1}\n").unwrap();
    mtime_em(&comp.join("velho.json"), agora - 3600);
    let mut grande = b"{\"x\":\"".to_vec();
    grande.extend(std::iter::repeat_n(b'a', 20 * 1024));
    grande.extend_from_slice(b"\"}\n");
    fs::write(comp.join("grande.json"), grande).unwrap();
    fs::write(comp.join("quebrado.json"), b"{\"x\":\n").unwrap();
    motor.passo();

    let atual: Value = serde_json::from_slice(&fs::read(p.tel("atual.json")).unwrap()).unwrap();
    assert_eq!(atual["fila"], serde_json::json!({"jobs": 2}));
    for fora in ["cpu", "velho", "grande", "quebrado"] {
        assert!(atual.get(fora).is_none() || fora == "cpu", "{fora}");
    }
    assert!(
        atual["cpu"].get("uso").is_some(),
        "o bloco cpu é do sensor, não do complemento"
    );
    let fora: Vec<String> = estado_json(&p)["complementos_fora"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["nome"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(fora, ["cpu", "grande", "quebrado", "velho"]);
    // O conferidor recusa os arquivos ruins, como deve; o serviço só os deixa fora da mescla.
    for ruim in ["cpu", "velho", "grande", "quebrado"] {
        fs::remove_file(comp.join(format!("{ruim}.json"))).unwrap();
    }
    let (ok, texto) = conferir(&p, agora);
    assert!(ok, "{texto}");
}

// ---- threads ----

#[test]
fn consulta_longa_aparece_em_consultando_sem_parar_o_tique_e_uma_por_cliente() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let claude = Roteiro::novo(
        "claude",
        vec![alvo("claude", true), alvo("claude:0a1b2c3d", false)],
    );
    let (libera, espera) = mpsc::channel::<()>();
    let espera = Mutex::new(espera);
    let primeira = Mutex::new(true);
    claude.definir(move |_, agora| {
        if std::mem::take(&mut *primeira.lock().unwrap()) {
            espera.lock().unwrap().recv().ok();
        }
        Ok(leitura(agora))
    });
    let mut motor = abrir(&p, &r, &[&claude], Execucao::Threads).unwrap();
    assert!(motor.passo().tique);
    assert_eq!(
        estado_json(&p)["consultando"],
        serde_json::json!(["claude"]),
        "só a principal consulta; a outra espera a vez do cliente"
    );

    // Com a consulta presa, o tique da máquina continua.
    r.avancar(5);
    assert!(motor.passo().tique);
    assert_eq!(atual_json(&p).ts, T0 + 5);
    assert_eq!(
        estado_json(&p)["consultando"],
        serde_json::json!(["claude"])
    );
    assert!(ia_json(&p).contas.is_empty());

    libera.send(()).unwrap();
    let limite = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        r.avancar(1);
        motor.passo();
        let ia = ia_json(&p);
        if ia.contas.len() == 2 && estado_json(&p).get("consultando").is_none() {
            break;
        }
        assert!(
            std::time::Instant::now() < limite,
            "consultas não terminaram"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(claude.total(), 2);
}

// ---- conferidor ----

#[test]
fn conferidor_aceita_pasta_com_falha_de_provedor_e_aviso_de_conta_com_erro() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let (claude, codex) = (Roteiro::claude(), Roteiro::codex());
    codex.definir(|_, _| Err(Falha::indisponivel("consulta indisponível")));
    let mut motor = abrir(&p, &r, &[&claude, &codex], Execucao::Sincrona).unwrap();
    rodar(&mut motor, &r, 12);
    let (ok, texto) = conferir(&p, r.epoch());
    assert!(ok, "{texto}");
    assert!(texto.contains("conta-com-erro"), "{texto}");
}

// ---- correções da revisão ----

#[test]
fn gpu_do_atual_e_a_principal_de_gpus() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let mut motor = abrir(&p, &r, &[], Execucao::Sincrona).unwrap();
    motor.passo();
    let atual = atual_json(&p);
    let gpus = atual.gpus.as_ref().unwrap();
    let principal = nexobar_contrato::atual::gpu_principal(gpus).unwrap();
    assert_eq!(principal.id, "gpu:1", "a dedicada de maior VRAM");
    let gpu = atual.gpu.valor().unwrap();
    assert_eq!(gpu.nome, principal.nome);
    assert_eq!(gpu.vram_total_mb, principal.vram_total_mb);
}

#[test]
fn conta_de_email_que_nao_mascara_para_o_formato_nao_vai_a_arquivo() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let claude = Roteiro::claude();
    claude.definir(|_, agora| {
        Ok(LeituraIa {
            conta: Some("a@b@c.com".into()),
            ..leitura(agora)
        })
    });
    let mut motor = abrir(&p, &r, &[&claude], Execucao::Sincrona).unwrap();
    motor.passo();
    assert_eq!(ia_json(&p).contas[0].conta, Nulavel::Nulo);
    for arq in ["ia.json", "atual.json", "estado.json"] {
        let texto = fs::read_to_string(p.tel(arq)).unwrap();
        assert!(!texto.contains("b@c.com"), "{arq}: {texto}");
    }
}

/// Sensores que gravam `pci` fora do formato (maiúsculas e função 8).
struct SensoresComPciRuim(SensoresSinteticos);

impl nexobar_motor::Sensores for SensoresComPciRuim {
    fn ler(&mut self) -> nexobar_motor::Leitura {
        let mut l = self.0.ler();
        let gpus = l.gpus.as_mut().unwrap();
        gpus[0].pci = Nulavel::Valor("8086:A780@00:02.0".into());
        gpus[1].pci = Nulavel::Valor("10de:2684@01:00.8".into());
        l
    }
}

/// Máquina sem GPU e sem outros blocos: o sensor diz `null`, o escritor grava `null`.
struct SensoresSemGpu(SensoresSinteticos);

impl nexobar_motor::Sensores for SensoresSemGpu {
    fn ler(&mut self) -> nexobar_motor::Leitura {
        let mut l = self.0.ler();
        l.gpu = Nulavel::Nulo;
        l.gpus = None;
        l.top_cpu = Nulavel::Nulo;
        l.ventoinhas_rpm = Nulavel::Nulo;
        l
    }
}

#[test]
fn maquina_sem_gpu_grava_null_e_o_conferidor_aceita() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let deps = Dependencias {
        relogio: r.clone(),
        sensores: Box::new(SensoresSemGpu(SensoresSinteticos::novo())),
        provedores: Vec::new(),
    };
    let mut motor =
        Motor::abrir(p.pastas(), identidade(So::Linux), deps, Execucao::Sincrona).unwrap();
    assert!(motor.passo().atual_gravado);
    let bruto: Value = serde_json::from_slice(&fs::read(p.tel("atual.json")).unwrap()).unwrap();
    for campo in ["gpu", "top_cpu", "ventoinhas_rpm"] {
        assert!(bruto.get(campo).is_some_and(Value::is_null), "{campo}");
    }
    assert!(bruto.get("gpus").is_none());
    let (ok, texto) = conferir(&p, T0);
    assert!(ok, "{texto}");
}

/// Sensores que publicam `volumes` (o Windows).
struct SensoresComVolumes(SensoresSinteticos);

impl nexobar_motor::Sensores for SensoresComVolumes {
    fn ler(&mut self) -> nexobar_motor::Leitura {
        let mut l = self.0.ler();
        l.volumes = Some(vec![nexobar_contrato::atual::Volume {
            nome: "C:".into(),
            total_gb: Nulavel::Valor(nexobar_contrato::medida::Medida(200.0)),
            livre_gb: Nulavel::Valor(nexobar_contrato::medida::Medida(35.2)),
            uso: Nulavel::Valor(nexobar_contrato::medida::Medida(82.0)),
            sistema: Some(true),
            ..Default::default()
        }]);
        l
    }
}

#[test]
fn volumes_saem_no_atual_e_sem_volumes_a_chave_nao_existe() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let deps = Dependencias {
        relogio: r.clone(),
        sensores: Box::new(SensoresComVolumes(SensoresSinteticos::novo())),
        provedores: Vec::new(),
    };
    let mut motor =
        Motor::abrir(p.pastas(), identidade(So::Linux), deps, Execucao::Sincrona).unwrap();
    assert!(motor.passo().atual_gravado);
    let bruto: Value = serde_json::from_slice(&fs::read(p.tel("atual.json")).unwrap()).unwrap();
    assert_eq!(bruto["volumes"][0]["nome"], "C:");
    assert_eq!(bruto["volumes"][0]["sistema"], true);
    assert_eq!(bruto["volumes"][0]["uso"], 82);
    let (ok, texto) = conferir(&p, T0);
    assert!(ok, "{texto}");

    let p2 = Pasta::nova();
    let deps2 = Dependencias {
        relogio: relogio(T0),
        sensores: Box::new(SensoresSinteticos::novo()),
        provedores: Vec::new(),
    };
    let mut motor2 = Motor::abrir(
        p2.pastas(),
        identidade(So::Linux),
        deps2,
        Execucao::Sincrona,
    )
    .unwrap();
    assert!(motor2.passo().atual_gravado);
    let bruto2: Value = serde_json::from_slice(&fs::read(p2.tel("atual.json")).unwrap()).unwrap();
    assert!(bruto2.get("volumes").is_none());
}

#[test]
fn pci_invalido_sai_do_arquivo_e_vira_erro_sem_derrubar_o_conferidor() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let deps = Dependencias {
        relogio: r.clone(),
        sensores: Box::new(SensoresComPciRuim(SensoresSinteticos::novo())),
        provedores: Vec::new(),
    };
    let mut motor =
        Motor::abrir(p.pastas(), identidade(So::Linux), deps, Execucao::Sincrona).unwrap();
    assert!(motor.passo().atual_gravado);
    let atual = atual_json(&p);
    for g in atual.gpus.as_ref().unwrap() {
        assert!(!g.pci.presente(), "{:?}", g.pci);
    }
    let erros = texto_erros(&motor);
    assert!(
        erros.contains("gpus[0].pci") && erros.contains("gpus[1].pci"),
        "{erros}"
    );
    let (ok, texto) = conferir(&p, T0);
    assert!(ok, "{texto}");
}

#[test]
fn temporarios_de_uma_execucao_morta_somem_na_partida() {
    let p = Pasta::nova();
    let pastas = p.pastas();
    pastas.criar().unwrap();
    fs::create_dir_all(&pastas.config).unwrap();
    let velhos = [
        pastas.telemetria.join(".atual.json.4242.0.tmp"),
        pastas.telemetria.join(".ia.json.4242.1.tmp"),
        pastas.telemetria.join(".estado.json.4242.2.tmp"),
    ];
    let preservados = [
        pastas.telemetria.join(".complemento.json.4242.0.tmp"),
        pastas.telemetria.join("2026-12-13.jsonl"),
        // Recente: pode ser de uma gravação em curso do `config set`.
        pastas.config.join(".servico.json.4242.9.tmp"),
    ];
    let config_velho = pastas.config.join(".servico.json.4242.8.tmp");
    for f in velhos.iter().chain(&preservados).chain([&config_velho]) {
        fs::write(f, b"x").unwrap();
    }
    File::options()
        .write(true)
        .open(&config_velho)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
    let r = relogio(T0);
    let _motor = abrir(&p, &r, &[], Execucao::Sincrona).unwrap();
    for f in velhos.iter().chain([&config_velho]) {
        assert!(!f.exists(), "sobrou {}", f.display());
    }
    for f in &preservados {
        assert!(f.exists(), "apagou {}", f.display());
    }
}

/// Leitor sem `FILE_SHARE_DELETE` segurando o destino: a troca é recusada no Windows.
#[cfg(windows)]
fn segurar(caminho: &Path) -> File {
    use std::os::windows::fs::OpenOptionsExt;
    File::options()
        .read(true)
        .share_mode(1) // FILE_SHARE_READ
        .open(caminho)
        .unwrap()
}

#[cfg(windows)]
#[test]
fn troca_recusada_tres_vezes_seguidas_vira_erro_no_estado() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let mut motor = abrir_so(&p, &r, &[], Execucao::Sincrona, So::Windows).unwrap();
    assert!(motor.passo().atual_gravado);
    let leitor = segurar(&p.tel("atual.json"));
    r.dormir(Duration::from_secs(1));
    let gravados: Vec<bool> = (0..3)
        .map(|_| {
            // Um tique por passo: avança além de `maquina_s`.
            r.dormir(Duration::from_secs(5));
            motor.passo().atual_gravado
        })
        .collect();
    assert_eq!(gravados, [false, false, false], "o leitor segura o arquivo");
    let erros = texto_erros(&motor);
    assert!(
        erros.contains("atual.json não gravado: troca recusada repetidamente"),
        "{erros}"
    );
    drop(leitor);
    r.dormir(Duration::from_secs(5));
    assert!(motor.passo().atual_gravado, "solto o leitor, o tique grava");
}

#[cfg(windows)]
#[test]
fn estado_adiado_e_regravado_no_passo_seguinte() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let mut motor = abrir_so(&p, &r, &[], Execucao::Sincrona, So::Windows).unwrap();
    motor.passo();
    assert_eq!(estado_json(&p)["ultimo_tique"], T0);
    let leitor = segurar(&p.tel("estado.json"));
    r.dormir(Duration::from_secs(5));
    motor.passo(); // tique: o estado.json é recusado
    assert_eq!(estado_json(&p)["ultimo_tique"], T0);
    drop(leitor);
    r.dormir(Duration::from_secs(1));
    motor.passo(); // sem tique, mas o estado seguia sujo
    assert_eq!(estado_json(&p)["ultimo_tique"], T0 + 5);
}

// ---- publicar = false: pasta privada (D4) ----

const SAIDA: [&str; 3] = ["atual.json", "ia.json", "estado.json"];

fn existem(pasta: &Path) -> Vec<bool> {
    SAIDA.iter().map(|n| pasta.join(n).is_file()).collect()
}

fn ler_json(caminho: &Path) -> Value {
    serde_json::from_slice(&fs::read(caminho).unwrap()).unwrap()
}

#[test]
fn sem_publicar_grava_so_na_pasta_privada_sem_historico_complementos_nem_remotos() {
    let p = Pasta::nova();
    let r = relogio(T0);
    fs::create_dir_all(p.0.join("cfg")).unwrap();
    escrever_config(&p, r#"{"v":1,"publicar":false}"#, 1);
    let claude = Roteiro::claude();
    let mut motor = abrir(&p, &r, &[&claude], Execucao::Sincrona).unwrap();
    // Um complemento válido e um arquivo de remoto: nenhum entra na saída privada.
    escrever_privado(
        &p.0.join("tel/complementos/extra.json"),
        br#"{"v":1,"ts":1797274800,"produtor":"x","dados":{"a":1}}"#,
    );
    fs::create_dir_all(p.0.join("tel/remotos/outra")).unwrap();
    escrever_privado(&p.0.join("tel/remotos/outra/atual.json"), b"{}\n");
    rodar(&mut motor, &r, 12);

    assert_eq!(existem(&p.0.join("vivo")), [true, true, true]);
    assert_eq!(existem(&p.0.join("tel")), [false, false, false]);
    let jsonl: Vec<_> = fs::read_dir(p.0.join("vivo"))
        .unwrap()
        .chain(fs::read_dir(p.0.join("tel")).unwrap())
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".jsonl"))
        .collect();
    assert!(jsonl.is_empty(), "sem histórico");
    assert!(p.0.join("tel/remotos/outra/atual.json").is_file());
    assert!(
        p.0.join("tel/servico.lock").is_file(),
        "a trava continua na canônica"
    );
    assert_eq!(ler_json(&p.vivo("estado.json"))["publicar"], false);
    assert_eq!(
        ler_json(&p.vivo("atual.json"))["ia"]["contas"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    assert!(
        ler_json(&p.vivo("atual.json")).get("a").is_none()
            && ler_json(&p.vivo("atual.json")).get("extra").is_none()
    );
    assert!(claude.total() >= 1);
}

#[test]
fn pasta_privada_so_do_usuario() {
    let p = Pasta::nova();
    let r = relogio(T0);
    fs::create_dir_all(p.0.join("cfg")).unwrap();
    escrever_config(&p, r#"{"v":1,"publicar":false}"#, 1);
    let mut motor = abrir(&p, &r, &[], Execucao::Sincrona).unwrap();
    motor.passo();
    let vivo = p.0.join("vivo");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let modo = |c: &Path| fs::metadata(c).unwrap().permissions().mode() & 0o777;
        assert_eq!(modo(&vivo), 0o700);
        assert_eq!(modo(&vivo.join("atual.json")), 0o600);
    }
    #[cfg(windows)]
    {
        let saida = Command::new("icacls").arg(&vivo).output().unwrap();
        let texto = String::from_utf8_lossy(&saida.stdout).into_owned();
        // A primeira linha do icacls é `<caminho> <ACE>`: o caminho (o TEMP pode estar em
        // `C:\Users`) sai antes de olhar as ACEs.
        let sem_caminho = texto.replace(&vivo.to_string_lossy().into_owned(), "");
        let entradas: Vec<&str> = sem_caminho.lines().filter(|l| l.contains(":(")).collect();
        // Uma só entrada, sem herança: o usuário com controle total, e mais ninguém.
        assert_eq!(entradas.len(), 1, "ACL com mais de uma entrada:\n{texto}");
        assert!(entradas[0].contains("(F)"), "{texto}");
        assert!(
            !sem_caminho.contains("(I)"),
            "herança ainda ligada:\n{texto}"
        );
        // Grupos comuns, só por tokens ASCII (a página de código OEM estraga nomes localizados;
        // a contagem acima cobre o resto).
        for fora in [
            "SYSTEM",
            "Administrators",
            "Administradores",
            "BUILTIN\\Users",
            "Everyone",
            "Authenticated Users",
            "S-1-5-32-545",
        ] {
            assert!(
                !entradas.iter().any(|e| e.contains(fora)),
                "{fora} na ACL:\n{texto}"
            );
        }
    }
}

#[test]
fn alternar_de_publicar_para_privado_migra_e_nao_deixa_a_canonica_com_dados_velhos() {
    let p = Pasta::nova();
    let r = relogio(T0);
    let claude = Roteiro::claude();
    let mut motor = abrir(&p, &r, &[&claude], Execucao::Sincrona).unwrap();
    rodar(&mut motor, &r, 8);
    assert_eq!(existem(&p.0.join("tel")), [true, true, true]);
    assert!(!p.0.join("vivo").exists());
    let historico = |p: &Pasta| {
        fs::read_dir(p.0.join("tel"))
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".jsonl"))
            .count()
    };
    assert_eq!(historico(&p), 1);

    escrever_config(&p, r#"{"v":1,"publicar":false}"#, 1);
    rodar(&mut motor, &r, 3);
    assert_eq!(
        existem(&p.0.join("tel")),
        [false, false, false],
        "canônica sem arquivo de dados"
    );
    assert_eq!(existem(&p.0.join("vivo")), [true, true, true]);
    // A saída nova já é a do instante da troca, não a anterior.
    assert!(ler_json(&p.vivo("atual.json"))["ts"].as_i64().unwrap() >= T0 + 8);
    assert_eq!(ler_json(&p.vivo("estado.json"))["publicar"], false);
    assert_eq!(ia_json_em(&p.vivo("ia.json")).contas.len(), 1);
    // Sem histórico novo: o arquivo do dia fica como estava.
    let tamanho = fs::metadata(
        fs::read_dir(p.0.join("tel"))
            .unwrap()
            .flatten()
            .find(|e| e.file_name().to_string_lossy().ends_with(".jsonl"))
            .unwrap()
            .path(),
    )
    .unwrap()
    .len();
    rodar(&mut motor, &r, 12);
    let depois = fs::metadata(
        fs::read_dir(p.0.join("tel"))
            .unwrap()
            .flatten()
            .find(|e| e.file_name().to_string_lossy().ends_with(".jsonl"))
            .unwrap()
            .path(),
    )
    .unwrap()
    .len();
    assert_eq!(tamanho, depois);
    assert_eq!(existem(&p.0.join("tel")), [false, false, false]);
}

#[test]
fn alternar_de_privado_para_publicar_migra_de_volta_e_apaga_a_privada() {
    let p = Pasta::nova();
    let r = relogio(T0);
    fs::create_dir_all(p.0.join("cfg")).unwrap();
    escrever_config(&p, r#"{"v":1,"publicar":false}"#, 1);
    let claude = Roteiro::claude();
    let mut motor = abrir(&p, &r, &[&claude], Execucao::Sincrona).unwrap();
    rodar(&mut motor, &r, 8);
    assert_eq!(existem(&p.0.join("vivo")), [true, true, true]);

    escrever_config(&p, r#"{"v":1,"publicar":true}"#, 2);
    rodar(&mut motor, &r, 3);
    assert_eq!(
        existem(&p.0.join("vivo")),
        [false, false, false],
        "privada sem arquivo de dados"
    );
    assert_eq!(existem(&p.0.join("tel")), [true, true, true]);
    assert!(ler_json(&p.tel("atual.json"))["ts"].as_i64().unwrap() >= T0 + 8);
    assert_eq!(ler_json(&p.tel("estado.json"))["publicar"], true);
    assert_eq!(ia_json(&p).contas.len(), 1);
    let (ok, texto) = conferir(&p, T0 + 11);
    assert!(ok, "conferidor recusou:\n{texto}");
}

#[test]
fn partida_sem_publicar_apaga_o_que_a_execucao_anterior_deixou_na_canonica() {
    let p = Pasta::nova();
    let r = relogio(T0);
    {
        let mut antigo = abrir(&p, &r, &[], Execucao::Sincrona).unwrap();
        rodar(&mut antigo, &r, 2);
    }
    assert_eq!(existem(&p.0.join("tel")), [true, true, true]);
    escrever_config(&p, r#"{"v":1,"publicar":false}"#, 1);
    let mut motor = abrir(&p, &r, &[], Execucao::Sincrona).unwrap();
    rodar(&mut motor, &r, 3);
    assert_eq!(existem(&p.0.join("tel")), [false, false, false]);
    assert_eq!(existem(&p.0.join("vivo")), [true, true, true]);
}

fn ia_json_em(caminho: &Path) -> Ia {
    ler(&fs::read(caminho).unwrap(), true, Some(TAM_IA)).unwrap()
}

#[test]
fn sem_publicar_pedidos_e_trava_de_consulta_ficam_na_pasta_privada() {
    let p = Pasta::nova();
    let r = relogio(T0);
    fs::create_dir_all(p.0.join("cfg")).unwrap();
    escrever_config(&p, r#"{"v":1,"publicar":false}"#, 1);
    let codex = Roteiro::codex();
    let mut motor = abrir(&p, &r, &[&codex], Execucao::Sincrona).unwrap();
    motor.passo();
    assert!(p.vivo("ia.codex.lock").is_file());
    assert!(!p.tel("ia.codex.lock").exists());

    // 31 s depois da tentativa: o pedido feito na pasta privada vale e é consumido.
    r.avancar(31);
    let pedidos = p.0.join("vivo/pedidos");
    nexobar_armazem::pedidos::pedir(&pedidos, &Pedido::Cliente("codex".into())).unwrap();
    motor.passo();
    assert!(!pedidos.join("ia-codex.pedido").exists());
    assert_eq!(codex.total(), 2);
}

// ---- trava: soltura no Drop ----

/// Outro fio do processo lança processos sem parar: entre o `fork` e o `exec`, cada filho
/// herda os fds abertos, inclusive o do `servico.lock`.
fn lancar_processos(parar: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let exe = std::env::current_exe().unwrap();
        while !parar.load(Ordering::Relaxed) {
            let _ = Command::new(&exe)
                .arg("--list")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
    })
}

/// Provedor lento que conta as consultas em voo.
fn provedor_lento(em_voo: &Arc<AtomicUsize>) -> Roteiro {
    let r = Roteiro::claude();
    let em_voo = em_voo.clone();
    r.definir(move |_, agora| {
        em_voo.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(3));
        em_voo.fetch_sub(1, Ordering::SeqCst);
        Ok(leitura(agora))
    });
    r
}

#[test]
fn abrir_e_dropar_em_laco_nunca_encontra_a_trava_presa() {
    let parar = Arc::new(AtomicBool::new(false));
    let spawner = lancar_processos(parar.clone());
    let fios: Vec<_> = (0..4)
        .map(|_| {
            std::thread::spawn(|| {
                let p = Pasta::nova();
                let em_voo = Arc::new(AtomicUsize::new(0));
                let r = relogio(T0);
                for i in 0..40 {
                    let sincrono = i % 2 == 0;
                    let execucao = if sincrono {
                        Execucao::Sincrona
                    } else {
                        Execucao::Threads
                    };
                    let prov = provedor_lento(&em_voo);
                    let mut motor = abrir(&p, &r, &[&prov], execucao)
                        .unwrap_or_else(|e| panic!("ciclo {i}: {e}"));
                    motor.passo();
                    drop(motor);
                    assert_eq!(
                        em_voo.load(Ordering::SeqCst),
                        0,
                        "ciclo {i}: consulta sobreviveu ao motor"
                    );
                    r.avancar(400);
                }
            })
        })
        .collect();
    for f in fios {
        f.join().unwrap();
    }
    parar.store(true, Ordering::Relaxed);
    spawner.join().unwrap();
}

#[test]
fn na_mesma_pasta_nunca_ha_dois_motores_vivos() {
    let p = Arc::new(Pasta::nova());
    let vivos = Arc::new(AtomicUsize::new(0));
    let abertos = Arc::new(AtomicUsize::new(0));
    let parar = Arc::new(AtomicBool::new(false));
    let spawner = lancar_processos(parar.clone());
    let fios: Vec<_> = (0..4)
        .map(|_| {
            let (p, vivos, abertos) = (p.clone(), vivos.clone(), abertos.clone());
            std::thread::spawn(move || {
                let r = relogio(T0);
                for _ in 0..40 {
                    match abrir(&p, &r, &[], Execucao::Sincrona) {
                        Ok(mut motor) => {
                            assert_eq!(vivos.fetch_add(1, Ordering::SeqCst), 0, "dois motores");
                            abertos.fetch_add(1, Ordering::SeqCst);
                            motor.passo();
                            std::thread::sleep(Duration::from_millis(1));
                            vivos.fetch_sub(1, Ordering::SeqCst);
                            drop(motor);
                        }
                        Err(ErroAbrir::JaEmExecucao { .. }) => std::thread::yield_now(),
                        Err(e) => panic!("{e}"),
                    }
                }
            })
        })
        .collect();
    for f in fios {
        f.join().unwrap();
    }
    parar.store(true, Ordering::Relaxed);
    spawner.join().unwrap();
    assert!(abertos.load(Ordering::SeqCst) > 0);
}

#[cfg(unix)]
#[test]
fn partida_corrige_para_0700_e_0600_o_que_o_servico_possui() {
    use std::os::unix::fs::PermissionsExt;
    let p = Pasta::nova();
    let modo = |c: &Path| fs::metadata(c).unwrap().permissions().mode() & 0o7777;
    let por = |c: &Path, m: u32| fs::set_permissions(c, fs::Permissions::from_mode(m)).unwrap();
    let tel = p.pastas().telemetria;
    let cfg = p.pastas().config;
    let logs = tel.join("logs");
    fs::create_dir_all(&logs).unwrap();
    fs::create_dir_all(&cfg).unwrap();
    let antigos = [
        tel.join("atual.json"),
        tel.join("servico.lock"),
        logs.join("servico-2026-12-14.log"),
        cfg.join("servico.json"),
    ];
    for f in &antigos {
        fs::write(f, b"").unwrap();
        por(f, 0o644);
    }
    for d in [&tel, &logs, &cfg] {
        por(d, 0o755);
    }
    let r = relogio(T0);
    let mut motor = abrir(&p, &r, &[], Execucao::Sincrona).unwrap();
    motor.passo();
    drop(motor);
    for d in [
        &tel,
        &logs,
        &cfg,
        &tel.join("complementos"),
        &tel.join("pedidos"),
    ] {
        assert_eq!(modo(d), 0o700, "{d:?}");
    }
    let mut arquivos = antigos.to_vec();
    arquivos.extend(["ia.json", "estado.json"].map(|n| tel.join(n)));
    for f in arquivos.iter().filter(|f| f.exists()) {
        assert_eq!(modo(f), 0o600, "{f:?}");
    }
}
