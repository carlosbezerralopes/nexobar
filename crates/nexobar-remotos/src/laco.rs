//! O laço de uma máquina remota: tenta as rotas em ordem, grava estado, leitura e histórico.

use crate::sessao::{Evento, Sessao};
use nexobar_armazem::atomico::{acrescentar_historico, gravar_atomico_volatil};
use nexobar_armazem::data::Data;
use nexobar_armazem::pastas::{So, criar_pasta};
use nexobar_contrato::estado::EstadoRemoto;
use nexobar_contrato::leitura::{Codificacao, TAM_ATUAL, ler_valor, para_linha, versao_e_1};
use nexobar_contrato::nulavel::Nulavel;
use serde_json::Value;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Fatia da espera: o laço confere o pedido de parada a cada uma.
const FATIA: Duration = Duration::from_millis(50);

/// Tudo que o laço de uma máquina usa. Montado por [`crate::Remotos::aplicar`].
#[derive(Debug)]
pub(crate) struct Alvo {
    pub(crate) nome: String,
    pub(crate) rotulo: Option<String>,
    /// `ia: false` na entrada: a cópia perde o bloco `ia`.
    pub(crate) sem_ia: bool,
    pub(crate) comando: String,
    pub(crate) tentativas: Vec<Vec<String>>,
    pub(crate) ssh: PathBuf,
    pub(crate) ambiente: Vec<(OsString, OsString)>,
    /// `remotos/`.
    pub(crate) pasta: PathBuf,
    /// Intervalo do histórico, em milissegundos. Muda sem reconectar.
    pub(crate) historico_ms: Arc<AtomicU64>,
    pub(crate) nova_tentativa: Duration,
    pub(crate) parar: Arc<AtomicBool>,
}

/// Por que uma linha não virou leitura.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Descarte {
    /// Não começa com `{` (o `|| echo` do comando remoto gera linha vazia).
    NaoEObjeto,
    /// Não passa nas regras de bytes ou não é `v == 1`.
    Invalida,
    /// Com `recebido` e `rotulo`, passa do limite do `atual.json`.
    Grande,
}

pub(crate) fn epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn codificacao() -> Codificacao {
    if So::ATUAL == So::Windows {
        Codificacao::AsciiEscapado
    } else {
        Codificacao::Utf8
    }
}

/// Dia local de um epoch, que nomeia o histórico.
fn dia_local(epoch: i64) -> Data {
    jiff::Timestamp::from_second(epoch)
        .ok()
        .map(|t| t.to_zoned_datetime(jiff::tz::TimeZone::system()))
        .and_then(|z| {
            Data::nova(
                i32::from(z.year()),
                u32::try_from(z.month()).ok()?,
                u32::try_from(z.day()).ok()?,
            )
        })
        .unwrap_or_else(|| Data::de_epoch_utc(epoch))
}

/// Linha do remoto para a leitura gravada: objeto `v == 1` com `recebido` e, se houver,
/// `rotulo`; sem o bloco `ia` quando `sem_ia`. Os outros campos passam como vieram.
pub(crate) fn preparar_linha(
    bruta: &[u8],
    rotulo: Option<&str>,
    sem_ia: bool,
    recebido: i64,
    cod: Codificacao,
) -> Result<Vec<u8>, Descarte> {
    let bruta = bruta.strip_suffix(b"\r").unwrap_or(bruta);
    if bruta.first() != Some(&b'{') {
        return Err(Descarte::NaoEObjeto);
    }
    let mut bytes = bruta.to_vec();
    bytes.push(b'\n');
    let mut valor = ler_valor(&bytes, true, Some(TAM_ATUAL)).map_err(|_| Descarte::Invalida)?;
    if !versao_e_1(&valor) {
        return Err(Descarte::Invalida);
    }
    let Some(obj) = valor.as_object_mut() else {
        return Err(Descarte::Invalida);
    };
    obj.insert("recebido".to_string(), Value::from(recebido));
    if let Some(r) = rotulo {
        obj.insert("rotulo".to_string(), Value::from(r));
    }
    if sem_ia {
        obj.remove("ia");
    }
    para_linha(&valor, cod, Some(TAM_ATUAL)).map_err(|_| Descarte::Grande)
}

/// `remotos/<nome>.estado.json` e o que o alimenta.
struct Situacao {
    estado: &'static str,
    desde: i64,
    erro: Option<String>,
    recebido: Option<i64>,
}

impl Alvo {
    fn gravar_estado(&self, s: &Situacao) {
        let doc = EstadoRemoto {
            v: 1,
            nome: Some(self.nome.clone()),
            rotulo: self.rotulo.clone().map_or(Nulavel::Ausente, Nulavel::Valor),
            estado: s.estado.to_string(),
            desde: s.desde,
            ultimo_erro: s.erro.clone().map_or(Nulavel::Nulo, Nulavel::Valor),
            recebido: s.recebido,
            extra: Default::default(),
        };
        if let Ok(linha) = para_linha(&doc, codificacao(), None) {
            let _ = gravar_atomico_volatil(
                &self.pasta.join(format!("{}.estado.json", self.nome)),
                &linha,
            );
        }
    }

    /// Muda o estado. O `desde` só anda quando o estado muda.
    fn mudar(&self, s: &mut Situacao, novo: &'static str, erro: Option<String>) {
        if s.estado != novo {
            s.desde = epoch();
        }
        s.estado = novo;
        s.erro = erro;
        self.gravar_estado(s);
    }

    fn parando(&self) -> bool {
        self.parar.load(Ordering::Relaxed)
    }

    /// Espera `total` em fatias; `false` se pediram para parar.
    fn dormir(&self, total: Duration) -> bool {
        let fim = Instant::now() + total;
        while Instant::now() < fim {
            if self.parando() {
                return false;
            }
            std::thread::sleep(FATIA.min(fim.saturating_duration_since(Instant::now())));
        }
        !self.parando()
    }

    /// Grava a leitura e, a cada intervalo do histórico, acrescenta a linha ao dia e renova o
    /// `recebido` do estado.
    fn receber(&self, bruta: &[u8], s: &mut Situacao, ultimo_historico: &mut Option<Instant>) {
        let agora = epoch();
        let Ok(linha) = preparar_linha(
            bruta,
            self.rotulo.as_deref(),
            self.sem_ia,
            agora,
            codificacao(),
        ) else {
            return;
        };
        let _ = gravar_atomico_volatil(&self.pasta.join(format!("{}.json", self.nome)), &linha);
        s.recebido = Some(agora);
        let intervalo = Duration::from_millis(self.historico_ms.load(Ordering::Relaxed));
        if ultimo_historico.is_none_or(|t| t.elapsed() >= intervalo) {
            *ultimo_historico = Some(Instant::now());
            let pasta = self.pasta.join(&self.nome);
            if criar_pasta(&pasta).is_ok() {
                let _ = acrescentar_historico(&pasta, &dia_local(agora), &linha);
            }
            self.gravar_estado(s);
        }
    }

    /// Uma conexão até cair. Devolve se a rota leu algo e o motivo da queda.
    fn sessao(&self, s: &mut Situacao, tentativa: &[String]) -> Fim {
        let sessao = match Sessao::abrir(&self.ssh, &self.ambiente, tentativa, &self.comando) {
            Ok(x) => x,
            Err(e) => {
                return Fim {
                    leu: false,
                    motivo: format!("ssh não iniciou ({:?})", e.kind()),
                };
            }
        };
        let mut leu = false;
        let mut ultimo_historico = None;
        while !self.parando() {
            let linha = match sessao.esperar(FATIA) {
                Evento::Nada => continue,
                Evento::Fim => break,
                Evento::Grande => None,
                Evento::Linha(l) => Some(l),
            };
            if !leu {
                leu = true;
                self.mudar(s, "conectado", None);
            }
            if let Some(l) = linha {
                self.receber(&l, s, &mut ultimo_historico);
            }
        }
        Fim {
            leu,
            motivo: sessao.encerrar(),
        }
    }
}

/// Como uma conexão acabou.
struct Fim {
    /// Chegou ao menos uma linha: a rota funciona e a rotação para nela.
    leu: bool,
    motivo: String,
}

/// O laço da thread da máquina. Sai quando pedem para parar.
pub(crate) fn executar(a: &Alvo) {
    let mut s = Situacao {
        estado: "conectando",
        desde: epoch(),
        erro: None,
        recebido: None,
    };
    while !a.parando() {
        let mut erro = s.erro.clone();
        for (i, tentativa) in a.tentativas.iter().enumerate() {
            if a.parando() {
                return;
            }
            // Máquina que já está `desconectado` segue assim durante a nova rodada: o `desde`
            // marca quando ela caiu, e a tela não pisca em `conectando` a cada 60 s.
            if s.estado != "desconectado" {
                a.mudar(&mut s, "conectando", erro.clone());
            }
            let fim = a.sessao(&mut s, tentativa);
            if fim.leu {
                erro = Some(fim.motivo);
                break;
            }
            erro = Some(format!("tentativa {}: {}", i + 1, fim.motivo));
        }
        if a.parando() {
            return;
        }
        a.mudar(&mut s, "desconectado", erro);
        if !a.dormir(a.nova_tentativa) {
            return;
        }
    }
}

/// Apaga a leitura e o estado de uma entrada que saiu da configuração. O histórico fica para a
/// retenção.
pub(crate) fn remover_arquivos(pasta: &Path, nome: &str) {
    let _ = std::fs::remove_file(pasta.join(format!("{nome}.json")));
    let _ = std::fs::remove_file(pasta.join(format!("{nome}.estado.json")));
}
