//! `/usage` do Claude lido da tela emulada. Porta de `ClaudeUsageParser` (Swift) e
//! `ClaudeNativeUsage` (C#); onde divergem, vale a escolha de `fixtures/ia/casos.json`.

use crate::QUADRO_MAXIMO;
use crate::erro::Erro;
use crate::modelo::{JanelaLida, Leitura};
use crate::texto::{linhas, nome_plano, numero_em, pular_espacos, tira_prefixo_ci};
use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use std::time::Duration;

const FONTE: &str = "Claude Code · /usage · consulta pela sessão existente";
const MESES: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

fn contem_algum(texto: &str, termos: &[&str]) -> bool {
    termos.iter().any(|t| texto.contains(t))
}

/// Palavra `error` inteira (`\berror\b`) em texto já em minúsculas.
fn tem_palavra_error(minusculo: &str) -> bool {
    let e_palavra = |c: char| c.is_alphanumeric() || c == '_';
    minusculo.match_indices("error").any(|(i, m)| {
        let antes = minusculo[..i].chars().next_back();
        let depois = minusculo[i + m.len()..].chars().next();
        !antes.is_some_and(e_palavra) && !depois.is_some_and(e_palavra)
    })
}

/// Telas em que o Claude espera uma ação da pessoa ou ainda não trouxe cota. Nunca se
/// responde a elas.
pub fn rejeitar_bloqueio(texto: &str) -> Result<(), Erro> {
    let t = texto.to_lowercase();
    if contem_algum(
        &t,
        &[
            "sign in",
            "log in",
            "/login",
            "authentication",
            "unauthorized",
            "not logged in",
            "login required",
        ],
    ) {
        return Err(Erro::Autenticacao);
    }
    if t.contains("permission required") {
        return Err(Erro::ConfiguracaoPendente(
            "Claude Code aguarda uma escolha de permissão",
        ));
    }
    if contem_algum(
        &t,
        &[
            "choose the text style",
            "choose a theme",
            "select a theme",
            "let’s get started",
            "let's get started",
        ],
    ) {
        return Err(Erro::ConfiguracaoPendente(
            "Claude Code ainda não concluiu a configuração inicial",
        ));
    }
    if contem_algum(
        &t,
        &[
            "do you trust",
            "trust this",
            "trust the files",
            "trust folder",
        ],
    ) {
        return Err(Erro::ConfiguracaoPendente(
            "Claude Code exige confiança na pasta de trabalho",
        ));
    }
    if contem_algum(
        &t,
        &[
            "failed to load",
            "error loading",
            "unable to load usage",
            "error fetching",
        ],
    ) {
        return Err(Erro::Indisponivel(
            "Claude Code não conseguiu carregar as cotas",
        ));
    }
    Ok(())
}

/// A tela ainda carrega as cotas.
pub fn carregando(texto: &str) -> bool {
    let t = texto.to_lowercase();
    contem_algum(&t, &["refreshing", "loading usage", "fetching usage"])
}

/// A tela inicial do Claude pronta para receber `/usage`: cabeçalho com o plano e um prompt.
pub fn prompt_inicial(texto: &str) -> Result<bool, Erro> {
    rejeitar_bloqueio(texto)?;
    let t = texto.to_lowercase();
    Ok(t.contains("claude code")
        && (plano(texto).is_some() || contem_algum(&t, &["max", "pro", "ultra", "claude.ai"]))
        && linhas(texto).any(|l| matches!(l.trim(), "❯" | "›" | "$" | ">")))
}

/// Plano do cabeçalho de partida (`Opus 5.5 · Claude Max`). O `/usage` não o repete.
/// `· Claude Code` é o nome do produto, nunca um plano.
pub fn plano(tela: &str) -> Option<String> {
    for linha in linhas(tela) {
        for (ponto, _) in linha.match_indices('·') {
            let depois = &linha[ponto + '·'.len_utf8()..];
            let depois = &depois[pular_espacos(depois, 0)..];
            let Some(resto) = tira_prefixo_ci(depois, "claude") else {
                continue;
            };
            let sem = pular_espacos(resto, 0);
            if sem == 0 {
                continue;
            }
            let grupo = resto[sem..].trim_end();
            if grupo.eq_ignore_ascii_case("code") {
                continue;
            }
            let valido = grupo
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic())
                && grupo.chars().count() <= 31
                && grupo.chars().all(|c| c.is_ascii_alphabetic() || c == ' ');
            if valido {
                return nome_plano(grupo);
            }
        }
    }
    None
}

struct Secao {
    id: String,
    nome: String,
    semanal: bool,
    linhas: Vec<String>,
}

/// Resto do título depois do nome: vazio, ou ` · <texto>` com texto não vazio. Desde o Claude
/// Code 2.1.357 a promoção põe ` · Up to 2x` no título; esse texto não entra no id nem no nome.
fn sufixo_aceito(resto: &str) -> bool {
    resto.is_empty()
        || resto
            .strip_prefix(" · ")
            .is_some_and(|t| !t.trim().is_empty())
}

/// Título de seção reconhecido, ou `None` quando a linha não é um título aceito.
fn titulo(linha: &str) -> Result<Option<Secao>, Erro> {
    if linha
        .strip_prefix("Current session")
        .is_some_and(sufixo_aceito)
    {
        return Ok(Some(Secao {
            id: "session".into(),
            nome: "Sessão".into(),
            semanal: false,
            linhas: Vec::new(),
        }));
    }
    let Some(depois) = linha.strip_prefix("Current week (") else {
        return Ok(None);
    };
    let Some(fim) = depois.find(')') else {
        return Ok(None);
    };
    if !sufixo_aceito(&depois[fim + 1..]) {
        return Ok(None);
    }
    let escopo = &depois[..fim];
    let n = escopo.chars().count();
    if n == 0 || n > 64 || escopo.contains(['(', ')', '\r', '\n']) {
        return Ok(None);
    }
    if escopo == "all models" {
        return Ok(Some(Secao {
            id: "weekly_all".into(),
            nome: "Semanal".into(),
            semanal: true,
            linhas: Vec::new(),
        }));
    }
    if !escopo
        .chars()
        .all(|c| c.is_alphanumeric() || " ._+-/".contains(c))
    {
        return Err(Erro::Malformado("Modelo inválido no cabeçalho semanal"));
    }
    let mut slug = String::new();
    for c in escopo.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !slug.ends_with('_') {
            slug.push('_');
        }
    }
    let slug = slug.trim_matches('_');
    if slug.is_empty() {
        return Err(Erro::Malformado("Modelo inválido no cabeçalho semanal"));
    }
    Ok(Some(Secao {
        id: format!("weekly_model_{slug}"),
        nome: format!("Semanal · {escopo}"),
        semanal: true,
        linhas: Vec::new(),
    }))
}

/// Cabeçalho de seção. Título que começa como a sessão ou a geral e não casa com nenhum aceito é
/// erro: a seção sumia calada do cartão.
fn cabecalho(linha: &str) -> Result<Option<Secao>, Erro> {
    match titulo(linha)? {
        Some(s) => Ok(Some(s)),
        None if linha.starts_with("Current session")
            || linha.starts_with("Current week (all models)") =>
        {
            Err(Erro::Malformado("Título de cota desconhecido"))
        }
        None => Ok(None),
    }
}

const BARRAS: &str = " ▏▎▍▌▋▊▉█░▒▓━─▕[]|\t";

/// Percentual de uma linha `... N% used`: um ou dois números iguais entre 0 e 100, e só
/// barras de progresso em volta.
fn percentual(linha: &str) -> Option<f64> {
    let mut valores: Vec<f64> = Vec::new();
    let mut resto = String::new();
    let mut i = 0;
    let mut livre = 0;
    let b = linha.as_bytes();
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let mut fim_int = i;
        while b.get(fim_int).is_some_and(u8::is_ascii_digit) {
            fim_int += 1;
        }
        let (valor, fim_num) = numero_em(linha, i)?;
        let apos = pular_espacos(linha, fim_num);
        if b.get(apos) == Some(&b'%') {
            valores.push(valor);
            resto.push_str(&linha[livre..i]);
            i = apos + 1;
            livre = i;
        } else {
            i = fim_int;
        }
    }
    resto.push_str(&linha[livre..]);
    if !(1..=2).contains(&valores.len()) {
        return None;
    }
    let primeiro = valores[0];
    if valores
        .iter()
        .any(|v| !v.is_finite() || !(0.0..=100.0).contains(v) || *v != primeiro)
    {
        return None;
    }
    let sem_used = match resto.len().checked_sub(4) {
        Some(n) if resto.is_char_boundary(n) && resto[n..].eq_ignore_ascii_case("used") => {
            &resto[..n]
        }
        _ => resto.as_str(),
    };
    sem_used
        .chars()
        .all(|c| BARRAS.contains(c))
        .then_some(primeiro)
}

fn relogio(texto: &str) -> Option<(i8, i8)> {
    let b = texto.as_bytes();
    let mut i = 0;
    while b.get(i).is_some_and(u8::is_ascii_digit) && i < 2 {
        i += 1;
    }
    if i == 0 {
        return None;
    }
    let mut hora: i8 = texto[..i].parse().ok()?;
    let mut minuto: i8 = 0;
    if b.get(i) == Some(&b':') {
        let m = texto.get(i + 1..i + 3)?;
        if !m.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        minuto = m.parse().ok()?;
        i += 3;
    }
    let i = pular_espacos(texto, i);
    let sufixo = &texto[i..];
    let pm = if sufixo.is_empty() {
        None
    } else if sufixo.eq_ignore_ascii_case("am") {
        Some(false)
    } else if sufixo.eq_ignore_ascii_case("pm") {
        Some(true)
    } else {
        return None;
    };
    if minuto > 59 {
        return None;
    }
    match pm {
        None if hora > 23 => return None,
        Some(p) => {
            if !(1..=12).contains(&hora) {
                return None;
            }
            hora = hora % 12 + if p { 12 } else { 0 };
        }
        None => {}
    }
    Some((hora, minuto))
}

/// Divide `Resets <hora> (<fuso>)[ · detalhe]`. O texto da hora é o menor trecho que deixa o
/// resto no formato.
fn partes_do_reset(linha: &str) -> Option<(&str, &str)> {
    let corpo = linha.strip_prefix("Resets ")?;
    for (i, _) in corpo.match_indices(" (") {
        if i == 0 {
            continue;
        }
        let dentro = &corpo[i + 2..];
        let Some(fecha) = dentro.find(')') else {
            continue;
        };
        let fuso = &dentro[..fecha];
        if fuso.is_empty() || fuso.contains('(') {
            continue;
        }
        let fim = &dentro[fecha + 1..];
        if fim.is_empty() || fim.strip_prefix(" · ").is_some_and(|d| !d.is_empty()) {
            return Some((&corpo[..i], fuso));
        }
    }
    None
}

struct DataSemanal<'a> {
    mes: i8,
    dia: i8,
    ano: Option<i16>,
    hora: &'a str,
}

fn separador(resto: &str) -> Option<&str> {
    let sem_virgula = resto.strip_prefix(',').unwrap_or(resto);
    let r = sem_virgula
        .strip_prefix(" at ")
        .or_else(|| sem_virgula.strip_prefix(' '))?;
    (!r.is_empty()).then_some(r)
}

/// `Mês dia[,] [ano] [at ]hora`, em inglês, como o Claude escreve.
fn data_semanal(texto: &str) -> Option<DataSemanal<'_>> {
    let letras = texto.bytes().take_while(u8::is_ascii_alphabetic).count();
    if letras == 0 || texto.as_bytes().get(letras) != Some(&b' ') {
        return None;
    }
    let nome = texto[..letras].to_lowercase();
    let mes = MESES
        .iter()
        .position(|m| *m == nome || m[..3] == nome)
        .map(|p| p as i8 + 1)?;
    let apos = &texto[letras + 1..];
    let digitos = apos.bytes().take_while(u8::is_ascii_digit).count().min(2);
    if digitos == 0 {
        return None;
    }
    let dia: i8 = apos[..digitos].parse().ok()?;
    let resto = &apos[digitos..];
    let com_ano = {
        let r = resto.strip_prefix(',').unwrap_or(resto);
        r.strip_prefix(' ').and_then(|r| {
            let n = r.bytes().take_while(u8::is_ascii_digit).count();
            (n >= 4).then(|| (r[..4].parse::<i16>().ok(), &r[4..]))
        })
    };
    if let Some((Some(ano), depois)) = com_ano
        && let Some(hora) = separador(depois)
    {
        return Some(DataSemanal {
            mes,
            dia,
            ano: Some(ano),
            hora,
        });
    }
    separador(resto).map(|hora| DataSemanal {
        mes,
        dia,
        ano: None,
        hora,
    })
}

fn instante(tz: &TimeZone, dt: DateTime) -> Option<i64> {
    // Hora ambígua ou inexistente (mudança de horário de verão) não dá contagem segura.
    tz.to_ambiguous_timestamp(dt)
        .unambiguous()
        .ok()
        .map(Timestamp::as_second)
}

fn reset(linha: &str, semanal: bool, agora: i64) -> Option<i64> {
    let (texto, nome_fuso) = partes_do_reset(linha)?;
    let tz = TimeZone::get(nome_fuso).ok()?;
    let hoje = tz.to_datetime(Timestamp::from_second(agora).ok()?);
    let (ano0, mes0, dia0) = (hoje.year(), hoje.month(), hoje.day());
    if semanal {
        let d = data_semanal(texto)?;
        let (hora, minuto) = relogio(d.hora)?;
        for deslocamento in 0..=1_i16 {
            let ano = d.ano.unwrap_or(ano0 + deslocamento);
            let Ok(dt) = DateTime::new(ano, d.mes, d.dia, hora, minuto, 0, 0) else {
                continue;
            };
            let r = instante(&tz, dt)?;
            if r > agora && r - agora <= 8 * 86_400 {
                return Some(r);
            }
        }
        return None;
    }
    let minusculo = texto.to_ascii_lowercase();
    let amanha = minusculo.starts_with("tomorrow ");
    let hoje_txt = minusculo.starts_with("today ");
    let texto = if amanha {
        &texto["tomorrow ".len()..]
    } else if hoje_txt {
        &texto["today ".len()..]
    } else {
        texto
    };
    let texto = if amanha || hoje_txt {
        tira_prefixo_ci(texto, "at ").unwrap_or(texto)
    } else {
        texto
    };
    let (hora, minuto) = relogio(texto)?;
    let mut dt = DateTime::new(ano0, mes0, dia0, hora, minuto, 0, 0).ok()?;
    let mut r = instante(&tz, dt)?;
    if amanha || (!hoje_txt && r <= agora) {
        dt = dt.tomorrow().ok()?;
        r = instante(&tz, dt)?;
    }
    (r > agora && r - agora <= 6 * 3600).then_some(r)
}

fn ordem(id: &str) -> u8 {
    match id {
        "session" => 0,
        "weekly_all" => 1,
        _ => 2,
    }
}

/// Interpreta o quadro do `/usage`. Seção sem linha de percentual é descartada (nunca vira
/// zero), exceto a geral semanal, que dá erro: título desconhecido ou geral sem percentual
/// faria a cota geral sumir do cartão sem aviso. Sem nenhuma janela real, a leitura falha.
pub fn interpretar(tela: &str, agora: i64) -> Result<Leitura, Erro> {
    if tela.len() > QUADRO_MAXIMO {
        return Err(Erro::Excesso);
    }
    rejeitar_bloqueio(tela)?;
    let minusculo = tela.to_lowercase();
    if carregando(tela) || tem_palavra_error(&minusculo) {
        return Err(Erro::Indisponivel("Cotas ainda não carregadas"));
    }
    let mut secoes: Vec<Secao> = Vec::new();
    let mut ativa: Option<Secao> = None;
    for bruta in linhas(tela) {
        let linha = bruta
            .trim_matches(char::is_whitespace)
            .trim_matches(['│', '┃', '║'])
            .trim_matches(char::is_whitespace);
        if let Some(s) = cabecalho(linha)? {
            secoes.extend(ativa.take());
            ativa = Some(s);
        } else if linha.to_lowercase().starts_with("what's contributing")
            || linha == "Extra usage"
            || linha == "Current week"
        {
            secoes.extend(ativa.take());
        } else if let Some(a) = ativa.as_mut() {
            a.linhas.push(linha.to_string());
        }
    }
    secoes.extend(ativa);

    let mut vistos: Vec<String> = Vec::new();
    let mut janelas: Vec<JanelaLida> = Vec::new();
    for s in secoes {
        if vistos.contains(&s.id) {
            return Err(Erro::Malformado("Janela duplicada"));
        }
        vistos.push(s.id.clone());
        let candidatas: Vec<&String> = s
            .linhas
            .iter()
            .filter(|l| l.to_lowercase().ends_with("used") && l.contains('%'))
            .collect();
        if candidatas.len() > 1 {
            return Err(Erro::Malformado("Percentuais duplicados"));
        }
        let Some(linha) = candidatas.first() else {
            // A geral sem percentual é erro: o motor mantém a última leitura boa e marca o erro.
            if s.id == "weekly_all" {
                return Err(Erro::Malformado("Cota semanal geral sem percentual"));
            }
            continue;
        };
        let uso = percentual(linha).ok_or(Erro::Malformado("Percentual inválido"))?;
        let resets: Vec<&String> = s
            .linhas
            .iter()
            .filter(|l| l.starts_with("Resets "))
            .collect();
        let proximo = (resets.len() == 1)
            .then(|| reset(resets[0], s.semanal, agora))
            .flatten();
        janelas.push(JanelaLida {
            da_conta: matches!(s.id.as_str(), "session" | "weekly_all"),
            id: s.id,
            nome: s.nome,
            uso: Some(uso),
            reset: proximo,
            ..JanelaLida::default()
        });
    }
    if janelas.is_empty() {
        return Err(Erro::Malformado("Nenhuma janela de cota informada"));
    }
    janelas.sort_by_key(|j| ordem(&j.id));
    let titulo = janelas
        .iter()
        .find(|j| j.id == "session")
        .or_else(|| janelas.iter().find(|j| j.id == "weekly_all"))
        .and_then(|j| j.uso);
    Ok(Leitura {
        cliente: "claude",
        janelas,
        titulo,
        plano: plano(tela),
        fonte: FONTE.to_string(),
        amostrada: agora,
    })
}

/// Controle de uma consulta `/usage` quadro a quadro: espera o prompt, envia o pedido uma
/// vez e só libera a leitura quando o quadro muda e fica estável por 1 s.
#[derive(Debug, Clone, Default)]
pub struct Protocolo {
    ultimo: String,
    mudou: Duration,
    enviado: Duration,
    mudou_apos_envio: bool,
    pedido_enviado: bool,
}

impl Protocolo {
    /// Protocolo novo.
    pub fn novo() -> Self {
        Self::default()
    }

    /// O pedido `/usage` já foi enviado.
    pub fn pedido_enviado(&self) -> bool {
        self.pedido_enviado
    }

    /// Vê um quadro. `Ok(true)` quando é hora de enviar `/usage` (uma vez só).
    pub fn observar(&mut self, quadro: &str, decorrido: Duration) -> Result<bool, Erro> {
        rejeitar_bloqueio(quadro)?;
        if quadro != self.ultimo {
            self.ultimo = quadro.to_string();
            self.mudou = decorrido;
            if self.pedido_enviado {
                self.mudou_apos_envio = true;
            }
        }
        if !self.pedido_enviado && prompt_inicial(quadro)? {
            self.pedido_enviado = true;
            self.enviado = decorrido;
            self.mudou = decorrido;
            return Ok(true);
        }
        Ok(false)
    }

    /// O quadro mudou depois do pedido e ficou estável por 1 s, sem estar carregando.
    pub fn pronto(&self, decorrido: Duration) -> bool {
        let um = Duration::from_secs(1);
        self.pedido_enviado
            && self.mudou_apos_envio
            && decorrido.saturating_sub(self.enviado) >= um
            && decorrido.saturating_sub(self.mudou) >= um
            && !carregando(&self.ultimo)
    }
}
