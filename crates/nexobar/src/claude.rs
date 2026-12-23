//! Provedor do Claude: contas pelo `.claude.json` e cotas pelo `/usage` num terminal temporário.
//!
//! O Claude só é consultado por terminal (D-R3). Este módulo liga três peças que não se
//! conhecem: as contas e o parser do `nexobar-ia`, o terminal do `nexobar-pty` e o motor. O
//! terminal só transporta bytes; a tela, as telas bloqueadas e o protocolo de espera vêm do
//! `nexobar-ia`. A trava `ia.claude.lock` é do motor.

use nexobar_contrato::Servico;
use nexobar_ia::Leitura;
use nexobar_ia::claude_atividade::atividade_da_conta;
use nexobar_ia::claude_uso::{Protocolo, interpretar, plano};
use nexobar_ia::contagem::{ContaClaude, EstadoClaude, sessoes_claude};
use nexobar_ia::contas::{
    AmbienteDesktop, ContaRegistrada, Identidade, candidatos_do_desktop, descobrir, duplicadas,
    identidade_de, identidade_do_desktop, pasta_principal, sanear,
};
use nexobar_ia::erro::Erro;
use nexobar_ia::janelas::janelas_do_contrato;
use nexobar_ia::localizar::Localizador;
use nexobar_ia::sessoes::Processos;
use nexobar_ia::tela::Tela;
use nexobar_motor::{Atividade, ContaAlvo, Falha, LeituraIa, Provedor};
use nexobar_pty::{Acao, Cancelamento, Consulta, ErroPty, Observador, Pty, TAMANHO};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Pasta de trabalho da coleta, quando o `servico.json` não define `claude.pasta_trabalho`.
/// O serviço nunca a cria: a confiança da pasta é concedida no próprio cliente.
const PASTA_DA_COLETA: &str = ".ia-contas";

/// Conta oferecida ao motor e onde ela mora. `None` é a pasta padrão do cliente.
type Mapa = Vec<(String, Option<PathBuf>)>;

/// Lê a tela do Claude por um terminal: espera o prompt, pede `/usage` uma vez e conclui quando
/// a tela traz as janelas e fica estável.
struct ObservadorUsage {
    tela: Tela,
    protocolo: Protocolo,
    agora: i64,
    /// Tela que o cliente mostrou e o serviço nunca responde (login, confiança, configuração).
    bloqueio: Option<Erro>,
    /// Último motivo para a tela estável ainda não valer como leitura.
    pendente: Option<Erro>,
    /// Plano do cabeçalho de partida: o `/usage` apaga a tela e não o repete.
    plano_abertura: Option<String>,
}

impl ObservadorUsage {
    fn novo(agora: i64) -> Self {
        Self {
            tela: Tela::nova(usize::from(TAMANHO.0), usize::from(TAMANHO.1)),
            protocolo: Protocolo::novo(),
            agora,
            bloqueio: None,
            pendente: None,
            plano_abertura: None,
        }
    }
}

impl Observador for ObservadorUsage {
    type Saida = Leitura;

    fn observar(&mut self, novos: &[u8], decorrido: Duration) -> Acao<Leitura> {
        self.tela.alimentar(novos);
        let quadro = self.tela.texto();
        match self.protocolo.observar(&quadro, decorrido) {
            Err(e) => {
                let motivo = e.to_string();
                self.bloqueio = Some(e);
                return Acao::Bloquear(motivo);
            }
            Ok(true) => {
                // A cota que já estava na tela antes do pedido nunca vale como resposta.
                self.plano_abertura = plano(&quadro);
                self.tela.apagar();
                return Acao::PedirUsage;
            }
            Ok(false) => {}
        }
        if self.protocolo.pronto(decorrido) {
            // O primeiro quadro depois do `apagar` já conta como mudança: só uma tela que o
            // parser lê até o fim conclui a consulta.
            match interpretar(&quadro, self.agora) {
                Ok(leitura) => return Acao::Concluir(leitura),
                Err(e) => self.pendente = Some(e),
            }
        }
        Acao::Esperar
    }
}

/// Plano da conta: o do cabeçalho da CLI vale primeiro, porque é o plano vigente. A organização
/// (`organizationType`) só responde quando o cabeçalho não traz plano, e ela mente para Ultra.
fn plano_da_conta(cabecalho: Option<String>, identidade: Option<&Identidade>) -> Option<String> {
    cabecalho.or_else(|| identidade.and_then(|i| i.plano.clone()))
}

/// Falha de consulta em texto fixo de até 120 caracteres: nada do terminal, do sistema, de
/// caminho ou de e-mail chega ao `ia.json`.
fn falha_do_terminal(erro: &ErroPty, obs: &ObservadorUsage) -> Falha {
    match erro {
        ErroPty::Bloqueado(_) => match &obs.bloqueio {
            Some(Erro::LimiteConsultas) => Falha::limite_de_taxa(Erro::LimiteConsultas.to_string()),
            Some(e) => Falha::indisponivel(e.to_string()),
            None => Falha::indisponivel("Claude Code pediu uma ação que o serviço não responde"),
        },
        ErroPty::Prazo => match &obs.pendente {
            Some(e) => Falha::indisponivel(e.to_string()),
            None => Falha::indisponivel("Tempo esgotado na consulta do Claude Code"),
        },
        ErroPty::Inicio(_) => Falha::indisponivel("Claude Code não iniciou"),
        ErroPty::Io(_) => Falha::indisponivel("Falha do terminal do Claude Code"),
        ErroPty::Cancelado | ErroPty::Encerrado => Falha::indisponivel("Consulta cancelada"),
        ErroPty::ClienteEncerrou => {
            Falha::indisponivel("Claude Code encerrou antes de informar as cotas")
        }
        ErroPty::SaidaExcedida => Falha::indisponivel("Saída do Claude Code maior que o limite"),
        ErroPty::PedidoRepetido => Falha::indisponivel("Falha interna no protocolo do terminal"),
        ErroPty::NaoSuportado => Falha::indisponivel("Terminal indisponível nesta plataforma"),
    }
}

/// Rótulo de conta descoberta: o que vem depois de `.claude-` ou `claude-` no nome da pasta.
fn rotulo_da_pasta(pasta: &Path, posicao: usize) -> String {
    let nome = pasta
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let sufixo = nome
        .strip_prefix(".claude-")
        .or_else(|| nome.strip_prefix("claude-"))
        .unwrap_or("");
    if sufixo.is_empty() {
        format!("Claude {posicao}")
    } else {
        sufixo.chars().take(64).collect()
    }
}

/// O Claude como provedor do motor.
pub(crate) struct ProvedorClaude {
    home: PathBuf,
    /// `CLAUDE_CONFIG_DIR` do ambiente: pista para descobrir contas, nunca herdada pelo cliente.
    dirs_ambiente: Vec<PathBuf>,
    localizador: Arc<dyn Localizador>,
    processos: Arc<dyn Processos>,
    pty: Pty,
    /// Contas do último `contas()`, com a pasta de cada uma.
    mapa: Mutex<Mapa>,
    /// Contas, pastas escondidas e identidade do Desktop do último `contas()`, para a contagem
    /// de sessões.
    estado: Mutex<EstadoClaude>,
    /// `claude.pasta_trabalho` do último `servico.json` que o motor mostrou.
    pasta_trabalho: Mutex<Option<PathBuf>>,
    /// Avisos de contas escondidas, à espera do motor (`drenar_avisos`).
    avisos: Mutex<Vec<String>>,
    /// Avisos já entregues ao motor: cada um sai uma vez, mesmo com `contas()` a cada minuto.
    avisados: Mutex<HashSet<String>>,
}

impl std::fmt::Debug for ProvedorClaude {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProvedorClaude").finish_non_exhaustive()
    }
}

fn travar<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ProvedorClaude {
    pub(crate) fn novo(
        home: PathBuf,
        dirs_ambiente: Vec<PathBuf>,
        localizador: Arc<dyn Localizador>,
        processos: Arc<dyn Processos>,
    ) -> Self {
        Self {
            home,
            dirs_ambiente,
            localizador,
            processos,
            pty: Pty::new(),
            mapa: Mutex::new(Vec::new()),
            estado: Mutex::new(EstadoClaude::default()),
            pasta_trabalho: Mutex::new(None),
            avisos: Mutex::new(Vec::new()),
            avisados: Mutex::new(HashSet::new()),
        }
    }

    fn guardar_avisos(&self, novos: Vec<String>) {
        let mut vistos = travar(&self.avisados);
        let mut fila = travar(&self.avisos);
        for aviso in novos {
            if vistos.insert(aviso.clone()) {
                fila.push(aviso);
            }
        }
    }

    fn pasta_da_conta(&self, id: &str) -> Option<Option<PathBuf>> {
        travar(&self.mapa)
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, p)| p.clone())
    }

    /// Pasta onde o cliente roda: a do `servico.json` (completa e existente) ou a da coleta.
    fn pasta_de_trabalho(&self) -> Result<PathBuf, Falha> {
        if let Some(p) = travar(&self.pasta_trabalho).clone() {
            return if p.is_absolute() && p.is_dir() {
                Ok(p)
            } else {
                Err(Falha::indisponivel(
                    "Pasta de trabalho do Claude inválida: use uma pasta existente e confiável",
                ))
            };
        }
        let padrao = self.home.join(PASTA_DA_COLETA);
        if padrao.is_dir() {
            Ok(padrao)
        } else {
            Err(Falha::indisponivel(
                "Defina claude.pasta_trabalho com uma pasta já confiável no Claude Code",
            ))
        }
    }
}

impl Provedor for ProvedorClaude {
    fn cliente(&self) -> &str {
        "claude"
    }

    fn contas(&self, cfg: &Servico) -> Vec<ContaAlvo> {
        let bloco = cfg.claude.as_ref();
        *travar(&self.pasta_trabalho) = bloco
            .and_then(|c| c.pasta_trabalho.valor())
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from);
        // Candidatas com a chave de identidade já conhecida pelo `.claude.json`: a deduplicação
        // acontece aqui, antes de qualquer consulta de `/usage`.
        let mut candidatas: Vec<(ContaAlvo, Option<PathBuf>, Option<String>)> = Vec::new();
        if cfg.efetivo().0.claude {
            let principal = pasta_principal(&self.home);
            let declaradas: Vec<_> = bloco
                .and_then(|c| c.contas.as_deref())
                .unwrap_or_default()
                .iter()
                .collect();
            let rotulo_principal = declaradas
                .iter()
                .find(|c| c.id == "claude")
                .and_then(|c| c.rotulo.valor().cloned())
                .filter(|r| !r.trim().is_empty())
                .unwrap_or_else(|| "Claude".to_string());
            let chave_principal = identidade_de(None, &self.home).map(|i| i.chave);
            candidatas.push((
                ContaAlvo {
                    id: "claude".to_string(),
                    rotulo: Some(rotulo_principal),
                    principal: true,
                },
                None,
                chave_principal,
            ));
            let ignoradas: Vec<String> =
                bloco.and_then(|c| c.ignoradas.clone()).unwrap_or_default();
            let registradas = sanear(
                &declaradas
                    .iter()
                    .filter(|c| c.id != "claude")
                    .filter_map(|c| {
                        Some(ContaRegistrada {
                            rotulo: c.rotulo.valor().cloned().unwrap_or_default(),
                            pasta: PathBuf::from(c.pasta.valor()?),
                        })
                    })
                    .collect::<Vec<_>>(),
                &principal,
            );
            for r in &registradas {
                let id = nexobar_contrato::conta::id_conta_claude(&r.pasta.to_string_lossy());
                let pasta = r.pasta.to_string_lossy();
                if ignoradas.iter().any(|i| *i == id || i.as_str() == pasta) {
                    continue;
                }
                let chave = identidade_de(Some(&r.pasta), &self.home).map(|i| i.chave);
                candidatas.push((
                    ContaAlvo {
                        id: id.clone(),
                        rotulo: Some(r.rotulo.clone()),
                        principal: false,
                    },
                    Some(r.pasta.clone()),
                    chave,
                ));
            }
            if bloco.and_then(|c| c.detectar_contas).unwrap_or(true) {
                let pastas: Vec<PathBuf> = registradas.iter().map(|r| r.pasta.clone()).collect();
                for (n, c) in descobrir(&self.home, &self.dirs_ambiente, &pastas, &ignoradas)
                    .into_iter()
                    .enumerate()
                {
                    candidatas.push((
                        ContaAlvo {
                            id: c.id.clone(),
                            rotulo: Some(rotulo_da_pasta(&c.pasta, n + 2 + registradas.len())),
                            principal: false,
                        },
                        Some(c.pasta),
                        Some(c.identidade.chave),
                    ));
                }
            }
        }
        // Mesma identidade: vence a primeira na ordem (a principal, depois a config). O id
        // entra como rótulo da fonte, para o aviso não levar rótulo de texto livre.
        let fontes: Vec<(String, String, Option<String>)> = candidatas
            .iter()
            .map(|(a, _, chave)| (a.id.clone(), a.id.clone(), chave.clone()))
            .collect();
        let ocultas = duplicadas(&fontes);
        let mut mapa: Mapa = Vec::new();
        let mut contas = Vec::new();
        let mut avisos = Vec::new();
        let mut estado = EstadoClaude::default();
        let principal = pasta_principal(&self.home);
        // O `ocultas` guarda o rótulo da fonte, que é o `id` (ver acima).
        for (alvo, pasta, chave) in candidatas {
            let pasta_real = pasta.clone().unwrap_or_else(|| principal.clone());
            if let Some(dono) = ocultas.get(&alvo.id) {
                avisos.push(format!(
                    "conta Claude {} escondida: mesma identidade de {dono}",
                    alvo.id
                ));
                estado.escondidas.push((dono.clone(), pasta_real));
                continue;
            }
            estado.contas.push(ContaClaude {
                id: alvo.id.clone(),
                pasta: pasta_real,
                chave,
            });
            mapa.push((alvo.id.clone(), pasta));
            contas.push(alvo);
        }
        if !estado.contas.is_empty() {
            estado.desktop = identidade_do_desktop(&candidatos_do_desktop(
                &AmbienteDesktop::do_sistema(&self.home),
            ));
        }
        self.guardar_avisos(avisos);
        *travar(&self.mapa) = mapa;
        *travar(&self.estado) = estado;
        contas
    }

    fn drenar_avisos(&self) -> Vec<String> {
        std::mem::take(&mut *travar(&self.avisos))
    }

    fn consultar(&self, conta: &ContaAlvo, agora: i64) -> Result<LeituraIa, Falha> {
        let config_dir = self
            .pasta_da_conta(&conta.id)
            .ok_or_else(|| Falha::indisponivel("Conta do Claude não encontrada"))?;
        let programa = self
            .localizador
            .localizar("claude")
            .ok_or_else(|| Falha::indisponivel("Claude Code nativo não encontrado"))?
            .programa;
        let pasta = self.pasta_de_trabalho()?;
        let consulta = Consulta::claude(programa, pasta, config_dir.clone());
        let mut observador = ObservadorUsage::novo(agora);
        let leitura = self
            .pty
            .consultar(&consulta, &mut observador, &Cancelamento::new())
            .map_err(|e| falha_do_terminal(&e, &observador))?;
        let janelas = janelas_do_contrato(&leitura, true);
        if janelas.is_empty() {
            return Err(Falha::indisponivel("Cliente sem janelas de cota"));
        }
        let identidade = identidade_de(config_dir.as_deref(), &self.home);
        let cabecalho = leitura.plano.clone().or(observador.plano_abertura.clone());
        Ok(LeituraIa {
            chave: identidade.as_ref().map(|i| i.chave.clone()),
            conta: identidade.as_ref().and_then(|i| i.mascara.clone()),
            plano: plano_da_conta(cabecalho, identidade.as_ref()),
            origem: Some("cli".to_string()),
            janelas,
        })
    }

    fn atividade(&self, conta: &ContaAlvo, agora: i64) -> Option<Atividade> {
        let pasta = match self.pasta_da_conta(&conta.id)? {
            Some(p) => p,
            None => pasta_principal(&self.home),
        };
        atividade_da_conta(&pasta, self.processos.as_ref(), agora)
    }

    fn sessoes(&self, _agora: i64) -> Vec<(String, i64)> {
        let estado = travar(&self.estado).clone();
        sessoes_claude(&estado, &self.processos.listar())
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use nexobar_contrato::conta::id_conta_claude;
    use nexobar_contrato::leitura::ler_valor;
    use nexobar_ia::contas::identidade_do_json;
    use nexobar_ia::localizar::LocalizadorFixo;
    use nexobar_ia::sessoes::ProcessosFixos;
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    const AGORA: i64 = 1_792_767_600;

    fn s(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    fn painel() -> String {
        let p =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ia/claude-painel.txt");
        fs::read_to_string(p).unwrap().replace('\n', "\r\n")
    }

    const ABERTURA: &str = "Claude Code v2\r\nOpus 5.5 \u{b7} Claude Max\r\n\u{276f}\r\n";

    struct Pasta(PathBuf);

    impl Pasta {
        fn nova() -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let p = std::env::temp_dir().join(format!(
                "nexobar-claude-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }

    impl Drop for Pasta {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn provedor(home: &Path) -> ProvedorClaude {
        ProvedorClaude::novo(
            home.to_path_buf(),
            Vec::new(),
            Arc::new(LocalizadorFixo::vazio()),
            Arc::new(ProcessosFixos::default()),
        )
    }

    fn servico(json: &str) -> Servico {
        let v = ler_valor(json.as_bytes(), false, None).unwrap();
        serde_json::from_value(v).unwrap()
    }

    fn conta_json(uuid: &str, email: &str) -> String {
        format!(
            r#"{{"oauthAccount":{{"accountUuid":"{uuid}","emailAddress":"{email}","organizationType":"claude_max"}}}}"#
        )
    }

    #[test]
    fn plano_do_cabecalho_vence_a_organizacao() {
        let conta = identidade_do_json(conta_json("u-ultra", "a@example.com").as_bytes());
        let ultra = plano("Opus 5.5 \u{b7} Claude Ultra");
        assert_eq!(
            plano_da_conta(ultra, conta.as_ref()),
            Some("Ultra".to_string())
        );
        assert_eq!(
            plano_da_conta(None, conta.as_ref()),
            Some("Max".to_string()),
            "sem cabeçalho, vale a organização"
        );
    }

    #[test]
    fn observador_guarda_o_plano_do_cabecalho_da_abertura() {
        let abertura = "Claude Code v2\r\nOpus 5.5 \u{b7} Claude Ultra\r\n\u{276f}\r\n";
        let mut o = ObservadorUsage::novo(AGORA);
        assert_eq!(o.observar(abertura.as_bytes(), s(1)), Acao::PedirUsage);
        assert_eq!(o.plano_abertura.as_deref(), Some("Ultra"));
        assert_eq!(o.tela.texto(), "", "o pedido apaga a tela, não o plano");
    }

    #[test]
    fn observador_pede_usage_uma_vez_e_limpa_a_tela() {
        let mut o = ObservadorUsage::novo(AGORA);
        assert_eq!(o.observar(b"", s(0)), Acao::Esperar);
        assert_eq!(
            o.observar(ABERTURA.as_bytes(), s(1)),
            Acao::PedirUsage,
            "prompt pronto"
        );
        assert_eq!(o.tela.texto(), "", "a tela anterior ao pedido não vale");
        assert_eq!(o.observar(b"", s(2)), Acao::Esperar, "sem segundo pedido");
    }

    #[test]
    fn tela_vazia_depois_do_pedido_nunca_conclui() {
        let mut o = ObservadorUsage::novo(AGORA);
        o.observar(ABERTURA.as_bytes(), s(1));
        for t in 2..40 {
            assert_eq!(o.observar(b"", s(t)), Acao::Esperar);
        }
        assert!(o.pendente.is_some(), "o motivo fica para a falha de prazo");
    }

    #[test]
    fn painel_estavel_por_um_segundo_conclui_com_as_tres_janelas() {
        let mut o = ObservadorUsage::novo(AGORA);
        o.observar(ABERTURA.as_bytes(), s(1));
        assert_eq!(o.observar(painel().as_bytes(), s(2)), Acao::Esperar);
        assert_eq!(o.observar(b"", s(2)), Acao::Esperar);
        match o.observar(b"", s(4)) {
            Acao::Concluir(l) => {
                let usos: Vec<_> = l.janelas.iter().map(|j| j.uso.unwrap()).collect();
                assert_eq!(usos, [40.0, 42.0, 0.0]);
            }
            outro => panic!("esperava Concluir, veio {outro:?}"),
        }
    }

    #[test]
    fn painel_carregando_espera() {
        let mut o = ObservadorUsage::novo(AGORA);
        o.observar(ABERTURA.as_bytes(), s(1));
        let carregando = format!("{}\r\nRefreshing\u{2026}", painel());
        o.observar(carregando.as_bytes(), s(2));
        assert_eq!(o.observar(b"", s(6)), Acao::Esperar);
    }

    #[test]
    fn tela_de_login_ou_confianca_bloqueia_sem_responder() {
        let mut o = ObservadorUsage::novo(AGORA);
        assert!(matches!(
            o.observar(b"Please sign in to continue", s(1)),
            Acao::Bloquear(_)
        ));
        assert_eq!(o.bloqueio, Some(Erro::Autenticacao));
        let mut o = ObservadorUsage::novo(AGORA);
        assert!(matches!(
            o.observar(b"Do you trust the files in this folder?", s(1)),
            Acao::Bloquear(_)
        ));
        assert!(matches!(o.bloqueio, Some(Erro::ConfiguracaoPendente(_))));
    }

    #[test]
    fn falhas_do_terminal_tem_texto_fixo_de_ate_120_caracteres() {
        let io = || std::io::Error::other("D:\\interno\\segredo.txt");
        let mut o = ObservadorUsage::novo(AGORA);
        o.bloqueio = Some(Erro::LimiteConsultas);
        let todas = [
            ErroPty::Inicio(io()),
            ErroPty::Io(io()),
            ErroPty::Cancelado,
            ErroPty::Prazo,
            ErroPty::Encerrado,
            ErroPty::ClienteEncerrou,
            ErroPty::SaidaExcedida,
            ErroPty::PedidoRepetido,
            ErroPty::Bloqueado("x".into()),
            ErroPty::NaoSuportado,
        ];
        for e in &todas {
            let f = falha_do_terminal(e, &o);
            assert!(f.mensagem.chars().count() <= 120, "{}", f.mensagem);
            assert!(!f.mensagem.contains("segredo"), "{}", f.mensagem);
        }
        assert_eq!(
            falha_do_terminal(&ErroPty::Bloqueado(String::new()), &o).tipo,
            nexobar_motor::TipoFalha::LimiteDeTaxa
        );
    }

    #[test]
    fn contas_principal_primeiro_extras_descobertas_e_ignoradas() {
        let h = Pasta::nova();
        fs::write(
            h.0.join(".claude.json"),
            conta_json("u-principal", "a@example.com"),
        )
        .unwrap();
        let extra = h.0.join(".claude-trabalho");
        fs::create_dir_all(&extra).unwrap();
        fs::write(
            extra.join(".claude.json"),
            conta_json("u-extra", "b@example.com"),
        )
        .unwrap();
        let p = provedor(&h.0);
        let contas = p.contas(&servico(r#"{"v":1}"#));
        assert_eq!(contas.len(), 2, "{contas:?}");
        assert_eq!(contas[0].id, "claude");
        assert!(contas[0].principal);
        assert_eq!(contas[1].rotulo.as_deref(), Some("trabalho"));
        assert!(contas[1].id.starts_with("claude:"));
        // `detectar_contas = false` deixa só a principal.
        let so_principal = p.contas(&servico(r#"{"v":1,"claude":{"detectar_contas":false}}"#));
        assert_eq!(so_principal.len(), 1);
        // A conta ignorada pelo id some.
        let id = contas[1].id.clone();
        let sem = p.contas(&servico(&format!(
            r#"{{"v":1,"claude":{{"ignoradas":["{id}"]}}}}"#
        )));
        assert_eq!(sem.len(), 1);
        // Provedor desligado não tem conta, e o mapa esvazia.
        let desligado = p.contas(&servico(r#"{"v":1,"provedores":{"claude":false}}"#));
        assert!(desligado.is_empty());
        assert!(p.pasta_da_conta("claude").is_none());
    }

    #[test]
    fn contas_declaradas_valem_mesmo_sem_deteccao() {
        let h = Pasta::nova();
        let extra = h.0.join("fora").join("conta-b");
        fs::create_dir_all(&extra).unwrap();
        fs::write(
            extra.join(".claude.json"),
            conta_json("u-b", "b@example.com"),
        )
        .unwrap();
        let cfg = format!(
            r#"{{"v":1,"claude":{{"detectar_contas":false,"contas":[{{"id":"x","pasta":{},"rotulo":"B"}}]}}}}"#,
            serde_json::to_string(&extra.to_string_lossy()).unwrap()
        );
        let p = provedor(&h.0);
        let contas = p.contas(&servico(&cfg));
        assert_eq!(contas.len(), 2, "{contas:?}");
        assert_eq!(contas[1].rotulo.as_deref(), Some("B"));
        assert_eq!(p.pasta_da_conta(&contas[1].id), Some(Some(extra)));
    }

    #[test]
    fn consulta_sem_cliente_instalado_falha_sem_abrir_processo() {
        let h = Pasta::nova();
        let p = provedor(&h.0);
        let contas = p.contas(&servico(r#"{"v":1}"#));
        let f = p.consultar(&contas[0], AGORA).unwrap_err();
        assert_eq!(f.mensagem, "Claude Code nativo não encontrado");
        let desconhecida = ContaAlvo {
            id: "claude:00000000".into(),
            rotulo: None,
            principal: false,
        };
        assert!(p.consultar(&desconhecida, AGORA).is_err());
    }

    #[test]
    fn pasta_de_trabalho_exige_pasta_existente() {
        let h = Pasta::nova();
        let p = provedor(&h.0);
        p.contas(&servico(r#"{"v":1}"#));
        assert!(p.pasta_de_trabalho().is_err(), "sem .ia-contas nem config");
        fs::create_dir_all(h.0.join(PASTA_DA_COLETA)).unwrap();
        assert_eq!(p.pasta_de_trabalho().unwrap(), h.0.join(PASTA_DA_COLETA));
        let inexistente = h.0.join("nao-existe");
        let cfg = format!(
            r#"{{"v":1,"claude":{{"pasta_trabalho":{}}}}}"#,
            serde_json::to_string(&inexistente.to_string_lossy()).unwrap()
        );
        p.contas(&servico(&cfg));
        assert!(p.pasta_de_trabalho().is_err());
    }

    /// `servico.json` com contas declaradas (`(pasta, rotulo)`) e a detecção ligada ou não.
    fn cfg_declaradas(declaradas: &[(&Path, &str)], detectar: bool) -> Servico {
        let contas: Vec<String> = declaradas
            .iter()
            .map(|(p, r)| {
                format!(
                    r#"{{"id":"claude:x","pasta":{},"rotulo":"{r}"}}"#,
                    serde_json::to_string(&p.to_string_lossy()).unwrap()
                )
            })
            .collect();
        servico(&format!(
            r#"{{"v":1,"claude":{{"detectar_contas":{detectar},"contas":[{}]}}}}"#,
            contas.join(",")
        ))
    }

    #[test]
    fn declarada_com_identidade_da_principal_fica_escondida_uma_vez() {
        let h = Pasta::nova();
        fs::write(h.0.join(".claude.json"), conta_json("u-a", "a@example.com")).unwrap();
        let dup = h.0.join("claude-conta2");
        fs::create_dir_all(&dup).unwrap();
        fs::write(dup.join(".claude.json"), conta_json("u-a", "a@example.com")).unwrap();
        let p = provedor(&h.0);
        let cfg = cfg_declaradas(&[(&dup, "Conta 2")], false);
        let contas = p.contas(&cfg);
        assert_eq!(contas.len(), 1, "{contas:?}");
        assert!(contas[0].principal);
        assert_eq!(contas[0].id, "claude");
        assert!(
            p.pasta_da_conta(&id_conta_claude(&dup.to_string_lossy()))
                .is_none()
        );
        let avisos = p.drenar_avisos();
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        assert!(avisos[0].contains(&id_conta_claude(&dup.to_string_lossy())));
        assert!(!avisos[0].contains('@') && !avisos[0].contains("Conta 2"));
        // Nova leitura com a mesma situação não repete o aviso.
        p.contas(&cfg);
        assert!(p.drenar_avisos().is_empty());
    }

    #[test]
    fn declarada_com_identidade_diferente_fica_ao_lado_da_principal() {
        let h = Pasta::nova();
        fs::write(h.0.join(".claude.json"), conta_json("u-a", "a@example.com")).unwrap();
        let outra = h.0.join("fora").join("conta-b");
        fs::create_dir_all(&outra).unwrap();
        fs::write(
            outra.join(".claude.json"),
            conta_json("u-b", "b@example.com"),
        )
        .unwrap();
        let p = provedor(&h.0);
        let contas = p.contas(&cfg_declaradas(&[(&outra, "B")], false));
        assert_eq!(contas.len(), 2, "{contas:?}");
        assert!(p.drenar_avisos().is_empty());
    }

    #[test]
    fn declaradas_com_a_mesma_identidade_ficam_so_com_a_primeira() {
        let h = Pasta::nova();
        fs::write(h.0.join(".claude.json"), conta_json("u-a", "a@example.com")).unwrap();
        let a = h.0.join("fora").join("primeira");
        let b = h.0.join("fora").join("segunda");
        for pasta in [&a, &b] {
            fs::create_dir_all(pasta).unwrap();
            fs::write(
                pasta.join(".claude.json"),
                conta_json("u-b", "b@example.com"),
            )
            .unwrap();
        }
        let p = provedor(&h.0);
        let contas = p.contas(&cfg_declaradas(&[(&a, "A"), (&b, "B")], false));
        assert_eq!(contas.len(), 2, "{contas:?}");
        assert_eq!(contas[1].id, id_conta_claude(&a.to_string_lossy()));
        assert_eq!(contas[1].rotulo.as_deref(), Some("A"));
    }

    #[test]
    fn descoberta_e_declarada_com_a_mesma_identidade_ficam_uma() {
        let h = Pasta::nova();
        fs::write(h.0.join(".claude.json"), conta_json("u-a", "a@example.com")).unwrap();
        let declarada = h.0.join("fora").join("conta-b");
        fs::create_dir_all(&declarada).unwrap();
        fs::write(
            declarada.join(".claude.json"),
            conta_json("u-b", "b@example.com"),
        )
        .unwrap();
        let descoberta = h.0.join(".claude-dup");
        fs::create_dir_all(&descoberta).unwrap();
        fs::write(
            descoberta.join(".claude.json"),
            conta_json("u-b", "b@example.com"),
        )
        .unwrap();
        let p = provedor(&h.0);
        let contas = p.contas(&cfg_declaradas(&[(&declarada, "B")], true));
        assert_eq!(contas.len(), 2, "{contas:?}");
        assert_eq!(contas[1].id, id_conta_claude(&declarada.to_string_lossy()));
        assert!(
            p.pasta_da_conta(&id_conta_claude(&descoberta.to_string_lossy()))
                .is_none()
        );
    }

    #[test]
    fn sessoes_somam_a_pasta_escondida_na_conta_dona() {
        use nexobar_ia::sessoes::Proc;
        let h = Pasta::nova();
        fs::write(h.0.join(".claude.json"), conta_json("u-a", "a@example.com")).unwrap();
        let dup = h.0.join("claude-conta2");
        fs::create_dir_all(&dup).unwrap();
        fs::write(dup.join(".claude.json"), conta_json("u-a", "a@example.com")).unwrap();
        let inicio = AGORA - 500;
        let sessao = |pasta: &Path, pid: u32| {
            let dir = pasta.join("sessions");
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join(format!("{pid}.json")),
                format!(
                    r#"{{"pid":{pid},"cwd":"/x","status":"busy","startedAt":{}}}"#,
                    (inicio + 1) * 1000
                ),
            )
            .unwrap();
        };
        sessao(&h.0.join(".claude"), 10);
        sessao(&dup, 11);
        let vivo = |pid: u32| Proc {
            inicio: Some(inicio),
            meu: Some(true),
            ..Proc::simples(pid, "claude")
        };
        let p = ProvedorClaude::novo(
            h.0.clone(),
            Vec::new(),
            Arc::new(LocalizadorFixo::vazio()),
            Arc::new(ProcessosFixos(vec![vivo(10), vivo(11)])),
        );
        // antes de `contas()` não há conta conhecida
        assert!(p.sessoes(AGORA).is_empty());
        let contas = p.contas(&cfg_declaradas(&[(&dup, "Conta 2")], false));
        assert_eq!(contas.len(), 1);
        assert_eq!(p.sessoes(AGORA), vec![("claude".to_string(), 2)]);
    }
}
