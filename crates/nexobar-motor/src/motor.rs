//! O motor: um passo por segundo faz tudo o que o contrato pede (seção 5).
//!
//! `passo()` confere a configuração, consome pedidos, decide quais contas de IA consultar, aplica
//! as respostas e, quando o tique da máquina vence, lê o hardware e grava `atual.json`, o
//! histórico e a retenção. O motor só conhece o relógio, os sensores e os provedores por trait,
//! então os testes não dormem nem tocam em hardware.

use crate::agenda;
use crate::config::{Carregador, Config, Recarga};
use crate::provedor::{Atividade, ContaAlvo, Falha, LeituraIa, Provedor};
use crate::relogio::Relogio;
use crate::sensores::{Leitura, Sensores};
use nexobar_armazem::CODIGO_JA_EM_EXECUCAO;
use nexobar_armazem::atomico::{
    Troca, acrescentar_historico, gravar_atomico_volatil, ler_limitado, limpar_temporarios,
    registrar_log,
};
use nexobar_armazem::complementos::{self, Recusado};
use nexobar_armazem::pastas::{Pastas, So, criar_pasta, criar_pasta_privada};
use nexobar_armazem::pedidos;
use nexobar_armazem::retencao::apagar_vencidos;
use nexobar_armazem::trava::{ErroTrava, Trava, pid_do_servico};
use nexobar_contrato::Pedido;
use nexobar_contrato::atual::Atual;
use nexobar_contrato::conta::mascarar_email;
use nexobar_contrato::estado::Estado;
use nexobar_contrato::ia::{Conta, Ia, Janela};
use nexobar_contrato::leitura::{Codificacao, ErroEscrita, TAM_ATUAL, TAM_IA, ler, para_linha};
use nexobar_contrato::nulavel::Nulavel;
use nexobar_contrato::servico::Efetivo;
use nexobar_contrato::texto::{e_chave, e_mascarado, e_pci};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

/// Erros recentes que o `estado.json` guarda.
const MAX_ERROS: usize = 20;
/// Tamanho máximo de texto de erro (`erro` do `ia.json` e mensagens do `estado.json`).
const MAX_TEXTO_ERRO: usize = 120;
/// A retenção roda uma vez por hora.
const INTERVALO_RETENCAO_S: i64 = 3600;
/// Trava de cliente ocupada por outro processo: o motor tenta de novo depois de 5 s.
const ESPERA_TRAVA_OCUPADA_S: i64 = 5;
/// O mesmo erro volta ao log no máximo uma vez por hora.
const INTERVALO_LOG_REPETIDO_S: i64 = 3600;
/// Quantas trocas recusadas seguidas, do mesmo arquivo, viram erro no `estado.json`.
const ADIADOS_ATE_ERRO: u32 = 3;
/// Um temporário do `servico.json` só é apagado depois deste tempo (outro processo pode gravar).
const IDADE_TMP_CONFIG: Duration = Duration::from_secs(60);
/// A pasta privada e o `pedidos/` dela (os visualizadores pedem consulta na pasta de saída).
fn preparar_privada(vivo: &Path) -> std::io::Result<()> {
    criar_pasta_privada(vivo)?;
    criar_pasta(&vivo.join("pedidos"))
}

/// Arquivos que o serviço grava na pasta de saída (a canônica ou a privada).
const ARQUIVOS_DE_SAIDA: [&str; 3] = ["atual.json", "ia.json", "estado.json"];
/// O motor pergunta aos provedores quais contas existem a cada minuto.
const INTERVALO_DESCOBERTA_S: i64 = 60;
/// Intervalo da leitura de atividade das sessões locais.
const INTERVALO_ATIVIDADE_S: i64 = 10;
/// Intervalo do laço de [`Motor::executar`]: varre pedidos e `servico.json` a cada segundo.
const PASSO: Duration = Duration::from_secs(1);

/// Quem o serviço diz que é.
#[derive(Debug, Clone)]
pub struct Identidade {
    /// Nome da máquina (`host` do `atual.json` e do `ia.json`).
    pub host: String,
    /// `nexobar/<versão> (<so>)`.
    pub produtor: String,
    /// Sistema. No Windows os arquivos saem em ASCII com `\uXXXX`; nos outros, em UTF-8.
    pub so: So,
}

impl Identidade {
    fn codificacao(&self) -> Codificacao {
        if self.so == So::Windows {
            Codificacao::AsciiEscapado
        } else {
            Codificacao::Utf8
        }
    }
}

/// Como as consultas de IA rodam.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Execucao {
    /// Na própria chamada de `passo`. Para `--uma-vez` e para testes com relógio falso.
    Sincrona,
    /// Numa thread por consulta. O laço segue enquanto a consulta demora.
    Threads,
}

/// O que o motor recebe de fora.
pub struct Dependencias {
    /// Hora e espera.
    pub relogio: Arc<dyn Relogio>,
    /// Hardware.
    pub sensores: Box<dyn Sensores>,
    /// Clientes de IA. Cada um responde por um cliente.
    pub provedores: Vec<Arc<dyn Provedor>>,
}

impl fmt::Debug for Dependencias {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Dependencias")
            .field("provedores", &self.provedores.len())
            .finish_non_exhaustive()
    }
}

/// Falha ao abrir o motor.
#[derive(Debug, PartialEq, Eq)]
pub enum ErroAbrir {
    /// Outra instância segura o `servico.lock`. O processo sai com [`CODIGO_JA_EM_EXECUCAO`].
    JaEmExecucao {
        /// `pid` que o `estado.json` informa, se ele existe e é válido.
        pid: Option<i64>,
    },
    /// Pasta ou trava inacessível. O texto é curto e sem caminho.
    Io(String),
}

impl ErroAbrir {
    /// Código de saída do processo.
    pub fn codigo_de_saida(&self) -> i32 {
        match self {
            Self::JaEmExecucao { .. } => CODIGO_JA_EM_EXECUCAO,
            Self::Io(_) => 1,
        }
    }
}

impl fmt::Display for ErroAbrir {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::JaEmExecucao { pid: Some(pid) } => {
                write!(f, "serviço já em execução (pid {pid})")
            }
            Self::JaEmExecucao { pid: None } => f.write_str("serviço já em execução"),
            Self::Io(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for ErroAbrir {}

/// O que um passo fez.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Passo {
    /// O tique da máquina rodou neste passo.
    pub tique: bool,
    /// O `atual.json` foi trocado. Falso no tique que falhou ou que o Windows adiou.
    pub atual_gravado: bool,
}

#[derive(Debug)]
enum Corpo {
    /// Outro processo segura `ia.<cliente>.lock` (o `nexobar diagnosticar-claude`, por exemplo).
    Ocupada,
    Boa(LeituraIa),
    Falhou(Falha),
}

#[derive(Debug)]
struct Retorno {
    id: String,
    tentado: i64,
    corpo: Corpo,
}

/// Situação de uma conta de IA.
#[derive(Debug, Clone)]
struct ContaEstado {
    cliente: String,
    alvo: ContaAlvo,
    chave: Option<String>,
    conta: Option<String>,
    plano: Option<String>,
    origem: Option<String>,
    lido: Option<i64>,
    tentado: Option<i64>,
    proximo: Option<i64>,
    erro: Option<String>,
    janelas: Vec<Janela>,
    falhas: u32,
    consultando: bool,
    /// Um pedido aceito: consulta já, ignorando `proximo`.
    forcada: bool,
    /// A trava do cliente estava ocupada: não tenta de novo antes deste epoch.
    tentar_apos: Option<i64>,
}

impl ContaEstado {
    fn nova(cliente: &str, alvo: ContaAlvo) -> Self {
        Self {
            cliente: cliente.to_string(),
            alvo,
            chave: None,
            conta: None,
            plano: None,
            origem: None,
            lido: None,
            tentado: None,
            proximo: None,
            erro: None,
            janelas: Vec::new(),
            falhas: 0,
            consultando: false,
            forcada: false,
            tentar_apos: None,
        }
    }

    /// Retoma o que o `ia.json` da execução anterior diz. Conta com erro volta a ser consultada
    /// na partida; conta sem erro respeita o `proximo` gravado.
    fn restaurar(cliente: &str, alvo: ContaAlvo, salva: &Conta) -> Self {
        let erro = salva.erro.valor().cloned();
        let proximo = if erro.is_some() {
            None
        } else {
            salva.proximo.valor().copied()
        };
        Self {
            chave: sanear_chave(salva.chave.valor().cloned()),
            conta: sanear_conta(salva.conta.valor().cloned()),
            plano: salva.plano.valor().cloned(),
            origem: salva.origem.valor().cloned(),
            lido: salva.lido.valor().copied(),
            tentado: salva.tentado.valor().copied(),
            proximo,
            erro,
            janelas: salva.janelas.clone(),
            ..Self::nova(cliente, alvo)
        }
    }
}

#[derive(Debug)]
struct ErroRegistrado {
    /// Última vez que o erro apareceu.
    ts: i64,
    /// Última vez que foi para o log.
    registrado_em: i64,
    msg: String,
}

/// O motor do serviço. Segura o `servico.lock` enquanto existir.
pub struct Motor {
    pastas: Pastas,
    ident: Identidade,
    execucao: Execucao,
    relogio: Arc<dyn Relogio>,
    sensores: Box<dyn Sensores>,
    provedores: Vec<Arc<dyn Provedor>>,
    _trava: Trava,
    carregador: Carregador,
    config: Config,
    /// Contas do `ia.json` da execução anterior, usadas na primeira descoberta.
    salvas: Vec<Conta>,
    contas: Vec<ContaEstado>,
    /// Atividade da última leitura, por `id` de conta. Nunca vem do `ia.json` anterior.
    atividades: HashMap<String, Atividade>,
    /// Sessões da última leitura, por `id` de conta. Nunca vem do `ia.json` anterior.
    sessoes: HashMap<String, i64>,
    ultima_atividade: Option<i64>,
    tx: Sender<Retorno>,
    rx: Receiver<Retorno>,
    inicio: i64,
    proxima_descoberta: i64,
    ultimo_tique: Option<i64>,
    proximo_tique: Option<i64>,
    ultimo_historico: Option<i64>,
    ultima_retencao: Option<i64>,
    /// O `ia.json` mais recente que o motor montou (vai no bloco `ia` do `atual.json`).
    ia_atual: Option<Ia>,
    /// O que está gravado em `ia.json`.
    ultimo_ia: Option<Ia>,
    erros: VecDeque<ErroRegistrado>,
    complementos_fora: Vec<Recusado>,
    estado_sujo: bool,
    consultando_gravado: Vec<String>,
    /// Trocas recusadas seguidas por destino (`Troca::Adiado`); zera no `Gravado`.
    adiados: HashMap<String, u32>,
    /// A pasta privada (`vivo`) existe e tem a ACL do usuário. Só vale com `publicar` falso.
    vivo_pronta: bool,
    /// Os arquivos da pasta que deixou de valer ainda estão lá: apagar quando os da nova
    /// estiverem gravados (partida e mudança de `publicar`).
    migracao: bool,
    /// Fios de consulta ainda não recolhidos. O `Drop` espera por eles antes de soltar a trava.
    consultas: Vec<JoinHandle<()>>,
}

impl Drop for Motor {
    /// Espera as consultas em andamento (cada provedor impõe o próprio tempo limite) e só então
    /// deixa o campo `_trava` cair: nenhum fio sobrevive ao motor nem toca a pasta sem a trava.
    fn drop(&mut self) {
        for fio in self.consultas.drain(..) {
            let _ = fio.join();
        }
    }
}

impl fmt::Debug for Motor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Motor")
            .field("execucao", &self.execucao)
            .field("contas", &self.contas.len())
            .finish_non_exhaustive()
    }
}

fn nul<T: Clone>(o: &Option<T>) -> Nulavel<T> {
    o.clone().map_or(Nulavel::Nulo, Nulavel::Valor)
}

fn nul_i(o: Option<i64>) -> Nulavel<i64> {
    o.map_or(Nulavel::Nulo, Nulavel::Valor)
}

/// Uma linha de texto sem controles, de até 120 caracteres.
fn curto(texto: &str) -> String {
    let limpo: String = texto
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    limpo.trim().chars().take(MAX_TEXTO_ERRO).collect()
}

/// `chave` válida (16 hexadecimais minúsculos) ou nada.
fn sanear_chave(chave: Option<String>) -> Option<String> {
    chave.filter(|k| e_chave(k))
}

/// E-mail mascarado ou nada: o e-mail inteiro nunca vai a arquivo.
fn sanear_conta(conta: Option<String>) -> Option<String> {
    conta.and_then(|s| {
        if e_mascarado(&s) {
            Some(s)
        } else {
            // `a@b@c.com` mascara para algo que o contrato recusa: nada vai a arquivo.
            mascarar_email(&s).filter(|m| e_mascarado(m))
        }
    })
}

fn ligado(e: &Efetivo, cliente: &str) -> bool {
    match cliente {
        "claude" => e.claude,
        "codex" => e.codex,
        "kiro" => e.kiro,
        "antigravity" => e.antigravity,
        "copilot" => e.copilot,
        _ => false,
    }
}

/// A trava `ia.<cliente>.lock` vale durante a consulta. Ocupada, a conta fica para o passo
/// seguinte, sem contar como falha. Pânico do provedor vira falha: não derruba o serviço.
fn consultar_com_trava(
    provedor: &dyn Provedor,
    alvo: &ContaAlvo,
    trava: &Path,
    agora: i64,
) -> Corpo {
    let _trava = match Trava::tentar(trava) {
        Ok(t) => t,
        Err(ErroTrava::EmUso) => return Corpo::Ocupada,
        Err(ErroTrava::Io(_)) => {
            return Corpo::Falhou(Falha::indisponivel("sem acesso à trava da consulta"));
        }
    };
    match catch_unwind(AssertUnwindSafe(|| provedor.consultar(alvo, agora))) {
        Ok(Ok(leitura)) => Corpo::Boa(leitura),
        Ok(Err(falha)) => Corpo::Falhou(falha),
        Err(_) => Corpo::Falhou(Falha::indisponivel("consulta interrompida")),
    }
}

impl Motor {
    /// Abre o motor: cria as pastas, pega o `servico.lock`, carrega (ou cria) o `servico.json` e
    /// retoma o `ia.json` anterior. Outra instância no ar: [`ErroAbrir::JaEmExecucao`].
    pub fn abrir(
        pastas: Pastas,
        ident: Identidade,
        deps: Dependencias,
        execucao: Execucao,
    ) -> Result<Self, ErroAbrir> {
        pastas.criar().map_err(|e| {
            ErroAbrir::Io(format!("pasta de telemetria inacessível ({})", e.kind()))
        })?;
        let trava = match Trava::tentar(&pastas.servico_lock()) {
            Ok(t) => t,
            Err(ErroTrava::EmUso) => {
                return Err(ErroAbrir::JaEmExecucao {
                    pid: pid_do_servico(&pastas.estado())
                        .or_else(|| pid_do_servico(&pastas.vivo.join("estado.json"))),
                });
            }
            Err(ErroTrava::Io(e)) => {
                return Err(ErroAbrir::Io(format!(
                    "servico.lock inacessível ({})",
                    e.kind()
                )));
            }
        };
        let (tx, rx) = mpsc::channel();
        let mut carregador = Carregador::novo(pastas.servico_json());
        let (config, recusa) = carregador.iniciar(ident.codificacao());
        let inicio = deps.relogio.epoch();
        let publicar = config.efetivo.publicar;
        if !publicar {
            preparar_privada(&pastas.vivo)
                .map_err(|e| ErroAbrir::Io(format!("pasta privada inacessível ({})", e.kind())))?;
        }
        // Com a trava na mão, ninguém mais grava nas pastas do serviço.
        let restricao = pastas.restringir();
        let mut motor = Self {
            pastas,
            ident,
            execucao,
            relogio: deps.relogio,
            sensores: deps.sensores,
            provedores: deps.provedores,
            _trava: trava,
            carregador,
            config,
            salvas: Vec::new(),
            contas: Vec::new(),
            atividades: HashMap::new(),
            sessoes: HashMap::new(),
            ultima_atividade: None,
            tx,
            rx,
            inicio,
            proxima_descoberta: 0,
            ultimo_tique: None,
            proximo_tique: None,
            ultimo_historico: None,
            ultima_retencao: None,
            ia_atual: None,
            ultimo_ia: None,
            erros: VecDeque::new(),
            complementos_fora: Vec::new(),
            estado_sujo: true,
            consultando_gravado: Vec::new(),
            adiados: HashMap::new(),
            vivo_pronta: !publicar,
            migracao: true,
            consultas: Vec::new(),
        };
        motor.limpar_temporarios_orfaos();
        motor.log(
            inicio,
            "INFO",
            &format!("serviço iniciado (pid {})", std::process::id()),
        );
        if let Some(motivo) = recusa {
            motor.registrar_erro(
                inicio,
                format!("configuração inválida, usando os padrões: {motivo}"),
            );
        }
        if let Err(e) = restricao {
            motor.registrar_erro(
                inicio,
                format!("permissões das pastas não ajustadas ({})", e.kind()),
            );
        }
        motor.registrar_ajustes(inicio);
        motor.carregar_ia_anterior(inicio);
        Ok(motor)
    }

    /// Apaga os temporários que uma execução morta deixou entre o `create_new` e o `rename`.
    /// Com a trava do serviço na mão, ninguém mais grava `atual.json`, `ia.json` ou
    /// `estado.json`; o `servico.json` também é gravado pela CLI, então só os temporários velhos.
    fn limpar_temporarios_orfaos(&self) {
        for base in ARQUIVOS_DE_SAIDA {
            limpar_temporarios(&self.pastas.telemetria, base, Duration::ZERO);
            limpar_temporarios(&self.pastas.vivo, base, Duration::ZERO);
        }
        limpar_temporarios(&self.pastas.config, "servico.json", IDADE_TMP_CONFIG);
    }

    /// Configuração em vigor.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Mensagens do `estado.json` (`erros`), da mais antiga para a mais nova.
    pub fn erros(&self) -> Vec<String> {
        self.erros.iter().map(|e| e.msg.clone()).collect()
    }

    /// Roda passos de um segundo até `parar` virar verdadeiro.
    pub fn executar(&mut self, parar: &AtomicBool) {
        while !parar.load(Ordering::Relaxed) {
            self.passo();
            self.relogio.dormir(PASSO);
        }
    }

    /// Um passo: recarga da configuração, pedidos, agenda de IA, tique da máquina e estado.
    pub fn passo(&mut self) -> Passo {
        let agora = self.relogio.epoch();
        self.recarregar(agora);
        if agora >= self.proxima_descoberta {
            self.descobrir_contas();
            self.proxima_descoberta = agora + INTERVALO_DESCOBERTA_S;
        }
        // Depois da descoberta: um pedido que sobrou da execução anterior ainda vale.
        self.consumir_pedidos(agora);
        self.aplicar_retornos(agora);
        self.despachar(agora);
        if self.atividade_devida(agora) {
            self.ler_atividades(agora);
            self.ler_sessoes(agora);
        }
        self.atualizar_ia(agora);
        let mut passo = Passo::default();
        if self.tique_devido(agora) {
            passo.tique = true;
            passo.atual_gravado = self.tique(agora);
        }
        if self.estado_sujo || self.consultando() != self.consultando_gravado {
            self.gravar_estado(agora);
        }
        self.concluir_migracao(agora);
        passo
    }

    // ---- configuração ----

    fn recarregar(&mut self, agora: i64) {
        match self.carregador.verificar() {
            Recarga::SemMudanca => {}
            Recarga::Invalida(motivo) => {
                self.log(agora, "ERRO", "configuração inválida; a anterior continua");
                self.registrar_erro(
                    agora,
                    format!("configuração inválida, mantida a anterior: {motivo}"),
                );
            }
            Recarga::Nova(config) => {
                let publicava = self.config.efetivo.publicar;
                self.config = *config;
                if self.config.efetivo.publicar != publicava {
                    self.trocar_saida(agora);
                }
                self.log(agora, "INFO", "configuração recarregada");
                self.registrar_ajustes(agora);
                let faixas = self.config.efetivo.faixas;
                if self.migracao {
                    // Tique já: a pasta nova não espera a cadência para ter `atual.json`.
                    self.proximo_tique = None;
                } else {
                    self.proximo_tique = self.ultimo_tique.map(|u| u + faixas.maquina_s);
                }
                for c in &mut self.contas {
                    if let Some(tentado) = c.tentado
                        && (c.erro.is_none() || c.cliente == "claude")
                    {
                        c.proximo = Some(agenda::proximo_apos_mudanca_de_cadencia(
                            c.proximo,
                            tentado,
                            faixas.ia_s,
                        ));
                    }
                }
                self.proxima_descoberta = 0;
                self.estado_sujo = true;
            }
        }
    }

    /// `publicar` mudou: os três arquivos passam a sair na outra pasta. Marca a migração e força
    /// a regravação do `ia.json`; o `atual.json` e o `estado.json` saem neste passo. Os da pasta
    /// velha são apagados em [`Self::concluir_migracao`], quando os novos já existem.
    fn trocar_saida(&mut self, agora: i64) {
        let destino = if self.config.efetivo.publicar {
            "canônica"
        } else {
            "privada"
        };
        self.log(
            agora,
            "INFO",
            &format!("publicar mudou: saída na pasta {destino}"),
        );
        self.migracao = true;
        self.ultimo_ia = None;
        self.estado_sujo = true;
        self.vivo_pronta = false;
        self.adiados.remove("migracao");
    }

    /// Pasta que recebe `atual.json`, `ia.json` e `estado.json` com a configuração em vigor.
    fn saida(&self) -> &Path {
        if self.config.efetivo.publicar {
            &self.pastas.telemetria
        } else {
            &self.pastas.vivo
        }
    }

    /// Pasta que deixou de valer (a que `saida` não devolve).
    fn pasta_velha(&self) -> &Path {
        if self.config.efetivo.publicar {
            &self.pastas.vivo
        } else {
            &self.pastas.telemetria
        }
    }

    /// Cria a pasta privada, com a ACL do usuário, antes da primeira gravação nela. Sem ela, o
    /// serviço não grava: nunca cai para a pasta canônica.
    fn garantir_saida(&mut self, agora: i64) -> bool {
        if self.config.efetivo.publicar || self.vivo_pronta {
            return true;
        }
        match preparar_privada(&self.pastas.vivo) {
            Ok(()) => {
                self.vivo_pronta = true;
                true
            }
            Err(e) => {
                self.registrar_erro(
                    agora,
                    format!("pasta privada inacessível ({}): nada gravado", e.kind()),
                );
                false
            }
        }
    }

    /// Apaga os arquivos da pasta velha quando os da nova já estão no disco: `atual.json` e
    /// `estado.json` gravados, `ia.json` gravado se o serviço já o montou. Falha de remoção
    /// (leitor aberto no Windows) tenta de novo no passo seguinte e, na terceira, vira erro.
    fn concluir_migracao(&mut self, agora: i64) {
        if !self.migracao || self.estado_sujo || self.ultimo_tique.is_none() {
            return;
        }
        let nova = self.saida().to_path_buf();
        let pronta = |nome: &str| nova.join(nome).is_file();
        if !pronta("atual.json") || !pronta("estado.json") {
            return;
        }
        if self.ia_atual.is_some() && !pronta("ia.json") {
            return;
        }
        let velha = self.pasta_velha().to_path_buf();
        let mut falhou = false;
        for nome in ARQUIVOS_DE_SAIDA {
            limpar_temporarios(&velha, nome, Duration::ZERO);
            match std::fs::remove_file(velha.join(nome)) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => falhou = true,
            }
        }
        if !falhou {
            self.migracao = false;
            self.adiados.remove("migracao");
            return;
        }
        let n = self.adiados.entry("migracao".into()).or_insert(0);
        *n += 1;
        if *n == ADIADOS_ATE_ERRO {
            self.registrar_erro(
                agora,
                "arquivos da pasta anterior não apagados: em uso".to_string(),
            );
        }
    }

    fn registrar_ajustes(&mut self, agora: i64) {
        for a in self.config.ajustes.clone() {
            self.log(
                agora,
                "AVISO",
                &format!("{} fora da faixa: {} vira {}", a.campo, a.de, a.para),
            );
        }
    }

    // ---- contas de IA ----

    fn carregar_ia_anterior(&mut self, agora: i64) {
        // Reinício logo depois de mudar `publicar`: o `ia.json` ainda pode estar na pasta velha.
        let bytes = ler_limitado(&self.saida().join("ia.json"), TAM_IA)
            .or_else(|_| ler_limitado(&self.pasta_velha().join("ia.json"), TAM_IA));
        let Ok(bytes) = bytes else {
            return;
        };
        match ler::<Ia>(&bytes, true, Some(TAM_IA)) {
            Ok(ia) => self.salvas = ia.contas,
            Err(e) => self.log(
                agora,
                "AVISO",
                &format!("ia.json anterior ignorado: {}", e.codigo()),
            ),
        }
    }

    /// Reconstrói a lista de contas a partir dos provedores ligados. A conta que já existe
    /// mantém o estado; a nova volta do `ia.json` anterior, se ele a tinha, ou nasce sem leitura.
    fn descobrir_contas(&mut self) {
        let provedores = self.provedores.clone();
        let mut antigas = std::mem::take(&mut self.contas);
        let salvas = std::mem::take(&mut self.salvas);
        let mut novas: Vec<ContaEstado> = Vec::new();
        for p in &provedores {
            let cliente = p.cliente();
            if !ligado(&self.config.efetivo, cliente) {
                continue;
            }
            for alvo in p.contas(&self.config.servico) {
                if novas.iter().any(|c| c.alvo.id == alvo.id) {
                    continue;
                }
                let conta = if let Some(i) = antigas.iter().position(|c| c.alvo.id == alvo.id) {
                    let mut c = antigas.remove(i);
                    c.alvo = alvo;
                    c
                } else if let Some(s) = salvas.iter().find(|s| s.id.as_deref() == Some(&alvo.id)) {
                    ContaEstado::restaurar(cliente, alvo, s)
                } else {
                    ContaEstado::nova(cliente, alvo)
                };
                novas.push(conta);
            }
        }
        let agora = self.relogio.epoch();
        for p in &provedores {
            for aviso in p.drenar_avisos() {
                self.log(agora, "INFO", &aviso);
            }
        }
        // `salvas` só vale na primeira descoberta; contas que ficaram para trás somem.
        self.contas = novas;
        self.estado_sujo = true;
    }

    fn consumir_pedidos(&mut self, agora: i64) {
        // A pasta de saída recebe os pedidos; a velha ainda pode ter um, logo depois da troca.
        let mut achados = pedidos::consumir(&self.saida().join("pedidos")).unwrap_or_default();
        if self.migracao {
            let velhos = pedidos::consumir(&self.pasta_velha().join("pedidos"));
            achados.extend(velhos.unwrap_or_default());
        }
        for achado in achados {
            let (mut aceitas, mut ignoradas) = (0, 0);
            for c in &mut self.contas {
                let alvo = match &achado.pedido {
                    Pedido::Cliente(cliente) => *cliente == c.cliente,
                    Pedido::Todos => true,
                };
                if !alvo || c.consultando {
                    continue;
                }
                if agenda::pedido_vale(c.tentado, agora) {
                    c.forcada = true;
                    aceitas += 1;
                } else {
                    ignoradas += 1;
                }
            }
            self.log(
                agora,
                "INFO",
                &format!(
                    "pedido {}: {aceitas} conta(s) aceita(s), {ignoradas} ignorada(s) por menos de {} s",
                    achado.pedido.nome_arquivo(),
                    agenda::INTERVALO_MINIMO_PEDIDO_S
                ),
            );
        }
    }

    /// Inicia as consultas vencidas, uma por cliente de cada vez.
    fn despachar(&mut self, agora: i64) {
        for i in 0..self.contas.len() {
            let c = &self.contas[i];
            let cliente_ocupado = self
                .contas
                .iter()
                .any(|o| o.consultando && o.cliente == c.cliente);
            if c.consultando
                || cliente_ocupado
                || c.tentar_apos.is_some_and(|t| agora < t)
                || !(c.forcada || agenda::devida(c.proximo, agora))
            {
                continue;
            }
            self.iniciar_consulta(i, agora);
            if self.execucao == Execucao::Sincrona {
                self.aplicar_retornos(agora);
            }
        }
    }

    fn iniciar_consulta(&mut self, i: usize, agora: i64) {
        let cliente = self.contas[i].cliente.clone();
        let Some(provedor) = self
            .provedores
            .iter()
            .find(|p| p.cliente() == cliente)
            .cloned()
        else {
            return;
        };
        let alvo = self.contas[i].alvo.clone();
        let trava = self.saida().join(format!("ia.{cliente}.lock"));
        let tx = self.tx.clone();
        let tx_falha = self.tx.clone();
        let id = alvo.id.clone();
        let id_falha = id.clone();
        self.contas[i].consultando = true;
        self.estado_sujo = true;
        let tarefa = move || {
            let corpo = consultar_com_trava(provedor.as_ref(), &alvo, &trava, agora);
            let _ = tx.send(Retorno {
                id,
                tentado: agora,
                corpo,
            });
        };
        match self.execucao {
            Execucao::Sincrona => tarefa(),
            Execucao::Threads => {
                let aberta = std::thread::Builder::new()
                    .name(format!("consulta-{cliente}"))
                    .spawn(tarefa);
                match aberta {
                    Ok(fio) => self.consultas.push(fio),
                    Err(_) => {
                        let _ = tx_falha.send(Retorno {
                            id: id_falha,
                            tentado: agora,
                            corpo: Corpo::Falhou(Falha::indisponivel("sem thread para a consulta")),
                        });
                    }
                }
            }
        }
    }

    fn aplicar_retornos(&mut self, agora: i64) {
        self.consultas.retain(|fio| !fio.is_finished());
        while let Ok(retorno) = self.rx.try_recv() {
            self.aplicar_retorno(retorno, agora);
        }
    }

    fn aplicar_retorno(&mut self, r: Retorno, agora: i64) {
        let ia_s = self.config.efetivo.faixas.ia_s;
        let Some(c) = self.contas.iter_mut().find(|c| c.alvo.id == r.id) else {
            return;
        };
        c.consultando = false;
        self.estado_sujo = true;
        let id = c.alvo.id.clone();
        let registro = match r.corpo {
            Corpo::Ocupada => {
                c.tentar_apos = Some(agora + ESPERA_TRAVA_OCUPADA_S);
                None
            }
            Corpo::Boa(leitura) => {
                c.forcada = false;
                c.tentar_apos = None;
                c.lido = Some(agora);
                c.tentado = Some(r.tentado);
                c.proximo = Some(agenda::proximo_apos_leitura(r.tentado, ia_s));
                c.erro = None;
                c.falhas = 0;
                c.chave = sanear_chave(leitura.chave);
                c.conta = sanear_conta(leitura.conta);
                c.plano = leitura.plano;
                c.origem = leitura.origem;
                c.janelas = leitura.janelas;
                Some(("INFO", format!("consulta de {id}: ok"), None))
            }
            Corpo::Falhou(falha) => {
                c.forcada = false;
                c.tentar_apos = None;
                c.tentado = Some(r.tentado);
                c.falhas = c.falhas.saturating_add(1);
                let espera = agenda::espera_apos_falha(&c.cliente, falha.tipo, c.falhas, ia_s);
                c.proximo = Some(r.tentado + espera);
                let msg = curto(&falha.mensagem);
                c.erro = Some(msg.clone());
                Some((
                    "AVISO",
                    format!("consulta de {id}: falhou, próxima em {espera} s"),
                    Some(format!("{id}: {msg}")),
                ))
            }
        };
        if let Some((nivel, linha, erro)) = registro {
            self.log(agora, nivel, &linha);
            if let Some(erro) = erro {
                self.registrar_erro(agora, erro);
            }
        }
    }

    /// Monta o `ia.json` e o grava quando mudou. Só entra conta que já foi tentada: conta sem
    /// `lido` nem `erro` violaria o contrato.
    fn atualizar_ia(&mut self, agora: i64) {
        let novo = self.construir_ia(agora);
        if let Some(anterior) = &self.ultimo_ia {
            let mut igual = novo.clone();
            igual.escrito = anterior.escrito;
            if igual == *anterior {
                return;
            }
        }
        for v in novo.violacoes() {
            self.registrar_erro(agora, format!("ia.json fora das regras da rev 2: {v:?}"));
        }
        let destino = self.saida().join("ia.json");
        let gravado = self.garantir_saida(agora)
            && self.gravar(&destino, &novo, Some(TAM_IA), "ia.json", agora);
        if gravado {
            self.ultimo_ia = Some(novo.clone());
        }
        self.ia_atual = Some(novo);
    }

    /// A atividade se lê a cada [`INTERVALO_ATIVIDADE_S`] (o Mac lê a cada 10 s), e de novo se o
    /// relógio andou para trás.
    fn atividade_devida(&mut self, agora: i64) -> bool {
        let devida = self
            .ultima_atividade
            .is_none_or(|u| agora - u >= INTERVALO_ATIVIDADE_S || agora < u);
        if devida {
            self.ultima_atividade = Some(agora);
        }
        devida
    }

    /// Pergunta a cada provedor a atividade das contas dele. Pânico do provedor vira "sem
    /// atividade": não derruba o serviço. Atividade com texto ou data fora do contrato é descartada.
    fn ler_atividades(&mut self, agora: i64) {
        let mut novas = HashMap::new();
        for conta in &self.contas {
            let Some(provedor) = self
                .provedores
                .iter()
                .find(|p| p.cliente() == conta.cliente)
            else {
                continue;
            };
            let lida = catch_unwind(AssertUnwindSafe(|| provedor.atividade(&conta.alvo, agora)))
                .ok()
                .flatten()
                .filter(|a| {
                    a.ts > 0
                        && (1..=40).contains(&a.fonte.chars().count())
                        && !a.fonte.chars().any(char::is_control)
                });
            if let Some(a) = lida {
                novas.insert(conta.alvo.id.clone(), a);
            }
        }
        self.atividades = novas;
    }

    /// Pergunta a cada provedor com conta ligada quantas sessões cada conta tem. Pânico do
    /// provedor vira "sem contagem". Número negativo e `id` que o provedor não tem são descartados.
    fn ler_sessoes(&mut self, agora: i64) {
        let mut novas = HashMap::new();
        for provedor in &self.provedores {
            let ids: Vec<&str> = self
                .contas
                .iter()
                .filter(|c| c.cliente == provedor.cliente())
                .map(|c| c.alvo.id.as_str())
                .collect();
            if ids.is_empty() {
                continue;
            }
            let lidas =
                catch_unwind(AssertUnwindSafe(|| provedor.sessoes(agora))).unwrap_or_default();
            for (id, n) in lidas {
                if n >= 0 && ids.contains(&id.as_str()) {
                    novas.insert(id, n);
                }
            }
        }
        self.sessoes = novas;
    }

    fn construir_ia(&self, agora: i64) -> Ia {
        let contas = self
            .contas
            .iter()
            .filter(|c| c.tentado.is_some())
            .map(|c| {
                // Com erro, as janelas são as da última leitura boa, sem reset vencido.
                let janelas = if c.erro.is_some() {
                    c.janelas
                        .iter()
                        .filter(|j| j.reset.valor().is_none_or(|r| *r > agora))
                        .cloned()
                        .collect()
                } else {
                    c.janelas.clone()
                };
                let atividade = self.atividades.get(&c.alvo.id);
                Conta {
                    atividade: atividade.map_or(Nulavel::Ausente, |a| {
                        Nulavel::Valor(a.estado.como_texto().to_string())
                    }),
                    atividade_ts: atividade.map_or(Nulavel::Ausente, |a| Nulavel::Valor(a.ts)),
                    fonte: atividade.map_or(Nulavel::Ausente, |a| Nulavel::Valor(a.fonte.clone())),
                    sessoes: self
                        .sessoes
                        .get(&c.alvo.id)
                        .map_or(Nulavel::Ausente, |n| Nulavel::Valor(*n)),
                    cliente: c.cliente.clone(),
                    id: Some(c.alvo.id.clone()),
                    principal: Some(c.alvo.principal),
                    chave: nul(&c.chave),
                    conta: nul(&c.conta),
                    rotulo: nul(&c.alvo.rotulo),
                    plano: nul(&c.plano),
                    lido: nul_i(c.lido),
                    tentado: nul_i(c.tentado),
                    proximo: nul_i(c.proximo),
                    erro: nul(&c.erro),
                    origem: nul(&c.origem),
                    janelas,
                    ..Conta::default()
                }
            })
            .collect();
        let mut ia = Ia {
            v: 1,
            rev: Some(2),
            host: Some(self.ident.host.clone()),
            escrito: Some(agora),
            produtor: Some(self.ident.produtor.clone()),
            cadencia_s: Some(self.config.efetivo.faixas.ia_s),
            contas,
            ..Ia::default()
        };
        ia.ordenar_principal_primeiro();
        ia
    }

    fn consultando(&self) -> Vec<String> {
        self.contas
            .iter()
            .filter(|c| c.consultando)
            .map(|c| c.alvo.id.clone())
            .collect()
    }

    // ---- tique da máquina ----

    fn tique_devido(&self, agora: i64) -> bool {
        match (self.proximo_tique, self.ultimo_tique) {
            (Some(proximo), Some(ultimo)) => agora >= proximo || agora < ultimo,
            _ => true,
        }
    }

    /// Lê o hardware e grava `atual.json`, histórico e retenção. Devolve se o `atual.json` foi
    /// trocado.
    fn tique(&mut self, agora: i64) -> bool {
        let faixas = self.config.efetivo.faixas;
        let leitura = self.sensores.ler();
        let leitura = self.sanear_leitura(leitura, agora);
        let hora = self.relogio.local(agora);
        // Sem publicação: sem complementos e sem histórico (contrato, seção 4).
        let publicar = self.config.efetivo.publicar;
        let extra = if publicar {
            self.mesclar_complementos(agora, faixas.maquina_s)
        } else {
            self.sem_complementos()
        };
        let atual = self.montar_atual(leitura, agora, hora.iso, extra);
        let gravado = self.gravar_atual(&atual, agora);

        if publicar
            && self
                .ultimo_historico
                .is_none_or(|t| agora - t >= faixas.historico_s)
        {
            // O histórico é da máquina: sem o bloco `ia`, que já tem arquivo próprio.
            let linha = Atual {
                ia: Nulavel::Ausente,
                ..atual
            };
            let escrito = para_linha(&linha, self.ident.codificacao(), Some(TAM_ATUAL))
                .map_err(|e| curto(&e.to_string()))
                .and_then(|b| {
                    acrescentar_historico(&self.pastas.telemetria, &hora.dia, &b)
                        .map_err(|e| format!("histórico não gravado ({})", e.kind()))
                });
            match escrito {
                Ok(()) => self.ultimo_historico = Some(agora),
                Err(m) => self.registrar_erro(agora, m),
            }
        }

        if self
            .ultima_retencao
            .is_none_or(|t| agora - t >= INTERVALO_RETENCAO_S)
        {
            self.ultima_retencao = Some(agora);
            match apagar_vencidos(&self.pastas.telemetria, &hora.dia, faixas.retencao_dias) {
                Ok(r) if r.arquivos > 0 || r.falhas > 0 => self.log(
                    agora,
                    "INFO",
                    &format!(
                        "retenção: {} arquivo(s) apagado(s), {} em uso",
                        r.arquivos, r.falhas
                    ),
                ),
                Ok(_) => {}
                Err(e) => self.registrar_erro(agora, format!("retenção falhou ({})", e.kind())),
            }
        }

        self.ultimo_tique = Some(agora);
        self.proximo_tique = Some(agora + faixas.maquina_s);
        self.estado_sujo = true;
        gravado
    }

    fn sem_complementos(&mut self) -> Map<String, Value> {
        if !self.complementos_fora.is_empty() {
            self.complementos_fora.clear();
            self.estado_sujo = true;
        }
        Map::new()
    }

    fn mesclar_complementos(&mut self, agora: i64, maquina_s: i64) -> Map<String, Value> {
        let lidos =
            match complementos::ler(&self.pastas.complementos(), maquina_s, self.relogio.agora()) {
                Ok(c) => c,
                Err(e) => {
                    self.registrar_erro(agora, format!("complementos ilegíveis ({})", e.kind()));
                    complementos::Complementos::default()
                }
            };
        for r in &lidos.recusados {
            if !self.complementos_fora.contains(r) {
                self.log(
                    agora,
                    "AVISO",
                    &format!("complemento {} fora da mescla: {}", r.nome, r.motivo),
                );
            }
        }
        if self.complementos_fora != lidos.recusados {
            self.estado_sujo = true;
        }
        self.complementos_fora = lidos.recusados;
        lidos.validos.into_iter().collect()
    }

    /// O `pci` de `gpus[]` segue `^[0-9a-f]{4}:[0-9a-f]{4}@[0-9a-f]{2}:[0-9a-f]{2}\.[0-7]$`; um valor
    /// fora do formato o conferidor recusa o arquivo inteiro. Sai do arquivo e vira erro.
    fn sanear_leitura(&mut self, mut leitura: Leitura, agora: i64) -> Leitura {
        let mut invalidos = Vec::new();
        if let Some(gpus) = leitura.gpus.as_mut() {
            for (i, g) in gpus.iter_mut().enumerate() {
                if g.pci.valor().is_some_and(|p| !e_pci(p)) {
                    g.pci = Nulavel::Ausente;
                    invalidos.push(i);
                }
            }
        }
        for i in invalidos {
            self.registrar_erro(agora, format!("gpus[{i}].pci fora do formato: omitido"));
        }
        leitura
    }

    fn montar_atual(
        &self,
        leitura: Leitura,
        agora: i64,
        hora: String,
        extra: Map<String, Value>,
    ) -> Atual {
        Atual {
            v: 1,
            rev: Some(2),
            host: self.ident.host.clone(),
            ts: agora,
            hora: Some(hora),
            produtor: Some(self.ident.produtor.clone()),
            cadencia_s: Some(self.config.efetivo.faixas.maquina_s),
            cpu: leitura.cpu,
            ram: leitura.ram,
            ssd: leitura.ssd,
            gpu: leitura.gpu,
            gpus: leitura.gpus,
            discos: leitura.discos,
            volumes: leitura.volumes,
            ventoinhas_rpm: leitura.ventoinhas_rpm,
            top_cpu: leitura.top_cpu,
            claude_sessoes: leitura.claude_sessoes,
            uptime_s: leitura.uptime_s,
            ia: self.ia_atual.clone().map_or(Nulavel::Nulo, Nulavel::Valor),
            extra,
        }
    }

    /// Grava o `atual.json`. Acima de 64 KiB, grava sem o bloco `ia` e registra o erro.
    fn gravar_atual(&mut self, atual: &Atual, agora: i64) -> bool {
        if !self.garantir_saida(agora) {
            return false;
        }
        let destino = self.saida().join("atual.json");
        let cod = self.ident.codificacao();
        let bytes = match para_linha(atual, cod, Some(TAM_ATUAL)) {
            Ok(b) => b,
            Err(ErroEscrita::Tamanho { .. }) if atual.ia.valor().is_some() => {
                self.registrar_erro(
                    agora,
                    "atual.json passou de 64 KiB: gravado sem o bloco ia".to_string(),
                );
                let sem_ia = Atual {
                    ia: Nulavel::Ausente,
                    ..atual.clone()
                };
                return self.gravar(&destino, &sem_ia, Some(TAM_ATUAL), "atual.json", agora);
            }
            Err(e) => {
                self.registrar_erro(
                    agora,
                    format!("atual.json não serializa: {}", curto(&e.to_string())),
                );
                return false;
            }
        };
        self.gravar_bytes(&destino, &bytes, "atual.json", agora)
    }

    // ---- estado ----

    fn gravar_estado(&mut self, agora: i64) {
        let faixas = self.config.efetivo.faixas;
        let mut extra = Map::new();
        extra.insert("maquina_s".into(), faixas.maquina_s.into());
        extra.insert("ia_s".into(), faixas.ia_s.into());
        extra.insert("historico_s".into(), faixas.historico_s.into());
        extra.insert("retencao_dias".into(), faixas.retencao_dias.into());
        extra.insert("publicar".into(), self.config.efetivo.publicar.into());
        extra.insert(
            "ajustes".into(),
            self.config
                .ajustes
                .iter()
                .map(|a| json!({"campo": a.campo, "de": a.de, "para": a.para}))
                .collect(),
        );
        let proximo: Map<String, Value> = self
            .contas
            .iter()
            .filter_map(|c| c.proximo.map(|p| (c.alvo.id.clone(), p.into())))
            .collect();
        extra.insert("proximo".into(), proximo.into());
        extra.insert(
            "complementos_fora".into(),
            self.complementos_fora
                .iter()
                .map(|r| json!({"nome": r.nome, "motivo": curto(&r.motivo.to_string())}))
                .collect(),
        );
        extra.insert(
            "erros".into(),
            self.erros
                .iter()
                .map(|e| json!({"ts": e.ts, "msg": e.msg}))
                .collect(),
        );
        let consultando = self.consultando();
        let estado = Estado {
            v: 1,
            pid: i64::from(std::process::id()),
            produtor: self.ident.produtor.clone(),
            inicio: Some(self.inicio),
            ultimo_tique: self.ultimo_tique,
            consultando: (!consultando.is_empty()).then(|| consultando.clone()),
            extra,
        };
        // Gravação adiada ou com erro: o estado continua sujo e o tique seguinte tenta de novo.
        let destino = self.saida().join("estado.json");
        if self.garantir_saida(agora) && self.gravar(&destino, &estado, None, "estado.json", agora)
        {
            self.estado_sujo = false;
            self.consultando_gravado = consultando;
        }
    }

    // ---- gravação, erros e log ----

    fn gravar<T: Serialize>(
        &mut self,
        destino: &Path,
        doc: &T,
        limite: Option<usize>,
        rotulo: &str,
        agora: i64,
    ) -> bool {
        match para_linha(doc, self.ident.codificacao(), limite) {
            Ok(bytes) => self.gravar_bytes(destino, &bytes, rotulo, agora),
            Err(e) => {
                self.registrar_erro(
                    agora,
                    format!("{rotulo} não gravado: {}", curto(&e.to_string())),
                );
                false
            }
        }
    }

    fn gravar_bytes(&mut self, destino: &Path, bytes: &[u8], rotulo: &str, agora: i64) -> bool {
        match gravar_atomico_volatil(destino, bytes) {
            Ok(Troca::Gravado) => {
                self.adiados.remove(rotulo);
                true
            }
            // Leitor aberto no Windows: o tique seguinte grava. Adiamento que não passa vira erro
            // (ACL negada, por exemplo, também chega aqui).
            Ok(Troca::Adiado) => {
                let n = self.adiados.entry(rotulo.to_string()).or_insert(0);
                *n += 1;
                if *n >= ADIADOS_ATE_ERRO {
                    self.registrar_erro(
                        agora,
                        format!("{rotulo} não gravado: troca recusada repetidamente"),
                    );
                }
                false
            }
            Err(e) => {
                self.adiados.remove(rotulo);
                self.registrar_erro(agora, format!("{rotulo} não gravado ({})", e.kind()));
                false
            }
        }
    }

    /// Registra um erro no `estado.json` e no log. A mesma mensagem não se repete: o erro que
    /// volta só renova o `ts` e sobe para o fim da lista, e só reaparece no log depois de uma
    /// hora. Uma pasta sem permissão não enche o log a cada tique.
    fn registrar_erro(&mut self, agora: i64, msg: String) {
        let msg = curto(&msg);
        let mut registrar = true;
        let anterior = self
            .erros
            .iter()
            .position(|e| e.msg == msg)
            .and_then(|i| self.erros.remove(i));
        if let Some(e) = &anterior {
            registrar = agora - e.registrado_em >= INTERVALO_LOG_REPETIDO_S;
        }
        let mut erro = anterior.unwrap_or_else(|| ErroRegistrado {
            ts: agora,
            registrado_em: agora,
            msg: msg.clone(),
        });
        erro.ts = agora;
        if registrar {
            erro.registrado_em = agora;
            self.log(agora, "ERRO", &msg);
        }
        if self.erros.len() == MAX_ERROS {
            self.erros.pop_front();
        }
        self.erros.push_back(erro);
        self.estado_sujo = true;
    }

    fn log(&self, agora: i64, nivel: &str, msg: &str) {
        let hora = self.relogio.local(agora);
        let _ = registrar_log(
            &self.pastas.logs(),
            &hora.dia,
            &format!("{} {nivel} {msg}", hora.iso),
        );
    }
}
