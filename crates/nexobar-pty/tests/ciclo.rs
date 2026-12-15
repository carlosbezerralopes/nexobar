//! Porta do `windows/native-tests` (C#): ciclo do ConPTY com clientes e descendentes sintéticos,
//! descoberta do `claude.exe`, 50 consultas sem órfão e um provedor de teste do motor.
//!
//! O cliente sintético é este mesmo executável, relançado com `--sintetico-cliente`. Nenhum
//! cliente de IA real roda aqui. Só Windows: nas outras plataformas o teste sai com SKIP.

#[cfg(not(windows))]
fn main() {
    eprintln!("SKIP: ciclo do ConPTY exige Windows nativo");
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    windows::main()
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    use nexobar_contrato::ia::Janela;
    use nexobar_contrato::medida::Medida;
    use nexobar_contrato::{Nulavel, Servico};
    use nexobar_motor::{ContaAlvo, Falha, LeituraIa, Provedor};
    use nexobar_pty::claude::localizar_nativo;
    use nexobar_pty::{Acao, Cancelamento, Consulta, ErroPty, Observador, Pty};
    use std::ffi::OsString;
    use std::fs;
    use std::io::{IsTerminal, Write};
    use std::path::{Path, PathBuf};
    use std::process::{Command, ExitCode};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetProcessHandleCount, OpenProcess, PROCESS_SYNCHRONIZE,
        WaitForSingleObject,
    };

    static VERIFICACOES: AtomicUsize = AtomicUsize::new(0);

    fn conferir(condicao: bool, rotulo: &str) {
        assert!(condicao, "FAIL {rotulo}");
        println!("PASS {rotulo}");
        VERIFICACOES.fetch_add(1, Ordering::SeqCst);
    }

    pub(crate) fn main() -> ExitCode {
        let args: Vec<String> = std::env::args().collect();
        match args.get(1).map(String::as_str) {
            Some("--sintetico-cliente") if args.len() >= 4 => {
                return cliente(&args[2], Path::new(&args[3]));
            }
            Some("--sintetico-descendente") => {
                std::thread::sleep(Duration::from_secs(60));
                return ExitCode::SUCCESS;
            }
            _ => {}
        }
        let raiz = pasta_isolada("ciclo");
        descoberta(&raiz);
        // Aquece threads e caminhos de código antes de medir handles. A primeira falha de
        // `CreateProcessW` abre 37 handles do sistema uma vez só (medido em 14/12/2026: 66 → 103
        // na primeira, 103 nas seguintes); por isso o aquecimento também passa por ela.
        caso(&raiz, "success", "aquecimento");
        caso(&raiz, "startup-failure", "aquecimento-falha");
        let inicial = handles();
        for modo in [
            "success",
            "trust",
            "login",
            "setup",
            "timeout",
            "cancel",
            "shutdown",
            "excess",
            "root-exit",
            "startup-failure",
        ] {
            caso(&raiz, modo, modo);
            println!("handles depois de {modo}: {}", handles());
        }
        let final_ = handles();
        println!("Handles depois do aquecimento: {inicial}; depois do ciclo: {final_}");
        conferir(
            final_ <= inicial + 20,
            "contagem de handles limitada depois do ciclo",
        );
        sem_orfaos(&raiz, 50);
        let depois = handles();
        println!("Handles depois de 50 consultas: {depois}");
        conferir(
            depois <= inicial + 20,
            "contagem de handles limitada depois de 50 consultas",
        );
        provedor_de_teste(&raiz);
        let _ = fs::remove_dir_all(&raiz);
        println!(
            "SUCCESS {} verificações; só processos sintéticos; nenhum cliente autenticado.",
            VERIFICACOES.load(Ordering::SeqCst)
        );
        ExitCode::SUCCESS
    }

    fn pasta_isolada(nome: &str) -> PathBuf {
        let n = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let p = std::env::temp_dir().join(format!("nexobar-pty-{nome}-{}-{n}", std::process::id()));
        fs::create_dir_all(&p).expect("pasta temporária");
        p
    }

    // ---------------------------------------------------------------- cliente sintético

    fn cliente(modo: &str, pasta: &Path) -> ExitCode {
        let console = format!(
            r#"{{"stdin":{},"stdout":{},"stderr":{}}}"#,
            std::io::stdin().is_terminal(),
            std::io::stdout().is_terminal(),
            std::io::stderr().is_terminal()
        );
        let _ = fs::write(pasta.join("console.json"), console);
        let _ = fs::write(pasta.join("root.pid"), std::process::id().to_string());
        let eu = std::env::current_exe().expect("executável atual");
        if let Ok(filho) = Command::new(eu)
            .arg("--sintetico-descendente")
            .arg(pasta)
            .spawn()
        {
            let _ = fs::write(pasta.join("child.pid"), filho.id().to_string());
        }
        if modo == "root-exit" {
            return ExitCode::SUCCESS;
        }
        let mut saida = std::io::stdout();
        if matches!(modo, "trust" | "login" | "setup") {
            let texto = match modo {
                "trust" => "Do you trust this folder?",
                "login" => "Please log in",
                _ => "Choose a theme",
            };
            let _ = write!(saida, "{texto}");
            let _ = saida.flush();
            // Toda entrada aqui é falha do protocolo do pai: nunca espere aprovação.
            let mut linha = String::new();
            let lido = std::io::stdin().read_line(&mut linha);
            let _ = fs::write(
                pasta.join("unexpected-input"),
                if matches!(lido, Ok(0)) { "EOF" } else { &linha },
            );
            std::thread::sleep(Duration::from_secs(60));
            return ExitCode::SUCCESS;
        }
        let _ = write!(saida, "Claude Code Max\r\n❯\r\n");
        let _ = saida.flush();
        let mut pedido = String::new();
        let lido = std::io::stdin().read_line(&mut pedido);
        let pedido = if matches!(lido, Ok(0)) {
            "EOF"
        } else {
            pedido.trim_end_matches(['\r', '\n'])
        };
        let _ = fs::write(pasta.join("request.txt"), pedido);
        if pedido != "/usage" {
            return ExitCode::from(2);
        }
        match modo {
            "excess" => {
                let bloco = "x".repeat(1024);
                for _ in 0..1024 {
                    let _ = saida.write_all(bloco.as_bytes());
                }
            }
            "success" => {
                let _ = write!(
                    saida,
                    "\x1b[2J\x1b[HCurrent week (all models)\r\n14% used\r\nRefreshing..."
                );
                let _ = saida.flush();
                std::thread::sleep(Duration::from_millis(1600));
                let _ = write!(
                    saida,
                    "\x1b[2J\x1b[HCurrent week (all models)\r\n17% used\r\nResets Oct 24 at 9am (America/Fortaleza)"
                );
            }
            "rapido" => {
                let _ = write!(
                    saida,
                    "\x1b[2J\x1b[HCurrent week (all models)\r\n17% used\r\nResets Oct 24 at 9am (America/Fortaleza)"
                );
            }
            _ => {}
        }
        let _ = saida.flush();
        std::thread::sleep(Duration::from_secs(60));
        ExitCode::SUCCESS
    }

    // ---------------------------------------------------------------- observador de teste

    /// Tela mínima (porta de `ClaudeTerminalScreen`, só para o teste): o ConPTY redesenha por
    /// diferença, então o texto só faz sentido num emulador.
    struct Tela {
        largura: usize,
        altura: usize,
        celulas: Vec<char>,
        x: usize,
        y: usize,
        salvo: (usize, usize),
        estado: u8,
        parametros: String,
        pendente: Vec<u8>,
    }

    impl Tela {
        fn nova() -> Self {
            let (largura, altura) = (160, 80);
            Self {
                largura,
                altura,
                celulas: vec![' '; largura * altura],
                x: 0,
                y: 0,
                salvo: (0, 0),
                estado: 0,
                parametros: String::new(),
                pendente: Vec::new(),
            }
        }

        fn texto(&self) -> String {
            let linhas: Vec<String> = self
                .celulas
                .chunks(self.largura)
                .map(|l| l.iter().collect::<String>().trim_end().to_owned())
                .collect();
            linhas.join("\n").trim_matches('\n').to_owned()
        }

        fn apagar(&mut self) {
            self.celulas.fill(' ');
        }

        fn alimentar(&mut self, bytes: &[u8]) {
            self.pendente.extend_from_slice(bytes);
            let valido = match std::str::from_utf8(&self.pendente) {
                Ok(_) => self.pendente.len(),
                Err(e) if e.error_len().is_none() => e.valid_up_to(),
                Err(_) => self.pendente.len(),
            };
            let resto = self.pendente.split_off(valido);
            let texto = String::from_utf8_lossy(&self.pendente).into_owned();
            self.pendente = resto;
            for c in texto.chars() {
                self.consumir(c);
            }
        }

        fn linha_nova(&mut self) {
            if self.y < self.altura - 1 {
                self.y += 1;
                return;
            }
            self.celulas.copy_within(self.largura.., 0);
            let inicio = (self.altura - 1) * self.largura;
            self.celulas[inicio..].fill(' ');
        }

        fn consumir(&mut self, c: char) {
            let v = c as u32;
            match self.estado {
                3 => {
                    if v == 7 {
                        self.estado = 0;
                    } else if v == 27 {
                        self.estado = 4;
                    }
                    return;
                }
                4 => {
                    self.estado = match v {
                        92 => 0,
                        27 => 4,
                        _ => 3,
                    };
                    return;
                }
                5 => {
                    self.estado = 0;
                    return;
                }
                1 => {
                    self.estado = 0;
                    match v {
                        91 => {
                            self.estado = 2;
                            self.parametros.clear();
                        }
                        93 | 80 | 94 | 95 => self.estado = 3,
                        40..=43 => self.estado = 5,
                        55 => self.salvo = (self.x, self.y),
                        56 => (self.x, self.y) = self.salvo,
                        68 => self.linha_nova(),
                        69 => {
                            self.x = 0;
                            self.linha_nova();
                        }
                        99 => {
                            self.apagar();
                            (self.x, self.y) = (0, 0);
                        }
                        _ => {}
                    }
                    return;
                }
                2 => {
                    if (0x40..=0x7e).contains(&v) {
                        self.csi(v);
                        self.parametros.clear();
                        self.estado = 0;
                    } else if v == 27 {
                        self.estado = 1;
                        self.parametros.clear();
                    } else if self.parametros.len() < 64 && (0x20..=0x3f).contains(&v) {
                        self.parametros.push(c);
                    } else {
                        self.parametros = "?".into();
                    }
                    return;
                }
                _ => {}
            }
            match v {
                27 => self.estado = 1,
                13 => self.x = 0,
                10 => self.linha_nova(),
                8 => self.x = self.x.saturating_sub(1),
                9 => self.x = ((self.x / 8 + 1) * 8).min(self.largura - 1),
                _ if v < 32 || v == 127 => {}
                _ => {
                    if self.x >= self.largura {
                        self.x = 0;
                        self.linha_nova();
                    }
                    self.celulas[self.y * self.largura + self.x] = c;
                    self.x += 1;
                }
            }
        }

        fn csi(&mut self, final_: u32) {
            if self
                .parametros
                .chars()
                .any(|c| !c.is_ascii_digit() && c != ';')
            {
                return;
            }
            let args: Vec<usize> = self
                .parametros
                .split(';')
                .map(|s| s.parse::<usize>().unwrap_or(0).min(4096))
                .collect();
            let modo = args[0];
            let n = modo.max(1);
            let (l, a) = (self.largura, self.altura);
            match final_ {
                65 => self.y = self.y.saturating_sub(n),
                66 => self.y = (self.y + n).min(a - 1),
                67 => self.x = (self.x + n).min(l - 1),
                68 => self.x = self.x.saturating_sub(n),
                71 => self.x = (n - 1).min(l - 1),
                72 | 102 => {
                    self.y = (n - 1).min(a - 1);
                    self.x = (args.get(1).copied().unwrap_or(1).max(1) - 1).min(l - 1);
                }
                75 => {
                    let cursor = self.x.min(l - 1);
                    let (de, ate) = match modo {
                        1 => (0, cursor),
                        2 => (0, l - 1),
                        _ => (cursor, l - 1),
                    };
                    let base = self.y * l;
                    self.celulas[base + de..=base + ate].fill(' ');
                }
                74 => {
                    if matches!(modo, 2 | 3) {
                        self.apagar();
                    } else {
                        let pos = self.y * l + self.x.min(l - 1);
                        if modo == 1 {
                            self.celulas[..=pos].fill(' ');
                        } else {
                            self.celulas[pos..].fill(' ');
                        }
                    }
                }
                115 => self.salvo = (self.x, self.y),
                117 => (self.x, self.y) = self.salvo,
                _ => {}
            }
        }
    }

    /// Protocolo do `ClaudeUsageProtocol`, reduzido ao que o cliente sintético mostra.
    struct ObservadorTeste {
        tela: Tela,
        estavel: Duration,
        ultimo: String,
        mudou: Duration,
        enviado: Option<Duration>,
        mudou_depois: bool,
    }

    impl ObservadorTeste {
        fn novo(estavel: Duration) -> Self {
            Self {
                tela: Tela::nova(),
                estavel,
                ultimo: String::new(),
                mudou: Duration::ZERO,
                enviado: None,
                mudou_depois: false,
            }
        }
    }

    fn percentual(texto: &str) -> Option<u32> {
        let linhas: Vec<&str> = texto
            .lines()
            .map(str::trim)
            .filter(|l| l.ends_with("% used"))
            .collect();
        match linhas.as_slice() {
            [l] => l.trim_end_matches("% used").trim().parse().ok(),
            _ => None,
        }
    }

    impl Observador for ObservadorTeste {
        type Saida = u32;

        fn observar(&mut self, novos: &[u8], decorrido: Duration) -> Acao<u32> {
            self.tela.alimentar(novos);
            let quadro = self.tela.texto();
            let minusculo = quadro.to_lowercase();
            for (sinal, motivo) in [
                ("do you trust", "confiança na pasta"),
                ("please log in", "login"),
                ("choose a theme", "configuração inicial"),
            ] {
                if minusculo.contains(sinal) {
                    return Acao::Bloquear(motivo.into());
                }
            }
            if quadro != self.ultimo {
                self.ultimo = quadro.clone();
                self.mudou = decorrido;
                if self.enviado.is_some() {
                    self.mudou_depois = true;
                }
            }
            let Some(enviado) = self.enviado else {
                if minusculo.contains("claude code") && quadro.lines().any(|l| l.trim() == "❯") {
                    self.enviado = Some(decorrido);
                    self.mudou = decorrido;
                    // A cota anterior ao pedido nunca é reaproveitada.
                    self.tela.apagar();
                    self.ultimo = self.tela.texto();
                    return Acao::PedirUsage;
                }
                return Acao::Esperar;
            };
            let pronto = self.mudou_depois
                && decorrido.saturating_sub(enviado) >= self.estavel
                && decorrido.saturating_sub(self.mudou) >= self.estavel
                && !minusculo.contains("refreshing");
            match percentual(&quadro) {
                Some(p) if pronto => Acao::Concluir(p),
                _ => Acao::Esperar,
            }
        }
    }

    // ---------------------------------------------------------------- processos e handles

    fn handles() -> u32 {
        let mut n = 0u32;
        // SAFETY: pseudo-handle do processo atual e ponteiro para local.
        unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut n) };
        n
    }

    /// Espera o processo sair (até 3 s). Verdadeiro se já não existe.
    fn saiu(pid: u32) -> bool {
        // SAFETY: abre só para esperar; o handle é fechado abaixo.
        let h = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
        if h.is_null() {
            return true;
        }
        // SAFETY: handle válido aberto acima, fechado uma vez.
        unsafe {
            let r = WaitForSingleObject(h, 3000);
            CloseHandle(h);
            r == WAIT_OBJECT_0
        }
    }

    fn sem_processo(pasta: &Path, rotulo: &str) {
        for arquivo in ["root.pid", "child.pid"] {
            let Ok(texto) = fs::read_to_string(pasta.join(arquivo)) else {
                continue;
            };
            let pid: u32 = texto.trim().parse().expect("pid");
            conferir(
                saiu(pid),
                &format!("{rotulo}: processo próprio saiu ({arquivo})"),
            );
        }
    }

    fn consulta_sintetica(
        pasta: &Path,
        programa: PathBuf,
        modo: &str,
        prazo: Duration,
    ) -> Consulta {
        Consulta {
            programa,
            argumentos: vec![
                OsString::from("--sintetico-cliente"),
                modo.into(),
                pasta.as_os_str().to_owned(),
            ],
            pasta: pasta.to_owned(),
            config_dir: None,
            prazo,
        }
    }

    // ---------------------------------------------------------------- casos

    fn caso(raiz: &Path, modo: &str, nome: &str) {
        let pasta = raiz.join(nome);
        let _ = fs::remove_dir_all(&pasta);
        fs::create_dir_all(&pasta).expect("pasta do caso");
        let eu = std::env::current_exe().expect("executável atual");
        let programa = if modo == "startup-failure" {
            pasta.join("absent.exe")
        } else {
            eu
        };
        let prazo = Duration::from_secs(if modo == "timeout" { 3 } else { 12 });
        let consulta = consulta_sintetica(&pasta, programa, modo, prazo);
        let pty = Arc::new(Pty::new());
        let cancelamento = Cancelamento::new();
        let (tx, rx) = mpsc::channel();
        let executor = {
            let pty = Arc::clone(&pty);
            let cancelamento = cancelamento.clone();
            std::thread::spawn(move || {
                let mut obs = ObservadorTeste::novo(Duration::from_secs(1));
                let _ = tx.send(pty.consultar(&consulta, &mut obs, &cancelamento));
            })
        };
        if modo == "cancel" {
            std::thread::sleep(Duration::from_secs(2));
            cancelamento.cancelar();
        }
        if modo == "shutdown" {
            std::thread::sleep(Duration::from_secs(2));
            pty.encerrar();
        }
        let resultado = rx
            .recv_timeout(Duration::from_secs(20))
            .unwrap_or_else(|_| panic!("FAIL {modo}: consulta travou além do vigia de 20 s"));
        executor.join().expect("thread da consulta");
        match (modo, &resultado) {
            ("success", Ok(17)) => conferir(
                true,
                "atualização completa devolve 17%, não os 14% iniciais",
            ),
            ("trust" | "login" | "setup", Err(ErroPty::Bloqueado(_)))
            | ("timeout", Err(ErroPty::Prazo))
            | ("cancel", Err(ErroPty::Cancelado))
            | ("shutdown", Err(ErroPty::Encerrado))
            | ("excess", Err(ErroPty::SaidaExcedida))
            | ("root-exit", Err(ErroPty::ClienteEncerrou)) => {
                conferir(
                    true,
                    &format!("{modo} aborta com segurança ({resultado:?})"),
                );
            }
            ("startup-failure", Err(ErroPty::Inicio(e))) if e.raw_os_error() == Some(2) => {
                conferir(
                    true,
                    "startup-failure aborta com segurança (arquivo ausente)",
                );
            }
            _ => panic!("FAIL {modo}: resultado inesperado {resultado:?}"),
        }
        conferir(
            pty.ativos() == 0,
            &format!("{modo}: registro próprio vazio"),
        );
        if modo != "startup-failure" {
            let console = fs::read_to_string(pasta.join("console.json")).unwrap_or_default();
            conferir(
                console == r#"{"stdin":true,"stdout":true,"stderr":true}"#,
                &format!("{modo}: fluxos padrão ligados ao ConPTY"),
            );
        }
        if matches!(modo, "trust" | "login" | "setup") {
            conferir(
                !pasta.join("unexpected-input").exists(),
                &format!("{modo}: não recebe entrada"),
            );
        }
        if let Ok(pedido) = fs::read_to_string(pasta.join("request.txt")) {
            conferir(
                pedido == "/usage",
                &format!("{modo}: só o comando fixo de uso"),
            );
        }
        sem_processo(&pasta, modo);
    }

    fn sem_orfaos(raiz: &Path, vezes: usize) {
        let pty = Pty::new();
        let eu = std::env::current_exe().expect("executável atual");
        for i in 0..vezes {
            let pasta = raiz.join(format!("orfao-{i:02}"));
            fs::create_dir_all(&pasta).expect("pasta");
            let consulta =
                consulta_sintetica(&pasta, eu.clone(), "rapido", Duration::from_secs(12));
            let mut obs = ObservadorTeste::novo(Duration::from_millis(200));
            let r = pty.consultar(&consulta, &mut obs, &Cancelamento::new());
            assert!(matches!(r, Ok(17)), "FAIL consulta sintética {i}: {r:?}");
            assert_eq!(pty.ativos(), 0, "FAIL registro não vazio na consulta {i}");
            for arquivo in ["root.pid", "child.pid"] {
                let pid: u32 = fs::read_to_string(pasta.join(arquivo))
                    .expect("pid gravado")
                    .trim()
                    .parse()
                    .expect("pid");
                assert!(saiu(pid), "FAIL órfão na consulta {i} ({arquivo})");
            }
        }
        conferir(
            true,
            &format!("nenhum órfão em {vezes} consultas sintéticas"),
        );
    }

    // ---------------------------------------------------------------- provedor de teste

    /// Provedor do motor sobre o PTY, com o cliente sintético no lugar do Claude Code. Mostra a
    /// forma da integração: `Send + Sync`, prazo próprio e Job morto ao voltar.
    #[derive(Debug)]
    struct ProvedorTeste {
        pty: Pty,
        programa: PathBuf,
        pasta: PathBuf,
        modo: &'static str,
    }

    impl Provedor for ProvedorTeste {
        fn cliente(&self) -> &str {
            "claude"
        }

        fn contas(&self, _cfg: &Servico) -> Vec<ContaAlvo> {
            vec![ContaAlvo {
                id: "claude".into(),
                rotulo: None,
                principal: true,
            }]
        }

        fn consultar(&self, _conta: &ContaAlvo, _agora: i64) -> Result<LeituraIa, Falha> {
            let consulta = consulta_sintetica(
                &self.pasta,
                self.programa.clone(),
                self.modo,
                Duration::from_secs(12),
            );
            let mut obs = ObservadorTeste::novo(Duration::from_millis(200));
            let uso = self
                .pty
                .consultar(&consulta, &mut obs, &Cancelamento::new())
                .map_err(|e| Falha::indisponivel(e.to_string()))?;
            Ok(LeituraIa {
                origem: Some("cli".into()),
                janelas: vec![Janela {
                    id: "weekly".into(),
                    nome: Nulavel::Valor("Semanal".into()),
                    uso: Nulavel::Valor(Medida(f64::from(uso))),
                    reset: Nulavel::Ausente,
                    escopo: Nulavel::Ausente,
                    extra: Default::default(),
                }],
                ..LeituraIa::default()
            })
        }
    }

    fn provedor_de_teste(raiz: &Path) {
        let eu = std::env::current_exe().expect("executável atual");
        for (modo, espera_ok) in [("rapido", true), ("trust", false)] {
            let pasta = raiz.join(format!("provedor-{modo}"));
            fs::create_dir_all(&pasta).expect("pasta");
            let provedor: Arc<dyn Provedor> = Arc::new(ProvedorTeste {
                pty: Pty::new(),
                programa: eu.clone(),
                pasta: pasta.clone(),
                modo,
            });
            let conta = provedor.contas(&Servico::default()).remove(0);
            // O motor consulta numa thread própria.
            let r = {
                let provedor = Arc::clone(&provedor);
                std::thread::spawn(move || provedor.consultar(&conta, 0))
                    .join()
                    .expect("thread do provedor")
            };
            if espera_ok {
                let leitura = r.expect("leitura do provedor de teste");
                conferir(
                    leitura
                        .janelas
                        .first()
                        .and_then(|j| j.uso.valor())
                        .map(|m| m.0)
                        == Some(17.0),
                    "provedor de teste devolve a janela lida pelo PTY",
                );
            } else {
                conferir(
                    r.is_err_and(|f| f.mensagem.contains("confiança")),
                    "provedor de teste vira falha sem responder à tela bloqueada",
                );
                conferir(
                    !pasta.join("unexpected-input").exists(),
                    "provedor de teste não envia entrada à tela bloqueada",
                );
            }
            sem_processo(&pasta, &format!("provedor {modo}"));
        }
    }

    // ---------------------------------------------------------------- descoberta

    fn tocar(caminho: &Path, conteudo: &str) -> PathBuf {
        fs::create_dir_all(caminho.parent().expect("pai")).expect("pasta");
        fs::write(caminho, conteudo).expect("arquivo");
        std::path::absolute(caminho).expect("absoluto")
    }

    const MANIFESTO: &str =
        r#"{"name":"@anthropic-ai/claude-code","bin":{"claude":"bin/claude.exe"}}"#;

    fn pacote(prefixo: &Path, manifesto: &str) -> PathBuf {
        let p = prefixo
            .join("node_modules")
            .join("@anthropic-ai")
            .join("claude-code");
        tocar(&p.join("package.json"), manifesto);
        tocar(
            &p.join("bin").join("claude.exe"),
            "fixture sintética; nunca executar",
        )
    }

    fn descoberta(raiz: &Path) {
        let f = raiz.join("descoberta");
        let home = f.join("home");
        let app_data = f.join("roaming data");
        let primeiro = f.join("first prefix");
        let segundo = f.join("second prefix");
        let busca = format!("{};{}", primeiro.display(), segundo.display());
        let localizar =
            |path: Option<&str>| localizar_nativo(&home, Some(path.unwrap_or(&busca)), &app_data);
        conferir(
            localizar(None).is_none(),
            "Claude ausente fica indisponível",
        );
        let marca = f.join("shim-executed");
        tocar(
            &primeiro.join("claude.cmd"),
            &format!("@echo off\r\necho executed>\"{}\"\r\n", marca.display()),
        );
        tocar(
            &primeiro.join("claude.ps1"),
            "throw 'shim must never execute'",
        );
        conferir(
            localizar(None).is_none(),
            "instalação só com shim fica indisponível",
        );
        let npm = pacote(&segundo, MANIFESTO);
        conferir(
            localizar(None) == Some(npm.clone()),
            "pacote npm nativo achado pelo PATH com espaços",
        );
        let npm_primeiro = pacote(&primeiro, MANIFESTO);
        conferir(
            localizar(None) == Some(npm_primeiro),
            "prefixos npm mantêm a ordem do PATH",
        );
        let canonico = pacote(&app_data.join("npm"), MANIFESTO);
        conferir(
            localizar(Some("")) == Some(canonico),
            "recurso canônico do APPDATA\\npm",
        );
        let citado = format!("\"{}\"", segundo.display());
        conferir(
            localizar(Some(&citado)) == Some(npm),
            "prefixo npm entre aspas no PATH",
        );
        let nativo = tocar(&segundo.join("claude.exe"), "fixture");
        conferir(
            localizar(None) == Some(nativo),
            "executável nativo no PATH vem antes do npm",
        );
        let antes = tocar(&primeiro.join("claude.exe"), "fixture");
        conferir(
            localizar(None) == Some(antes),
            "ordem do PATH preservada para o nativo",
        );
        let cargo = tocar(
            &home.join(".cargo").join("bin").join("claude.exe"),
            "fixture",
        );
        conferir(
            localizar(None) == Some(cargo),
            "precedência do cargo preservada",
        );
        let local = tocar(
            &home.join(".local").join("bin").join("claude.exe"),
            "fixture",
        );
        conferir(
            localizar(None) == Some(local),
            "~/.local/bin tem a primeira precedência",
        );
        for (i, invalido) in [
            r#"{"name":"another-package","bin":{"claude":"bin/claude.exe"}}"#,
            r#"{"name":"@anthropic-ai/claude-code","bin":{"claude":"../claude.exe"}}"#,
            r#"{"name":"@anthropic-ai/claude-code","bin":{"claude":"bin/../bin/claude.exe"}}"#,
            r#"{"name":"@anthropic-ai/claude-code","bin":{"claude":"C:/outside/claude.exe"}}"#,
            r#"{"name":"@anthropic-ai/claude-code","bin":"bin/claude.exe"}"#,
            r#"{"name":null,"bin":{"claude":true}}"#,
            "[]",
            "{invalid",
        ]
        .into_iter()
        .enumerate()
        {
            let isolado = f.join(format!("invalido-{i}"));
            pacote(&isolado, invalido);
            let busca = isolado.display().to_string();
            conferir(
                localizar_nativo(
                    &isolado.join("home"),
                    Some(&busca),
                    &isolado.join("roaming"),
                )
                .is_none(),
                "identidade ou entrada npm inválida recusada",
            );
        }
        // Ponto de reparse (junção, que não pede admin) em `bin` tira a entrada do pacote.
        let redirecionado = f.join("reparse");
        pacote(&redirecionado, MANIFESTO);
        let bin = redirecionado
            .join("node_modules")
            .join("@anthropic-ai")
            .join("claude-code")
            .join("bin");
        let fora = redirecionado.join("fora");
        fs::create_dir_all(&fora).expect("pasta");
        fs::rename(&bin, fora.join("bin")).expect("mover bin");
        let juncao = Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(&bin)
            .arg(fora.join("bin"))
            .output()
            .expect("mklink");
        assert!(juncao.status.success(), "FAIL mklink /J");
        let busca = redirecionado.display().to_string();
        conferir(
            localizar_nativo(
                &redirecionado.join("home"),
                Some(&busca),
                &redirecionado.join("roaming"),
            )
            .is_none(),
            "pacote npm com ponto de reparse recusado",
        );
        let ausente = f.join("missing-native");
        let exe = pacote(&ausente, MANIFESTO);
        fs::remove_file(exe).expect("remover");
        let busca = ausente.display().to_string();
        conferir(
            localizar_nativo(
                &ausente.join("home"),
                Some(&busca),
                &ausente.join("roaming"),
            )
            .is_none(),
            "manifesto npm sem a entrada nativa recusado",
        );
        conferir(!marca.exists(), "a descoberta nunca executa shims do npm");
    }
}
