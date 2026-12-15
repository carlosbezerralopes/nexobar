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
