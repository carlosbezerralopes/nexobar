//! Atividade das sessões locais (R2e): Claude, Kiro, Codex e Antigravity. Porta do
//! `AIActivity.swift` para os três sistemas.
//!
//! Cada leitor olha só arquivos pequenos de sessão que o cliente já grava, com teto de tamanho
//! e de quantidade, e devolve um [`Resumo`]. Nada é copiado: o resultado leva o estado e a hora
//! do evento, nunca texto de prompt, nome de pasta ou de arquivo. Não abre processo (a lista de
//! processos entra pronta) e não pega a trava de consulta. `Ocioso` e "não sei" viram campo
//! ausente no contrato (`atividade`: só `ativo` ou `aguardando`).
//!
//! A validação de identidade do arquivo de sessão do Claude (`identidade_claude`) é a mesma da
//! contagem de sessões por conta ([`crate::contagem`]); a atividade só acrescenta o estado.
//!
//! Fora do porte: o SQLite do Codex (`state_5.sqlite`; a leitura cai nas pastas por data) e o
//! passo pendente de permissão do Antigravity (`conversations/*.db`). O Claude e o Kiro não
//! precisam de nenhum dos dois.

use crate::sessoes::{Proc, e_coleta, mapa_de};
use crate::tempo::iso_instante;
use nexobar_motor::{Atividade, EstadoAtividade};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// `fonte` do contrato para tudo que sai daqui.
pub const FONTE: &str = "sessao-local";

const TETO_SESSAO_CLAUDE: u64 = 64 * 1024;
const TETO_SESSAO_KIRO: u64 = 128 * 1024;
const CAUDA_PADRAO: u64 = 1024 * 1024;
const CAUDA_EVENTOS: u64 = 64 * 1024;
/// Início de turno do Codex até esta idade (10 minutos) é trabalho; vale também para a
/// janela de conversa viva da contagem de sessões.
pub(crate) const JANELA_CONVERSA_CODEX_S: i64 = 600;
/// Pastas de trabalho da coleta de `/usage`: do serviço (`.ia-contas`) e do app do Mac, que roda
/// junto na sombra (`NexoBar/usage`). Sessão aberta nelas não é do usuário.
const PASTAS_DA_COLETA: [&str; 2] = [".ia-contas", "NexoBar/usage"];

/// O que a sessão faz agora.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Situacao {
    /// Espera o usuário.
    Aguardando,
    /// Trabalha.
    Ativo,
    /// Terminou o último turno.
    Ocioso,
}

impl Situacao {
    fn ordem(self) -> u8 {
        match self {
            Situacao::Aguardando => 0,
            Situacao::Ativo => 1,
            Situacao::Ocioso => 2,
        }
    }
}

/// Estado e hora do evento (epoch) que o confirma.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resumo {
    /// Estado.
    pub situacao: Situacao,
    /// Epoch do evento.
    pub ts: i64,
}

impl Resumo {
    /// Como o contrato registra: `Ocioso` não vira campo.
    pub fn para_contrato(self) -> Option<Atividade> {
        let estado = match self.situacao {
            Situacao::Aguardando => EstadoAtividade::Aguardando,
            Situacao::Ativo => EstadoAtividade::Ativo,
            Situacao::Ocioso => return None,
        };
        (self.ts > 0).then(|| Atividade {
            estado,
            ts: self.ts,
            fonte: FONTE.to_string(),
        })
    }
}

/// O mais urgente entre vários: espera, depois trabalho, depois ocioso; empate pelo mais novo.
pub fn agregar(valores: impl IntoIterator<Item = Resumo>) -> Option<Resumo> {
    valores
        .into_iter()
        .min_by_key(|r| (r.situacao.ordem(), std::cmp::Reverse(r.ts)))
}

// ---- arquivos ----

pub(crate) fn mtime(p: &Path) -> i64 {
    fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64)
}

/// Arquivo regular até `teto` bytes; maior que isso, nada.
fn ler_limitado(p: &Path, teto: u64) -> Option<Vec<u8>> {
    let f = fs::File::open(p).ok()?;
    if !f.metadata().ok()?.is_file() {
        return None;
    }
    let mut dados = Vec::new();
    f.take(teto + 1).read_to_end(&mut dados).ok()?;
    (dados.len() as u64 <= teto).then_some(dados)
}

/// Os últimos `teto` bytes, sem a primeira linha quando o corte caiu no meio dela.
fn cauda(p: &Path, teto: u64) -> Option<Vec<u8>> {
    let mut f = fs::File::open(p).ok()?;
    if !f.metadata().ok()?.is_file() {
        return None;
    }
    let tam = f.metadata().ok()?.len();
    let inicio = tam.saturating_sub(teto);
    f.seek(SeekFrom::Start(inicio)).ok()?;
    let mut dados = Vec::new();
    f.take(teto).read_to_end(&mut dados).ok()?;
    if inicio > 0 {
        let corte = dados
            .iter()
            .position(|c| *c == b'\n')
            .map_or(dados.len(), |i| i + 1);
        dados.drain(..corte);
    }
    Some(dados)
}

fn linhas_de_tras(dados: &[u8]) -> impl Iterator<Item = &[u8]> {
    dados.split(|c| *c == b'\n').rev().filter(|l| !l.is_empty())
}

pub(crate) fn entradas(pasta: &Path) -> Vec<PathBuf> {
    fs::read_dir(pasta)
        .map(|r| r.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

fn mais_novos(mut v: Vec<PathBuf>, n: usize) -> Vec<PathBuf> {
    v.sort_by_key(|p| std::cmp::Reverse(mtime(p)));
    v.truncate(n);
    v
}

/// `p` existe e fica dentro de `raiz` depois de resolver ligações.
fn dentro_de(p: &Path, raiz: &Path) -> bool {
    match (fs::canonicalize(p), fs::canonicalize(raiz)) {
        (Ok(a), Ok(b)) => a.starts_with(b),
        _ => false,
    }
}

/// Epoch em segundos de um número (segundos ou milissegundos) ou de uma data ISO 8601.
pub(crate) fn data_de(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => {
            let x = n.as_f64()?;
            x.is_finite().then(|| {
                if x > 10_000_000_000.0 {
                    (x / 1000.0).floor() as i64
                } else {
                    x.floor() as i64
                }
            })
        }
        Value::String(s) => iso_instante(s),
        _ => None,
    }
}

// ---- Claude ----

/// Janela da hora de início: o `startedAt` do arquivo fica de 0,4 a 3,4 s depois do início do
/// processo. Um pid reciclado começa sempre depois do `startedAt` antigo, então o lado positivo
/// largo não abre brecha.
const TOLERANCIA_ANTES_S: f64 = -2.0;
const TOLERANCIA_DEPOIS_S: f64 = 60.0;

/// O que a lista de processos e o sistema dizem, para validar arquivos de sessão do Claude.
pub(crate) struct ContextoClaude<'a> {
    procs: &'a [Proc],
    mapa: HashMap<u32, &'a Proc>,
    dominio: &'static str,
    servico: u32,
}

impl<'a> ContextoClaude<'a> {
    pub(crate) fn novo(procs: &'a [Proc]) -> Self {
        Self {
            procs,
            mapa: mapa_de(procs),
            dominio: match std::env::consts::OS {
                "macos" => "darwin",
                "windows" => "win32",
                outro => outro,
            },
            servico: std::process::id(),
        }
    }

    pub(crate) fn mapa(&self) -> &HashMap<u32, &'a Proc> {
        &self.mapa
    }

    pub(crate) fn servico(&self) -> u32 {
        self.servico
    }
}

/// Resultado da checagem de identidade de um arquivo de sessão.
pub(crate) enum Identidade<'a> {
    /// O arquivo é do processo vivo.
    Valida(&'a Proc),
    /// Não é sessão viva do usuário (pid morto, reciclado, coleta, contêiner, outro SO).
    Recusada,
    /// Falta o início do processo para provar que é o mesmo (só com `exigir_inicio`).
    SemProva,
}

/// Identidade: pid válido e vivo, `cwd` fora das pastas da coleta, não coleta, não contêiner,
/// `pidDomain` e `startedAt` contra o início do processo. Sem início, e sem `exigir_inicio`, o
/// executável precisa ser `claude` ou `node` (regra da atividade).
pub(crate) fn identidade_claude<'a>(
    o: &Map<String, Value>,
    ctx: &ContextoClaude<'a>,
    exigir_inicio: bool,
) -> Identidade<'a> {
    let Some(pid) = o.get("pid").and_then(Value::as_f64) else {
        return Identidade::Recusada;
    };
    if !(1.0..=f64::from(i32::MAX)).contains(&pid) || pid.fract() != 0.0 {
        return Identidade::Recusada;
    }
    let Some(proc_) = ctx.procs.iter().find(|p| f64::from(p.pid) == pid) else {
        return Identidade::Recusada;
    };
    let Some(cwd) = o.get("cwd").and_then(Value::as_str) else {
        return Identidade::Recusada;
    };
    let cwd_normal = cwd.replace('\\', "/");
    if PASTAS_DA_COLETA.iter().any(|m| cwd_normal.contains(m))
        || proc_.meu == Some(false)
        || e_coleta(proc_, &ctx.mapa, ctx.servico)
    {
        return Identidade::Recusada;
    }
    if o.get("pidDomain")
        .and_then(Value::as_str)
        .is_some_and(|d| d.split(':').next() != Some(ctx.dominio))
    {
        return Identidade::Recusada;
    }
    let Some(iniciou) = o.get("startedAt").and_then(Value::as_f64) else {
        return Identidade::Recusada;
    };
    match proc_.inicio {
        Some(inicio) => {
            let dif = iniciou / 1000.0 - inicio as f64;
            if !(TOLERANCIA_ANTES_S..=TOLERANCIA_DEPOIS_S).contains(&dif) {
                return Identidade::Recusada;
            }
        }
        None if exigir_inicio => return Identidade::SemProva,
        None => {
            if !matches!(proc_.nome_exato().as_str(), "claude" | "node") {
                return Identidade::Recusada;
            }
        }
    }
    Identidade::Valida(proc_)
}

/// Estado do arquivo de sessão; `None` quando o texto não é um estado conhecido.
fn situacao_claude(o: &Map<String, Value>) -> Option<Situacao> {
    let bruto = o
        .get("tempo")
        .and_then(Value::as_str)
        .or_else(|| o.get("status").and_then(Value::as_str))
        .unwrap_or("");
    match bruto {
        "blocked" | "waiting" => Some(Situacao::Aguardando),
        "active" | "busy" => Some(Situacao::Ativo),
        "idle" => Some(Situacao::Ocioso),
        _ => None,
    }
}

/// Sessões do Claude de uma pasta de conta (`<pasta>/sessions/*.json`). Uma sessão conta quando
/// o pid está vivo na lista e é o mesmo processo que a gravou (hora de início de -2 a +60 s do
/// `startedAt` quando o sistema a informa; sem ela, o executável precisa ser `claude` ou `node`).
/// O `cwd` da coleta de contas e o processo de contêiner ficam de fora.
pub fn ler_claude(pasta_conta: &Path, procs: &[Proc], agora: i64) -> Option<Resumo> {
    let arquivos: Vec<PathBuf> = entradas(&pasta_conta.join("sessions"))
        .into_iter()
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    let ctx = ContextoClaude::novo(procs);
    let mut lidos = Vec::new();
    for arquivo in mais_novos(arquivos, 100) {
        let Some(bytes) = ler_limitado(&arquivo, TETO_SESSAO_CLAUDE) else {
            continue;
        };
        let Ok(Value::Object(o)) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        if !matches!(identidade_claude(&o, &ctx, false), Identidade::Valida(_)) {
            continue;
        }
        let Some(situacao) = situacao_claude(&o) else {
            continue;
        };
        let ts = o
            .get("statusUpdatedAt")
            .or_else(|| o.get("updatedAt"))
            .and_then(data_de)
            .unwrap_or_else(|| mtime(&arquivo));
        if ts > agora + 1 {
            continue;
        }
        lidos.push(Resumo { situacao, ts });
    }
    agregar(lidos)
}

// ---- Kiro ----

/// Sessões do Kiro (`<home>/.kiro/sessions/<projeto>/<sessão>/session.json`): a mais nova com
/// estado explícito e atualizada há menos de 2 minutos. Sem confirmação do processo.
pub fn ler_kiro(home: &Path, agora: i64) -> Option<Resumo> {
    let raiz = home.join(".kiro").join("sessions");
    let mut candidatos = Vec::new();
    for projeto in entradas(&raiz).into_iter().take(100) {
        candidatos.extend(
            entradas(&projeto)
                .into_iter()
                .take(200)
                .map(|s| s.join("session.json")),
        );
    }
    for arquivo in mais_novos(candidatos, 20) {
        let Some(bytes) = ler_limitado(&arquivo, TETO_SESSAO_KIRO) else {
            continue;
        };
        let Ok(Value::Object(o)) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        if o.get("_meta")
            .and_then(Value::as_object)
            .is_some_and(|m| m.contains_key("sincronizarConversas"))
        {
            continue;
        }
        let situacao = match o.get("status").and_then(Value::as_str) {
            Some("idle") => Situacao::Ocioso,
            Some("waiting_on_user") => Situacao::Aguardando,
            Some("working" | "running") => Situacao::Ativo,
            _ => continue,
        };
        let ts = o
            .get("lastModifiedAt")
            .and_then(data_de)
            .unwrap_or_else(|| mtime(&arquivo));
        if !(0..120).contains(&(agora - ts)) {
            continue;
        }
        return Some(Resumo { situacao, ts });
    }
    None
}

// ---- Codex ----

/// Pastas `sessions/AAAA/MM/DD` dos dias em torno de `agora` (UTC, de -3 a +1 dia, porque o
/// Codex nomeia a pasta pela data local).
pub(crate) fn pastas_do_codex(home: &Path, agora: i64) -> Vec<PathBuf> {
    use jiff::Timestamp;
    use jiff::tz::TimeZone;
    let raiz = home.join(".codex").join("sessions");
    (-3..=1)
        .filter_map(|d| {
            let ts = Timestamp::from_second(agora + d * 86_400).ok()?;
            let dt = TimeZone::UTC.to_datetime(ts);
            Some(
                raiz.join(format!("{:04}", dt.year()))
                    .join(format!("{:02}", dt.month()))
                    .join(format!("{:02}", dt.day())),
            )
        })
        .collect()
}

/// Codex: o último evento de turno (`task_started`, `task_complete`, `turn_aborted`) nos oito
/// arquivos mais novos de `<home>/.codex/sessions`. Início há menos de 10 minutos é trabalho;
/// conclusão é ocioso; o resto, sem confirmação.
pub fn ler_codex(home: &Path, agora: i64) -> Option<Resumo> {
    let arquivos: Vec<PathBuf> = pastas_do_codex(home, agora)
        .iter()
        .flat_map(|d| entradas(d))
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    let mut ultimo: Option<(i64, &'static str)> = None;
    for arquivo in mais_novos(arquivos, 8) {
        if let Some((ts, tipo)) = ultimo_evento_de_turno(&arquivo)
            && ultimo.is_none_or(|(t, _)| ts > t)
        {
            ultimo = Some((ts, tipo));
        }
    }
    let (ts, tipo) = ultimo?;
    match tipo {
        "task_complete" => Some(Resumo {
            situacao: Situacao::Ocioso,
            ts,
        }),
        "task_started" if agora - ts < JANELA_CONVERSA_CODEX_S => Some(Resumo {
            situacao: Situacao::Ativo,
            ts,
        }),
        _ => None,
    }
}

/// Último evento de turno (`task_started`, `task_complete`, `turn_aborted`) na cauda de um
/// `rollout-*.jsonl`, com a hora dele.
pub(crate) fn ultimo_evento_de_turno(arquivo: &Path) -> Option<(i64, &'static str)> {
    let dados = cauda(arquivo, CAUDA_PADRAO)?;
    for linha in linhas_de_tras(&dados) {
        let Ok(Value::Object(o)) = serde_json::from_slice::<Value>(linha) else {
            continue;
        };
        if o.get("type").and_then(Value::as_str) != Some("event_msg") {
            continue;
        }
        let tipo = match o
            .get("payload")
            .and_then(|p| p.get("type"))
            .and_then(Value::as_str)
        {
            Some("task_started") => "task_started",
            Some("task_complete") => "task_complete",
            Some("turn_aborted") => "turn_aborted",
            _ => continue,
        };
        let Some(ts) = o.get("timestamp").and_then(data_de) else {
            continue;
        };
        return Some((ts, tipo));
    }
    None
}

// ---- Antigravity ----

/// Estado pelo fim do `transcript.jsonl` de uma trajetória. `lancado` é o início do processo
/// nativo vivo; sem ele, nada é confirmado. `permissao` é o status do último passo (2 = pendente).
pub fn antigravity_estado(
    cauda: &[u8],
    modificado: i64,
    lancado: Option<i64>,
    permissao: Option<i64>,
    agora: i64,
) -> Option<Resumo> {
    let lancado = lancado?;
    if modificado < lancado || modificado > agora + 1 {
        return None;
    }
    for linha in linhas_de_tras(cauda) {
        let Ok(Value::Object(ev)) = serde_json::from_slice::<Value>(linha) else {
            continue;
        };
        let Some(tipo) = ev.get("type").and_then(Value::as_str) else {
            continue;
        };
        if matches!(
            tipo,
            "EPHEMERAL_MESSAGE" | "CONVERSATION_HISTORY" | "KNOWLEDGE_ARTIFACTS" | "CHECKPOINT"
        ) {
            continue;
        }
        let ts = ev.get("created_at").and_then(data_de)?;
        if ts < lancado || ts > agora + 1 {
            return None;
        }
        if tipo == "PLANNER_RESPONSE" {
            let chamadas = ev
                .get("tool_calls")
                .and_then(Value::as_array)
                .filter(|c| !c.is_empty());
            if let Some(chamadas) = chamadas {
                for c in chamadas {
                    let nome = c
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_lowercase();
                    let pergunta = nome.contains("ask_question") || nome == "askquestion";
                    let artefato = [
                        "multi_replace_file_content",
                        "write_to_file",
                        "replace_file_content",
                    ]
                    .iter()
                    .any(|n| nome.contains(n));
                    let pede = c
                        .get("arguments")
                        .and_then(|a| a.get("ArtifactMetadata"))
                        .and_then(|a| a.get("RequestFeedback"))
                        .and_then(Value::as_bool)
                        == Some(true);
                    if pergunta || (artefato && pede) {
                        return Some(Resumo {
                            situacao: Situacao::Aguardando,
                            ts,
                        });
                    }
                }
            } else {
                if agora - ts > 15 {
                    return None;
                }
                return Some(Resumo {
                    situacao: Situacao::Ocioso,
                    ts,
                });
            }
        } else if !matches!(
            tipo,
            "USER_INPUT" | "TOOL_CALL" | "TOOL_RESPONSE" | "TOOL_RESULT"
        ) {
            return None;
        }
        if agora - ts > 60 {
            return None;
        }
        let situacao = if permissao == Some(2) {
            Situacao::Aguardando
        } else {
            Situacao::Ativo
        };
        return Some(Resumo { situacao, ts });
    }
    None
}

/// Binário nativo de cada cliente, só por texto do caminho (porte do `trustedBinary` do Mac,
/// sem a checagem de bundle do Info.plist, que só existe no macOS).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClienteNativo {
    /// Editor Cursor.
    Cursor,
    /// CLI do Grok.
    Grok,
    /// Editor Antigravity e CLI `agy`.
    Antigravity,
}

/// O caminho é o executável principal do cliente. `agy_instalado` é o `agy` que a busca da CLI achou.
pub fn binario_confiavel(
    caminho: &str,
    cliente: ClienteNativo,
    home: &Path,
    agy_instalado: Option<&str>,
) -> bool {
    match cliente {
        ClienteNativo::Cursor => caminho.ends_with("/Cursor.app/Contents/MacOS/Cursor"),
        ClienteNativo::Grok => {
            let base = format!("{}/.grok/downloads/grok-", home.to_string_lossy());
            caminho.starts_with(&base)
        }
        ClienteNativo::Antigravity => {
            caminho.ends_with("/Antigravity.app/Contents/MacOS/Antigravity")
                || agy_instalado.is_some_and(|a| caminho == a)
        }
    }
}

/// `agy` ou editor Antigravity vivo. Onde a lista traz o caminho (macOS, Linux), ele precisa ser
/// o binário confiável; no Windows, onde a lista só traz o nome da imagem, vale o nome.
fn processo_do_antigravity(p: &Proc, home: &Path, agy_instalado: Option<&Path>) -> bool {
    let nome = p.nome();
    if !(nome == "agy" || nome.contains("antigrav")) {
        return false;
    }
    if cfg!(windows) {
        return true;
    }
    let primeiro = p.linha.split_whitespace().next().unwrap_or("");
    let resolvido = fs::canonicalize(primeiro).map_or_else(
        |_| primeiro.to_string(),
        |c| c.to_string_lossy().into_owned(),
    );
    let primeiro = resolvido.as_str();
    let agy = agy_instalado.map(|a| a.to_string_lossy().replace('\\', "/"));
    binario_confiavel(primeiro, ClienteNativo::Antigravity, home, agy.as_deref())
}

/// Antigravity: trajetórias de `<home>/.gemini/antigravity*/brain` mexidas depois do início do
/// processo nativo vivo (`agy` ou `antigravity`). Sem processo com hora de início, nada.
pub fn ler_antigravity(
    home: &Path,
    procs: &[Proc],
    agy_instalado: Option<&Path>,
    agora: i64,
) -> Option<Resumo> {
    let lancado = procs
        .iter()
        .filter(|p| processo_do_antigravity(p, home, agy_instalado))
        .filter_map(|p| p.inicio)
        .min()?;
    let instalacoes: Vec<PathBuf> = entradas(&home.join(".gemini"))
        .into_iter()
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("antigravity"))
        })
        .take(20)
        .collect();
    let mut arquivos = Vec::new();
    for instalacao in &instalacoes {
        let brain = instalacao.join("brain");
        for trajetoria in entradas(&brain).into_iter().take(2000) {
            let transcript = trajetoria
                .join(".system_generated")
                .join("logs")
                .join("transcript.jsonl");
            let m = mtime(&transcript);
            if m >= lancado && m <= agora + 1 && dentro_de(&transcript, &brain) {
                arquivos.push(transcript);
            }
        }
    }
    let lidos = mais_novos(arquivos, 8)
        .into_iter()
        .filter_map(|f| {
            let dados = cauda(&f, CAUDA_EVENTOS)?;
            antigravity_estado(&dados, mtime(&f), Some(lancado), None, agora)
        })
        .collect::<Vec<_>>();
    agregar(lidos)
}
