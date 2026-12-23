//! Lê os sensores do Windows ou do macOS duas vezes e grava um `atual.json` (host fictício) na
//! pasta dada, ou o imprime. Serve para conferir o formato com `scripts/conferir-telemetria.py`.
//!
//! `cargo run -p nexobar-sensores --example ler -- [pasta]`

#[cfg(any(windows, target_os = "macos"))]
fn main() {
    use nexobar_contrato::atual::Atual;
    use nexobar_contrato::nulavel::Nulavel;
    use nexobar_motor::Sensores;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    #[cfg(windows)]
    let (mut s, host, produtor) = (
        nexobar_sensores::SensoresWindows::novo().com_servico_de_sensores(),
        "host-exemplo-win",
        "nexobar/0.0.0 (windows)",
    );
    #[cfg(target_os = "macos")]
    let (mut s, host, produtor) = (
        nexobar_sensores::SensoresMacos::novo(),
        "host-exemplo-mac",
        "nexobar/0.0.0 (macos)",
    );
    std::thread::sleep(Duration::from_secs(2));
    let _descartada = s.ler();
    std::thread::sleep(Duration::from_secs(2));
    let l = s.ler();
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let atual = Atual {
        v: 1,
        rev: Some(2),
        host: host.into(),
        ts,
        hora: Some("2026-12-14T16:00:00-03:00".into()),
        produtor: Some(produtor.into()),
        cadencia_s: Some(5),
        cpu: l.cpu,
        ram: l.ram,
        ssd: l.ssd,
        gpu: l.gpu,
        gpus: l.gpus,
        discos: l.discos,
        volumes: l.volumes,
        ventoinhas_rpm: l.ventoinhas_rpm,
        top_cpu: l.top_cpu,
        uptime_s: l.uptime_s,
        ia: Nulavel::Ausente,
        ..Atual::default()
    };
    let json = serde_json::to_string(&atual).expect("serializa");
    match std::env::args().nth(1) {
        Some(pasta) => {
            let caminho = std::path::Path::new(&pasta).join("atual.json");
            std::fs::write(&caminho, format!("{json}\n")).expect("grava");
            println!("{}", caminho.display());
        }
        None => println!("{json}"),
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn main() {
    eprintln!("só no Windows e no macOS");
}
