//! Ciclo do pty Unix com clientes e descendentes sintéticos (mesmos modos do `ciclo.rs`).
//!
//! O cliente sintético é este executável, relançado com `--sintetico-cliente`. Nenhum cliente
//! de IA real roda aqui. Fora do Unix, o teste sai com SKIP. Só um processo, em sequência.

#[cfg(not(unix))]
fn main() {
    eprintln!("SKIP: ciclo do pty Unix exige Linux ou macOS");
}

#[cfg(unix)]
fn main() -> std::process::ExitCode {
    unix::main()
}

#[cfg(unix)]
mod unix {
    use nexobar_pty::{Acao, Cancelamento, Consulta, ErroPty, Observador, Pty};
    use std::ffi::OsString;
    use std::fs;
    use std::io::{IsTerminal, Write};
    use std::path::{Path, PathBuf};
    use std::process::{Command, ExitCode};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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
        caso(&raiz, "success", "aquecimento");
        caso(&raiz, "startup-failure", "aquecimento-falha");
        let inicial = descritores();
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
        }
        let depois_do_ciclo = descritores();
        println!(
            "Descritores depois do aquecimento: {inicial}; depois do ciclo: {depois_do_ciclo}"
        );
        conferir(
            depois_do_ciclo <= inicial + 5,
            "contagem de descritores limitada depois do ciclo",
        );
        sem_orfaos(&raiz, 50);
        let final_ = descritores();
        println!("Descritores depois de 50 consultas: {final_}");
        conferir(
            final_ <= inicial + 5,
            "contagem de descritores limitada depois de 50 consultas",
        );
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

    /// Descritores abertos deste processo (`/proc/self/fd` no Linux, `/dev/fd` no macOS). A
    /// leitura do diretório abre um descritor próprio, igual nas duas contagens.
    fn descritores() -> usize {
        let pasta = if cfg!(target_os = "linux") {
            "/proc/self/fd"
        } else {
            "/dev/fd"
        };
        fs::read_dir(pasta).map_or(0, Iterator::count)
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
            // Toda entrada aqui é falha do protocolo do pai.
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
                let _ = write!(saida, "\r\nCurrent week\r\n14% used\r\nRefreshing...\r\n");
                let _ = saida.flush();
                std::thread::sleep(Duration::from_millis(1600));
                let _ = write!(saida, "\r\nCurrent week\r\n17% used\r\nResets Oct 24\r\n");
            }
            "rapido" => {
                let _ = write!(saida, "\r\nCurrent week\r\n17% used\r\nResets Oct 24\r\n");
            }
            _ => {}
        }
        let _ = saida.flush();
        std::thread::sleep(Duration::from_secs(60));
        ExitCode::SUCCESS
    }

    // ---------------------------------------------------------------- observador de teste

    /// Acumula o texto desde o pedido. Conclui quando a tela estabiliza por `estavel` com um
    /// único valor final `NN% used` seguido de `Resets` e sem `Refreshing` por último.
    struct ObservadorTeste {
        texto: String,
        estavel: Duration,
        mudou: Duration,
        enviado: bool,
    }

    impl ObservadorTeste {
        fn novo(estavel: Duration) -> Self {
            Self {
                texto: String::new(),
                estavel,
                mudou: Duration::ZERO,
                enviado: false,
            }
        }
    }

    fn ultimo_percentual(texto: &str) -> Option<u32> {
        texto
            .lines()
            .map(str::trim)
            .rfind(|l| l.ends_with("% used"))
            .and_then(|l| l.trim_end_matches("% used").trim().parse().ok())
    }

    impl Observador for ObservadorTeste {
        type Saida = u32;

        fn observar(&mut self, novos: &[u8], decorrido: Duration) -> Acao<u32> {
            if !novos.is_empty() {
                self.texto.push_str(&String::from_utf8_lossy(novos));
                self.mudou = decorrido;
            }
            let minusculo = self.texto.to_lowercase();
            for (sinal, motivo) in [
                ("do you trust", "confiança na pasta"),
                ("please log in", "login"),
                ("choose a theme", "configuração inicial"),
            ] {
                if minusculo.contains(sinal) {
                    return Acao::Bloquear(motivo.into());
                }
            }
            if !self.enviado {
                if minusculo.contains("claude code") && self.texto.contains('❯') {
                    self.enviado = true;
                    self.texto.clear();
                    self.mudou = decorrido;
                    return Acao::PedirUsage;
                }
                return Acao::Esperar;
            }
            let pronto = decorrido.saturating_sub(self.mudou) >= self.estavel
                && self.texto.contains("Resets")
                && !self
                    .texto
                    .rsplit("Resets")
                    .next()
                    .is_some_and(|r| r.contains("Refreshing"));
            match ultimo_percentual(&self.texto) {
                Some(p) if pronto => Acao::Concluir(p),
                _ => Acao::Esperar,
            }
        }
    }

    // ---------------------------------------------------------------- processos

    /// Vivo e não zumbi: `kill(pid, 0)` também acerta zumbis, então o estado vem do `ps`.
    fn vivo(pid: u32) -> bool {
        Command::new("ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output()
            .map(|o| {
                let s = String::from_utf8_lossy(&o.stdout);
                let s = s.trim();
                !s.is_empty() && !s.starts_with('Z')
            })
            .unwrap_or(false)
    }

    /// Espera o processo sair (até 3 s).
    fn saiu(pid: u32) -> bool {
        let limite = Instant::now() + Duration::from_secs(3);
        while Instant::now() < limite {
            if !vivo(pid) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        !vivo(pid)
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
            pasta.join("ausente")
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
                &format!("{modo}: fluxos padrão ligados ao pty"),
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
}
