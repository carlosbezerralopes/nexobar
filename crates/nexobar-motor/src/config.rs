//! Configuração do serviço (`servico.json`): carga, criação dos padrões e recarga por `mtime`
//! e tamanho (seção 4 do contrato).

use nexobar_armazem::atomico::{criar_se_ausente, ler_limitado};
use nexobar_armazem::pastas::criar_pasta;
use nexobar_contrato::Servico;
use nexobar_contrato::leitura::{Codificacao, ErroLeitura, TAM_SERVICO, ler, para_linha};
use nexobar_contrato::servico::{
    Ajuste, Efetivo, PADRAO_HISTORICO_S, PADRAO_IA_S, PADRAO_MAQUINA_S, PADRAO_RETENCAO_DIAS,
    Provedores,
};
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const LIMITE_BYTES: usize = TAM_SERVICO;
/// Até esta idade do `mtime`, a assinatura inclui um hash do conteúdo: duas gravações do mesmo
/// tamanho dentro da granularidade do `mtime` (ext4, HFS+ de 1 s, exFAT de 2 s) seriam iguais.
const JANELA_HASH: Duration = Duration::from_secs(2);

/// Configuração em vigor.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// O arquivo, como foi lido.
    pub servico: Servico,
    /// Padrões e faixas aplicados.
    pub efetivo: Efetivo,
    /// Valores que o serviço trouxe para dentro da faixa.
    pub ajustes: Vec<Ajuste>,
}

impl Config {
    fn de(servico: Servico) -> Self {
        let (efetivo, ajustes) = servico.efetivo();
        Self {
            servico,
            efetivo,
            ajustes,
        }
    }
}

/// O que a verificação encontrou.
#[derive(Debug, Clone, PartialEq)]
pub enum Recarga {
    /// Nada mudou desde a última leitura.
    SemMudanca,
    /// O arquivo mudou e a configuração nova vale.
    Nova(Box<Config>),
    /// O arquivo mudou e não vale. A configuração anterior fica. O texto é curto e sem caminho.
    Invalida(String),
}

/// Identifica uma versão do arquivo. Sem ler o conteúdo, exceto enquanto o `mtime` é recente.
#[derive(Debug, Clone, Copy)]
struct Assinatura {
    mtime: SystemTime,
    tamanho: u64,
    /// Dispositivo e inode (Unix): `rename` por cima troca o inode mesmo com o mesmo `mtime`.
    id: Option<(u64, u64)>,
    /// Hash do conteúdo, só com o `mtime` dentro de [`JANELA_HASH`].
    hash: Option<u64>,
}

impl PartialEq for Assinatura {
    fn eq(&self, o: &Self) -> bool {
        // Hash só decide quando os dois lados o têm: envelhecer o arquivo não é mudança.
        self.mtime == o.mtime
            && self.tamanho == o.tamanho
            && self.id == o.id
            && match (self.hash, o.hash) {
                (Some(a), Some(b)) => a == b,
                _ => true,
            }
    }
}

#[cfg(unix)]
fn id_do_arquivo(m: &fs::Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    Some((m.dev(), m.ino()))
}

#[cfg(not(unix))]
fn id_do_arquivo(_: &fs::Metadata) -> Option<(u64, u64)> {
    None
}

/// Guarda de recarga do `servico.json`.
#[derive(Debug)]
pub struct Carregador {
    caminho: PathBuf,
    assinatura: Option<Assinatura>,
}

fn assinatura(caminho: &Path) -> Option<Assinatura> {
    let m = fs::metadata(caminho).ok()?;
    let mtime = m.modified().ok()?;
    // `mtime` no futuro (relógio ajustado) também conta como recente.
    let recente = SystemTime::now()
        .duration_since(mtime)
        .is_ok_and(|d| d < JANELA_HASH)
        || mtime > SystemTime::now();
    let hash = if recente {
        let bytes = ler_limitado(caminho, LIMITE_BYTES).ok()?;
        let mut h = DefaultHasher::new();
        bytes.hash(&mut h);
        Some(h.finish())
    } else {
        None
    };
    Some(Assinatura {
        mtime,
        tamanho: m.len(),
        id: id_do_arquivo(&m),
        hash,
    })
}

/// `servico.json` com os padrões escritos, para o usuário editar. Só o que o contrato define:
/// os blocos `claude`, `codex` e `remotos` ficam por conta de quem os grava.
pub fn servico_com_padroes() -> Servico {
    Servico {
        v: 1,
        publicar: Some(true),
        maquina_s: Some(PADRAO_MAQUINA_S),
        historico_s: Some(PADRAO_HISTORICO_S),
        ia_s: Some(PADRAO_IA_S),
        retencao_dias: Some(PADRAO_RETENCAO_DIAS),
        provedores: Some(Provedores {
            claude: Some(true),
            codex: Some(true),
            kiro: Some(true),
            antigravity: Some(true),
            copilot: Some(false),
            ..Provedores::default()
        }),
        ..Servico::default()
    }
}

/// Texto fixo por tipo de falha. A mensagem do `serde_json` cita o valor recusado, que pode ser
/// um e-mail ou um caminho: ela nunca vai ao `estado.json` nem ao log.
fn motivo_seguro(e: &ErroLeitura) -> &'static str {
    match e {
        ErroLeitura::Bom => "servico.json com BOM; o contrato pede UTF-8 sem BOM",
        ErroLeitura::Tamanho { .. } => "servico.json grande demais",
        ErroLeitura::FormatoLinha => "servico.json fora do formato de linha",
        ErroLeitura::JsonInvalido(_) | ErroLeitura::RaizNaoObjeto => {
            "servico.json não é um objeto JSON válido"
        }
        ErroLeitura::Versao => "servico.json: v precisa ser o inteiro 1",
        ErroLeitura::Estrutura(_) => "servico.json: alguma chave tem valor de tipo errado",
    }
}

fn ler_arquivo(caminho: &Path) -> Result<Servico, String> {
    let bytes = ler_limitado(caminho, LIMITE_BYTES)
        .map_err(|e| format!("servico.json ilegível ({})", e.kind()))?;
    ler::<Servico>(&bytes, false, Some(LIMITE_BYTES)).map_err(|e| motivo_seguro(&e).to_string())
}

impl Carregador {
    /// Guarda para o `servico.json` em `caminho`. Ainda não leu nada.
    pub fn novo(caminho: PathBuf) -> Self {
        Self {
            caminho,
            assinatura: None,
        }
    }

    /// Carga da partida. Arquivo ausente: padrões, e o arquivo é criado (troca atômica, `0600`).
    /// Arquivo inválido: padrões, e o arquivo fica como está. Devolve a configuração e, se houve,
    /// o motivo da recusa.
    pub fn iniciar(&mut self, codificacao: Codificacao) -> (Config, Option<String>) {
        self.assinatura = assinatura(&self.caminho);
        if self.assinatura.is_none() {
            let padroes = servico_com_padroes();
            if self.criar(&padroes, codificacao) {
                return (Config::de(padroes), None);
            }
            // Outro escritor criou o arquivo na janela: o dele vale, nunca os padrões por cima.
            self.assinatura = assinatura(&self.caminho);
            if self.assinatura.is_none() {
                return (Config::de(padroes), None);
            }
        }
        match ler_arquivo(&self.caminho) {
            Ok(servico) => (Config::de(servico), None),
            Err(motivo) => (Config::de(Servico::padrao()), Some(motivo)),
        }
    }

    /// Cria o arquivo só se ele ainda faltar. `true`: criou com os padrões.
    fn criar(&mut self, servico: &Servico, codificacao: Codificacao) -> bool {
        let Some(pasta) = self.caminho.parent() else {
            return false;
        };
        let criou = criar_pasta(pasta).is_ok()
            && para_linha(servico, codificacao, None)
                .ok()
                .is_some_and(|b| criar_se_ausente(&self.caminho, &b).is_ok_and(|criou| criou));
        if criou {
            self.assinatura = assinatura(&self.caminho);
        }
        criou
    }

    /// Confere o `mtime` e o tamanho. Mudou: lê de novo. Arquivo que sumiu com o serviço no ar
    /// mantém a configuração anterior (um editor que apaga e recria não derruba a configuração).
    pub fn verificar(&mut self) -> Recarga {
        let atual = assinatura(&self.caminho);
        if atual == self.assinatura {
            return Recarga::SemMudanca;
        }
        let Some(_) = atual else {
            return Recarga::SemMudanca;
        };
        self.assinatura = atual;
        match ler_arquivo(&self.caminho) {
            Ok(servico) => Recarga::Nova(Box::new(Config::de(servico))),
            Err(motivo) => Recarga::Invalida(motivo),
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn pasta_de_teste(nome: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("nexobar-config-{nome}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn nao_sobrescreve_arquivo_criado_na_janela() {
        let pasta = pasta_de_teste("janela");
        let caminho = pasta.join("servico.json");
        let mut c = Carregador::novo(caminho.clone());
        // Outro escritor cria o arquivo entre a conferência e a criação: simula pela ordem.
        assert!(c.assinatura.is_none());
        fs::write(&caminho, b"{\"v\":1,\"maquina_s\":7}\n").unwrap();
        assert!(!c.criar(&servico_com_padroes(), Codificacao::Utf8));
        assert_eq!(fs::read(&caminho).unwrap(), b"{\"v\":1,\"maquina_s\":7}\n");
        // E a partida seguinte lê o arquivo do outro, sem trocar por padrões.
        let mut c = Carregador::novo(caminho.clone());
        let (config, recusa) = c.iniciar(Codificacao::Utf8);
        assert!(recusa.is_none());
        assert_eq!(config.servico.maquina_s, Some(7));
        let _ = fs::remove_dir_all(&pasta);
    }

    #[test]
    fn arquivo_ausente_e_criado_com_os_padroes() {
        let pasta = pasta_de_teste("ausente");
        let caminho = pasta.join("sub").join("servico.json");
        let mut c = Carregador::novo(caminho.clone());
        let (config, recusa) = c.iniciar(Codificacao::Utf8);
        assert!(recusa.is_none());
        assert_eq!(config.servico, servico_com_padroes());
        assert!(caminho.exists());
        assert_eq!(c.verificar(), Recarga::SemMudanca);
        let _ = fs::remove_dir_all(&pasta);
    }

    #[test]
    fn regravacao_do_mesmo_tamanho_e_mtime_e_detectada() {
        let pasta = pasta_de_teste("mtime");
        let caminho = pasta.join("servico.json");
        fs::write(&caminho, b"{\"v\":1,\"maquina_s\":5}\n").unwrap();
        let mtime = fs::metadata(&caminho).unwrap().modified().unwrap();
        let mut c = Carregador::novo(caminho.clone());
        let (config, _) = c.iniciar(Codificacao::Utf8);
        assert_eq!(config.servico.maquina_s, Some(5));
        assert_eq!(c.verificar(), Recarga::SemMudanca);
        // Mesmo tamanho e mesmo `mtime`, conteúdo diferente.
        fs::write(&caminho, b"{\"v\":1,\"maquina_s\":6}\n").unwrap();
        fs::File::options()
            .write(true)
            .open(&caminho)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
        match c.verificar() {
            Recarga::Nova(n) => assert_eq!(n.servico.maquina_s, Some(6)),
            outro => panic!("esperava Nova, veio {outro:?}"),
        }
        assert_eq!(c.verificar(), Recarga::SemMudanca);
        let _ = fs::remove_dir_all(&pasta);
    }

    #[test]
    fn padroes_escritos_batem_com_o_contrato() {
        let (efetivo, ajustes) = servico_com_padroes().efetivo();
        assert!(ajustes.is_empty());
        let (padrao, _) = Servico::padrao().efetivo();
        assert_eq!(efetivo, padrao);
    }
}
