//! Leitores de linha de comando: `nexobar --linha`, `--conky` e `--json` (seção 10 do contrato).
//!
//! Só leem o `atual.json`. Arquivo ausente, velho ou fora do contrato mostra `indisponível`:
//! o leitor nunca mede hardware no lugar do serviço.
//!
//! A formatação segue o `telemetria.sh` para a mesma leitura. As larguras contam bytes, como o
//! `printf` do bash (`°` e `—` ocupam 2 e 3 bytes). Uma diferença: valor ausente vira `—`, onde
//! o script imprimia vazio, `null` ou nada.

use nexobar_armazem::atomico::ler_limitado;
use nexobar_armazem::pastas::Pastas;
use nexobar_contrato::leitor::atual_fresco;
use nexobar_contrato::leitura::{TAM_ATUAL, ler_valor, versao_e_1};
use serde_json::Value;
use std::io::Write;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

const INDISPONIVEL: &str = "indisponível";
const TRACO: &str = "—";

/// Formato de saída pedido.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Modo {
    /// Uma linha, para barras e scripts.
    Linha,
    /// Bloco sem cores, para o conky.
    Conky,
    /// O `atual.json` como ele está no disco.
    Json,
}

/// Lê o `atual.json` da pasta canônica e imprime no formato pedido.
pub(crate) fn executar(modo: Modo) -> ExitCode {
    let Some(pastas) = Pastas::do_ambiente() else {
        eprintln!("nexobar: sem pasta de telemetria (defina HOME ou USERPROFILE)");
        return ExitCode::FAILURE;
    };
    let bytes = ler_limitado(
        &pastas.saida_conforme_servico().join("atual.json"),
        TAM_ATUAL,
    )
    .ok();
    let agora = agora_epoch();
    let doc = bytes.as_deref().and_then(|b| atual_valido(b, agora));
    let mut saida = std::io::stdout().lock();
    match (modo, doc, bytes) {
        (Modo::Json, Some(_), Some(bytes)) => {
            let _ = saida.write_all(&bytes);
            ExitCode::SUCCESS
        }
        (Modo::Json, _, _) => {
            eprintln!("nexobar --json: {INDISPONIVEL}");
            ExitCode::FAILURE
        }
        (Modo::Linha, Some(doc), _) => {
            let _ = writeln!(saida, "{}", linha(&doc));
            ExitCode::SUCCESS
        }
        (Modo::Conky, Some(doc), _) => {
            let _ = write!(saida, "{}", bloco(&doc));
            ExitCode::SUCCESS
        }
        (_, None, _) => {
            let _ = writeln!(saida, "{INDISPONIVEL}");
            ExitCode::SUCCESS
        }
    }
}

/// `atual.json` válido (bytes, `v == 1`, `ts` e frescor). Fora disso: `None`.
pub(crate) fn atual_valido(bytes: &[u8], agora: i64) -> Option<Value> {
    let doc = ler_valor(bytes, true, Some(TAM_ATUAL)).ok()?;
    if !versao_e_1(&doc) {
        return None;
    }
    let ts = doc.get("ts").and_then(Value::as_i64)?;
    let cadencia = doc.get("cadencia_s").and_then(Value::as_i64);
    atual_fresco(ts, cadencia, agora).then_some(doc)
}

pub(crate) fn agora_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Texto de um número como o `jq` escreve: inteiro sem casa decimal, decimal no formato curto.
/// Ausente, `null` ou não numérico vira vazio.
fn texto(doc: &Value, caminho: &str) -> String {
    match doc.pointer(caminho) {
        Some(Value::Number(n)) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", f as i64),
            Some(f) => format!("{f}"),
            None => n.to_string(),
        },
        _ => String::new(),
    }
}

/// Valor numérico de um campo, para contas.
fn numero(doc: &Value, caminho: &str) -> Option<f64> {
    doc.pointer(caminho).and_then(Value::as_f64)
}

/// Preenche à direita até `w` bytes, como `%-Ns` do bash.
fn esquerda(s: &str, w: usize) -> String {
    format!("{s}{}", " ".repeat(w.saturating_sub(s.len())))
}

/// Preenche à esquerda até `w` bytes, como `%Ns` do bash.
fn direita(s: &str, w: usize) -> String {
    format!("{}{s}", " ".repeat(w.saturating_sub(s.len())))
}

/// Campo ausente vira `—`.
fn ou_traco(s: &str) -> &str {
    if s.is_empty() { TRACO } else { s }
}

/// Temperatura na linha: ` 47°` (ausente: nada).
fn t_linha(s: &str) -> String {
    if s.is_empty() {
        String::new()
    } else {
        format!(" {s}°")
    }
}

/// Temperatura no bloco: `47 °C` (ausente: vazio).
fn t_bloco(s: &str) -> String {
    if s.is_empty() {
        String::new()
    } else {
        format!("{s} °C")
    }
}

/// Decimal com vírgula, como no NexoBar (só o primeiro ponto, como o `sed` do script).
fn decimal(s: &str) -> String {
    s.replacen('.', ",", 1)
}

/// VRAM em GB, `uso/total` com `%.1f/%.0f` sobre MB ÷ 1024. Sem os dois valores: vazio.
fn vram_gb(doc: &Value) -> String {
    match (
        numero(doc, "/gpu/vram_mb"),
        numero(doc, "/gpu/vram_total_mb"),
    ) {
        (Some(u), Some(t)) => format!("{:.1}/{:.0}", u / 1024.0, t / 1024.0),
        _ => String::new(),
    }
}

/// Porcentagem de RAM: `100 × usada ÷ total`, arredondada como `%.0f`. Sem os dois valores: vazio.
fn ram_percentual(doc: &Value) -> String {
    match (numero(doc, "/ram/usada_gb"), numero(doc, "/ram/total_gb")) {
        (Some(u), Some(t)) => format!("{:.0}", 100.0 * u / t),
        _ => String::new(),
    }
}

/// Uma linha: `CPU 9% 47° · GPU 0% 39° · SSD 2% 36° 310 GB livre · RAM 6,1/15.5 GB`.
/// O segmento da GPU aparece só com `gpu.uso` presente.
pub(crate) fn linha(doc: &Value) -> String {
    let cpu = texto(doc, "/cpu/uso");
    let mut s = format!(
        "CPU {}%{}",
        ou_traco(&cpu),
        t_linha(&texto(doc, "/cpu/temp"))
    );
    let gpu = texto(doc, "/gpu/uso");
    if !gpu.is_empty() {
        s += &format!(" · GPU {}%{}", gpu, t_linha(&texto(doc, "/gpu/temp")));
    }
    s += &format!(
        " · SSD {}%{} {} GB livre",
        ou_traco(&texto(doc, "/ssd/ativo")),
        t_linha(&texto(doc, "/ssd/temp")),
        ou_traco(&texto(doc, "/ssd/livre_gb")),
    );
    s += &format!(
        " · RAM {}/{} GB",
        ou_traco(&decimal(&texto(doc, "/ram/usada_gb"))),
        ou_traco(&texto(doc, "/ram/total_gb")),
    );
    s
}

/// Bloco de quatro linhas para o conky (CPU, GPU, SSD e RAM), cada uma com `\n`.
pub(crate) fn bloco(doc: &Value) -> String {
    let mut s = String::new();
    let cpu = texto(doc, "/cpu/uso");
    s += &format!(
        "{} {}%  {}\n",
        esquerda("CPU", 4),
        direita(ou_traco(&cpu), 4),
        t_bloco(&texto(doc, "/cpu/temp"))
    );
    let gpu = texto(doc, "/gpu/uso");
    if gpu.is_empty() {
        s += &format!("{} {}\n", esquerda("GPU", 4), direita(TRACO, 5));
    } else {
        s += &format!(
            "{} {}%  {} VRAM {} GB\n",
            esquerda("GPU", 4),
            direita(&gpu, 4),
            esquerda(&t_bloco(&texto(doc, "/gpu/temp")), 6),
            decimal(&vram_gb(doc)),
        );
    }
    s += &format!(
        "{} {}%  {} {} GB livre\n",
        esquerda("SSD", 4),
        direita(ou_traco(&texto(doc, "/ssd/ativo")), 4),
        esquerda(&t_bloco(&texto(doc, "/ssd/temp")), 6),
        ou_traco(&texto(doc, "/ssd/livre_gb")),
    );
    s += &format!(
        "{} {}%  {}/{} GB\n",
        esquerda("RAM", 4),
        direita(ou_traco(&ram_percentual(doc)), 4),
        ou_traco(&decimal(&texto(doc, "/ram/usada_gb"))),
        ou_traco(&texto(doc, "/ram/total_gb")),
    );
    s
}
