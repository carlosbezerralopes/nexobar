//! Conferência nativa contra fontes independentes (Windows, sem elevação). Roda só com
//! `cargo test -p nexobar-sensores -- --ignored --nocapture`: precisa de hardware e de
//! `nvidia-smi`, `pwsh`. Sem NVIDIA, o teste correspondente avisa e passa.

#![cfg(windows)]

use nexobar_contrato::atual::GpuItem;
use nexobar_motor::{Leitura, Sensores};
use nexobar_sensores::SensoresWindows;
use std::process::Command;
use std::time::Duration;

fn duas_leituras(mut s: SensoresWindows) -> Leitura {
    std::thread::sleep(Duration::from_secs(2));
    let _ = s.ler();
    std::thread::sleep(Duration::from_secs(2));
    s.ler()
}

/// Duas leituras do `nvidia-smi` em volta da leitura do nexobar: a GPU é compartilhada e muda
/// entre as amostras, então o valor tem de cair na faixa das duas, com a tolerância.
fn dentro(valor: f64, antes: &[f64], depois: &[f64], i: usize, tol: f64) -> bool {
    let (a, b) = (antes[i].min(depois[i]), antes[i].max(depois[i]));
    valor >= a - tol && valor <= b + tol
}

fn nvidia_smi() -> Option<Vec<f64>> {
    let o = Command::new("nvidia-smi")
        .args([
            "--query-gpu=temperature.gpu,memory.used,memory.total,utilization.gpu,power.draw",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .ok()?;
    if !o.status.success() {
        return None;
    }
    let linha = String::from_utf8_lossy(&o.stdout);
    linha
        .lines()
        .next()?
        .split(',')
        .map(|c| c.trim().parse::<f64>().ok())
        .collect()
}

fn nvidia(l: &Leitura) -> Option<&GpuItem> {
    l.gpus
        .as_ref()?
        .iter()
        .find(|g| g.pci.valor().is_some_and(|p| p.starts_with("10de:")))
}

fn num(n: &nexobar_contrato::nulavel::Nulavel<nexobar_contrato::medida::Medida>) -> f64 {
    n.valor().expect("campo presente").0
}

#[test]
#[ignore = "precisa de GPU NVIDIA e nvidia-smi"]
fn nvml_confere_com_nvidia_smi() {
    let Some(smi) = nvidia_smi() else {
        eprintln!("sem nvidia-smi: nada a conferir");
        return;
    };
    let l = duas_leituras(SensoresWindows::novo());
    let depois = nvidia_smi().expect("nvidia-smi");
    let g = nvidia(&l).expect("GPU NVIDIA em gpus[]");
    eprintln!("nvidia-smi antes {smi:?}, depois {depois:?}\nnexobar: {g:?}");
    assert!(dentro(num(&g.temp), &smi, &depois, 0, 2.0), "temp");
    assert!(
        dentro(num(&g.vram_mb), &smi, &depois, 1, 64.0),
        "vram usada"
    );
    assert!(
        dentro(num(&g.vram_total_mb), &smi, &depois, 2, 64.0),
        "vram total"
    );
    assert!(dentro(num(&g.uso), &smi, &depois, 3, 30.0), "uso");
    let w = num(&l.gpu.valor().expect("gpu").watts);
    assert!(dentro(w, &smi, &depois, 4, 15.0), "watts");
}

#[test]
#[ignore = "precisa de GPU NVIDIA, nvidia-smi e pwsh"]
fn pdh_sem_nvml_confere_com_get_counter_e_nvidia_smi() {
    let Some(smi) = nvidia_smi() else {
        eprintln!("sem nvidia-smi: nada a conferir");
        return;
    };
    let l = duas_leituras(SensoresWindows::novo().sem_nvml());
    let g = nvidia(&l).expect("GPU NVIDIA em gpus[]");
    let o = Command::new("pwsh")
        .args([
            "-NoProfile",
            "-Command",
            r"(Get-Counter '\GPU Adapter Memory(*)\Dedicated Usage').CounterSamples | ForEach-Object { $_.CookedValue } | Sort-Object -Descending | Select-Object -First 1",
        ])
        .output()
        .expect("pwsh");
    let get_counter: f64 = String::from_utf8_lossy(&o.stdout)
        .trim()
        .replace(',', ".")
        .parse()
        .expect("número do Get-Counter");
    let depois = nvidia_smi().expect("nvidia-smi");
    eprintln!(
        "Get-Counter (MiB): {:.1}; nvidia-smi antes {smi:?}, depois {depois:?}\nnexobar: {g:?}",
        get_counter / 1_048_576.0
    );
    assert!(
        (num(&g.vram_mb) - get_counter / 1_048_576.0).abs() <= 128.0,
        "PDH x Get-Counter"
    );
    assert!(
        dentro(num(&g.vram_mb), &smi, &depois, 1, 64.0),
        "PDH x nvidia-smi"
    );
    // Total do D3DKMT: fonte diferente da NVML (306 MiB a menos no S2).
    assert!(
        (num(&g.vram_total_mb) - smi[2]).abs() <= 512.0,
        "total D3DKMT"
    );
    assert!(
        dentro(num(&g.temp), &smi, &depois, 0, 3.0),
        "temp do tipo 62"
    );
}

#[test]
#[ignore = "precisa de pwsh"]
fn livre_dos_discos_confere_com_drive_info() {
    let l = duas_leituras(SensoresWindows::novo());
    let o = Command::new("pwsh")
        .args([
            "-NoProfile",
            "-Command",
            "[IO.DriveInfo]::GetDrives() | Where-Object { $_.DriveType -eq 'Fixed' -and $_.IsReady } | ForEach-Object { $_.TotalFreeSpace } | Measure-Object -Sum | ForEach-Object { $_.Sum }",
        ])
        .output()
        .expect("pwsh");
    let bytes: f64 = String::from_utf8_lossy(&o.stdout)
        .trim()
        .replace(',', ".")
        .parse()
        .expect("soma");
    let nosso: f64 = l
        .discos
        .as_ref()
        .expect("discos")
        .iter()
        .map(|d| num(&d.livre_gb))
        .sum();
    eprintln!(
        "DriveInfo: {:.1} GB; nexobar: {nosso:.1} GB",
        bytes / 1_073_741_824.0
    );
    assert!((nosso - bytes / 1_073_741_824.0).abs() <= 1.0);
}

#[test]
#[ignore = "precisa de hardware Windows"]
fn volumes_em_ordem_com_sistema_disco_e_atividade() {
    let l = duas_leituras(SensoresWindows::novo());
    let volumes = l.volumes.as_ref().expect("volumes");
    let discos = l.discos.as_ref().expect("discos");
    let nomes: Vec<&str> = volumes.iter().map(|v| v.nome.as_str()).collect();
    let mut ordenados = nomes.clone();
    ordenados.sort_unstable();
    assert_eq!(nomes, ordenados, "volumes fora de ordem de letra");
    assert_eq!(
        volumes.iter().filter(|v| v.sistema == Some(true)).count(),
        1,
        "exatamente um volume é o da pasta do Windows"
    );
    for v in volumes {
        assert!(
            num(&v.livre_gb) <= num(&v.total_gb),
            "{}: livre acima do total",
            v.nome
        );
        assert!(
            v.uso.valor().is_some_and(|u| (0.0..=100.0).contains(&u.0)),
            "{}: uso fora de 0 a 100",
            v.nome
        );
        let disco = v.disco.valor().expect("disco");
        assert!(
            discos.iter().any(|d| d.id == *disco),
            "{}: disco {disco} não está em discos[]",
            v.nome
        );
        if let Some(a) = v.ativo.valor() {
            assert!((0.0..=100.0).contains(&a.0), "{}: ativo {}", v.nome, a.0);
        }
    }
    let da_pasta = volumes
        .iter()
        .find(|v| v.sistema == Some(true))
        .expect("volume da pasta");
    let ativo = da_pasta
        .ativo
        .valor()
        .expect("ativo do volume da pasta na segunda leitura");
    assert!((0.0..=100.0).contains(&ativo.0), "ativo {}", ativo.0);
    let soma_volumes: f64 = volumes.iter().map(|v| num(&v.livre_gb)).sum();
    let soma_discos: f64 = discos.iter().map(|d| num(&d.livre_gb)).sum();
    let tolerancia = 0.05 * (volumes.len() + discos.len()) as f64;
    assert!(
        (soma_volumes - soma_discos).abs() <= tolerancia,
        "volumes {soma_volumes:.1} GB; discos {soma_discos:.1} GB"
    );
}

#[test]
#[ignore = "precisa de pwsh"]
fn swap_confere_com_page_file_usage_e_top_cpu_tem_ate_tres() {
    let l = duas_leituras(SensoresWindows::novo());
    let o = Command::new("pwsh")
        .args([
            "-NoProfile",
            "-Command",
            "(Get-CimInstance Win32_PageFileUsage | Measure-Object CurrentUsage -Sum).Sum",
        ])
        .output()
        .expect("pwsh");
    let mb: f64 = String::from_utf8_lossy(&o.stdout)
        .trim()
        .replace(',', ".")
        .parse()
        .unwrap_or(0.0);
    let ram = l.ram.valor().expect("ram");
    let swap = num(&ram.swap_gb);
    eprintln!("Win32_PageFileUsage: {mb} MB; nexobar: {swap} GB");
    assert!((swap - mb / 1024.0).abs() <= 0.25);
    let top = l.top_cpu.valor().expect("top_cpu");
    eprintln!("top_cpu: {top:?}");
    assert!(!top.is_empty() && top.len() <= 3);
    assert!(
        top.windows(2)
            .all(|w| w[0].cpu.unwrap().0 >= w[1].cpu.unwrap().0)
    );
}

fn load1(l: &Leitura) -> Option<f64> {
    l.cpu.valor()?.load1.valor().map(|m| m.0)
}

#[test]
#[ignore = "precisa de CPU livre por ~25 s"]
fn load1_estimado_sobe_com_threads_ocupadas() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let logicos = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut s = SensoresWindows::novo();
    std::thread::sleep(Duration::from_secs(2));
    let ocioso = load1(&s.ler()).expect("load1 depois da primeira amostra");
    eprintln!("ocioso: {ocioso}");
    assert!((0.0..4.0 * logicos as f64).contains(&ocioso), "ocioso");

    // O dobro de threads ocupadas que de processadores lógicos: executam e ainda sobra fila.
    let parar = Arc::new(AtomicBool::new(false));
    let trabalhadores: Vec<_> = (0..2 * logicos)
        .map(|_| {
            let parar = Arc::clone(&parar);
            std::thread::spawn(move || {
                let mut x = 1u64;
                while !parar.load(Ordering::Relaxed) {
                    x = std::hint::black_box(x.wrapping_mul(6364136223846793005).wrapping_add(1));
                }
                x
            })
        })
        .collect();
    let mut sob_carga = ocioso;
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(2500));
        let v = load1(&s.ler()).expect("load1");
        eprintln!("com carga: {v}");
        sob_carga = v;
    }
    parar.store(true, Ordering::Relaxed);
    for t in trabalhadores {
        t.join().expect("thread");
    }
    assert!(
        sob_carga >= ocioso + 0.15 * logicos as f64,
        "load1 {sob_carga} não subiu de {ocioso} com {logicos} processadores"
    );
}
