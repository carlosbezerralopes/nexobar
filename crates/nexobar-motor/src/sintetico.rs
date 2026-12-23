//! Sensores e provedores sintéticos: dados fictícios e determinísticos, sem tocar em hardware,
//! em CLI de IA nem na rede. Servem ao `nexobar servico --sintetico` e aos testes.
//!
//! Os valores só variam com a ordem das chamadas, nunca com a hora. Os nomes, os endereços
//! PCI e os e-mails são inventados (`example.com`, RFC 2606).

use crate::provedor::{ContaAlvo, Falha, LeituraIa, Provedor};
use crate::sensores::{Leitura, Sensores};
use nexobar_contrato::Servico;
use nexobar_contrato::atual::{Cpu, Disco, Gpu, GpuItem, Ram, Ssd, TopCpu};
use nexobar_contrato::conta::{chave_conta, id_conta_claude, mascarar_email};
use nexobar_contrato::ia::Janela;
use nexobar_contrato::medida::Medida;
use nexobar_contrato::nulavel::Nulavel;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Sensores fictícios: duas GPUs (uma integrada sem temperatura, com `motivo`, e uma dedicada,
/// as duas com `pci`), um disco, ventoinha e processos.
#[derive(Debug, Default)]
pub struct SensoresSinteticos {
    leituras: i64,
}

impl SensoresSinteticos {
    /// Sensores no início da sequência.
    pub fn novo() -> Self {
        Self::default()
    }
}

fn m(v: f64) -> Nulavel<Medida> {
    Nulavel::Valor(Medida(v))
}

fn t(s: &str) -> Nulavel<String> {
    Nulavel::Valor(s.to_string())
}

impl Sensores for SensoresSinteticos {
    fn ler(&mut self) -> Leitura {
        let n = self.leituras;
        self.leituras += 1;
        let uso = (10 + n * 7 % 40) as f64;
        let gpu_dedicada = GpuItem {
            id: "gpu:1".into(),
            pci: t("10de:2684@01:00.0"),
            nome: t("GPU Sintetica"),
            uso: m(7.0),
            temp: m(48.0),
            temp_media: m(46.0),
            vram_mb: m(2100.0),
            vram_total_mb: m(24564.0),
            ..GpuItem::default()
        };
        Leitura {
            cpu: Nulavel::Valor(Cpu {
                nome: t("CPU Sintetica"),
                uso: m(uso),
                temp: m(54.0),
                load1: Nulavel::Nulo,
                ..Cpu::default()
            }),
            ram: Nulavel::Valor(Ram {
                usada_gb: m(21.4),
                total_gb: m(64.0),
                instalada_gb: m(64.0),
                swap_gb: Nulavel::Nulo,
                ..Ram::default()
            }),
            ssd: Nulavel::Valor(Ssd {
                ativo: m(3.0),
                leitura_bs: m(120_000.0),
                escrita_bs: m(800_000.0),
                livre_gb: m(140.0),
                temp: m(41.0),
                ..Ssd::default()
            }),
            gpu: Nulavel::Valor(Gpu::de_item(&gpu_dedicada)),
            gpus: Some(vec![
                GpuItem {
                    id: "gpu:0".into(),
                    pci: t("8086:a780@00:02.0"),
                    nome: t("GPU Integrada Sintetica"),
                    uso: m(3.0),
                    temp: Nulavel::Nulo,
                    motivo: t("sensor de temperatura indisponivel"),
                    vram_mb: m(310.0),
                    vram_total_mb: m(2048.0),
                    ..GpuItem::default()
                },
                gpu_dedicada,
            ]),
            discos: Some(vec![Disco {
                id: "disk:0".into(),
                nome: t("C:"),
                tipo: t("ssd"),
                ativo: m(3.0),
                leitura_bs: m(120_000.0),
                escrita_bs: m(800_000.0),
                livre_gb: m(140.0),
                ..Disco::default()
            }]),
            ventoinhas_rpm: Nulavel::Valor(vec![Medida(1200.0)]),
            top_cpu: Nulavel::Valor(vec![TopCpu {
                pid: Nulavel::Valor(4242),
                cpu: Some(Medida(uso / 2.0)),
                ram_mb: Some(Medida(512.0)),
                nome: Some("exemplo".into()),
                cmd: Some("exemplo --servidor".into()),
                ..TopCpu::default()
            }]),
            uptime_s: Nulavel::Valor(86_400 + n),
            claude_sessoes: Nulavel::Valor(1),
            volumes: None,
        }
    }
}

/// Cliente de IA fictício: toda consulta dá certo, com janelas fixas e conta com e-mail
/// mascarado. Conta as consultas.
#[derive(Debug)]
pub struct ProvedorSintetico {
    cliente: &'static str,
    contas: Vec<ContaAlvo>,
    chamadas: Arc<AtomicUsize>,
}

impl ProvedorSintetico {
    /// Provedor de `cliente` com as `contas` dadas.
    pub fn novo(cliente: &'static str, contas: Vec<ContaAlvo>) -> Self {
        Self {
            cliente,
            contas,
            chamadas: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// Claude com duas contas (a principal e uma `claude:<hash8>`).
    pub fn claude() -> Self {
        let segunda = id_conta_claude("sintetico/claude-trabalho");
        Self::novo(
            "claude",
            vec![
                ContaAlvo {
                    id: "claude".into(),
                    rotulo: Some("Claude".into()),
                    principal: true,
                },
                ContaAlvo {
                    id: segunda,
                    rotulo: Some("Claude 2".into()),
                    principal: false,
                },
            ],
        )
    }

    /// Codex com uma conta.
    pub fn codex() -> Self {
        Self::novo(
            "codex",
            vec![ContaAlvo {
                id: "codex".into(),
                rotulo: Some("Codex".into()),
                principal: true,
            }],
        )
    }

    /// Quantas consultas este provedor recebeu. Os clones do contador veem o mesmo valor.
    pub fn chamadas(&self) -> Arc<AtomicUsize> {
        Arc::clone(&self.chamadas)
    }
}

/// O conjunto que o `nexobar servico --sintetico` usa: Claude com duas contas e Codex.
pub fn provedores_sinteticos() -> Vec<Arc<dyn Provedor>> {
    vec![
        Arc::new(ProvedorSintetico::claude()),
        Arc::new(ProvedorSintetico::codex()),
    ]
}

impl Provedor for ProvedorSintetico {
    fn cliente(&self) -> &str {
        self.cliente
    }

    fn contas(&self, _cfg: &Servico) -> Vec<ContaAlvo> {
        self.contas.clone()
    }

    fn consultar(&self, conta: &ContaAlvo, agora: i64) -> Result<LeituraIa, Falha> {
        self.chamadas.fetch_add(1, Ordering::SeqCst);
        let (chave, email) = if self.cliente == "claude" {
            let uuid = format!("uuid-sintetico-{}", conta.id);
            (
                Some(chave_conta(Some(&uuid), None, None)),
                mascarar_email(&format!("{}@example.com", conta.id.replace(':', "."))),
            )
        } else {
            (None, None)
        };
        Ok(LeituraIa {
            chave,
            conta: email,
            plano: Some("Max".into()),
            origem: Some("sintetico".into()),
            janelas: vec![
                Janela {
                    id: "session".into(),
                    nome: Nulavel::Valor("Sessão".into()),
                    uso: m(42.0),
                    reset: Nulavel::Valor(agora + 3 * 3600),
                    ..Janela::default()
                },
                Janela {
                    id: "weekly".into(),
                    nome: Nulavel::Valor("Semana".into()),
                    uso: m(61.0),
                    reset: Nulavel::Valor(agora + 3 * 86_400),
                    ..Janela::default()
                },
            ],
        })
    }
}
