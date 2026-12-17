//! Conferência nativa contra fontes independentes (Linux, sem elevação). Roda só com
//! `cargo test -p nexobar-sensores --test nativo_linux -- --ignored --nocapture`: precisa de
//! hardware real, `df` e, para a GPU, `nvidia-smi`. Sem NVIDIA, o teste correspondente avisa e
//! passa. A paridade campo a campo com o `telemetria.sh` é do `scripts/sombra-telemetria.py`.

#![cfg(target_os = "linux")]

use nexobar_motor::{Leitura, Sensores};
use nexobar_sensores::SensoresLinux;
use std::process::Command;
use std::time::Duration;

fn duas_leituras() -> Leitura {
    let mut s = SensoresLinux::novo();
    std::thread::sleep(Duration::from_secs(2));
    let _ = s.ler();
    std::thread::sleep(Duration::from_secs(2));
    s.ler()
}

fn saida(programa: &str, args: &[&str]) -> Option<String> {
    let o = Command::new(programa).args(args).output().ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}

#[test]
#[ignore = "precisa de hardware Linux e do df"]
fn ssd_uso_e_livre_conferem_com_df() {
    let df = saida("df", &["-B1", "--output=pcent,avail", "/"]).expect("df");
    let linha = df.lines().nth(1).expect("linha do df");
    let mut c = linha.split_whitespace();
    let pcent: f64 = c.next().unwrap().trim_end_matches('%').parse().unwrap();
    let livre_gb: f64 = c.next().unwrap().parse::<f64>().unwrap() / 1_073_741_824.0;
    let l = duas_leituras();
    let ssd = l.ssd.valor().expect("ssd");
    let uso = ssd.uso.valor().expect("ssd.uso").0;
    let livre = ssd.livre_gb.valor().expect("ssd.livre_gb").0;
    println!("df: {pcent}% {livre_gb:.1} GB; nexobar: {uso}% {livre} GB");
    assert!((uso - pcent).abs() <= 1.0, "uso {uso} x df {pcent}");
    assert!(
        (livre - livre_gb).abs() <= 1.0,
        "livre {livre} x df {livre_gb}"
    );
    let discos = l.discos.expect("discos[]");
    assert_eq!(discos[0].id, "disk:0");
}

#[test]
#[ignore = "precisa de hardware Linux com hwmon de CPU"]
fn temperatura_da_cpu_confere_com_hwmon() {
    let mut esperado = None;
    for d in std::fs::read_dir("/sys/class/hwmon").unwrap().flatten() {
        let nome = std::fs::read_to_string(d.path().join("name")).unwrap_or_default();
        if matches!(nome.trim(), "k10temp" | "coretemp" | "zenpower")
            && let Ok(t) = std::fs::read_to_string(d.path().join("temp1_input"))
        {
            esperado = t.trim().parse::<f64>().ok().map(|m| m / 1000.0);
            break;
        }
    }
    let Some(esperado) = esperado else {
        println!("sem hwmon de CPU: nada a conferir");
        return;
    };
    let l = duas_leituras();
    let temp = l.cpu.valor().unwrap().temp.valor().expect("cpu.temp").0;
    println!("hwmon: {esperado} °C; nexobar: {temp} °C");
    assert!((temp - esperado).abs() <= 5.0);
}

#[test]
#[ignore = "precisa de GPU NVIDIA e nvidia-smi"]
fn nvml_confere_com_nvidia_smi() {
    let Some(smi) = saida(
        "nvidia-smi",
        &[
            "--query-gpu=temperature.gpu,memory.used,memory.total",
            "--format=csv,noheader,nounits",
        ],
    ) else {
        println!("sem nvidia-smi: nada a conferir");
        return;
    };
    let v: Vec<f64> = smi
        .lines()
        .next()
        .unwrap()
        .split(',')
        .map(|c| c.trim().parse().unwrap())
        .collect();
    let l = duas_leituras();
    let g = l
        .gpus
        .as_ref()
        .and_then(|g| {
            g.iter()
                .find(|i| i.pci.valor().is_some_and(|p| p.starts_with("10de:")))
        })
        .expect("GPU NVIDIA em gpus[]");
    let total = g.vram_total_mb.valor().expect("vram_total_mb").0;
    let temp = g.temp.valor().expect("temp").0;
    println!(
        "nvidia-smi: {v:?}; nexobar: {total} MiB, {temp} °C, nome {:?}",
        g.nome
    );
    assert!((total - v[2]).abs() <= v[2] * 0.02);
    assert!((temp - v[0]).abs() <= 5.0);
    assert!(g.nome.valor().is_some(), "nome da NVML");
}

#[test]
#[ignore = "precisa de hardware Linux"]
fn top_cpu_tem_ate_tres_e_sem_caminho_pessoal() {
    let l = duas_leituras();
    let top = l.top_cpu.valor().expect("top_cpu");
    assert!(top.len() <= 3);
    let home = std::env::var("HOME").unwrap_or_default();
    for p in top {
        let cmd = p.cmd.clone().unwrap_or_default();
        println!("{:?} {:?} {cmd}", p.nome, p.cpu);
        assert!(
            home.len() < 2 || !cmd.contains(&home),
            "caminho pessoal em cmd"
        );
    }
    assert!(l.uptime_s.valor().is_some_and(|u| *u > 0));
}
