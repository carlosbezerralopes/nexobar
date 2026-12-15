//! Protocolo do pipe `NexoBar.Sensors.v1`: o serviço elevado publica a temperatura da CPU e dos
//! discos em JSON. Código puro; a leitura do canal fica em `windows::pipe`. As regras são as de
//! `SensorProtocol.Parse` do app C# (`windows/core/SensorProtocol.cs`).

use crate::disco::temperatura_valida;
use serde::Deserialize;

/// Nome do canal que o serviço serve.
pub const NOME_CANAL: &str = "NexoBar.Sensors.v1";
/// Nome do serviço no Gerenciador de Controle de Serviços.
pub const NOME_SERVICO: &str = "NexoBarSensors";
/// Executável do serviço, relativo à pasta de programas. O servidor do pipe tem de rodar esse binário.
pub const EXECUTAVEL_RELATIVO: &str = r"NexoBar\Sensores\NexoBar.Sensors.exe";
/// Tamanho máximo de uma amostra, em bytes.
pub const TAMANHO_MAXIMO: usize = 64 * 1024;
/// Idade máxima de uma amostra, em ms, nos dois sentidos (passado e futuro).
pub const IDADE_MAXIMA_MS: i64 = 15_000;
/// Orçamento total de espera por `ERROR_PIPE_BUSY`, em ms.
pub const ORCAMENTO_ESPERA_MS: u32 = 1_500;

const VERSAO_ESQUEMA: i64 = 1;
const DISCOS_MAXIMOS: usize = 32;
const ESPERA_INICIAL_MS: u32 = 5;
const ESPERA_MAXIMA_MS: u32 = 250;

/// Amostra válida do serviço.
#[derive(Debug, Clone, PartialEq)]
pub struct Amostra {
    /// Temperatura da CPU, se o serviço a enviou dentro da faixa aceita.
    pub temperatura_cpu: Option<f64>,
    /// Temperaturas dos discos, uma por número de disco (o primeiro vence em repetição).
    pub discos: Vec<TemperaturaDisco>,
}

/// Temperatura de um disco físico, pelo `DiskNumber` do serviço.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TemperaturaDisco {
    /// Número do disco físico (`PhysicalDrive<n>`), entre 0 e 255.
    pub numero: u32,
    /// Temperatura, se válida.
    pub temperatura: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Bruto {
    #[serde(default)]
    schema_version: i64,
    captured_at: String,
    cpu_temperature: Option<f64>,
    disks: Option<Vec<BrutoDisco>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct BrutoDisco {
    disk_number: i64,
    temperature: Option<f64>,
}

/// Valida uma amostra bruta. `agora_ms` é a época em milissegundos.
///
/// Recusa a amostra inteira (`None`) se ela for grande demais, de outro esquema, sem lista de
/// discos, com mais de 32 discos, malformada ou com `CapturedAt` a mais de 15 s de `agora_ms`
/// (passado ou futuro). Temperatura fora da faixa só some do campo; não derruba a amostra.
pub fn interpretar(bytes: &[u8], agora_ms: i64) -> Option<Amostra> {
    if bytes.len() > TAMANHO_MAXIMO {
        return None;
    }
    let texto = std::str::from_utf8(bytes).ok()?.trim();
    let bruto: Bruto = serde_json::from_str(texto).ok()?;
    if bruto.schema_version != VERSAO_ESQUEMA {
        return None;
    }
    let discos = bruto.disks?;
    if discos.len() > DISCOS_MAXIMOS {
        return None;
    }
    let capturado = epoch_ms(&bruto.captured_at)?;
    if (agora_ms - capturado).abs() > IDADE_MAXIMA_MS {
        return None;
    }
    let mut vistos: Vec<u32> = Vec::with_capacity(discos.len());
    let mut lista = Vec::with_capacity(discos.len());
    for disco in discos {
        if !(0..256).contains(&disco.disk_number) {
            continue;
        }
        let numero = disco.disk_number as u32;
        if vistos.contains(&numero) {
            continue;
        }
        vistos.push(numero);
        lista.push(TemperaturaDisco {
            numero,
            temperatura: disco.temperature.and_then(temperatura_valida),
        });
    }
    Some(Amostra {
        temperatura_cpu: bruto.cpu_temperature.and_then(temperatura_valida),
        discos: lista,
    })
}

/// Instante RFC 3339 (`AAAA-MM-DDTHH:MM:SS[.fração](Z|±HH:MM)`) em milissegundos desde a época.
/// A fração aceita qualquer número de dígitos; o que passa de milissegundo é descartado.
pub fn epoch_ms(texto: &str) -> Option<i64> {
    let b = texto.as_bytes();
    if b.len() < 20
        || b[4] != b'-'
        || b[7] != b'-'
        || !matches!(b[10], b'T' | b't' | b' ')
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let num = |a: usize, n: usize| -> Option<i64> {
        let s = texto.get(a..a + n)?;
        if s.bytes().all(|c| c.is_ascii_digit()) {
            s.parse().ok()
        } else {
            None
        }
    };
    let (ano, mes, dia) = (num(0, 4)?, num(5, 2)?, num(8, 2)?);
    let (hora, minuto, segundo) = (num(11, 2)?, num(14, 2)?, num(17, 2)?);
    if !(1..=12).contains(&mes)
        || !(1..=dias_no_mes(ano, mes)).contains(&dia)
        || hora > 23
        || minuto > 59
        || segundo > 59
    {
        return None;
    }
    let mut i = 19;
    let mut milissegundos = 0;
    if b.get(i) == Some(&b'.') {
        i += 1;
        let inicio = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == inicio {
            return None;
        }
        for k in 0..3 {
            let digito = if inicio + k < i {
                i64::from(b[inicio + k] - b'0')
            } else {
                0
            };
            milissegundos = milissegundos * 10 + digito;
        }
    }
    let offset_s = match b.get(i).copied() {
        Some(b'Z' | b'z') if i + 1 == b.len() => 0,
        Some(sinal @ (b'+' | b'-')) if i + 6 == b.len() && b[i + 3] == b':' => {
            let (hh, mm) = (num(i + 1, 2)?, num(i + 4, 2)?);
            if hh > 23 || mm > 59 {
                return None;
            }
            let total = hh * 3600 + mm * 60;
            if sinal == b'-' { -total } else { total }
        }
        _ => return None,
    };
    let segundos = dias_desde_epoch(ano, mes, dia) * 86_400 + hora * 3600 + minuto * 60 + segundo;
    Some((segundos - offset_s) * 1000 + milissegundos)
}

/// Espera antes da próxima tentativa, depois de `ERROR_PIPE_BUSY`: 5, 10, 20 … ms, até 250 ms por
/// vez, sem passar do orçamento de [`ORCAMENTO_ESPERA_MS`] somado a `gasto_ms`. `None` quando o
/// orçamento acabou.
pub fn proxima_espera_ms(tentativa: u32, gasto_ms: u32) -> Option<u32> {
    let restante = ORCAMENTO_ESPERA_MS
        .checked_sub(gasto_ms)
        .filter(|r| *r > 0)?;
    let base = (ESPERA_INICIAL_MS << tentativa.min(16)).min(ESPERA_MAXIMA_MS);
    Some(base.min(restante))
}

fn dias_no_mes(ano: i64, mes: i64) -> i64 {
    match mes {
        2 if ano % 4 == 0 && (ano % 100 != 0 || ano % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Dias desde 1970-01-01 (algoritmo de dias a partir de data civil, proleptic gregoriano).
fn dias_desde_epoch(ano: i64, mes: i64, dia: i64) -> i64 {
    let y = if mes <= 2 { ano - 1 } else { ano };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (mes + 9) % 12;
    let doy = (153 * mp + 2) / 5 + dia - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod testes {
    use super::*;

    const AGORA: i64 = 1_800_000_000_000;

    /// Amostra sintética no formato do `System.Text.Json` do serviço.
    fn json(capturado: &str, cpu: &str, discos: &str) -> String {
        format!(
            r#"{{"SchemaVersion":1,"CapturedAt":"{capturado}","CpuTemperature":{cpu},"Disks":{discos},"CpuStatus":null}}"#
        )
    }

    fn capturado_em(delta_ms: i64) -> String {
        // AGORA em RFC 3339 com o mesmo instante base, mais o deslocamento.
        let base = AGORA + delta_ms;
        let seg = base.div_euclid(1000);
        let ms = base.rem_euclid(1000);
        let dias = seg.div_euclid(86_400);
        let resto = seg.rem_euclid(86_400);
        let (ano, mes, dia) = civil(dias);
        format!(
            "{ano:04}-{mes:02}-{dia:02}T{:02}:{:02}:{:02}.{ms:03}0000+00:00",
            resto / 3600,
            resto % 3600 / 60,
            resto % 60
        )
    }

    /// Data civil a partir de dias desde a época (inverso de `dias_desde_epoch`).
    fn civil(dias: i64) -> (i64, i64, i64) {
        let z = dias + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let dia = doy - (153 * mp + 2) / 5 + 1;
        let mes = if mp < 10 { mp + 3 } else { mp - 9 };
        let ano = yoe + era * 400 + i64::from(mes <= 2);
        (ano, mes, dia)
    }

    fn valida(texto: &str) -> Option<Amostra> {
        interpretar(texto.as_bytes(), AGORA)
    }

    #[test]
    fn amostra_valida_vira_temperaturas() {
        let s = json(
            &capturado_em(-1190),
            "49",
            r#"[{"DiskNumber":0,"Name":"Disco de teste","Temperature":35}]"#,
        );
        let a = valida(&s).expect("amostra válida");
        assert_eq!(a.temperatura_cpu, Some(49.0));
        assert_eq!(
            a.discos,
            vec![TemperaturaDisco {
                numero: 0,
                temperatura: Some(35.0)
            }]
        );
    }

    #[test]
    fn idade_de_quinze_segundos_passa_e_quinze_e_um_nao() {
        let passa = json(&capturado_em(-15_000), "40", "[]");
        let velha = json(&capturado_em(-15_001), "40", "[]");
        assert!(valida(&passa).is_some());
        assert!(valida(&velha).is_none());
    }

    #[test]
    fn amostra_do_futuro_tambem_e_descartada() {
        assert!(valida(&json(&capturado_em(15_000), "40", "[]")).is_some());
        assert!(valida(&json(&capturado_em(15_001), "40", "[]")).is_none());
    }

    #[test]
    fn esquema_diferente_de_um_e_recusado() {
        let s = json(&capturado_em(0), "40", "[]")
            .replace("\"SchemaVersion\":1", "\"SchemaVersion\":2");
        assert!(valida(&s).is_none());
    }

    #[test]
    fn lista_de_discos_ausente_ou_grande_demais_e_recusada() {
        assert!(valida(&json(&capturado_em(0), "40", "null")).is_none());
        let muitos: Vec<String> = (0..33)
            .map(|n| format!(r#"{{"DiskNumber":{n}}}"#))
            .collect();
        let s = json(&capturado_em(0), "40", &format!("[{}]", muitos.join(",")));
        assert!(valida(&s).is_none());
    }

    #[test]
    fn temperatura_fora_da_faixa_some_sem_derrubar_a_amostra() {
        let quente = valida(&json(&capturado_em(0), "150", "[]")).expect("amostra");
        assert_eq!(quente.temperatura_cpu, None);
        let fria = valida(&json(&capturado_em(0), "-20", "[]")).expect("amostra");
        assert_eq!(fria.temperatura_cpu, None);
        let limite = valida(&json(&capturado_em(0), "149.9", "[]")).expect("amostra");
        assert_eq!(limite.temperatura_cpu, Some(149.9));
    }

    #[test]
    fn nan_nao_e_json_e_a_amostra_e_recusada() {
        assert!(valida(&json(&capturado_em(0), "NaN", "[]")).is_none());
    }

    #[test]
    fn payload_grande_demais_e_recusado() {
        let mut s = json(&capturado_em(0), "40", "[]");
        s.push_str(&" ".repeat(TAMANHO_MAXIMO));
        assert!(valida(&s).is_none());
    }

    #[test]
    fn disco_repetido_ou_fora_da_faixa_e_descartado() {
        let discos = r#"[{"DiskNumber":0,"Temperature":30},{"DiskNumber":0,"Temperature":99},{"DiskNumber":300},{"DiskNumber":-1},{"DiskNumber":1,"Temperature":null}]"#;
        let a = valida(&json(&capturado_em(0), "40", discos)).expect("amostra");
        assert_eq!(a.discos.len(), 2);
        assert_eq!(
            a.discos[0],
            TemperaturaDisco {
                numero: 0,
                temperatura: Some(30.0)
            }
        );
        assert_eq!(
            a.discos[1],
            TemperaturaDisco {
                numero: 1,
                temperatura: None
            }
        );
    }

    #[test]
    fn data_rfc3339_com_offsets_e_fracao_variavel() {
        assert_eq!(epoch_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(epoch_ms("1970-01-01T01:00:00+01:00"), Some(0));
        assert_eq!(epoch_ms("1969-12-31T21:00:00-03:00"), Some(0));
        assert_eq!(epoch_ms("2000-03-01T00:00:00Z"), Some(951_868_800_000));
        assert_eq!(
            epoch_ms("2000-03-01T00:00:00.1234567+00:00"),
            Some(951_868_800_123)
        );
        assert_eq!(
            epoch_ms("2000-03-01T00:00:00.5+00:00"),
            Some(951_868_800_500)
        );
        assert_eq!(epoch_ms("2000-03-01T00:00:00.123z"), Some(951_868_800_123));
    }

    #[test]
    fn data_malformada_e_recusada() {
        assert_eq!(epoch_ms("2000-03-01T00:00:00"), None);
        assert_eq!(epoch_ms("2000-03-01T00:00:00.+00:00"), None);
        assert_eq!(epoch_ms("2001-02-29T00:00:00Z"), None);
        assert_eq!(epoch_ms("2000-02-29T00:00:00Z"), Some(951_782_400_000));
        assert_eq!(epoch_ms("1900-02-29T00:00:00Z"), None);
        assert_eq!(epoch_ms("2000-03-01T24:00:00Z"), None);
        assert_eq!(epoch_ms("2000-03-01T00:00:00+24:00"), None);
    }

    #[test]
    fn espera_cresce_e_para_no_orcamento() {
        let mut gasto = 0;
        let mut esperas = Vec::new();
        let mut tentativa = 0;
        while let Some(e) = proxima_espera_ms(tentativa, gasto) {
            esperas.push(e);
            gasto += e;
            tentativa += 1;
        }
        assert_eq!(&esperas[..7], &[5, 10, 20, 40, 80, 160, 250]);
        assert_eq!(gasto, ORCAMENTO_ESPERA_MS);
        assert_eq!(*esperas.last().expect("há esperas"), 185);
        assert_eq!(proxima_espera_ms(0, ORCAMENTO_ESPERA_MS), None);
    }
}
