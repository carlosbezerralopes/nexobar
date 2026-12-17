//! Leitura do `/proc` e do `/sys` do Linux: parsers puros, sem E/S. Porta campo a campo do
//! `telemetria.sh`. Os formatos são os do kernel; as fixtures de `tests/fixtures/linux/` são
//! cópias sintéticas desses formatos (sem dado de máquina). A E/S fica em `linux`.

use crate::cpu_ram::TemposCpu;
use crate::disco::Atividade;

/// Tamanho do setor que o kernel usa em `/sys/block/*/stat`, qualquer que seja o disco.
pub const BYTES_POR_SETOR: u64 = 512;

/// Primeira linha `cpu ` do `/proc/stat`. Como o script: os 8 primeiros contadores; ocioso é
/// `idle + iowait`. O total vai em `nucleo` (e `usuario` fica 0), o que o [`uso_cpu`](crate::cpu_ram::uso_cpu)
/// espera.
pub fn tempos_cpu(proc_stat: &str) -> Option<TemposCpu> {
    let linha = proc_stat.lines().find(|l| l.starts_with("cpu "))?;
    let c: Vec<u64> = linha
        .split_whitespace()
        .skip(1)
        .take(8)
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    if c.len() < 5 {
        return None;
    }
    Some(TemposCpu {
        ocioso: c[3] + c[4],
        nucleo: c.iter().sum(),
        usuario: 0,
    })
}

/// `model name` da primeira CPU lógica, com espaços repetidos reduzidos.
pub fn nome_cpu(cpuinfo: &str) -> Option<String> {
    let v = cpuinfo
        .lines()
        .find(|l| l.starts_with("model name"))?
        .split_once(':')?
        .1;
    let n = v.split_whitespace().collect::<Vec<_>>().join(" ");
    (!n.is_empty()).then(|| n.chars().take(80).collect())
}

/// Memória do `/proc/meminfo`, em KiB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memoria {
    /// `MemTotal`.
    pub total_kb: u64,
    /// `MemAvailable`.
    pub disponivel_kb: u64,
    /// `SwapTotal`.
    pub swap_total_kb: u64,
    /// `SwapFree`.
    pub swap_livre_kb: u64,
}

impl Memoria {
    /// Bytes em uso: `MemTotal - MemAvailable`, como o script.
    pub fn usada_bytes(&self) -> u64 {
        self.total_kb.saturating_sub(self.disponivel_kb) * 1024
    }

    /// Bytes de swap em uso.
    pub fn swap_usada_bytes(&self) -> u64 {
        self.swap_total_kb.saturating_sub(self.swap_livre_kb) * 1024
    }
}

/// Lê `MemTotal` e `MemAvailable` (obrigatórios) e o swap (ausente vale 0).
pub fn memoria(meminfo: &str) -> Option<Memoria> {
    let campo = |nome: &str| -> Option<u64> {
        meminfo
            .lines()
            .find_map(|l| l.strip_prefix(nome)?.strip_prefix(':'))?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    };
    Some(Memoria {
        total_kb: campo("MemTotal")?,
        disponivel_kb: campo("MemAvailable")?,
        swap_total_kb: campo("SwapTotal").unwrap_or(0),
        swap_livre_kb: campo("SwapFree").unwrap_or(0),
    })
}

/// Primeiro campo do `/proc/loadavg`.
pub fn load1(loadavg: &str) -> Option<f64> {
    loadavg
        .split_whitespace()
        .next()?
        .parse()
        .ok()
        .filter(|v: &f64| v.is_finite() && *v >= 0.0)
}

/// Segundos inteiros do primeiro campo do `/proc/uptime`.
pub fn uptime_s(uptime: &str) -> Option<i64> {
    let v: f64 = uptime.split_whitespace().next()?.parse().ok()?;
    (v.is_finite() && v >= 0.0).then_some(v as i64)
}

/// Soma dos `MEMORY_DEVICE_<n>_SIZE` (bytes) da base do udev para o DMI. Os campos de serial e
/// de fabricante nunca são lidos.
pub fn memoria_instalada(propriedades: &str) -> Option<u64> {
    let mut total = 0u64;
    for l in propriedades.lines() {
        let Some(resto) = l.strip_prefix("MEMORY_DEVICE_") else {
            continue;
        };
        let Some((indice, valor)) = resto.split_once("_SIZE=") else {
            continue;
        };
        if indice.is_empty() || !indice.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if let Ok(v) = valor.trim().parse::<u64>() {
            total = total.saturating_add(v);
        }
    }
    (total > 0).then_some(total)
}

/// Contadores de `/sys/block/<disco>/stat` que o serviço usa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EstatBloco {
    /// Setores lidos (campo 3).
    pub setores_lidos: u64,
    /// Setores escritos (campo 7).
    pub setores_escritos: u64,
    /// Milissegundos com E/S em andamento (campo 10, `io_ticks`).
    pub io_ticks_ms: u64,
}

/// Lê o `stat` de um disco. Aceita 11 campos (kernel antigo), 15 (com descarte) e 17 (com
/// flush); só os 11 primeiros contam.
pub fn estat_bloco(texto: &str) -> Option<EstatBloco> {
    let c: Vec<u64> = texto
        .split_whitespace()
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    if c.len() < 11 {
        return None;
    }
    Some(EstatBloco {
        setores_lidos: c[2],
        setores_escritos: c[6],
        io_ticks_ms: c[9],
    })
}

/// Atividade entre duas leituras, `dt_s` segundos depois. Como o script: tempo ativo é
/// `Δio_ticks / (dt * 10)` (ms sobre 1000 ms, em %), limitado a 100. `None` com relógio parado
/// ou contador que recuou.
pub fn atividade_bloco(antes: &EstatBloco, depois: &EstatBloco, dt_s: f64) -> Option<Atividade> {
    if !(dt_s.is_finite() && dt_s > 0.0)
        || depois.setores_lidos < antes.setores_lidos
        || depois.setores_escritos < antes.setores_escritos
        || depois.io_ticks_ms < antes.io_ticks_ms
    {
        return None;
    }
    let bytes = |a: u64, d: u64| (d - a) as f64 * BYTES_POR_SETOR as f64 / dt_s;
    Some(Atividade {
        ativo: ((depois.io_ticks_ms - antes.io_ticks_ms) as f64 / (dt_s * 10.0)).min(100.0),
        leitura_bs: bytes(antes.setores_lidos, depois.setores_lidos),
        escrita_bs: bytes(antes.setores_escritos, depois.setores_escritos),
    })
}

/// Montagem do `/proc/self/mountinfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Montagem {
    /// `major:minor` do dispositivo.
    pub dispositivo: String,
    /// Ponto de montagem, com os escapes octais desfeitos.
    pub ponto: String,
    /// Origem (`/dev/nvme0n1p2`, `tmpfs`...).
    pub origem: String,
}

fn desfazer_escapes(s: &str) -> String {
    let b = s.as_bytes();
    let mut r = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\'
            && i + 3 < b.len()
            && b[i + 1..=i + 3].iter().all(|c| (b'0'..=b'7').contains(c))
        {
            let v = u32::from(b[i + 1] - b'0') * 64
                + u32::from(b[i + 2] - b'0') * 8
                + u32::from(b[i + 3] - b'0');
            r.push(v as u8);
            i += 4;
        } else {
            r.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&r).into_owned()
}

/// Lê o `mountinfo`: campos 3 (`major:minor`) e 5 (ponto), e a origem depois do `-`.
pub fn montagens(mountinfo: &str) -> Vec<Montagem> {
    mountinfo
        .lines()
        .filter_map(|l| {
            let c: Vec<&str> = l.split(' ').collect();
            let traco = c.iter().position(|x| *x == "-")?;
            Some(Montagem {
                dispositivo: (*c.get(2)?).to_string(),
                ponto: desfazer_escapes(c.get(4)?),
                origem: (*c.get(traco + 2)?).to_string(),
            })
        })
        .collect()
}

/// Origem do último `/` montado (montagens posteriores cobrem as anteriores).
pub fn origem_da_raiz(mountinfo: &str) -> Option<String> {
    montagens(mountinfo)
        .into_iter()
        .rev()
        .find(|m| m.ponto == "/")
        .map(|m| m.origem)
}

/// Se o caminho real do dispositivo em `/sys/class/block/<nome>` é de uma partição (`tem_partition`
/// diz que o arquivo `partition` existe), o disco inteiro é o diretório pai.
pub fn disco_da_particao(caminho_real: &str, tem_partition: bool) -> Option<String> {
    if !tem_partition {
        return None;
    }
    let mut partes = caminho_real.trim_end_matches('/').rsplit('/');
    partes.next()?;
    partes
        .next()
        .filter(|p| !p.is_empty())
        .map(ToString::to_string)
}

/// Tipo do disco pelo nome e pela rotação (`queue/rotational`).
pub fn tipo_do_disco(nome: &str, rotacional: Option<bool>) -> &'static str {
    if nome.starts_with("nvme") {
        "nvme"
    } else if rotacional == Some(true) {
        "hdd"
    } else {
        "ssd"
    }
}

/// Dispositivos de bloco que nunca são disco de usuário (loop, ram, zram, óptico).
pub fn disco_ignorado(nome: &str) -> bool {
    ["loop", "ram", "zram", "sr", "fd", "md"]
        .iter()
        .any(|p| nome.starts_with(p) && nome[p.len()..].bytes().all(|b| b.is_ascii_digit()))
}

/// Um hwmon lido do `/sys/class/hwmon`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hwmon {
    /// Conteúdo de `name`.
    pub nome: String,
    /// `temp1_input` em milésimos de grau.
    pub temp1_mc: Option<i64>,
    /// `fan*_input`, em RPM, na ordem numérica.
    pub ventoinhas: Vec<u32>,
    /// Caminho real de `device` (ancestral do dispositivo de bloco que o sensor mede). Pode ser
    /// o controlador (`.../nvme/nvme0`) ou a função PCI, conforme o kernel.
    pub dispositivo: Option<String>,
}

/// Faixa que o contrato aceita para temperatura (a mesma do Windows).
pub fn temperatura_valida(mc: i64) -> Option<f64> {
    crate::disco::temperatura_valida(mc as f64 / 1000.0)
}

/// Temperatura da CPU: o primeiro hwmon `k10temp`, `coretemp` ou `zenpower` com `temp1_input`
/// (o pacote). A ordem é a do diretório, como no script.
pub fn temperatura_cpu(hwmons: &[Hwmon]) -> Option<f64> {
    hwmons
        .iter()
        .filter(|h| matches!(h.nome.as_str(), "k10temp" | "coretemp" | "zenpower"))
        .find_map(|h| h.temp1_mc.and_then(temperatura_valida))
}

/// Ventoinhas de uma fonte só: `alienware_wmi`, depois `dell_smm`, depois o primeiro hwmon que
/// tenha `fan*_input`. `None` sem nenhuma.
pub fn ventoinhas(hwmons: &[Hwmon]) -> Option<Vec<u32>> {
    for nome in [Some("alienware_wmi"), Some("dell_smm"), None] {
        let achou = hwmons
            .iter()
            .find(|h| !h.ventoinhas.is_empty() && nome.is_none_or(|n| h.nome == n));
        if let Some(h) = achou {
            return Some(h.ventoinhas.clone());
        }
    }
    None
}

/// Temperatura do disco cujo caminho real em `/sys/class/block` é `disco_real`: o hwmon `nvme`
/// ou `drivetemp` cujo `device` é ancestral desse caminho (comparação por componente: `nvme1`
/// não vale para `nvme10n1`). Nunca o hwmon de outro disco.
pub fn temperatura_disco(hwmons: &[Hwmon], disco_real: &str) -> Option<f64> {
    let disco = std::path::Path::new(disco_real);
    hwmons
        .iter()
        .filter(|h| matches!(h.nome.as_str(), "nvme" | "drivetemp"))
        .filter(|h| {
            h.dispositivo
                .as_deref()
                .is_some_and(|d| disco.starts_with(d))
        })
        .find_map(|h| h.temp1_mc.and_then(temperatura_valida))
}

/// Endereço PCI de `/sys/bus/pci/devices/<domínio>:<bus>:<dev>.<fn>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Endereco {
    /// Barramento.
    pub bus: u32,
    /// Dispositivo.
    pub dispositivo: u32,
    /// Função.
    pub funcao: u32,
}

/// Lê `0000:01:00.0`.
pub fn endereco_pci(nome: &str) -> Option<Endereco> {
    let (resto, funcao) = nome.rsplit_once('.')?;
    let mut p = resto.rsplit(':');
    let dispositivo = u32::from_str_radix(p.next()?, 16).ok()?;
    let bus = u32::from_str_radix(p.next()?, 16).ok()?;
    p.next()?;
    Some(Endereco {
        bus,
        dispositivo,
        funcao: funcao.parse().ok()?,
    })
}

/// Número hexadecimal de um arquivo do `sysfs` (`0x10de`, `0x030000`).
pub fn hex_do_sysfs(texto: &str) -> Option<u32> {
    u32::from_str_radix(texto.trim().strip_prefix("0x")?, 16).ok()
}

/// A classe PCI `0x03....` é controlador de vídeo (VGA, 3D, outro).
pub fn classe_e_video(classe: u32) -> bool {
    classe >> 16 == 0x03
}

/// Um processo lido de `/proc/<pid>/stat`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcStat {
    /// Nome do executável (`comm`), até 15 caracteres.
    pub comm: String,
    /// Tempo de usuário em ticks do relógio.
    pub utime: u64,
    /// Tempo de sistema em ticks.
    pub stime: u64,
    /// Início do processo, em ticks desde o boot (distingue pid reaproveitado).
    pub inicio: u64,
}

impl ProcStat {
    /// Ticks de CPU gastos (`utime + stime`).
    pub fn ticks(&self) -> u64 {
        self.utime + self.stime
    }
}

/// Lê o `stat` de um processo. O `comm` vai entre parênteses e pode ter espaços e `)`: vale o
/// último `)` do texto.
pub fn proc_stat(texto: &str) -> Option<ProcStat> {
    let abre = texto.find('(')?;
    let fecha = texto.rfind(')')?;
    if fecha <= abre {
        return None;
    }
    let c: Vec<&str> = texto[fecha + 1..].split_whitespace().collect();
    Some(ProcStat {
        comm: texto[abre + 1..fecha].to_string(),
        utime: c.get(11)?.parse().ok()?,
        stime: c.get(12)?.parse().ok()?,
        inicio: c.get(19)?.parse().ok()?,
    })
}

/// Uso de CPU de um processo entre dois tiques, em pontos percentuais de um núcleo (100 = um
/// núcleo inteiro, como o `top`). `None` se o pid foi reaproveitado, o tempo recuou ou o
/// relógio não andou.
pub fn uso_processo_ticks(
    antes: &ProcStat,
    depois: &ProcStat,
    dt_s: f64,
    ticks_por_s: f64,
) -> Option<f64> {
    if antes.inicio != depois.inicio
        || depois.ticks() < antes.ticks()
        || !(dt_s.is_finite() && dt_s > 0.0)
        || ticks_por_s <= 0.0
    {
        return None;
    }
    Some((depois.ticks() - antes.ticks()) as f64 / ticks_por_s / dt_s * 100.0)
}

/// RSS em MiB: segundo campo do `/proc/<pid>/statm` (páginas).
pub fn rss_mb(statm: &str, bytes_por_pagina: u64) -> Option<f64> {
    let p: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
    Some((p * bytes_por_pagina) as f64 / 1_048_576.0)
}

/// Linha de comando legível: argumentos separados por espaço, sem controles, até 120 caracteres.
/// O contrato proíbe caminho pessoal em `top_cpu[].cmd`: `home` e qualquer `/home/<x>` ou
/// `/Users/<x>` viram `~`.
pub fn cmd_saneado(cmdline: &[u8], home: Option<&str>) -> String {
    let texto: String = String::from_utf8_lossy(cmdline)
        .split('\0')
        .filter(|a| !a.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let texto: String = texto.chars().filter(|c| !c.is_control()).collect();
    let sem_home = sem_pasta_pessoal(&texto, home);
    sem_home.chars().take(120).collect()
}

/// Troca `h` por `~` só em limite de componente: o próximo caractere é `/`, espaço ou o fim.
fn trocar_home(texto: &str, h: &str) -> String {
    let mut saida = String::with_capacity(texto.len());
    let mut resto = texto;
    while let Some(i) = resto.find(h) {
        let depois = &resto[i + h.len()..];
        saida.push_str(&resto[..i]);
        if depois.is_empty() || depois.starts_with(['/', ' ']) {
            saida.push('~');
        } else {
            saida.push_str(h);
        }
        resto = depois;
    }
    saida.push_str(resto);
    saida
}

fn sem_pasta_pessoal(texto: &str, home: Option<&str>) -> String {
    let mut r = texto.to_string();
    if let Some(h) = home
        .map(|h| h.trim_end_matches('/'))
        .filter(|h| h.len() > 1)
    {
        r = trocar_home(&r, h);
    }
    for base in ["/home/", "/Users/"] {
        let mut saida = String::with_capacity(r.len());
        let mut resto = r.as_str();
        while let Some(i) = resto.find(base) {
            saida.push_str(&resto[..i]);
            let depois = &resto[i + base.len()..];
            let fim = depois
                .find(|c: char| c == '/' || c.is_whitespace())
                .unwrap_or(depois.len());
            if fim == 0 {
                saida.push_str(base);
                resto = depois;
            } else {
                saida.push('~');
                resto = &depois[fim..];
            }
        }
        saida.push_str(resto);
        r = saida;
    }
    r
}

/// Nome do processo para `top_cpu` e `gpu.processos`: o binário do Claude Code tem o nome da
/// versão (`.../claude/versions/2.1.3`), então vira `claude`. Fora isso, o nome base do
/// `argv[0]` quando ele continua o `comm` (que o kernel corta em 15 caracteres), senão o `comm`.
pub fn nome_do_processo(comm: &str, cmdline: &[u8]) -> String {
    let argv0 =
        String::from_utf8_lossy(cmdline.split(|b| *b == 0).next().unwrap_or(&[])).into_owned();
    if argv0.contains("/claude/versions/") {
        return "claude".to_string();
    }
    let base = argv0.rsplit('/').next().unwrap_or("");
    let nome = if !base.is_empty() && base.starts_with(comm) && !base.contains(' ') {
        base
    } else {
        comm
    };
    nome.chars().filter(|c| !c.is_control()).take(80).collect()
}

#[cfg(test)]
mod testes {
    use super::*;

    const PROC_STAT: &str = include_str!("../tests/fixtures/linux/proc_stat.txt");
    const CPUINFO: &str = include_str!("../tests/fixtures/linux/cpuinfo.txt");
    const MEMINFO: &str = include_str!("../tests/fixtures/linux/meminfo.txt");
    const MOUNTINFO: &str = include_str!("../tests/fixtures/linux/mountinfo.txt");
    const UDEV: &str = include_str!("../tests/fixtures/linux/udev_dmi.txt");

    #[test]
    fn cpu_soma_oito_campos_e_ocioso_com_iowait() {
        let t = tempos_cpu(PROC_STAT).unwrap();
        assert_eq!(t.ocioso, 98_765_432 + 54_321);
        assert_eq!(
            t.nucleo,
            4_705_123 + 3_811 + 1_297_345 + 98_765_432 + 54_321 + 91_234
        );
        // As linhas `cpu0`, `cpu1` não entram.
        assert!(tempos_cpu("cpu0 1 2 3 4 5 6 7 8\n").is_none());
        assert!(tempos_cpu("cpu  1 2\n").is_none());
    }

    #[test]
    fn uso_da_cpu_pelo_total() {
        let a = TemposCpu {
            ocioso: 800,
            nucleo: 1000,
            usuario: 0,
        };
        let d = TemposCpu {
            ocioso: 1550,
            nucleo: 2000,
            usuario: 0,
        };
        // Δtotal 1000, Δocioso 750: 25%.
        assert_eq!(crate::cpu_ram::uso_cpu(&a, &d), Some(25.0));
    }

    #[test]
    fn nome_da_cpu_reduz_espacos() {
        assert_eq!(
            nome_cpu(CPUINFO).unwrap(),
            "12th Gen Intel(R) Core(TM) i7-12700H"
        );
        assert_eq!(nome_cpu("processor : 0\n"), None);
    }

    #[test]
    fn memoria_como_o_script() {
        let m = memoria(MEMINFO).unwrap();
        assert_eq!(m.usada_bytes(), (16_318_464 - 9_876_543) * 1024);
        assert_eq!(m.swap_usada_bytes(), (8_388_604 - 8_000_000) * 1024);
        assert_eq!(memoria("MemTotal: 1 kB\n"), None);
        let sem_swap = memoria("MemTotal: 10 kB\nMemAvailable: 4 kB\n").unwrap();
        assert_eq!(sem_swap.swap_usada_bytes(), 0);
    }

    #[test]
    fn carga_e_uptime() {
        assert_eq!(
            load1(include_str!("../tests/fixtures/linux/loadavg.txt")),
            Some(0.42)
        );
        assert_eq!(
            uptime_s(include_str!("../tests/fixtures/linux/uptime.txt")),
            Some(172_800)
        );
        assert_eq!(load1("abc"), None);
        assert_eq!(uptime_s(""), None);
    }

    #[test]
    fn memoria_instalada_soma_so_os_tamanhos() {
        assert_eq!(memoria_instalada(UDEV), Some(2 * 8_589_934_592));
        assert_eq!(memoria_instalada("MEMORY_DEVICE_0_SIZE=0\n"), None);
        assert_eq!(memoria_instalada("MEMORY_DEVICE_X_SIZE=5\n"), None);
    }

    #[test]
    fn stat_de_bloco_aceita_11_15_e_17_campos() {
        let esperado = EstatBloco {
            setores_lidos: 18_765_432,
            setores_escritos: 9_876_543_210,
            io_ticks_ms: 54_321,
        };
        for f in [
            include_str!("../tests/fixtures/linux/block_stat_17.txt"),
            include_str!("../tests/fixtures/linux/block_stat_15.txt"),
            include_str!("../tests/fixtures/linux/block_stat_11.txt"),
        ] {
            assert_eq!(estat_bloco(f), Some(esperado));
        }
        assert_eq!(estat_bloco("1 2 3\n"), None);
        assert_eq!(estat_bloco("a b c d e f g h i j k\n"), None);
    }

    #[test]
    fn atividade_do_disco_como_o_awk() {
        let a = EstatBloco {
            setores_lidos: 1000,
            setores_escritos: 2000,
            io_ticks_ms: 100,
        };
        // 2 s depois: 400 ms de E/S = 20%; 2000 setores lidos = 1 MiB em 2 s.
        let d = EstatBloco {
            setores_lidos: 3000,
            setores_escritos: 2000,
            io_ticks_ms: 500,
        };
        let r = atividade_bloco(&a, &d, 2.0).unwrap();
        assert_eq!(r.ativo, 20.0);
        assert_eq!(r.leitura_bs, 512_000.0);
        assert_eq!(r.escrita_bs, 0.0);
        let estourado = EstatBloco {
            io_ticks_ms: 100_000,
            ..d
        };
        assert_eq!(atividade_bloco(&a, &estourado, 2.0).unwrap().ativo, 100.0);
        assert!(atividade_bloco(&d, &a, 2.0).is_none());
        assert!(atividade_bloco(&a, &d, 0.0).is_none());
    }

    #[test]
    fn mountinfo_raiz_e_escapes() {
        assert_eq!(origem_da_raiz(MOUNTINFO).unwrap(), "/dev/nvme0n1p2");
        let m = montagens(MOUNTINFO);
        assert_eq!(m.len(), 5);
        assert_eq!(m[3].ponto, "/mnt/dados com espaco");
        assert_eq!(m[4].origem, "/dev/mapper/vg-home");
        assert_eq!(m[4].dispositivo, "0:50");
    }

    #[test]
    fn particao_sobe_ao_disco() {
        assert_eq!(
            disco_da_particao(
                "/sys/devices/pci0000:00/0000:00:1d.0/0000:3d:00.0/nvme/nvme0/nvme0n1/nvme0n1p2",
                true
            )
            .as_deref(),
            Some("nvme0n1")
        );
        assert_eq!(
            disco_da_particao(
                "/sys/devices/pci0000:00/ata1/host0/target0:0:0/0:0:0:0/block/sda/sda3",
                true
            )
            .as_deref(),
            Some("sda")
        );
        assert_eq!(disco_da_particao("/sys/devices/x/nvme0n1", false), None);
    }

    #[test]
    fn tipo_e_ignorados() {
        assert_eq!(tipo_do_disco("nvme0n1", Some(false)), "nvme");
        assert_eq!(tipo_do_disco("sda", Some(true)), "hdd");
        assert_eq!(tipo_do_disco("sda", Some(false)), "ssd");
        assert_eq!(tipo_do_disco("sdb", None), "ssd");
        for n in ["loop3", "zram0", "ram1", "sr0", "md0"] {
            assert!(disco_ignorado(n), "{n}");
        }
        for n in ["sda", "nvme0n1", "vda", "mmcblk0", "loopback", "mdx"] {
            assert!(!disco_ignorado(n), "{n}");
        }
    }

    fn hw(nome: &str, temp: Option<i64>) -> Hwmon {
        Hwmon {
            nome: nome.into(),
            temp1_mc: temp,
            ..Hwmon::default()
        }
    }

    #[test]
    fn temperatura_da_cpu_pega_o_pacote() {
        let h = [
            hw("acpitz", Some(30_000)),
            hw("coretemp", Some(47_000)),
            hw("k10temp", Some(60_000)),
        ];
        assert_eq!(temperatura_cpu(&h), Some(47.0));
        assert_eq!(temperatura_cpu(&[hw("coretemp", None)]), None);
        assert_eq!(temperatura_cpu(&[hw("coretemp", Some(300_000))]), None);
        assert_eq!(temperatura_cpu(&[]), None);
    }

    #[test]
    fn ventoinhas_de_uma_fonte_por_prioridade() {
        let com = |n: &str, v: &[u32]| Hwmon {
            nome: n.into(),
            ventoinhas: v.to_vec(),
            ..Hwmon::default()
        };
        let h = [
            com("outro", &[100]),
            com("dell_smm", &[2400, 2300]),
            com("alienware_wmi", &[2500, 2450]),
        ];
        assert_eq!(ventoinhas(&h), Some(vec![2500, 2450]));
        assert_eq!(ventoinhas(&h[..2]), Some(vec![2400, 2300]));
        assert_eq!(ventoinhas(&h[..1]), Some(vec![100]));
        assert_eq!(ventoinhas(&[hw("coretemp", None)]), None);
    }

    #[test]
    fn temperatura_do_disco_por_ancestralidade() {
        let hw = |nome: &str, dev: &str, t: i64| Hwmon {
            nome: nome.into(),
            temp1_mc: Some(t),
            dispositivo: Some(dev.into()),
            ..Hwmon::default()
        };
        let pci = "/sys/devices/pci0000:00/0000:00:1d.0/0000:3d:00.0";
        let h = [
            // `device` aponta para o controlador (forma comum)...
            hw("nvme", &format!("{pci}/nvme/nvme1"), 41_000),
            hw("nvme", &format!("{pci}/nvme/nvme0"), 36_850),
            // ...ou para a função PCI (outra forma, vista em kernels diferentes).
            hw(
                "nvme",
                "/sys/devices/pci0000:00/0000:00:1c.0/0000:05:00.0",
                44_000,
            ),
            hw(
                "drivetemp",
                "/sys/devices/pci0000:00/0000:00:17.0/ata1/host0/target0:0:0/0:0:0:0",
                33_000,
            ),
        ];
        let d = |c: &str| format!("{pci}/nvme/{c}");
        assert_eq!(
            temperatura_disco(&h, &format!("{}/nvme0n1", d("nvme0"))),
            Some(36.85)
        );
        assert_eq!(
            temperatura_disco(&h, &format!("{}/nvme1n1", d("nvme1"))),
            Some(41.0)
        );
        assert_eq!(
            temperatura_disco(
                &h,
                "/sys/devices/pci0000:00/0000:00:1c.0/0000:05:00.0/nvme/nvme2/nvme2n1"
            ),
            Some(44.0)
        );
        assert_eq!(
            temperatura_disco(
                &h,
                "/sys/devices/pci0000:00/0000:00:17.0/ata1/host0/target0:0:0/0:0:0:0/block/sda"
            ),
            Some(33.0)
        );
        // `nvme1` não é ancestral de `nvme10n1`; disco sem hwmon fica sem leitura.
        assert_eq!(
            temperatura_disco(&h, &format!("{pci}/nvme/nvme10/nvme10n1")),
            None
        );
        assert_eq!(
            temperatura_disco(&h, "/sys/devices/virtual/block/dm-0"),
            None
        );
    }

    #[test]
    fn pci_endereco_e_classe() {
        let e = endereco_pci("0000:01:00.0").unwrap();
        assert_eq!((e.bus, e.dispositivo, e.funcao), (1, 0, 0));
        let e = endereco_pci("0000:3d:1f.7").unwrap();
        assert_eq!((e.bus, e.dispositivo, e.funcao), (0x3d, 0x1f, 7));
        assert_eq!(endereco_pci("lixo"), None);
        let classe =
            hex_do_sysfs(include_str!("../tests/fixtures/linux/pci_class_vga.txt")).unwrap();
        assert!(classe_e_video(classe));
        assert!(classe_e_video(0x038000));
        assert!(!classe_e_video(0x060400));
        assert_eq!(hex_do_sysfs("0x10de\n"), Some(0x10de));
        assert_eq!(hex_do_sysfs("10de"), None);
    }

    #[test]
    fn stat_de_processo_com_comm_comum_e_com_parenteses() {
        let p = proc_stat(include_str!("../tests/fixtures/linux/pid_stat.txt")).unwrap();
        assert_eq!(p.comm, "python3");
        assert_eq!((p.utime, p.stime, p.inicio), (1500, 250, 9_876_543));
        let q = proc_stat(include_str!(
            "../tests/fixtures/linux/pid_stat_parenteses.txt"
        ))
        .unwrap();
        assert_eq!(q.comm, "my (weird) name");
        assert_eq!((q.utime, q.stime, q.inicio), (40, 10, 111));
        assert_eq!(proc_stat("1 sem parenteses"), None);
        assert_eq!(proc_stat("1 (x) S 1 2"), None);
    }

    #[test]
    fn uso_de_processo_em_pontos_de_um_nucleo() {
        let mut a = proc_stat(include_str!("../tests/fixtures/linux/pid_stat.txt")).unwrap();
        let mut d = a.clone();
        a.utime = 1000;
        a.stime = 0;
        d.utime = 1150;
        d.stime = 50;
        // 200 ticks em 2 s a 100 Hz: 1 núcleo.
        assert_eq!(uso_processo_ticks(&a, &d, 2.0, 100.0), Some(100.0));
        d.inicio += 1;
        assert_eq!(uso_processo_ticks(&a, &d, 2.0, 100.0), None);
        d.inicio = a.inicio;
        d.utime = 10;
        assert_eq!(uso_processo_ticks(&a, &d, 2.0, 100.0), None);
    }

    #[test]
    fn rss_em_mib() {
        assert_eq!(rss_mb("1000 256 10 1 0 5 0\n", 4096), Some(1.0));
        assert_eq!(rss_mb("1000\n", 4096), None);
    }

    #[test]
    fn cmd_sem_caminho_pessoal() {
        let c = cmd_saneado(
            b"/home/fulano/.local/bin/python3\0/home/fulano/app/coletor.py\0--x\0/home/outra/y",
            Some("/home/fulano"),
        );
        assert_eq!(c, "~/.local/bin/python3 ~/app/coletor.py --x ~/y");
        assert!(!c.contains("fulano") && !c.contains("outra"));
        // Prefixo de outro usuário não vaza o resto do nome; o fim da linha também troca.
        let c = cmd_saneado(b"/home/carlosb/x\0/home/carlos", Some("/home/carlos"));
        assert_eq!(c, "~/x ~");
        let c = cmd_saneado(b"/root/x\0/rootx", Some("/root"));
        assert_eq!(c, "~/x /rootx");
        let mac = cmd_saneado(b"/Users/beltrano/bin/x\0a", None);
        assert_eq!(mac, "~/bin/x a");
        // Sem pasta pessoal, o texto fica como está; controles somem; o corte é 120.
        assert_eq!(cmd_saneado(b"/usr/bin/top\0-b\n", None), "/usr/bin/top -b");
        let longo = vec![b'a'; 300];
        assert_eq!(cmd_saneado(&longo, None).chars().count(), 120);
        assert_eq!(cmd_saneado(b"/home/\0x", None), "/home/ x");
    }

    #[test]
    fn nome_do_processo_regras() {
        assert_eq!(
            nome_do_processo(
                "2.1.319",
                b"/home/u/.local/share/claude/versions/2.1.319\0--x"
            ),
            "claude"
        );
        assert_eq!(
            nome_do_processo("python3", b"/usr/bin/python3\0coletor.py"),
            "python3"
        );
        // `comm` cortado em 15 caracteres: vale o nome base do argv[0].
        assert_eq!(
            nome_do_processo("systemd-resolve", b"/usr/lib/systemd/systemd-resolved\0"),
            "systemd-resolved"
        );
        assert_eq!(nome_do_processo("kworker/0:1", b""), "kworker/0:1");
        assert_eq!(nome_do_processo("node", b"node /app/x.js\0"), "node");
    }
}
