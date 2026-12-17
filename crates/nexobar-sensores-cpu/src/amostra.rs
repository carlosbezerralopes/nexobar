//! Amostra do pipe `NexoBar.Sensors.v1` no formato do `SensorProtocol.Serialize` do C#
//! (`windows/core/SensorProtocol.cs`): chaves em PascalCase e `CapturedAt` com offset. Código puro.

use crate::registradores::temperatura_valida;
use serde::Serialize;

/// Nome do canal.
pub const NOME_CANAL: &str = "NexoBar.Sensors.v1";
/// Nome do serviço no Gerenciador de Controle de Serviços.
pub const NOME_SERVICO: &str = "NexoBarSensors";
/// Máximo de discos aceito pelo leitor.
pub const DISCOS_MAXIMOS: usize = 32;
const NOME_MAXIMO: usize = 64;

/// Temperatura de um disco físico.
#[derive(Debug, Clone, PartialEq)]
pub struct Disco {
    /// `PhysicalDrive<n>`.
    pub numero: u32,
    /// Modelo; vazio vira "Disco <n>".
    pub nome: Option<String>,
    /// °C, se houver.
    pub temperatura: Option<f64>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Saida<'a> {
    schema_version: u32,
    captured_at: String,
    cpu_temperature: Option<f64>,
    disks: Vec<SaidaDisco>,
    cpu_status: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct SaidaDisco {
    disk_number: u32,
    name: String,
    temperature: Option<f64>,
}

/// Serializa uma amostra. `capturado_ms` é a época em milissegundos (UTC).
/// Temperaturas fora da faixa saem `null`; caracteres de controle saem do nome.
pub fn serializar(
    capturado_ms: i64,
    cpu: Option<f64>,
    discos: &[Disco],
    cpu_status: Option<&str>,
) -> String {
    let disks = discos
        .iter()
        .filter(|d| d.numero < 256)
        .take(DISCOS_MAXIMOS)
        .map(|d| SaidaDisco {
            disk_number: d.numero,
            name: nome_seguro(d.nome.as_deref()).unwrap_or_else(|| format!("Disco {}", d.numero)),
            temperature: d.temperatura.and_then(temperatura_valida),
        })
        .collect();
    let saida = Saida {
        schema_version: 1,
        captured_at: rfc3339(capturado_ms),
        cpu_temperature: cpu.and_then(temperatura_valida),
        disks,
        cpu_status,
    };
    // Os tipos acima não têm mapa com chave não textual nem número não finito: não falha.
    serde_json::to_string(&saida).unwrap_or_default()
}

fn nome_seguro(nome: Option<&str>) -> Option<String> {
    let limpo: String = nome?
        .chars()
        .filter(|c| !c.is_control())
        .take(NOME_MAXIMO)
        .collect();
    let limpo = limpo.trim();
    (!limpo.is_empty()).then(|| limpo.to_owned())
}

/// Instante em RFC 3339 com sete casas e offset `+00:00`, como o `DateTimeOffset` do .NET.
pub fn rfc3339(ms: i64) -> String {
    let segundos = ms.div_euclid(1000);
    let fracao = ms.rem_euclid(1000);
    let (ano, mes, dia) = civil(segundos.div_euclid(86_400));
    let resto = segundos.rem_euclid(86_400);
    format!(
        "{ano:04}-{mes:02}-{dia:02}T{:02}:{:02}:{:02}.{fracao:03}0000+00:00",
        resto / 3600,
        resto % 3600 / 60,
        resto % 60
    )
}

/// Data civil a partir de dias desde 1970-01-01 (gregoriano proléptico).
fn civil(dias: i64) -> (i64, i64, i64) {
    let z = dias + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let dia = doy - (153 * mp + 2) / 5 + 1;
    let mes = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(mes <= 2), mes, dia)
}

#[cfg(test)]
mod testes {
    use super::*;

    /// Amostra dourada: o mesmo texto é conferido pelo `SensorProtocol.Parse` do C#
    /// (`windows/tests/Program.cs`, "Rust sensor helper golden sample").
    const DOURADA: &str = r#"{"SchemaVersion":1,"CapturedAt":"2026-12-15T12:00:00.5000000+00:00","CpuTemperature":47.0,"Disks":[{"DiskNumber":0,"Name":"Samsung SSD 9100 PRO 2TB","Temperature":32.0},{"DiskNumber":1,"Name":"Disco 1","Temperature":null}],"CpuStatus":null}"#;
    const DOURADA_MS: i64 = 1_797_336_000_500;

    #[test]
    fn amostra_dourada() {
        let s = serializar(
            DOURADA_MS,
            Some(47.0),
            &[
                Disco {
                    numero: 0,
                    nome: Some("Samsung SSD 9100 PRO 2TB".into()),
                    temperatura: Some(32.0),
                },
                Disco {
                    numero: 1,
                    nome: None,
                    temperatura: None,
                },
            ],
            None,
        );
        assert_eq!(s, DOURADA);
        let a = nexobar_sensores::protocolo::interpretar(s.as_bytes(), DOURADA_MS + 14_000)
            .expect("o leitor do núcleo aceita");
        assert_eq!(a.temperatura_cpu, Some(47.0));
        assert_eq!(a.discos.len(), 2);
        assert_eq!(a.discos[0].temperatura, Some(32.0));
    }

    #[test]
    fn rfc3339_em_datas_conhecidas() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00.0000000+00:00");
        assert_eq!(
            rfc3339(951_782_400_123),
            "2000-02-29T00:00:00.1230000+00:00"
        );
        assert_eq!(
            rfc3339(1_797_336_000_500),
            "2026-12-15T12:00:00.5000000+00:00"
        );
    }

    #[test]
    fn nome_vazio_ou_com_controle() {
        let s = serializar(
            0,
            None,
            &[
                Disco {
                    numero: 3,
                    nome: Some("\u{7}\t ".into()),
                    temperatura: None,
                },
                Disco {
                    numero: 4,
                    nome: Some(format!("A\u{1b}{}", "x".repeat(100))),
                    temperatura: Some(150.0),
                },
            ],
            Some("indisponível: leitor sem elevação"),
        );
        assert!(
            s.contains(r#"{"DiskNumber":3,"Name":"Disco 3","Temperature":null}"#),
            "{s}"
        );
        assert!(
            s.contains(&format!(
                r#""Name":"A{}","Temperature":null"#,
                "x".repeat(63)
            )),
            "{s}"
        );
        assert!(
            s.ends_with(r#""CpuStatus":"indisponível: leitor sem elevação"}"#),
            "{s}"
        );
    }
}
