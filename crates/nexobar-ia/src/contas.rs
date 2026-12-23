//! Contas do Claude: identidade pelo `.claude.json`, descoberta de pastas de conta e
//! auxiliares puros. Só se lê o `oauthAccount` desse arquivo de configuração; nenhum arquivo
//! de sessão é aberto, listado ou testado. Uma pasta conta como conta quando o `.claude.json`
//! dela traz a identidade (`accountUuid` ou e-mail).

use nexobar_contrato::conta::{chave_conta, id_conta_claude, mascarar_email};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Contas extras no máximo (a principal não conta).
pub const MAXIMO_CONTAS: usize = 8;
/// Pastas ignoradas lembradas no máximo.
pub const MAXIMO_IGNORADAS: usize = 32;
/// Candidatas por padrão de nome na home.
pub const MAXIMO_CANDIDATAS: usize = 64;
/// Pastas irmãs examinadas por conta registrada.
pub const MAXIMO_IRMAS: usize = 200;
/// Tamanho máximo do `.claude.json`.
pub const MAXIMO_CONFIG_BYTES: u64 = 4 * 1024 * 1024;

/// Quem é a conta, sem segredo: `chave` e e-mail mascarado são o que vai a arquivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identidade {
    /// `chave` do contrato: 16 hexadecimais.
    pub chave: String,
    /// E-mail mascarado (`c***@exemplo.com`), ou `None` quando a conta não tem e-mail.
    pub mascara: Option<String>,
    /// Plano pelo `organizationType` (`claude_max` vira `Max`); tipo desconhecido fica `None`.
    pub plano: Option<String>,
}

fn texto_curto(conta: &Value, nome: &str) -> Option<String> {
    let t = conta.get(nome)?.as_str()?.trim();
    (!t.is_empty() && t.chars().count() <= 256).then(|| t.to_string())
}

/// Identidade a partir do conteúdo do `.claude.json`. Chave duplicada no objeto (o Claude
/// grava `D:/x` e `d:/x` em `projects`) vale a última, sem erro.
pub fn identidade_do_json(bytes: &[u8]) -> Option<Identidade> {
    if bytes.len() as u64 > MAXIMO_CONFIG_BYTES {
        return None;
    }
    let raiz: Value = serde_json::from_slice(bytes).ok()?;
    let conta = raiz.get("oauthAccount").filter(|c| c.is_object())?;
    let uuid = texto_curto(conta, "accountUuid");
    let org = texto_curto(conta, "organizationUuid");
    let email = texto_curto(conta, "emailAddress");
    if uuid.is_none() && email.is_none() {
        return None;
    }
    let plano = plano_da_organizacao(texto_curto(conta, "organizationType").as_deref());
    Some(Identidade {
        chave: chave_conta(uuid.as_deref(), org.as_deref(), email.as_deref()),
        mascara: email.as_deref().and_then(mascarar_email),
        plano,
    })
}

/// Plano pelo `organizationType`, mesmo quando o arquivo não traz identidade de conta.
pub fn plano_do_json(bytes: &[u8]) -> Option<String> {
    if bytes.len() as u64 > MAXIMO_CONFIG_BYTES {
        return None;
    }
    let raiz: Value = serde_json::from_slice(bytes).ok()?;
    let conta = raiz.get("oauthAccount").filter(|c| c.is_object())?;
    plano_da_organizacao(texto_curto(conta, "organizationType").as_deref())
}

fn plano_da_organizacao(tipo: Option<&str>) -> Option<String> {
    match tipo? {
        "claude_max" => Some("Max"),
        "claude_pro" => Some("Pro"),
        "claude_team" => Some("Team"),
        "claude_enterprise" => Some("Enterprise"),
        _ => None,
    }
    .map(str::to_string)
}

/// Arquivo de configuração do Claude: `<pasta>/.claude.json`, ou `~/.claude.json` na pasta padrão.
pub fn arquivo_config(pasta: Option<&Path>, home: &Path) -> PathBuf {
    match pasta {
        None => home.join(".claude.json"),
        Some(p) => p.join(".claude.json"),
    }
}

/// Pasta da conta principal.
pub fn pasta_principal(home: &Path) -> PathBuf {
    home.join(".claude")
}

fn ler_limitado(arquivo: &Path) -> Option<Vec<u8>> {
    let f = fs::File::open(arquivo).ok()?;
    if !f.metadata().ok()?.is_file() {
        return None;
    }
    let mut dados = Vec::new();
    f.take(MAXIMO_CONFIG_BYTES + 1)
        .read_to_end(&mut dados)
        .ok()?;
    (dados.len() as u64 <= MAXIMO_CONFIG_BYTES).then_some(dados)
}

/// Identidade da conta de uma pasta (`None` = a principal). Arquivo ausente, grande ou sem
/// `oauthAccount` dá `None`.
pub fn identidade_de(pasta: Option<&Path>, home: &Path) -> Option<Identidade> {
    identidade_do_json(&ler_limitado(&arquivo_config(pasta, home))?)
}

/// Só os dois campos do `config.json` do aplicativo Claude Desktop que dizem qual é a conta. O
/// resto do arquivo tem material cifrado e nunca é guardado: o tipo não tem campo para ele.
#[derive(serde::Deserialize)]
struct ConfigDesktop {
    #[serde(rename = "lastKnownAccountUuid")]
    conta: Option<String>,
    #[serde(rename = "lastActiveOrgUuid")]
    organizacao: Option<String>,
}

/// `chave` da conta que um `config.json` do Desktop informa; sem conta, `None`.
fn chave_do_desktop(bytes: &[u8]) -> Option<String> {
    if bytes.len() as u64 > MAXIMO_CONFIG_BYTES {
        return None;
    }
    let c: ConfigDesktop = serde_json::from_slice(bytes).ok()?;
    let valido = |t: &Option<String>| {
        t.as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty() && t.chars().count() <= 256)
            .map(str::to_string)
    };
    let uuid = valido(&c.conta)?;
    Some(chave_conta(
        Some(&uuid),
        valido(&c.organizacao).as_deref(),
        None,
    ))
}

/// Identidade da conta do app Claude Desktop pelos `config.json` candidatos. Com mais de um
/// arquivo válido, vale o de `mtime` maior. Leitura de `config.json` é só desses dois campos.
pub fn identidade_do_desktop(candidatos: &[PathBuf]) -> Option<String> {
    candidatos
        .iter()
        .filter_map(|c| {
            let chave = chave_do_desktop(&ler_limitado(c)?)?;
            let mtime = fs::metadata(c).and_then(|m| m.modified()).ok()?;
            Some((mtime, chave))
        })
        .max_by_key(|(m, _)| *m)
        .map(|(_, chave)| chave)
}

/// Pastas e variáveis que definem onde o Desktop grava o `config.json`.
#[derive(Debug, Clone)]
pub struct AmbienteDesktop {
    /// `windows`, `macos` ou outro (Linux).
    pub so: &'static str,
    /// Pasta pessoal.
    pub home: PathBuf,
    /// `%LOCALAPPDATA%` (Windows).
    pub local_app_data: Option<PathBuf>,
    /// `%APPDATA%` (Windows).
    pub app_data: Option<PathBuf>,
    /// `$XDG_CONFIG_HOME` (Linux).
    pub xdg_config: Option<PathBuf>,
}

impl AmbienteDesktop {
    /// O ambiente deste processo.
    pub fn do_sistema(home: &Path) -> Self {
        let var = |n: &str| {
            std::env::var_os(n)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
        };
        Self {
            so: std::env::consts::OS,
            home: home.to_path_buf(),
            local_app_data: var("LOCALAPPDATA"),
            app_data: var("APPDATA"),
            xdg_config: var("XDG_CONFIG_HOME"),
        }
    }
}

/// Máximo de arquivos `config.json` candidatos por padrão de pasta.
const MAXIMO_CONFIGS_DESKTOP: usize = 8;

/// `config.json` do Desktop onde cada sistema o grava. Windows: `Claude-Data\claude_*` (até 8),
/// `%APPDATA%\Claude` e o pacote MSIX `Claude_*`; macOS: `Application Support/Claude`; Linux:
/// `$XDG_CONFIG_HOME` ou `~/.config`, depois `/Claude`.
pub fn candidatos_do_desktop(a: &AmbienteDesktop) -> Vec<PathBuf> {
    let mut saida = Vec::new();
    match a.so {
        "windows" => {
            if let Some(local) = &a.local_app_data {
                saida.extend(
                    filhas(
                        &local.join("Claude-Data"),
                        |n| n.starts_with("claude_"),
                        MAXIMO_CONFIGS_DESKTOP,
                    )
                    .into_iter()
                    .map(|p| p.join("config.json")),
                );
            }
            if let Some(roaming) = &a.app_data {
                saida.push(roaming.join("Claude").join("config.json"));
            }
            if let Some(local) = &a.local_app_data {
                saida.extend(
                    filhas(
                        &local.join("Packages"),
                        |n| n.starts_with("Claude_"),
                        MAXIMO_CONFIGS_DESKTOP,
                    )
                    .into_iter()
                    .map(|p| {
                        p.join("LocalCache")
                            .join("Roaming")
                            .join("Claude")
                            .join("config.json")
                    }),
                );
            }
        }
        "macos" => saida.push(
            a.home
                .join("Library")
                .join("Application Support")
                .join("Claude")
                .join("config.json"),
        ),
        _ => {
            let base = a
                .xdg_config
                .clone()
                .unwrap_or_else(|| a.home.join(".config"));
            saida.push(base.join("Claude").join("config.json"));
        }
    }
    saida
}

/// Conta extra encontrada no disco.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContaDescoberta {
    /// `claude:<hash8>` da pasta.
    pub id: String,
    /// Pasta de configuração.
    pub pasta: PathBuf,
    /// Quem é a conta.
    pub identidade: Identidade,
}

fn caminho_completo(p: &str) -> bool {
    let b = p.as_bytes();
    let unidade =
        b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/');
    unidade || p.starts_with("\\\\") || Path::new(p).is_absolute()
}

fn normal(p: &Path) -> Option<String> {
    let t = p.to_string_lossy();
    let t = t.trim();
    (!t.is_empty()
        && t.chars().count() <= 260
        && !t.chars().any(char::is_control)
        && caminho_completo(t))
    .then(|| t.to_string())
}

fn id_da_pasta(p: &Path) -> Option<String> {
    normal(p).map(|t| id_conta_claude(&t))
}

fn filhas(pai: &Path, aceita: impl Fn(&str) -> bool, limite: usize) -> Vec<PathBuf> {
    let Ok(entradas) = fs::read_dir(pai) else {
        return Vec::new();
    };
    let mut nomes: Vec<PathBuf> = entradas
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_str().is_some_and(&aceita))
        .map(|e| e.path())
        .filter(|p| fs::metadata(p).is_ok_and(|m| m.is_dir()))
        .collect();
    nomes.sort();
    nomes.truncate(limite);
    nomes
}

/// Descoberta limitada, nunca uma varredura de disco: `~/.claude*`, `~/claude-*`, as pastas
/// de `CLAUDE_CONFIG_DIR` (`dirs_ambiente`) e as irmãs das contas registradas. A candidata só
/// vira conta se o `.claude.json` dela traz a identidade, e se a identidade ainda não existe
/// na principal nem nas registradas. `ignoradas` aceita pasta ou `id`. O total com as registradas nunca passa de `MAXIMO_CONTAS`.
pub fn descobrir(
    home: &Path,
    dirs_ambiente: &[PathBuf],
    registradas: &[PathBuf],
    ignoradas: &[String],
) -> Vec<ContaDescoberta> {
    let principal = pasta_principal(home);
    let mut pular: HashSet<String> = HashSet::new();
    pular.extend(id_da_pasta(&principal));
    for i in ignoradas.iter().take(MAXIMO_IGNORADAS) {
        pular.insert(i.clone());
        pular.insert(id_conta_claude(i));
    }
    let mut identidades: HashSet<String> = HashSet::new();
    identidades.extend(identidade_de(None, home).map(|i| i.chave));
    for r in registradas {
        pular.extend(id_da_pasta(r));
        identidades.extend(identidade_de(Some(r), home).map(|i| i.chave));
    }
    let mut candidatas: Vec<PathBuf> = Vec::new();
    candidatas.extend(filhas(
        home,
        |n| n.starts_with(".claude"),
        MAXIMO_CANDIDATAS,
    ));
    candidatas.extend(filhas(
        home,
        |n| n.starts_with("claude-"),
        MAXIMO_CANDIDATAS,
    ));
    candidatas.extend(dirs_ambiente.iter().cloned());
    for r in registradas {
        if let Some(pai) = r.parent() {
            candidatas.extend(filhas(pai, |_| true, MAXIMO_IRMAS));
        }
    }
    let mut vistos: HashSet<String> = HashSet::new();
    // Registradas e descobertas somam no máximo `MAXIMO_CONTAS` (limite do C#).
    let vagas = MAXIMO_CONTAS.saturating_sub(registradas.len());
    let mut achadas = Vec::new();
    for c in candidatas.into_iter().take(MAXIMO_CANDIDATAS * 4) {
        let Some(id) = id_da_pasta(&c) else {
            continue;
        };
        if !vistos.insert(id.clone()) || pular.contains(&id) || achadas.len() >= vagas {
            continue;
        }
        let Some(identidade) = identidade_de(Some(&c), home) else {
            continue;
        };
        if identidades.insert(identidade.chave.clone()) {
            achadas.push(ContaDescoberta {
                id,
                pasta: c,
                identidade,
            });
        }
    }
    achadas
}

/// Para cada `id`, o rótulo da fonte anterior que já lê a mesma conta. Fonte sem identidade
/// nunca se mescla.
pub fn duplicadas(fontes: &[(String, String, Option<String>)]) -> BTreeMap<String, String> {
    let mut resultado = BTreeMap::new();
    let mut primeiras: BTreeMap<&str, &str> = BTreeMap::new();
    for (id, rotulo, chave) in fontes {
        let Some(chave) = chave else {
            continue;
        };
        match primeiras.get(chave.as_str()) {
            Some(dono) => {
                resultado.insert(id.clone(), (*dono).to_string());
            }
            None => {
                primeiras.insert(chave, rotulo);
            }
        }
    }
    resultado
}

/// Conta extra cadastrada na configuração.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContaRegistrada {
    /// Rótulo para a tela.
    pub rotulo: String,
    /// Pasta de configuração, caminho completo.
    pub pasta: PathBuf,
}

fn rotulo_seguro(rotulo: &str, padrao: String) -> String {
    let t: String = rotulo
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect();
    let t = t.trim();
    if t.is_empty() { padrao } else { t.to_string() }
}

/// Tira entrada inválida, repetida ou excedente; a pasta principal nunca é conta extra.
pub fn sanear(contas: &[ContaRegistrada], principal: &Path) -> Vec<ContaRegistrada> {
    let mut vistos: HashSet<String> = HashSet::new();
    vistos.extend(id_da_pasta(principal));
    let mut saida = Vec::new();
    for c in contas {
        let Some(id) = id_da_pasta(&c.pasta) else {
            continue;
        };
        if saida.len() >= MAXIMO_CONTAS || !vistos.insert(id) {
            continue;
        }
        let padrao = format!("Claude {}", saida.len() + 2);
        saida.push(ContaRegistrada {
            rotulo: rotulo_seguro(&c.rotulo, padrao),
            pasta: c.pasta.clone(),
        });
    }
    saida
}

/// Estado de login do `claude auth status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EstadoLogin {
    /// A CLI está logada.
    pub logado: bool,
    /// `authMethod`, até 64 caracteres.
    pub metodo: Option<String>,
    /// `subscriptionType`, até 64 caracteres.
    pub assinatura: Option<String>,
}

/// Lê o JSON de `claude auth status`, mesmo com texto em volta. Sem `loggedIn` booleano, `None`.
pub fn interpretar_login(saida: &str) -> Option<EstadoLogin> {
    let t = saida.trim();
    let (a, z) = (t.find('{')?, t.rfind('}')?);
    if z < a {
        return None;
    }
    let obj: Value = serde_json::from_str(&t[a..=z]).ok()?;
    let logado = obj.get("loggedIn")?.as_bool()?;
    let texto = |nome: &str| {
        obj.get(nome)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty() && s.chars().count() <= 64)
            .map(str::to_string)
    };
    Some(EstadoLogin {
        logado,
        metodo: texto("authMethod"),
        assinatura: texto("subscriptionType"),
    })
}

/// Letra sem acento para o nome de pasta (Latin-1 e Latin Extended-A mais comuns).
fn sem_acento(c: char) -> Option<char> {
    Some(match c {
        'à'..='å' | 'À'..='Å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'Ç' | 'ć' | 'č' => 'c',
        'è'..='ë' | 'È'..='Ë' | 'ē' | 'ę' | 'ě' => 'e',
        'ì'..='ï' | 'Ì'..='Ï' | 'ī' => 'i',
        'ñ' | 'Ñ' | 'ń' | 'ň' => 'n',
        'ò'..='ö' | 'Ò'..='Ö' | 'ø' | 'Ø' | 'ō' | 'ő' => 'o',
        'ù'..='ü' | 'Ù'..='Ü' | 'ū' | 'ů' | 'ű' => 'u',
        'ý' | 'ÿ' | 'Ý' => 'y',
        'š' | 'ś' => 's',
        'ž' | 'ź' | 'ż' => 'z',
        _ => return None,
    })
}

/// Nome de pasta de conta (`.claude-<nome>`): minúsculas, sem acento, `[a-z0-9-]`, até 40.
pub fn slug(rotulo: &str) -> String {
    let mut s = String::new();
    for c in rotulo.chars() {
        let c = sem_acento(c).unwrap_or(c).to_ascii_lowercase();
        let nova = match c {
            'a'..='z' | '0'..='9' => Some(c),
            ' ' | '-' | '_' => Some('-'),
            _ => None,
        };
        if let Some(n) = nova
            && !(n == '-' && s.ends_with('-'))
        {
            s.push(n);
        }
    }
    let s = s.trim_matches('-');
    let s: String = s.chars().take(40).collect();
    s.trim_matches('-').to_string()
}
