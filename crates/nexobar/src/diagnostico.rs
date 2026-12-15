//! `nexobar diagnosticar-claude [--espera <segundos>]`: ferramenta manual que consulta o `/usage`
//! de cada conta do Claude e imprime o resultado. Espera a trava `ia.claude.lock` (a mesma do
//! serviço, então nunca há duas consultas ao mesmo tempo), segura-a durante todas as consultas e
//! **não grava** nada na pasta canônica: só escreve no stdout.
//!
//! A consulta é real (terminal temporário, uma por conta). Só roda quando o usuário a pede.

use nexobar_armazem::trava::{ErroTrava, Trava};
use nexobar_contrato::Servico;
use nexobar_motor::Provedor;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

pub(crate) const USO: &str = "uso: nexobar diagnosticar-claude [--espera <segundos>]";

/// Espera padrão pela trava: mais que o prazo de uma consulta do serviço.
const ESPERA_PADRAO: Duration = Duration::from_secs(120);
/// Teto da espera pedida.
const ESPERA_MAXIMA: Duration = Duration::from_secs(900);
const PASSO: Duration = Duration::from_millis(250);

/// Lê `--espera <s>`. `None` = uso inválido.
pub(crate) fn espera_dos_argumentos(args: &[String]) -> Option<Duration> {
    match args {
        [] => Some(ESPERA_PADRAO),
        [flag, s] if flag == "--espera" => s
            .parse::<u64>()
            .ok()
            .map(|s| Duration::from_secs(s).min(ESPERA_MAXIMA)),
        _ => None,
    }
}

/// Espera a trava até `espera`. `Err` leva o código de saída.
fn pegar_trava(caminho: &Path, espera: Duration) -> Result<Trava, ExitCode> {
    let limite = Instant::now() + espera;
    loop {
        match Trava::tentar(caminho) {
            Ok(t) => return Ok(t),
            Err(ErroTrava::EmUso) if Instant::now() < limite => std::thread::sleep(PASSO),
            Err(ErroTrava::EmUso) => {
                eprintln!("nexobar diagnosticar-claude: ia.claude.lock segue ocupada");
                return Err(ExitCode::from(3));
            }
            Err(ErroTrava::Io(e)) => {
                eprintln!(
                    "nexobar diagnosticar-claude: sem acesso à trava ({}); o serviço já rodou nesta pasta de telemetria?",
                    e.kind()
                );
                return Err(ExitCode::FAILURE);
            }
        }
    }
}

/// Consulta cada conta do `provedor` com a trava `trava` presa. Saída 0 se todas leram, 1 se
/// alguma falhou ou não há conta, 3 se a trava não soltou a tempo.
pub(crate) fn diagnosticar(
    provedor: &dyn Provedor,
    cfg: &Servico,
    trava: &Path,
    espera: Duration,
    agora: i64,
    saida: &mut dyn Write,
) -> ExitCode {
    let _trava = match pegar_trava(trava, espera) {
        Ok(t) => t,
        Err(codigo) => return codigo,
    };
    let contas = provedor.contas(cfg);
    if contas.is_empty() {
        let _ = writeln!(
            saida,
            "nenhuma conta do Claude (desligado no servico.json?)"
        );
        return ExitCode::FAILURE;
    }
    let mut tudo_ok = true;
    for conta in &contas {
        let rotulo = conta.rotulo.as_deref().unwrap_or("-");
        match provedor.consultar(conta, agora) {
            Ok(l) => {
                let janelas: Vec<String> = l
                    .janelas
                    .iter()
                    .map(|j| match j.uso.valor() {
                        Some(u) => format!("{} {}%", j.id, u.0),
                        None => format!("{} -", j.id),
                    })
                    .collect();
                let _ = writeln!(saida, "{} ({rotulo}): {}", conta.id, janelas.join("; "));
            }
            Err(f) => {
                tudo_ok = false;
                let _ = writeln!(saida, "{} ({rotulo}): falha: {}", conta.id, f.mensagem);
            }
        }
    }
    if tudo_ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use nexobar_motor::{ContaAlvo, Falha, LeituraIa};
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Debug)]
    struct Sintetico {
        trava: std::path::PathBuf,
        consultas: AtomicUsize,
        trava_presa_na_consulta: std::sync::atomic::AtomicBool,
    }

    impl Provedor for Sintetico {
        fn cliente(&self) -> &str {
            "claude"
        }

        fn contas(&self, _cfg: &Servico) -> Vec<ContaAlvo> {
            vec![ContaAlvo {
                id: "claude".into(),
                rotulo: Some("Claude".into()),
                principal: true,
            }]
        }

        fn consultar(&self, _c: &ContaAlvo, _agora: i64) -> Result<LeituraIa, Falha> {
            self.consultas.fetch_add(1, Ordering::SeqCst);
            // Durante a consulta, a trava é do diagnóstico: o serviço não consulta em paralelo.
            self.trava_presa_na_consulta.store(
                matches!(Trava::tentar(&self.trava), Err(ErroTrava::EmUso)),
                Ordering::SeqCst,
            );
            Ok(LeituraIa::default())
        }
    }

    fn pasta(nome: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("nexobar-diag-{nome}-{}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn sintetico(trava: &Path) -> Sintetico {
        Sintetico {
            trava: trava.to_path_buf(),
            consultas: AtomicUsize::new(0),
            trava_presa_na_consulta: std::sync::atomic::AtomicBool::new(false),
        }
    }

    fn cfg() -> Servico {
        Servico {
            v: 1,
            ..Servico::default()
        }
    }

    #[test]
    fn trava_ocupada_adia_a_consulta_e_sai_com_3() {
        let dir = pasta("ocupada");
        let trava = dir.join("ia.claude.lock");
        let _servico = Trava::tentar(&trava).unwrap();
        let p = sintetico(&trava);
        let mut saida = Vec::new();
        let t = Instant::now();
        let codigo = diagnosticar(
            &p,
            &cfg(),
            &trava,
            Duration::from_millis(600),
            0,
            &mut saida,
        );
        assert_eq!(format!("{codigo:?}"), format!("{:?}", ExitCode::from(3)));
        assert!(t.elapsed() >= Duration::from_millis(600));
        assert_eq!(p.consultas.load(Ordering::SeqCst), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn espera_a_trava_soltar_consulta_com_ela_presa_e_a_solta_no_fim() {
        let dir = pasta("livre");
        let trava = dir.join("ia.claude.lock");
        let servico = Trava::tentar(&trava).unwrap();
        let soltar = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            drop(servico);
        });
        let p = sintetico(&trava);
        let mut saida = Vec::new();
        let codigo = diagnosticar(&p, &cfg(), &trava, Duration::from_secs(10), 0, &mut saida);
        soltar.join().unwrap();
        assert_eq!(format!("{codigo:?}"), format!("{:?}", ExitCode::SUCCESS));
        assert_eq!(p.consultas.load(Ordering::SeqCst), 1);
        assert!(p.trava_presa_na_consulta.load(Ordering::SeqCst));
        assert!(
            String::from_utf8(saida)
                .unwrap()
                .starts_with("claude (Claude):")
        );
        assert!(Trava::tentar(&trava).is_ok(), "a trava deve soltar no fim");
        // Nada além da trava foi escrito na pasta.
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn espera_so_aceita_o_flag_e_tem_teto() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(espera_dos_argumentos(&a(&[])), Some(ESPERA_PADRAO));
        assert_eq!(
            espera_dos_argumentos(&a(&["--espera", "5"])),
            Some(Duration::from_secs(5))
        );
        assert_eq!(
            espera_dos_argumentos(&a(&["--espera", "99999"])),
            Some(ESPERA_MAXIMA)
        );
        assert_eq!(espera_dos_argumentos(&a(&["--espera"])), None);
        assert_eq!(espera_dos_argumentos(&a(&["x"])), None);
    }
}
