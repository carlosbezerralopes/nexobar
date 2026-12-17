//! Decodificação dos sensores do macOS com dados gravados, em qualquer host (roda no Windows e
//! no Linux). Nada aqui toca o hardware: as fontes são `tests/fixtures/macos/*`.
//!
//! As fixtures são derivadas, não capturas novas: veja o campo `origem` de cada uma. A prova
//! nativa (símbolos, ligação, valores reais) é `tests/nativo_macos.rs`, num Mac.

use nexobar_contrato::atual::Atual;
use nexobar_contrato::nulavel::Nulavel;
use nexobar_motor::Leitura;
use nexobar_sensores::macos::host::{AmostraMemoria, TicksCpu};
use nexobar_sensores::macos::ioreport::{Canal, watts_gpu};
use nexobar_sensores::macos::montagem::{Coleta, Montador};
use nexobar_sensores::macos::registro::{
    self, Acelerador, Dicionario, Valor, bloco_de, escolher, memoria_gpu_em_uso_mib,
    texto_da_propriedade, uso_gpu,
};
use nexobar_sensores::macos::smc::{
    EstadoSmc, LeitorSmc, Reproducao, TAMANHO, Troca, Varredura, decodificar_numero, varrer,
};
use serde_json::Value as Json;
use std::path::{Path, PathBuf};

const SMC: &str = include_str!("fixtures/macos/smc-m5-pro.json");
const REGISTRO: &str = include_str!("fixtures/macos/registro-m5-pro.json");
const IOREPORT: &str = include_str!("fixtures/macos/ioreport-energia.json");
const PS: &str = include_str!("fixtures/macos/ps-mac.txt");

fn json(texto: &str) -> Json {
    serde_json::from_str(texto).expect("fixture em JSON")
}

fn hex(s: &str) -> Vec<u8> {
    assert!(s.len().is_multiple_of(2), "hex de tamanho ímpar");
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex válido"))
        .collect()
}

fn mensagem(s: &str) -> [u8; TAMANHO] {
    hex(s).try_into().expect("80 bytes")
}

fn reproducao() -> Reproducao {
    let doc = json(SMC);
    Reproducao::novo(doc["trocas"].as_array().unwrap().iter().map(|t| Troca {
        entrada: mensagem(t["entrada"].as_str().unwrap()),
        saida: t["saida"].as_str().map(mensagem),
    }))
}

fn nunca() -> impl FnMut() -> bool {
    || false
}

fn perto(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

#[test]
fn smc_cada_chave_gravada_decodifica_o_valor_esperado() {
    let doc = json(SMC);
    let chaves = doc["chaves"].as_array().unwrap();
    assert!(chaves.len() >= 30, "a fixture perdeu chaves");
    let mut leitor = LeitorSmc::novo(reproducao());
    for c in chaves {
        let chave = c["chave"].as_str().unwrap();
        let esperado = c["esperado"].as_f64().unwrap();
        let direto = decodificar_numero(
            c["tipo"].as_str().unwrap(),
            &hex(c["bytes"].as_str().unwrap()),
        )
        .unwrap_or_else(|| panic!("{chave}: não decodificou"));
        assert!(
            perto(direto, esperado, 1e-3),
            "{chave}: {direto} != {esperado}"
        );
        // Pelo caminho todo: comando 9 (tamanho e tipo), depois comando 5 (bytes).
        let lido = leitor
            .valor(chave)
            .unwrap_or_else(|| panic!("{chave}: o leitor não leu"));
        assert!(perto(lido, esperado, 1e-3), "{chave}: {lido} != {esperado}");
    }
}

#[test]
fn smc_ventoinha_gravada_de_um_mac17_8_da_1354_rpm() {
    let mut leitor = LeitorSmc::novo(reproducao());
    assert_eq!(leitor.valor("F0Ac").map(f64::round), Some(1354.0));
}

#[test]
fn smc_chave_ausente_responde_0x84_e_nao_vira_zero() {
    let mut leitor = LeitorSmc::novo(reproducao());
    assert_eq!(leitor.valor("F1Ac"), None);
    assert_eq!(leitor.valor("ZZZZ"), None);
}

#[test]
fn smc_sentinelas_zero_e_128_nao_viram_temperatura() {
    let mut leitor = LeitorSmc::novo(reproducao());
    assert_eq!(leitor.valor("Tzer"), Some(0.0));
    assert_eq!(leitor.temperatura("Tzer"), None);
    assert_eq!(leitor.temperatura("T128"), None);
}

#[test]
fn smc_varredura_do_m5_pro_le_cpu_gpu_ssd_e_ventoinha() {
    let mut leitor = LeitorSmc::novo(reproducao());
    let v = varrer(&mut leitor, "Apple M5 Pro", &mut nunca());
    assert_eq!(v.estado, EstadoSmc::Lido);
    assert_eq!(v.cpu.len(), 18, "as 18 chaves de CPU do M5");
    assert_eq!(v.gpu.len(), 7, "Tg1g está ausente na gravação");
    assert_eq!(v.ssd.len(), 3);
    assert!(v.ssd_mapeado);
    assert_eq!(v.ventoinhas, Some(vec![1354.0]));
    let max = |l: &[(String, f64)]| l.iter().map(|(_, t)| *t).fold(f64::MIN, f64::max);
    assert!(perto(max(&v.cpu), 69.97, 0.01), "{:?}", v.cpu);
    assert!(perto(max(&v.gpu), 77.52, 0.01), "{:?}", v.gpu);
    assert!(perto(max(&v.ssd), 39.9, 0.01), "{:?}", v.ssd);
}

#[test]
fn smc_intel_le_sp78_do_mapa_de_cpu() {
    let mut leitor = LeitorSmc::novo(reproducao());
    let v = varrer(&mut leitor, "Intel(R) Core(TM) i7-9750H", &mut nunca());
    assert_eq!(v.estado, EstadoSmc::Lido);
    assert_eq!(v.cpu, vec![("TC0D".to_string(), 42.5)]);
    assert!(!v.ssd_mapeado, "Intel não tem mapa de SSD");
}

#[test]
fn smc_modelo_sem_mapa_ainda_le_as_ventoinhas() {
    let mut leitor = LeitorSmc::novo(reproducao());
    let v = varrer(&mut leitor, "Apple M9 Ultra", &mut nunca());
    assert_eq!(v.estado, EstadoSmc::SemMapa);
    assert!(v.cpu.is_empty());
    assert_eq!(v.ventoinhas, Some(vec![1354.0]));
}

#[test]
fn smc_prazo_estourado_descarta_todas_as_temperaturas() {
    let mut leitor = LeitorSmc::novo(reproducao());
    let mut chamadas = 0;
    let v = varrer(&mut leitor, "Apple M5 Pro", &mut || {
        chamadas += 1;
        chamadas > 20
    });
    assert_eq!(v.estado, EstadoSmc::Excedeu);
    assert!(v.cpu.is_empty() && v.gpu.is_empty() && v.ssd.is_empty());
}

#[test]
fn ioreport_canais_gravados_dao_os_watts_da_gpu() {
    let doc = json(IOREPORT);
    let canais: Vec<Canal> = doc["canais"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| Canal {
            nome: c["nome"].as_str().unwrap().to_string(),
            unidade: c["unidade"].as_str().unwrap().to_string(),
            valor: c["valor"].as_i64().unwrap(),
        })
        .collect();
    let segundos = doc["segundos"].as_f64().unwrap();
    let w = watts_gpu(&canais, segundos).expect("canal GPU Energy");
    assert!(
        perto(w, doc["watts_gpu_esperado"].as_f64().unwrap(), 1e-6),
        "{w}"
    );
    assert_eq!(
        watts_gpu(&canais, 0.0),
        None,
        "intervalo zero não vira infinito"
    );
    assert_eq!(
        watts_gpu(&canais[1..], segundos),
        None,
        "sem o canal da GPU"
    );
}

fn valor_json(j: &Json) -> Valor {
    match j {
        Json::Number(n) => Valor::Num(n.as_f64().unwrap()),
        Json::Bool(b) => Valor::Bool(*b),
        Json::String(s) => Valor::Texto(s.clone()),
        Json::Object(o) if o.len() == 1 && o.contains_key("$dados_hex") => {
            Valor::Dados(hex(o["$dados_hex"].as_str().unwrap()))
        }
        Json::Object(o) => Valor::Dic(dic(o)),
        _ => Valor::Outro,
    }
}

fn dic(o: &serde_json::Map<String, Json>) -> Dicionario {
    o.iter().map(|(k, v)| (k.clone(), valor_json(v))).collect()
}

fn sub(j: &Json, chave: &str) -> Dicionario {
    match &j[chave] {
        Json::Object(o) => dic(o),
        _ => Dicionario::new(),
    }
}

fn aceleradores() -> Vec<Acelerador> {
    json(REGISTRO)["aceleradores"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| Acelerador {
            modelo: texto_da_propriedade(&valor_json(&a["model"])),
            estatisticas: sub(a, "PerformanceStatistics"),
        })
        .collect()
}

fn blocos() -> Vec<registro::Bloco> {
    json(REGISTRO)["blocos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| {
            let (proto, disp) = (
                sub(b, "Protocol Characteristics"),
                sub(b, "Device Characteristics"),
            );
            bloco_de(&sub(b, "Statistics"), Some(&proto), Some(&disp))
        })
        .collect()
}

#[test]
fn registro_acelerador_traz_modelo_uso_e_memoria() {
    let a = aceleradores();
    assert_eq!(a.len(), 1);
    assert_eq!(
        a[0].modelo.as_deref(),
        Some("Apple M5 Pro"),
        "CFData com NUL final"
    );
    assert_eq!(uso_gpu(&a[0].estatisticas), Some(51.5));
    assert_eq!(memoria_gpu_em_uso_mib(&a[0].estatisticas), Some(3072.0));
}

#[test]
fn registro_escolhe_o_ssd_interno_e_nao_o_leitor_de_cartao_nem_o_externo() {
    let escolhido = escolher(blocos()).expect("há disco interno");
    assert_eq!(escolhido.nome.as_deref(), Some("APPLE SSD AP2048Z"));
    assert!(escolhido.interno && escolhido.estado_solido);
}

#[test]
fn ps_gravado_interpreta_sete_processos_e_ignora_comentario() {
    let linhas = nexobar_sensores::macos::host::interpretar_ps(PS);
    assert_eq!(linhas.len(), 7, "a linha de comentário não é processo");
    assert_eq!(linhas[2].nome, "Google Chrome Helper", "nome com espaço");
}

/// Uma coleta completa do M5 Pro a partir das fixtures. `passo` desloca o relógio e os
/// contadores acumulados, como acontece entre dois tiques.
fn coleta(passo: u64) -> Coleta {
    let mut c = Coleta::vazia(100.0 + 5.0 * passo as f64);
    c.nome_cpu = Some("Apple M5 Pro".to_string());
    c.modelo = "Apple M5 Pro".to_string();
    let mut leitor = LeitorSmc::novo(reproducao());
    c.smc = varrer(&mut leitor, &c.modelo, &mut nunca());
    c.ticks_cpu = Some(TicksCpu {
        usuario: 1000 + 50 * passo,
        sistema: 500 + 20 * passo,
        ocioso: 8000 + 80 * passo,
        nice: 0,
    });
    c.carga_1min = Some(1.234);
    c.memoria = Some(AmostraMemoria {
        ativas: 1_000_000,
        fixas: 500_000,
        comprimidas: 250_000,
        tamanho_pagina: 16_384,
        total_bytes: 48 << 30,
    });
    c.ram_fisica_bytes = Some(48 << 30);
    c.swap_usado_bytes = Some(1 << 30);
    c.aceleradores = aceleradores();
    c.watts_gpu = (passo > 0).then_some(0.46);
    c.limite_gpu_mib = Some(36_864.0);
    let mut disco = escolher(blocos());
    if let Some(d) = disco.as_mut() {
        d.contadores.bytes_lidos += 25_000_000.0 * passo as f64;
        d.contadores.bytes_escritos += 10_000_000.0 * passo as f64;
        d.contadores.ocupado_ns += 1_000_000_000.0 * passo as f64;
    }
    c.disco = disco;
    c.livre_bytes = Some(420 << 30);
    c.ps = Some(PS.to_string());
    c.uptime_s = Some(43_200);
    c
}

fn como_atual(l: Leitura, ts: i64) -> Atual {
    Atual {
        v: 1,
        rev: Some(2),
        host: "host-exemplo-mac".into(),
        ts,
        hora: None,
        produtor: Some("nexobar/0.0.0 (macos)".into()),
        cadencia_s: Some(5),
        cpu: l.cpu,
        ram: l.ram,
        ssd: l.ssd,
        gpu: l.gpu,
        gpus: l.gpus,
        discos: l.discos,
        ventoinhas_rpm: l.ventoinhas_rpm,
        top_cpu: l.top_cpu,
        uptime_s: l.uptime_s,
        ia: Nulavel::Ausente,
        ..Atual::default()
    }
}

#[test]
fn primeira_leitura_nao_inventa_uso_nem_atividade() {
    let l = Montador::novo().montar(&coleta(0));
    let j = serde_json::to_value(como_atual(l, 1_800_000_000)).unwrap();
    assert!(j["cpu"].get("uso").is_none(), "{}", j["cpu"]);
    assert!(j["ssd"].get("ativo").is_none(), "{}", j["ssd"]);
    assert!(j["gpu"].get("watts").is_none(), "{}", j["gpu"]);
    assert_eq!(j["cpu"]["nome"], "Apple M5 Pro");
    assert_eq!(j["discos"][0]["nome"], "APPLE SSD AP2048Z");
}

#[test]
fn segunda_leitura_monta_o_atual_do_m5_pro() {
    let mut m = Montador::novo();
    let _ = m.montar(&coleta(0));
    let j = serde_json::to_value(como_atual(m.montar(&coleta(1)), 1_800_000_000)).unwrap();

    // CPU: (50 + 20) / (50 + 20 + 80) = 46,7 %; temperaturas das 18 chaves gravadas.
    assert_eq!(j["cpu"]["uso"], 46.7);
    assert_eq!(j["cpu"]["load1"], 1.23);
    assert!(
        perto(j["cpu"]["temp"].as_f64().unwrap(), 70.0, 0.1),
        "{}",
        j["cpu"]
    );
    assert!(
        perto(j["cpu"]["temp_media"].as_f64().unwrap(), 68.3, 0.1),
        "{}",
        j["cpu"]
    );
    assert!(j["cpu"].get("motivo").is_none(), "{}", j["cpu"]);

    // RAM: (ativas + fixas + comprimidas) x 16 KiB = 26,7 GB de 48.
    assert_eq!(j["ram"]["total_gb"], 48);
    assert_eq!(j["ram"]["instalada_gb"], 48);
    assert_eq!(j["ram"]["swap_gb"], 1);
    assert!(
        perto(j["ram"]["usada_gb"].as_f64().unwrap(), 26.7, 0.1),
        "{}",
        j["ram"]
    );

    // SSD: 25 MB e 10 MB em 5 s, 1 s de ocupação = 20 %; NAND medido no M5 Pro.
    assert_eq!(j["ssd"]["ativo"], 20);
    assert_eq!(j["ssd"]["leitura_bs"], 5_000_000);
    assert_eq!(j["ssd"]["escrita_bs"], 2_000_000);
    assert_eq!(j["ssd"]["livre_gb"], 420);
    assert!(
        perto(j["ssd"]["temp"].as_f64().unwrap(), 39.9, 0.1),
        "{}",
        j["ssd"]
    );
    assert_eq!(j["discos"][0]["tipo"], "ssd");
    assert_eq!(j["discos"][0]["id"], "disk:0");

    // GPU: uso do IOAccelerator, temperaturas do SMC, watts do IOReport, memória do Metal.
    assert_eq!(j["gpu"]["uso"], 51.5);
    assert_eq!(j["gpu"]["watts"], 0.46);
    assert_eq!(j["gpus"][0]["id"], "gpu:0");
    assert_eq!(j["gpus"][0]["nome"], "Apple M5 Pro");
    assert!(
        j["gpus"][0].get("pci").is_none(),
        "Apple Silicon não tem PCI"
    );
    assert_eq!(j["gpus"][0]["vram_total_mb"], 36864);
    assert!(
        perto(j["gpus"][0]["temp"].as_f64().unwrap(), 77.5, 0.1),
        "{}",
        j["gpus"][0]
    );

    assert_eq!(j["ventoinhas_rpm"], serde_json::json!([1354]));
    assert_eq!(j["uptime_s"], 43_200);
    let top = j["top_cpu"].as_array().unwrap();
    assert_eq!(top.len(), 3);
    assert_eq!(top[0]["nome"], "Xcode");
}

#[test]
fn sem_smc_as_temperaturas_ficam_nulas_com_motivo_e_nunca_zero() {
    let mut c = coleta(0);
    c.smc = Varredura::vazia(EstadoSmc::Indisponivel(
        "AppleSMC IOServiceOpen recusado: 0xe00002c1.".to_string(),
    ));
    let j = serde_json::to_value(como_atual(Montador::novo().montar(&c), 1_800_000_000)).unwrap();
    assert_eq!(j["cpu"]["temp"], Json::Null);
    assert!(j["cpu"]["motivo"].as_str().unwrap().contains("AppleSMC"));
    assert_eq!(j["ssd"]["temp"], Json::Null);
    assert_eq!(j["ventoinhas_rpm"], Json::Null);
}

fn python() -> &'static str {
    ["python3", "python"]
        .into_iter()
        .find(|p| {
            std::process::Command::new(p)
                .arg("--version")
                .output()
                .is_ok_and(|o| o.status.success())
        })
        .expect("Python 3 ausente: o oráculo do contrato não pode ser dispensado")
}

fn raiz() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// O oráculo do contrato (`scripts/conferir-telemetria.py`) aceita o `atual.json` montado.
#[test]
fn o_conferidor_do_contrato_aceita_o_atual_do_mac() {
    let py = python();
    let mut m = Montador::novo();
    let _ = m.montar(&coleta(0));
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let atual = como_atual(m.montar(&coleta(1)), ts);

    let pasta =
        std::env::temp_dir().join(format!("nexobar-mac-decodificacao-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&pasta);
    std::fs::create_dir_all(&pasta).unwrap();
    let arquivo = pasta.join("atual.json");
    std::fs::write(
        &arquivo,
        format!("{}\n", serde_json::to_string(&atual).unwrap()),
    )
    .unwrap();
    // O conferidor exige 0700 na pasta e 0600 no arquivo (contrato, seção de permissões).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&pasta, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::set_permissions(&arquivo, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let o = std::process::Command::new(py)
        .arg(raiz().join("scripts/conferir-telemetria.py"))
        .arg("--pasta")
        .arg(&pasta)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&pasta);
    let saida =
        String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "conferidor recusou:\n{saida}");
    assert!(saida.contains("0 erro(s)"), "{saida}");
}
