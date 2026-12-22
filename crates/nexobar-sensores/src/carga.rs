//! Carga média estimada de 1 minuto (`cpu.load1`) para o sistema sem load average nativo (Windows).
//!
//! O kernel do Linux soma, a cada 5 s, as tarefas em execução, as prontas para executar e as em
//! espera não interrompível, e aplica `carga = carga * e + n * (1 - e)` com `e = exp(-5/60)`. O
//! Windows não guarda essa média. A estimativa usa o que ele informa sem elevação: as threads em
//! execução (uso da CPU × processadores lógicos) mais a fila do processador (threads prontas à
//! espera de CPU). Não conta as threads em espera de E/S, que o Linux inclui. O número é um
//! equivalente, não a mesma medida: serve para comparar o peso de uma máquina com ela mesma.
//!
//! Este módulo é código puro e roda em qualquer sistema; a leitura da fila e dos processadores
//! fica em `windows`.

use nexobar_contrato::medida::Medida;
use nexobar_contrato::nulavel::Nulavel;

/// Janela da média, em segundos: a de 1 minuto do load average.
pub const JANELA_S: f64 = 60.0;

/// Sem amostra por mais tempo que isso (suspensão, sensor fora do ar), a média perde o sentido e
/// recomeça: o valor volta a `null` até a próxima amostra.
pub const LACUNA_MAXIMA_S: f64 = 300.0;

/// Média móvel exponencial da carga, com o fator calculado pelo intervalo real entre amostras
/// (`exp(-dt/60)`). Com `dt` de 5 s, é a do kernel do Linux; com outra cadência (`maquina_s` de 2
/// a 15) ou um tique atrasado, a janela continua de 1 minuto.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MediaCarga {
    /// Valor da média e instante (em segundos) da amostra que o produziu.
    estado: Option<(f64, f64)>,
}

impl MediaCarga {
    /// Média sem amostra: `valor` é `None`.
    pub fn nova() -> Self {
        Self::default()
    }

    /// Valor atual da média, `None` até a primeira amostra.
    pub fn valor(&self) -> Option<f64> {
        self.estado.map(|(v, _)| v)
    }

    /// Descarta a média: o próximo valor volta a ser a primeira amostra.
    pub fn reiniciar(&mut self) {
        self.estado = None;
    }

    /// Registra a amostra do instante `agora_s` (relógio monotônico, em segundos) e devolve a
    /// média. `amostra` `None` marca um tique sem leitura: a média fica como está, até
    /// [`LACUNA_MAXIMA_S`].
    ///
    /// - A primeira amostra vira a própria média, sem partir de zero.
    /// - Amostra negativa ou não finita, e instante que não avançou, são ignorados.
    /// - O fator vale `exp(-dt/60)`, com `dt` desde a última amostra aceita.
    pub fn atualizar(&mut self, agora_s: f64, amostra: Option<f64>) -> Option<f64> {
        if !agora_s.is_finite() {
            return self.valor();
        }
        if let Some((_, quando)) = self.estado
            && agora_s - quando > LACUNA_MAXIMA_S
        {
            self.estado = None;
        }
        let Some(a) = amostra.filter(|a| a.is_finite() && *a >= 0.0) else {
            return self.valor();
        };
        match self.estado {
            None => self.estado = Some((a, agora_s)),
            Some((media, quando)) => {
                let dt = agora_s - quando;
                if dt > 0.0 {
                    let fator = (-dt / JANELA_S).exp();
                    self.estado = Some((a + (media - a) * fator, agora_s));
                }
            }
        }
        self.valor()
    }
}

/// Carga instantânea: threads em execução (`uso_pct` de 0 a 100 sobre `logicos` processadores)
/// mais a fila do processador. `None` com entrada inválida (uso fora de 0 a 100, fila negativa,
/// valor não finito ou nenhum processador).
pub fn carga_instantanea(uso_pct: f64, logicos: u32, fila: f64) -> Option<f64> {
    let valido = uso_pct.is_finite()
        && (0.0..=100.0).contains(&uso_pct)
        && fila.is_finite()
        && fila >= 0.0
        && logicos > 0;
    valido.then(|| uso_pct / 100.0 * f64::from(logicos) + fila)
}

/// Duas casas decimais, como o `load1` do Linux e do macOS.
pub fn duas_casas(v: f64) -> Nulavel<Medida> {
    Nulavel::Valor(Medida((v * 100.0).round() / 100.0))
}

#[cfg(test)]
mod testes {
    use super::*;

    fn quase(a: Option<f64>, b: f64) {
        let a = a.expect("com valor");
        assert!((a - b).abs() < 1e-9, "{a} != {b}");
    }

    #[test]
    fn sem_amostra_nao_ha_valor() {
        let mut m = MediaCarga::nova();
        assert_eq!(m.valor(), None);
        assert_eq!(m.atualizar(0.0, None), None);
        assert_eq!(m.atualizar(5.0, None), None);
    }

    #[test]
    fn primeira_amostra_vira_a_media() {
        let mut m = MediaCarga::nova();
        assert_eq!(m.atualizar(100.0, Some(3.0)), Some(3.0));
        assert_eq!(m.valor(), Some(3.0));
    }

    #[test]
    fn entrada_constante_decai_como_o_kernel() {
        // Semente 2, entrada 0, 12 passos de 5 s (60 s): 2 * e^-1.
        let mut m = MediaCarga::nova();
        m.atualizar(0.0, Some(2.0));
        let mut v = None;
        for i in 1..=12 {
            v = m.atualizar(f64::from(i) * 5.0, Some(0.0));
        }
        quase(v, 2.0 * (-1.0f64).exp());
        assert!((v.unwrap() - 0.7357588823).abs() < 1e-9);
    }

    #[test]
    fn passo_a_passo_confere_com_a_recorrencia_do_kernel() {
        // Sequência conhecida: carga = carga * e + n * (1 - e), com e = exp(-5/60).
        let e = (-5.0f64 / 60.0).exp();
        let entradas = [4.0, 4.0, 0.5, 8.0, 0.0, 0.0, 1.5];
        let mut m = MediaCarga::nova();
        let mut esperado = entradas[0];
        assert_eq!(m.atualizar(0.0, Some(entradas[0])), Some(esperado));
        for (i, n) in entradas.iter().enumerate().skip(1) {
            esperado = esperado * e + n * (1.0 - e);
            quase(m.atualizar(i as f64 * 5.0, Some(*n)), esperado);
        }
    }

    #[test]
    fn resposta_ao_degrau_chega_a_63_por_cento_em_um_minuto() {
        let mut m = MediaCarga::nova();
        m.atualizar(0.0, Some(0.0));
        let mut v = None;
        for i in 1..=12 {
            v = m.atualizar(f64::from(i) * 5.0, Some(32.0));
        }
        quase(v, 32.0 * (1.0 - (-1.0f64).exp()));
    }

    #[test]
    fn o_intervalo_real_define_o_fator() {
        // Dois passos de 2,5 s dão o mesmo que um de 5 s, e 15 s não valem 5 s.
        let mut a = MediaCarga::nova();
        a.atualizar(0.0, Some(2.0));
        a.atualizar(2.5, Some(6.0));
        let a = a.atualizar(5.0, Some(6.0));
        let mut b = MediaCarga::nova();
        b.atualizar(0.0, Some(2.0));
        let b = b.atualizar(5.0, Some(6.0));
        quase(a, b.unwrap());
        let mut c = MediaCarga::nova();
        c.atualizar(0.0, Some(2.0));
        let c = c.atualizar(15.0, Some(6.0)).unwrap();
        assert!(c > b.unwrap(), "{c} deveria andar mais que {b:?}");
        quase(Some(c), 6.0 + (2.0 - 6.0) * (-15.0f64 / 60.0).exp());
    }

    #[test]
    fn tique_sem_leitura_segura_o_valor_e_o_proximo_usa_o_intervalo_inteiro() {
        let mut a = MediaCarga::nova();
        a.atualizar(0.0, Some(2.0));
        assert_eq!(a.atualizar(5.0, None), Some(2.0));
        let a = a.atualizar(10.0, Some(6.0));
        let mut b = MediaCarga::nova();
        b.atualizar(0.0, Some(2.0));
        quase(a, b.atualizar(10.0, Some(6.0)).unwrap());
    }

    #[test]
    fn lacuna_longa_volta_a_null_e_recomeca_da_proxima_amostra() {
        let mut m = MediaCarga::nova();
        m.atualizar(0.0, Some(9.0));
        assert_eq!(m.atualizar(LACUNA_MAXIMA_S, None), Some(9.0));
        assert_eq!(m.atualizar(LACUNA_MAXIMA_S + 1.0, None), None);
        assert_eq!(m.valor(), None);
        assert_eq!(m.atualizar(LACUNA_MAXIMA_S + 6.0, Some(1.0)), Some(1.0));
        // Amostra depois da lacuna também recomeça: não mistura com o valor antigo.
        let mut n = MediaCarga::nova();
        n.atualizar(0.0, Some(9.0));
        assert_eq!(n.atualizar(LACUNA_MAXIMA_S + 1.0, Some(1.0)), Some(1.0));
    }

    #[test]
    fn reinicio_descarta_a_media() {
        let mut m = MediaCarga::nova();
        m.atualizar(0.0, Some(5.0));
        m.reiniciar();
        assert_eq!(m.valor(), None);
        assert_eq!(m.atualizar(5.0, Some(1.0)), Some(1.0));
    }

    #[test]
    fn amostra_invalida_e_instante_parado_sao_ignorados() {
        let mut m = MediaCarga::nova();
        assert_eq!(m.atualizar(0.0, Some(f64::NAN)), None);
        assert_eq!(m.atualizar(0.0, Some(-1.0)), None);
        assert_eq!(m.atualizar(f64::NAN, Some(1.0)), None);
        m.atualizar(10.0, Some(2.0));
        assert_eq!(m.atualizar(15.0, Some(f64::INFINITY)), Some(2.0));
        assert_eq!(m.atualizar(15.0, Some(-0.5)), Some(2.0));
        // Mesmo instante e relógio que recuou não mexem na média.
        assert_eq!(m.atualizar(10.0, Some(50.0)), Some(2.0));
        assert_eq!(m.atualizar(9.0, Some(50.0)), Some(2.0));
        // Depois do ruído, o intervalo ainda conta da última amostra aceita.
        quase(
            m.atualizar(20.0, Some(4.0)),
            4.0 + (2.0 - 4.0) * (-10.0f64 / 60.0).exp(),
        );
    }

    #[test]
    fn carga_instantanea_soma_execucao_e_fila() {
        assert_eq!(carga_instantanea(50.0, 24, 2.0), Some(14.0));
        assert_eq!(carga_instantanea(0.0, 24, 0.0), Some(0.0));
        assert_eq!(carga_instantanea(100.0, 8, 3.0), Some(11.0));
        assert_eq!(carga_instantanea(12.5, 8, 0.0), Some(1.0));
    }

    #[test]
    fn carga_instantanea_recusa_entrada_invalida() {
        assert_eq!(carga_instantanea(50.0, 0, 1.0), None);
        assert_eq!(carga_instantanea(-1.0, 8, 1.0), None);
        assert_eq!(carga_instantanea(101.0, 8, 1.0), None);
        assert_eq!(carga_instantanea(50.0, 8, -1.0), None);
        assert_eq!(carga_instantanea(f64::NAN, 8, 1.0), None);
        assert_eq!(carga_instantanea(50.0, 8, f64::INFINITY), None);
    }

    #[test]
    fn duas_casas_arredonda() {
        assert_eq!(duas_casas(1.2349).valor().unwrap().0, 1.23);
        assert_eq!(duas_casas(1.235).valor().unwrap().0, 1.24);
        assert_eq!(duas_casas(0.0).valor().unwrap().0, 0.0);
    }
}
