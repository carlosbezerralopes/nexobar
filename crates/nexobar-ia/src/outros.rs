//! Cursor e Grok: porte puro dos casos do `AIActivityTests`. O contrato não tem esses clientes,
//! então nada daqui chega ao `ia.json`; fica pronto para a decisão do DP10.
//!
//! Fora do porte, por exigir recurso nativo: o SQLite do Cursor (`composerHeaders`), a lista de
//! arquivos abertos por pid (Mac e Windows pedem código `unsafe`) e a identidade do bundle
//! Electron (Info.plist, só no macOS). Quem chamar passa os processos já prontos.

use crate::atividade::{Resumo, Situacao, agregar, data_de};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

/// Metadados de uma conversa do Cursor (epoch em segundos).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CursorMeta {
    /// `unfinishedRunAt`.
    pub inacabada_em: Option<i64>,
    /// Pedido de aprovação bloqueando.
    pub bloqueada: bool,
    /// Plano pendente.
    pub plano_pendente: bool,
    /// Último checkpoint.
    pub checkpoint: Option<i64>,
    /// Última atualização.
    pub atualizada: Option<i64>,
    /// Criação.
    pub criada: Option<i64>,
    /// Subagente.
    pub subagente: bool,
    /// Arquivada.
    pub arquivada: bool,
}

/// Estado de uma conversa do Cursor. A janela de 900 s é a do projeto de origem; o lançamento
/// do editor protege contra editor fechado.
pub fn cursor_estado(m: &CursorMeta, lancado: Option<i64>, agora: i64) -> Option<Resumo> {
    let lancado = lancado?;
    if m.arquivada || m.subagente {
        return None;
    }
    let tocada = m
        .checkpoint
        .or(m.atualizada)
        .or(m.inacabada_em)
        .or(m.criada)?;
    if tocada < lancado || tocada > agora + 1 {
        return None;
    }
    if m.bloqueada || m.plano_pendente {
        return Some(Resumo {
            situacao: Situacao::Aguardando,
            ts: tocada,
        });
    }
    (m.inacabada_em.is_some() && agora - tocada <= 900).then_some(Resumo {
        situacao: Situacao::Ativo,
        ts: tocada,
    })
}

/// Processo nativo do Grok.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessoGrok {
    /// Identificador.
    pub pid: u32,
    /// Epoch do início.
    pub inicio: i64,
    /// Pastas de sessão que o processo mantém abertas.
    pub sessoes_abertas: Vec<PathBuf>,
}

/// Linha de `active_sessions.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistroGrok {
    /// `session_id`.
    pub sessao: String,
    /// Pid.
    pub pid: Option<u32>,
    /// Epoch de `opened_at`.
    pub aberta_em: Option<i64>,
    /// Pasta de trabalho da sessão.
    pub cwd: Option<String>,
}

/// Id de sessão seguro como nome de pasta: até 128 caracteres de `[A-Za-z0-9_-]`.
pub fn sessao_valida(id: &str) -> bool {
    !id.is_empty()
        && id.chars().count() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// O registro descreve este processo: pid igual, id válido e, se o processo segura sessões, uma
/// delas é a do registro; sem sessão aberta, `opened_at` a menos de 300 s do início do processo.
pub fn grok_processo_confere(r: &RegistroGrok, p: &ProcessoGrok) -> bool {
    if !sessao_valida(&r.sessao) || r.pid != Some(p.pid) {
        return false;
    }
    let seguro = p.sessoes_abertas.iter().any(|s| {
        s.file_name()
            .is_some_and(|n| n.to_string_lossy() == r.sessao)
    });
    if !p.sessoes_abertas.is_empty() && !seguro {
        return false;
    }
    seguro || r.aberta_em.is_some_and(|o| (o - p.inicio).abs() < 300)
}

/// Estado pelo fim de `updates.jsonl`. O TUI expira em 45 s; o headless não expira por tempo.
pub fn grok_estado(cauda: &[u8], modificado: i64, agora: i64, headless: bool) -> Option<Resumo> {
    if modificado > agora + 1 || (!headless && agora - modificado > 45) {
        return None;
    }
    for linha in cauda.split(|c| *c == b'\n').rev().filter(|l| !l.is_empty()) {
        let Ok(v) = serde_json::from_slice::<Value>(linha) else {
            continue;
        };
        let Some(tipo) = v
            .get("params")
            .and_then(|p| p.get("update"))
            .and_then(|u| u.get("sessionUpdate"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        return match tipo {
            "hook_execution" => continue,
            "turn_completed" => Some(Resumo {
                situacao: Situacao::Ocioso,
                ts: modificado,
            }),
            "user_message_chunk"
            | "agent_message_chunk"
            | "agent_thought_chunk"
            | "tool_call"
            | "tool_call_update"
            | "turn_started"
            | "plan" => Some(Resumo {
                situacao: Situacao::Ativo,
                ts: modificado,
            }),
            _ => None,
        };
    }
    None
}

fn mtime(p: &Path) -> i64 {
    fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64)
}

fn cauda(p: &Path, teto: usize) -> Option<Vec<u8>> {
    let d = fs::read(p).ok()?;
    if d.len() <= teto {
        return Some(d);
    }
    let corte = d.len() - teto;
    let resto = &d[corte..];
    let i = resto
        .iter()
        .position(|c| *c == b'\n')
        .map_or(resto.len(), |i| i + 1);
    Some(resto[i..].to_vec())
}

fn codificar(texto: &str) -> String {
    let mut s = String::new();
    for b in texto.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            s.push(char::from(b));
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

fn dentro_de(p: &Path, raiz: &Path) -> bool {
    match (fs::canonicalize(p), fs::canonicalize(raiz)) {
        (Ok(a), Ok(b)) => a.starts_with(b),
        _ => false,
    }
}

fn pasta_da_sessao(id: &str, cwd: Option<&str>, raiz: &Path) -> Option<PathBuf> {
    if !sessao_valida(id) {
        return None;
    }
    if let Some(cwd) = cwd {
        let candidata = raiz.join(codificar(cwd)).join(id);
        if candidata.exists() && dentro_de(&candidata, raiz) {
            return Some(candidata);
        }
    }
    fs::read_dir(raiz)
        .ok()?
        .flatten()
        .take(1000)
        .map(|e| e.path().join(id))
        .find(|p| p.exists() && dentro_de(p, raiz))
}

fn registros(home: &Path) -> Vec<RegistroGrok> {
    let bytes = fs::read(home.join(".grok").join("active_sessions.json")).unwrap_or_default();
    if bytes.len() > 2 * 1024 * 1024 {
        return Vec::new();
    }
    let Ok(Value::Array(itens)) = serde_json::from_slice::<Value>(&bytes) else {
        return Vec::new();
    };
    itens
        .iter()
        .filter_map(|v| {
            Some(RegistroGrok {
                sessao: v.get("session_id")?.as_str()?.to_string(),
                pid: v
                    .get("pid")
                    .and_then(Value::as_u64)
                    .and_then(|p| u32::try_from(p).ok()),
                aberta_em: v.get("opened_at").and_then(data_de),
                cwd: v.get("cwd").and_then(Value::as_str).map(str::to_string),
            })
        })
        .collect()
}

/// Grok: sessões do registro associadas a um processo vivo, mais as headless que o processo
/// mantém abertas (`summary.json` com `session_kind: headless`).
pub fn ler_grok(home: &Path, procs: &[ProcessoGrok], agora: i64) -> Option<Resumo> {
    let raiz = home.join(".grok").join("sessions");
    let mut candidatos = Vec::new();
    let mut vistos: Vec<PathBuf> = Vec::new();
    for r in registros(home) {
        let Some(p) = r.pid.and_then(|pid| procs.iter().find(|p| p.pid == pid)) else {
            continue;
        };
        if !grok_processo_confere(&r, p) {
            continue;
        }
        let segura = p
            .sessoes_abertas
            .iter()
            .find(|s| {
                s.file_name()
                    .is_some_and(|n| n.to_string_lossy() == r.sessao)
            })
            .cloned();
        let Some(pasta) = segura.or_else(|| pasta_da_sessao(&r.sessao, r.cwd.as_deref(), &raiz))
        else {
            continue;
        };
        let arq = pasta.join("updates.jsonl");
        let (Some(dados), m) = (cauda(&arq, 64 * 1024), mtime(&arq)) else {
            continue;
        };
        if m < p.inicio {
            continue;
        }
        if let Some(e) = grok_estado(&dados, m, agora, false) {
            candidatos.push(e);
            vistos.push(pasta);
        }
    }
    for p in procs {
        for pasta in p.sessoes_abertas.iter().filter(|s| !vistos.contains(s)) {
            let Ok(meta) = fs::read(pasta.join("summary.json")) else {
                continue;
            };
            let headless = serde_json::from_slice::<Value>(&meta)
                .ok()
                .and_then(|v| {
                    v.get("session_kind")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .is_some_and(|k| k == "headless");
            let arq = pasta.join("updates.jsonl");
            let (true, Some(dados), m) = (headless, cauda(&arq, 64 * 1024), mtime(&arq)) else {
                continue;
            };
            if m < p.inicio {
                continue;
            }
            if let Some(e) = grok_estado(&dados, m, agora, true) {
                candidatos.push(e);
            }
        }
    }
    agregar(candidatos)
}
