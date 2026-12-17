//! Conferência nativa dos sensores do macOS contra fontes independentes (`sysctl`, `vm_stat`,
//! `ioreg`, `df`, `ps`) e contra o app Swift. Roda só num Mac, sem root, com
//! `cargo test -p nexobar-sensores --test nativo_macos -- --ignored --nocapture --test-threads=1`.
//!
//! A compilação cruzada não prova nada daqui: só este teste confere símbolos, ligação e valores
//! reais. Para comparar com o app Swift, aponte `NEXOBAR_SWIFT_BIN` para o executável dele
//! (`NexoBar.app/Contents/MacOS/NexoBar`); sem a variável, o teste procura em `/Applications`.

#![cfg(target_os = "macos")]

use nexobar_contrato::medida::Medida;
use nexobar_contrato::nulavel::Nulavel;
use nexobar_motor::{Leitura, Sensores};
use nexobar_sensores::SensoresMacos;
use std::process::Command;
use std::time::{Duration, Instant};

const GIB: f64 = 1_073_741_824.0;

fn duas_leituras() -> Leitura {
    let mut s = SensoresMacos::novo();
    std::thread::sleep(Duration::from_secs(2));
    let _ = s.ler();
    std::thread::sleep(Duration::from_secs(2));
    s.ler()
}

fn saida(programa: &str, args: &[&str]) -> String {
    let o = Command::new(programa)
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .unwrap_or_else(|e| panic!("{programa}: {e}"));
    assert!(o.status.success(), "{programa} {args:?} falhou");
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn num(n: &Nulavel<Medida>) -> f64 {
    n.valor().expect("campo presente").0
}

/// O primeiro número depois de `rotulo` em `texto`.
fn depois_de(texto: &str, rotulo: &str) -> f64 {
    let resto = &texto[texto
        .find(rotulo)
        .unwrap_or_else(|| panic!("sem `{rotulo}`"))
        + rotulo.len()..];
    let n: String = resto
        .trim_start_matches([' ', '=', ':'])
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    n.parse()
        .unwrap_or_else(|_| panic!("sem número depois de `{rotulo}`"))
}

#[test]
#[ignore = "precisa de um Mac"]
fn nome_ram_e_uptime_conferem_com_sysctl() {
    let l = duas_leituras();
    let nome = saida("sysctl", &["-n", "machdep.cpu.brand_string"]);
    let mem: f64 = saida("sysctl", &["-n", "hw.memsize"])
        .trim()
        .parse()
        .unwrap();
    let boot = depois_de(&saida("sysctl", &["-n", "kern.boottime"]), "sec");
    let agora = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    let cpu = l.cpu.valor().expect("cpu");
    eprintln!("cpu: {cpu:?}");
    assert_eq!(cpu.nome.valor().map(String::as_str), Some(nome.trim()));
    let ram = l.ram.valor().expect("ram");
    assert!((num(&ram.total_gb) - mem / GIB).abs() <= 0.06, "total");
    let esperado = agora - boot;
    let nosso = *l.uptime_s.valor().expect("uptime") as f64;
    assert!(
        (nosso - esperado).abs() <= 10.0,
        "uptime {nosso} x {esperado}"
    );
}

#[test]
#[ignore = "precisa de um Mac"]
fn ram_usada_e_swap_conferem_com_vm_stat_e_sysctl() {
    let l = duas_leituras();
    let vm = saida("vm_stat", &[]);
    let pagina = depois_de(&vm, "page size of");
    let paginas = |r: &str| depois_de(&vm, r);
    let usada = (paginas("Pages active:")
        + paginas("Pages wired down:")
        + paginas("Pages occupied by compressor:"))
        * pagina
        / GIB;
    let ram = l.ram.valor().expect("ram");
    eprintln!("vm_stat: {usada:.2} GB; nexobar: {:?}", ram.usada_gb);
    assert!(
        (num(&ram.usada_gb) - usada).abs() <= (usada * 0.05).max(1.0),
        "usada"
    );
    let swap = saida("sysctl", &["-n", "vm.swapusage"]);
    let mib = depois_de(&swap, "used =");
    assert!((num(&ram.swap_gb) - mib / 1024.0).abs() <= 0.25, "swap");
}

#[test]
#[ignore = "precisa de um Mac"]
fn cpu_uso_e_carga_sao_plausiveis() {
    let l = duas_leituras();
    let cpu = l.cpu.valor().expect("cpu");
    let uso = num(&cpu.uso);
    assert!((0.0..=100.0).contains(&uso), "uso {uso}");
    let carga = saida("sysctl", &["-n", "vm.loadavg"]);
    let um_min: f64 = carga
        .trim_matches(|c: char| c == '{' || c.is_whitespace())
        .split_whitespace()
        .next()
        .and_then(|t| t.parse().ok())
        .expect("vm.loadavg");
    assert!((num(&cpu.load1) - um_min).abs() <= 2.0, "load1");
}

#[test]
#[ignore = "precisa de um Mac"]
fn disco_e_espaco_livre_conferem_com_df() {
    let l = duas_leituras();
    let discos = l.discos.as_ref().expect("discos");
    assert_eq!(discos.len(), 1);
    let d = &discos[0];
    eprintln!("disco: {d:?}");
    assert_eq!(d.id, "disk:0");
    assert!(
        d.nome.valor().is_some_and(|n| !n.is_empty()),
        "nome do disco"
    );
    // `df` mostra o livre do APFS sem o espaço purgável, que o Finder (e o nexobar) contam.
    let df = saida("df", &["-k", "/"]);
    let linha = df.lines().nth(1).expect("linha do df");
    let colunas: Vec<f64> = linha
        .split_whitespace()
        .skip(1)
        .filter_map(|c| c.parse().ok())
        .collect();
    let (total, livre) = (colunas[0] * 1024.0 / GIB, colunas[2] * 1024.0 / GIB);
    let nosso = num(&d.livre_gb);
    assert!(
        nosso >= livre - 1.0 && nosso <= total,
        "livre {nosso} fora de [{livre}, {total}]"
    );
    let ssd = l.ssd.valor().expect("ssd");
    assert_eq!(num(&ssd.livre_gb), nosso, "ssd é a cópia de discos[0]");
}

#[test]
#[ignore = "precisa de um Mac"]
fn gpu_confere_com_ioreg_e_metal() {
    let l = duas_leituras();
    let ioreg = saida("ioreg", &["-r", "-c", "IOAccelerator", "-w0"]);
    assert!(
        ioreg.contains("Device Utilization %"),
        "o ioreg não tem o contador"
    );
    let g = &l.gpus.as_ref().expect("gpus")[0];
    eprintln!("gpu: {g:?}");
    assert_eq!(g.id, "gpu:0");
    assert!(
        g.nome.valor().is_some_and(|n| n.contains("Apple")),
        "nome da GPU"
    );
    let uso = num(&g.uso);
    assert!((0.0..=100.0).contains(&uso), "uso {uso}");
    let ram_mib = depois_de(&saida("sysctl", &["hw.memsize"]), "hw.memsize:") / 1_048_576.0;
    let total = num(&g.vram_total_mb);
    assert!(
        total > 1024.0 && total <= ram_mib,
        "limite do Metal {total} MiB"
    );
    let w = num(&l.gpu.valor().expect("gpu").watts);
    assert!((0.0..200.0).contains(&w), "watts {w}");
}

/// No M5 Pro (08/11/2026) o SMC dava 18 temperaturas de CPU, 7 de GPU e 3 do NAND. Outro chip
/// pode ter outro mapa, então a prova é: ou há valor plausível, ou há `null` com `motivo`.
#[test]
#[ignore = "precisa de um Mac"]
fn temperaturas_e_ventoinhas_sao_plausiveis_ou_nulas_com_motivo() {
    let l = duas_leituras();
    let cpu = l.cpu.valor().expect("cpu");
    let gpu = &l.gpus.as_ref().expect("gpus")[0];
    let disco = &l.discos.as_ref().expect("discos")[0];
    eprintln!(
        "cpu {cpu:?}\ngpu {gpu:?}\ndisco {disco:?}\nventoinhas {:?}",
        l.ventoinhas_rpm
    );
    match &cpu.temp {
        Nulavel::Valor(t) => {
            assert!((20.0..=110.0).contains(&t.0), "temp CPU {t:?}");
            assert!(num(&cpu.temp_media) <= t.0, "média acima do máximo");
        }
        outro => {
            assert!(matches!(outro, Nulavel::Nulo), "{outro:?}");
            assert!(cpu.motivo.valor().is_some(), "temp nula sem motivo");
        }
    }
    if let Nulavel::Valor(t) = &disco.temp {
        assert!((15.0..=95.0).contains(&t.0), "temp SSD {t:?}");
    }
    if let Some(v) = l.ventoinhas_rpm.valor() {
        assert!(v.iter().all(|r| (0.0..20_000.0).contains(&r.0)), "{v:?}");
    }
}

#[test]
#[ignore = "precisa de um Mac"]
fn top_cpu_tem_ate_tres_processos_que_existem_no_ps() {
    let l = duas_leituras();
    let top = l.top_cpu.valor().expect("top_cpu");
    eprintln!("top_cpu: {top:?}");
    assert!(!top.is_empty() && top.len() <= 3);
    assert!(
        top.windows(2)
            .all(|w| w[0].cpu.unwrap().0 >= w[1].cpu.unwrap().0)
    );
    let ps = saida("ps", &["-Aceo", "comm="]);
    for p in top {
        let nome = p.nome.as_deref().expect("nome");
        assert!(
            ps.lines().any(|l| l.trim() == nome),
            "{nome} não está no ps"
        );
    }
}

#[test]
#[ignore = "precisa de um Mac"]
fn uma_leitura_leva_menos_que_o_prazo_do_smc_mais_o_ps() {
    let mut s = SensoresMacos::novo();
    let t = Instant::now();
    let _ = s.ler();
    let d = t.elapsed();
    eprintln!("primeira leitura: {d:?}");
    assert!(d < Duration::from_secs(8), "{d:?}");
}

fn binario_swift() -> Option<String> {
    let caminho = std::env::var("NEXOBAR_SWIFT_BIN")
        .unwrap_or_else(|_| "/Applications/NexoBar.app/Contents/MacOS/NexoBar".to_string());
    std::path::Path::new(&caminho).is_file().then_some(caminho)
}

/// `NexoBar --diagnose` imprime `<id>: <valor> | <detalhe>`; o primeiro número do valor basta.
fn diagnose_swift(bin: &str) -> std::collections::HashMap<String, f64> {
    let o = Command::new(bin)
        .arg("--diagnose")
        .output()
        .expect("o app Swift");
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter_map(|l| {
            let (id, resto) = l.split_once(':')?;
            let valor = resto.split('|').next()?;
            let n: String = valor
                .trim()
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            Some((id.trim().to_string(), n.parse().ok()?))
        })
        .collect()
}

/// O Rust contra o Swift na mesma máquina, no mesmo minuto. As amostras não são simultâneas,
/// então uso e temperatura têm folga; RAM e disco devem coincidir quase.
#[test]
#[ignore = "precisa de um Mac e do NexoBar.app (NEXOBAR_SWIFT_BIN)"]
fn bate_com_o_app_swift() {
    let Some(bin) = binario_swift() else {
        eprintln!("sem o executável do app Swift (NEXOBAR_SWIFT_BIN): nada a comparar");
        return;
    };
    let l = duas_leituras();
    let swift = diagnose_swift(&bin);
    eprintln!("swift: {swift:?}");
    let perto = |nome: &str, nosso: f64, tol: f64| {
        if let Some(s) = swift.get(nome) {
            assert!((nosso - s).abs() <= tol, "{nome}: rust {nosso} x swift {s}");
        } else {
            eprintln!("{nome}: o Swift não mediu");
        }
    };
    let cpu = l.cpu.valor().expect("cpu");
    let gpu = l.gpu.valor().expect("gpu");
    perto("cpu", num(&cpu.uso), 35.0);
    perto("gpu", num(&gpu.uso), 40.0);
    // O `value` do Swift em `memory` é a porcentagem usada, não os GB.
    let ram = l.ram.valor().expect("ram");
    let pct = num(&ram.usada_gb) / num(&ram.total_gb) * 100.0;
    perto("memory", pct, 2.0);
    if let Nulavel::Valor(t) = &cpu.temp {
        perto("cpuTemperature", t.0, 8.0);
    }
    if let Nulavel::Valor(t) = &gpu.temp {
        perto("gpuTemperature", t.0, 10.0);
    }
    if let Nulavel::Valor(t) = &l.discos.as_ref().expect("discos")[0].temp {
        perto("ssdTemperature", t.0, 8.0);
    }
}
