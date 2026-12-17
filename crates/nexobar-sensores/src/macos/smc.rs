//! AppleSMC: o ABI de 80 bytes, os tipos numéricos e a leitura de chaves, sem tocar no sistema.
//!
//! Porta de `HardwareSensors.swift` (`ReadOnlySMC`, `SMCMessage`, `HardwareSensorDecoding`). O
//! layout da mensagem, os comandos 5 e 9 e os tipos `flt ` e `sp78` são adaptados do Stats
//! (MIT, revisão `5de11712ca182d134e28c2db0b543dca0c17a407`; `docs/HARDWARE-NOTICES.md`). O
//! código aqui só lê: não há comando de escrita nem controle de ventoinha.
//!
//! A chamada ao driver (`IOConnectCallStructMethod`) fica em `sys`, por trás de
//! [`TransporteSmc`]. Com isso a lógica de leitura roda em qualquer sistema contra respostas
//! gravadas ([`Reproducao`]), e o macOS só troca o transporte.

use std::collections::HashMap;

use super::chaves::{self, CHAVES_VENTOINHA};

/// Tamanho do `SMCKeyData_t` em bytes.
pub const TAMANHO: usize = 80;
/// Seletor de `IOConnectCallStructMethod` (`kSMCHandleYPCEvent`).
pub const SELETOR: u32 = 2;
/// Comando: ler os bytes da chave.
pub const COMANDO_LER_BYTES: u8 = 5;
/// Comando: ler tamanho e tipo da chave.
pub const COMANDO_LER_INFO: u8 = 9;
/// `resultado` de sucesso.
pub const RESULTADO_OK: u8 = 0;
/// `resultado` de chave inexistente (firmware); não é falha de leitura.
pub const RESULTADO_SEM_CHAVE: u8 = 0x84;

/// Deslocamento de `chave` na mensagem.
pub const DESLOC_CHAVE: usize = 0;
/// Deslocamento de `info.tamanho`.
pub const DESLOC_INFO: usize = 28;
/// Deslocamento de `resultado`.
pub const DESLOC_RESULTADO: usize = 40;
/// Deslocamento de `comando`.
pub const DESLOC_COMANDO: usize = 42;
/// Deslocamento de `bytes`.
pub const DESLOC_BYTES: usize = 48;

/// Versão do firmware (sem uso na leitura).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Versao {
    /// Número maior.
    pub maior: u8,
    /// Número menor.
    pub menor: u8,
    /// Compilação.
    pub compilacao: u8,
    /// Reservado.
    pub reservado: u8,
    /// Lançamento.
    pub lancamento: u16,
}

/// Limites de potência (sem uso na leitura).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Limites {
    /// Versão do bloco.
    pub versao: u16,
    /// Tamanho do bloco.
    pub tamanho: u16,
    /// Limite da CPU.
    pub cpu: u32,
    /// Limite da GPU.
    pub gpu: u32,
    /// Limite da memória.
    pub memoria: u32,
}

/// Tamanho, tipo e atributos de uma chave.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InfoChave {
    /// Bytes do valor.
    pub tamanho: u32,
    /// Código de quatro letras do tipo (`flt `, `sp78`...), big-endian.
    pub tipo: u32,
    /// Atributos.
    pub atributos: u8,
}

/// `SMCKeyData_t`: a mensagem trocada com o AppleSMC. O `repr(C)` reproduz o layout em C, com
/// o preenchimento dentro de [`InfoChave`] (o Swift o declara como o campo `padding`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mensagem {
    /// Código da chave: quatro letras ASCII, big-endian.
    pub chave: u32,
    /// Versão.
    pub versao: Versao,
    /// Limites.
    pub limites: Limites,
    /// Informação da chave.
    pub info: InfoChave,
    /// Resultado do firmware.
    pub resultado: u8,
    /// Estado.
    pub status: u8,
    /// Comando.
    pub comando: u8,
    /// Índice.
    pub indice: u32,
    /// Valor.
    pub bytes: [u8; 32],
}

const _: () = assert!(size_of::<Mensagem>() == TAMANHO);

impl Mensagem {
    /// A mensagem de um comando sobre uma chave. Para ler os bytes, o chamador informa o
    /// `tamanho` que o comando 9 devolveu.
    pub fn pedido(chave: u32, comando: u8, tamanho: u32) -> Self {
        Self {
            chave,
            comando,
            info: InfoChave {
                tamanho,
                ..InfoChave::default()
            },
            ..Self::default()
        }
    }

    /// Os 80 bytes como o driver os vê (little-endian, tanto em Intel como em Apple Silicon).
    /// Só os campos que a leitura usa vão para os bytes; o preenchimento fica zerado.
    pub fn para_bytes(&self) -> [u8; TAMANHO] {
        let mut b = [0u8; TAMANHO];
        b[DESLOC_CHAVE..DESLOC_CHAVE + 4].copy_from_slice(&self.chave.to_le_bytes());
        b[DESLOC_INFO..DESLOC_INFO + 4].copy_from_slice(&self.info.tamanho.to_le_bytes());
        b[DESLOC_INFO + 4..DESLOC_INFO + 8].copy_from_slice(&self.info.tipo.to_le_bytes());
        b[DESLOC_INFO + 8] = self.info.atributos;
        b[DESLOC_RESULTADO] = self.resultado;
        b[DESLOC_RESULTADO + 1] = self.status;
        b[DESLOC_COMANDO] = self.comando;
        b[DESLOC_BYTES..].copy_from_slice(&self.bytes);
        b
    }

    /// Inverso de [`Mensagem::para_bytes`], para respostas gravadas.
    pub fn de_bytes(b: &[u8; TAMANHO]) -> Self {
        let u32_em = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let mut bytes = [0u8; 32];
        bytes.copy_from_slice(&b[DESLOC_BYTES..]);
        Self {
            chave: u32_em(DESLOC_CHAVE),
            info: InfoChave {
                tamanho: u32_em(DESLOC_INFO),
                tipo: u32_em(DESLOC_INFO + 4),
                atributos: b[DESLOC_INFO + 8],
            },
            resultado: b[DESLOC_RESULTADO],
            status: b[DESLOC_RESULTADO + 1],
            comando: b[DESLOC_COMANDO],
            bytes,
            ..Self::default()
        }
    }
}

/// Código de uma chave de quatro letras ASCII (big-endian). Outro tamanho não é chave.
pub fn codigo_da_chave(chave: &str) -> Option<u32> {
    let b = chave.as_bytes();
    (b.len() == 4).then(|| b.iter().fold(0u32, |acc, &c| (acc << 8) | u32::from(c)))
}

/// Texto de quatro letras de um código de tipo (`0x666c7420` é `flt `). Byte fora de ASCII
/// invalida o texto, como `String(bytes:encoding: .ascii)` do Swift.
pub fn tipo_em_texto(tipo: u32) -> Option<String> {
    let b = tipo.to_be_bytes();
    b.is_ascii()
        .then(|| b.iter().map(|&c| char::from(c)).collect())
}

/// Valor numérico de uma chave `flt ` (f32 little-endian) ou `sp78` (inteiro de 16 bits com
/// sinal, big-endian, em 1/256). Outro tipo, tamanho errado ou valor não finito não é número.
/// Não filtra faixa: o chamador decide se é temperatura ou rotação.
pub fn decodificar_numero(tipo: &str, bytes: &[u8]) -> Option<f64> {
    let v = match tipo {
        "flt " => {
            let b: [u8; 4] = bytes.try_into().ok()?;
            f64::from(f32::from_le_bytes(b))
        }
        "sp78" => {
            let b: [u8; 2] = bytes.try_into().ok()?;
            f64::from(i16::from_be_bytes(b)) / 256.0
        }
        _ => return None,
    };
    v.is_finite().then_some(v)
}

/// Falha do transporte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErroSmc {
    /// O serviço não abriu (ausente, recusado pelo sandbox ou sem permissão). O texto vai ao
    /// `motivo`, sem caminho.
    Indisponivel(String),
    /// A chamada falhou ou voltou com tamanho inesperado; a conexão deve ser refeita.
    Chamada(String),
}

/// A conversa com o driver: uma mensagem de ida e uma de volta.
pub trait TransporteSmc {
    /// Abre a conexão se ela estiver fechada. Idempotente.
    fn abrir(&mut self) -> Result<(), ErroSmc>;

    /// Envia `entrada` e devolve a resposta. Reabre a conexão se uma falha anterior a fechou.
    fn chamar(&mut self, entrada: &Mensagem) -> Result<Mensagem, ErroSmc>;
}

/// O transporte real só envia leitura (info e bytes da chave); nenhum comando de escrita sai.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn comando_permitido(m: &Mensagem) -> bool {
    m.comando == COMANDO_LER_INFO || m.comando == COMANDO_LER_BYTES
}

/// Leitor de chaves sobre um [`TransporteSmc`], com o cache de tamanho e tipo por chave.
#[derive(Debug)]
pub struct LeitorSmc<T> {
    transporte: T,
    metadados: HashMap<u32, InfoChave>,
    ultimo_erro: Option<String>,
    /// Uma chamada falhou desde o último `abrir`: o resto da varredura para (como no Swift).
    falhou: bool,
}

impl<T: TransporteSmc> LeitorSmc<T> {
    /// Leitor sem cache.
    pub fn novo(transporte: T) -> Self {
        Self {
            transporte,
            metadados: HashMap::new(),
            ultimo_erro: None,
            falhou: false,
        }
    }

    /// Abre a conexão. Em falha, devolve o texto do `motivo`.
    pub fn abrir(&mut self) -> Result<(), String> {
        match self.transporte.abrir() {
            Ok(()) => {
                self.falhou = false;
                self.ultimo_erro = None;
                Ok(())
            }
            Err(e) => {
                let texto = texto_do_erro(&e);
                self.ultimo_erro = Some(texto.clone());
                Err(texto)
            }
        }
    }

    /// O transporte, por exemplo para ler as trocas de um [`Gravador`].
    pub fn transporte(&self) -> &T {
        &self.transporte
    }

    /// Último erro de leitura (chamada que falhou ou firmware que recusou).
    pub fn ultimo_erro(&self) -> Option<&str> {
        self.ultimo_erro.as_deref()
    }

    fn chamar(&mut self, entrada: &Mensagem) -> Option<Mensagem> {
        if self.falhou {
            return None;
        }
        match self.transporte.chamar(entrada) {
            Ok(saida) => {
                if saida.resultado != RESULTADO_OK && saida.resultado != RESULTADO_SEM_CHAVE {
                    self.ultimo_erro = Some(format!(
                        "AppleSMC recusou leitura (firmware {}).",
                        saida.resultado
                    ));
                }
                Some(saida)
            }
            Err(e) => {
                self.ultimo_erro = Some(texto_do_erro(&e));
                self.falhou = true;
                // A conexão foi fechada: os metadados podem não valer na próxima.
                self.metadados.clear();
                None
            }
        }
    }

    /// Valor numérico de uma chave `flt `/`sp78`, sem filtro de faixa (rotação da ventoinha, por
    /// exemplo). `None` se a chave não existe, o tipo não é numérico ou a leitura falhou.
    pub fn valor(&mut self, chave: &str) -> Option<f64> {
        let codigo = codigo_da_chave(chave)?;
        let info = match self.metadados.get(&codigo) {
            Some(i) => *i,
            None => {
                let saida = self.chamar(&Mensagem::pedido(codigo, COMANDO_LER_INFO, 0))?;
                let i = saida.info;
                if saida.resultado != RESULTADO_OK || !(1..=32).contains(&i.tamanho) || i.tipo == 0
                {
                    return None;
                }
                i
            }
        };
        let saida = self.chamar(&Mensagem::pedido(codigo, COMANDO_LER_BYTES, info.tamanho))?;
        if saida.resultado != RESULTADO_OK {
            self.metadados.remove(&codigo);
            return None;
        }
        self.metadados.insert(codigo, info);
        let tipo = tipo_em_texto(info.tipo).unwrap_or_default();
        decodificar_numero(&tipo, &saida.bytes[..info.tamanho as usize])
    }

    /// Temperatura de uma chave, ou `None` se o valor é sentinela (0, 128) ou fora da faixa.
    pub fn temperatura(&mut self, chave: &str) -> Option<f64> {
        self.valor(chave).filter(|&v| chaves::temperatura_valida(v))
    }
}

fn texto_do_erro(e: &ErroSmc) -> String {
    match e {
        ErroSmc::Indisponivel(t) | ErroSmc::Chamada(t) => t.clone(),
    }
}

/// Estado da varredura, para o `motivo` dos campos que faltam.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EstadoSmc {
    /// A conexão abriu e as chaves do mapa foram lidas (algumas podem faltar).
    Lido,
    /// Não há mapa de chaves para este modelo.
    SemMapa,
    /// O AppleSMC não abriu; o texto é o `motivo`.
    Indisponivel(String),
    /// A varredura passou do prazo; as temperaturas foram descartadas.
    Excedeu,
}

/// Resultado de uma varredura do AppleSMC: as chaves lidas, na ordem do mapa.
#[derive(Debug, Clone, PartialEq)]
pub struct Varredura {
    /// Estado da varredura.
    pub estado: EstadoSmc,
    /// CPU: chave e °C.
    pub cpu: Vec<(String, f64)>,
    /// GPU: chave e °C.
    pub gpu: Vec<(String, f64)>,
    /// NAND do SSD interno: chave e °C.
    pub ssd: Vec<(String, f64)>,
    /// O modelo tem chaves de SSD no mapa.
    pub ssd_mapeado: bool,
    /// Rotação das ventoinhas lidas, em rpm, já filtradas e arredondadas. `None` sem conexão.
    pub ventoinhas: Option<Vec<f64>>,
    /// Último erro de leitura do driver ou do firmware, se houve.
    pub erro: Option<String>,
}

impl Varredura {
    /// Varredura sem nenhuma leitura, no `estado` dado.
    pub fn vazia(estado: EstadoSmc) -> Self {
        Self {
            estado,
            cpu: Vec::new(),
            gpu: Vec::new(),
            ssd: Vec::new(),
            ssd_mapeado: false,
            ventoinhas: None,
            erro: None,
        }
    }
}

/// Varre o AppleSMC: ventoinhas (`F0Ac`..`F3Ac`) e as temperaturas do mapa do `modelo`.
///
/// `expirou` diz se o prazo da coleta acabou; é consultado antes de cada chave. Uma varredura
/// que passou do prazo descarta todas as temperaturas: uma varredura parcial mudaria em
/// silêncio qual é o máximo.
pub fn varrer<T: TransporteSmc>(
    leitor: &mut LeitorSmc<T>,
    modelo: &str,
    expirou: &mut dyn FnMut() -> bool,
) -> Varredura {
    if let Err(motivo) = leitor.abrir() {
        return Varredura::vazia(EstadoSmc::Indisponivel(motivo));
    }
    let ventoinhas: Vec<f64> = CHAVES_VENTOINHA
        .iter()
        .filter_map(|c| leitor.valor(c))
        .filter_map(chaves::rpm_valido)
        .collect();
    let mut r = Varredura::vazia(EstadoSmc::Lido);
    r.ventoinhas = Some(ventoinhas);
    let ssd_chaves = chaves::chaves_ssd(modelo);
    r.ssd_mapeado = !ssd_chaves.is_empty();
    let Some(mapa) = chaves::chaves_de_temperatura(modelo) else {
        r.estado = EstadoSmc::SemMapa;
        return r;
    };
    let mut ler = |chaves: &[String]| -> Vec<(String, f64)> {
        let mut v = Vec::new();
        for c in chaves {
            if expirou() {
                break;
            }
            if let Some(t) = leitor.temperatura(c) {
                v.push((c.clone(), t));
            }
        }
        v
    };
    let cpu = ler(&mapa.cpu);
    let gpu = ler(&mapa.gpu);
    let ssd_chaves: Vec<String> = ssd_chaves.iter().map(|s| (*s).to_string()).collect();
    let ssd = ler(&ssd_chaves);
    r.erro = leitor.ultimo_erro().map(str::to_string);
    if expirou() {
        r.estado = EstadoSmc::Excedeu;
        return r;
    }
    r.cpu = cpu;
    r.gpu = gpu;
    r.ssd = ssd;
    r
}

/// Uma troca gravada: a mensagem enviada e a resposta, em bytes. `saida` vazio é "falha de
/// chamada".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Troca {
    /// Os 80 bytes enviados.
    pub entrada: [u8; TAMANHO],
    /// Os 80 bytes recebidos; `None` se a chamada falhou.
    pub saida: Option<[u8; TAMANHO]>,
}

/// Decorador que grava as trocas de um transporte real. No Mac, o exemplo `gravar-smc` o usa
/// para trocar os vetores derivados dos testes do Swift por capturas do hardware.
#[derive(Debug)]
pub struct Gravador<T> {
    interno: T,
    trocas: Vec<Troca>,
}

impl<T: TransporteSmc> Gravador<T> {
    /// Grava as trocas de `interno`.
    pub fn novo(interno: T) -> Self {
        Self {
            interno,
            trocas: Vec::new(),
        }
    }

    /// As trocas gravadas até agora.
    pub fn trocas(&self) -> &[Troca] {
        &self.trocas
    }
}

impl<T: TransporteSmc> TransporteSmc for Gravador<T> {
    fn abrir(&mut self) -> Result<(), ErroSmc> {
        self.interno.abrir()
    }

    fn chamar(&mut self, entrada: &Mensagem) -> Result<Mensagem, ErroSmc> {
        let r = self.interno.chamar(entrada);
        self.trocas.push(Troca {
            entrada: entrada.para_bytes(),
            saida: r.as_ref().ok().map(Mensagem::para_bytes),
        });
        r
    }
}

/// Transporte que responde com trocas gravadas. Chave que não está na gravação responde como o
/// firmware responde a uma chave inexistente (`0x84`).
#[derive(Debug, Clone, Default)]
pub struct Reproducao {
    trocas: HashMap<[u8; TAMANHO], Option<[u8; TAMANHO]>>,
}

impl Reproducao {
    /// Monta a reprodução a partir das trocas gravadas.
    pub fn novo(trocas: impl IntoIterator<Item = Troca>) -> Self {
        Self {
            trocas: trocas.into_iter().map(|t| (t.entrada, t.saida)).collect(),
        }
    }
}

impl TransporteSmc for Reproducao {
    fn abrir(&mut self) -> Result<(), ErroSmc> {
        Ok(())
    }

    fn chamar(&mut self, entrada: &Mensagem) -> Result<Mensagem, ErroSmc> {
        match self.trocas.get(&entrada.para_bytes()) {
            Some(Some(b)) => Ok(Mensagem::de_bytes(b)),
            Some(None) => Err(ErroSmc::Chamada("chamada gravada como falha".to_string())),
            None => Ok(Mensagem {
                chave: entrada.chave,
                resultado: RESULTADO_SEM_CHAVE,
                ..Mensagem::default()
            }),
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::mem::offset_of;

    #[test]
    fn abi_de_80_bytes_como_o_testsmcabi_do_swift() {
        assert_eq!(size_of::<Mensagem>(), 80);
        assert_eq!(offset_of!(Mensagem, chave), DESLOC_CHAVE);
        assert_eq!(offset_of!(Mensagem, info), DESLOC_INFO);
        assert_eq!(offset_of!(Mensagem, resultado), DESLOC_RESULTADO);
        assert_eq!(offset_of!(Mensagem, comando), DESLOC_COMANDO);
        assert_eq!(offset_of!(Mensagem, bytes), DESLOC_BYTES);
        // O tipo e os atributos da chave ficam dentro dos 12 bytes de `InfoChave`.
        assert_eq!(size_of::<InfoChave>(), 12);
        assert_eq!(offset_of!(Mensagem, info) + offset_of!(InfoChave, tipo), 32);
    }

    #[test]
    fn codigo_da_chave_e_big_endian() {
        assert_eq!(codigo_da_chave("TH0x"), Some(0x5448_3078));
        assert_eq!(codigo_da_chave("F0Ac"), Some(0x4630_4163));
        assert_eq!(codigo_da_chave("TH0"), None);
        assert_eq!(codigo_da_chave("TH0xx"), None);
        assert_eq!(codigo_da_chave(""), None);
    }

    #[test]
    fn tipo_em_texto_de_quatro_letras() {
        assert_eq!(tipo_em_texto(0x666c_7420).as_deref(), Some("flt "));
        assert_eq!(tipo_em_texto(0x7370_3738).as_deref(), Some("sp78"));
        assert_eq!(tipo_em_texto(0xff00_0000), None);
    }

    #[test]
    fn flt_e_sp78_como_nos_testes_do_swift() {
        // `testSMCFloatingPointAndSignedFixedPoint`.
        assert_eq!(decodificar_numero("flt ", &[0, 0, 0x50, 0x42]), Some(52.0));
        assert_eq!(decodificar_numero("sp78", &[0x2a, 0x80]), Some(42.5));
        assert_eq!(decodificar_numero("sp78", &[0xff, 0x80]), Some(-0.5));
        // F0Ac medido num Mac17,8: 1354 rpm (`testFanSpeedIsReadWithoutTheTemperatureFilter`).
        assert_eq!(decodificar_numero("flt ", &[0, 64, 169, 68]), Some(1354.0));
    }

    #[test]
    fn recusa_tamanho_errado_tipo_desconhecido_e_nao_finito() {
        for b in [&[][..], &[0], &[0, 0], &[0, 0, 0], &[0, 0, 0, 0, 0]] {
            assert_eq!(decodificar_numero("flt ", b), None);
        }
        assert_eq!(decodificar_numero("sp78", &[0, 0, 0]), None);
        assert_eq!(decodificar_numero("flt ", &[0, 0, 0x80, 0x7f]), None); // inf
        assert_eq!(decodificar_numero("flt ", &[0, 0, 0xc0, 0x7f]), None); // NaN
        assert_eq!(decodificar_numero("ui32", &[0, 0, 0, 52]), None);
    }

    #[test]
    fn bytes_da_mensagem_fazem_ida_e_volta() {
        let mut m = Mensagem::pedido(codigo_da_chave("TH0x").unwrap(), COMANDO_LER_BYTES, 4);
        m.info.tipo = 0x666c_7420;
        m.info.atributos = 0xd4;
        m.resultado = 0x84;
        m.status = 1;
        m.bytes[0] = 7;
        m.bytes[31] = 9;
        let b = m.para_bytes();
        assert_eq!(&b[0..4], &[0x78, 0x30, 0x48, 0x54]);
        assert_eq!(b[DESLOC_COMANDO], COMANDO_LER_BYTES);
        assert_eq!(Mensagem::de_bytes(&b), m);
    }

    /// Um firmware de mentira: guarda chave, tipo e bytes e responde aos comandos 9 e 5.
    #[derive(Default)]
    struct Falso {
        chaves: HashMap<u32, (u32, Vec<u8>)>,
        chamadas: Vec<u8>,
    }

    impl Falso {
        fn com(mut self, chave: &str, tipo: &str, bytes: &[u8]) -> Self {
            let t = u32::from_be_bytes(tipo.as_bytes().try_into().unwrap());
            self.chaves
                .insert(codigo_da_chave(chave).unwrap(), (t, bytes.to_vec()));
            self
        }
    }

    impl TransporteSmc for Falso {
        fn abrir(&mut self) -> Result<(), ErroSmc> {
            Ok(())
        }

        fn chamar(&mut self, e: &Mensagem) -> Result<Mensagem, ErroSmc> {
            self.chamadas.push(e.comando);
            let mut s = Mensagem {
                chave: e.chave,
                ..Mensagem::default()
            };
            let Some((tipo, bytes)) = self.chaves.get(&e.chave) else {
                s.resultado = RESULTADO_SEM_CHAVE;
                return Ok(s);
            };
            match e.comando {
                COMANDO_LER_INFO => {
                    s.info.tamanho = bytes.len() as u32;
                    s.info.tipo = *tipo;
                }
                COMANDO_LER_BYTES => {
                    assert_eq!(
                        e.info.tamanho as usize,
                        bytes.len(),
                        "o tamanho vai no pedido"
                    );
                    s.bytes[..bytes.len()].copy_from_slice(bytes);
                }
                _ => s.resultado = 1,
            }
            Ok(s)
        }
    }

    #[test]
    fn le_a_chave_em_duas_chamadas_e_guarda_os_metadados() {
        let mut l = LeitorSmc::novo(Falso::default().com("TH0x", "flt ", &[0, 0, 0x1e, 0x42]));
        assert_eq!(l.temperatura("TH0x"), Some(39.5));
        assert_eq!(l.temperatura("TH0x"), Some(39.5));
        // 9 e 5 na primeira leitura; só 5 na segunda.
        assert_eq!(l.transporte.chamadas, vec![9, 5, 5]);
    }

    #[test]
    fn so_comando_de_leitura_passa_no_filtro() {
        for (cmd, ok) in [
            (COMANDO_LER_INFO, true),
            (COMANDO_LER_BYTES, true),
            (6, false),
            (0, false),
        ] {
            let m = Mensagem::pedido(codigo_da_chave("TH0x").unwrap(), cmd, 4);
            assert_eq!(comando_permitido(&m), ok, "{cmd}");
        }
    }

    #[test]
    fn falha_de_chamada_para_o_resto_da_varredura_ate_reabrir() {
        struct Quebra {
            chamadas: u32,
        }
        impl TransporteSmc for Quebra {
            fn abrir(&mut self) -> Result<(), ErroSmc> {
                Ok(())
            }
            fn chamar(&mut self, _: &Mensagem) -> Result<Mensagem, ErroSmc> {
                self.chamadas += 1;
                Err(ErroSmc::Chamada("x".into()))
            }
        }
        let mut l = LeitorSmc::novo(Quebra { chamadas: 0 });
        assert_eq!(l.valor("Tp00"), None);
        assert_eq!(l.valor("Tp04"), None);
        assert_eq!(l.transporte.chamadas, 1);
        assert!(l.ultimo_erro().is_some());
        l.abrir().unwrap();
        assert_eq!(l.ultimo_erro(), None);
        assert_eq!(l.valor("Tp00"), None);
        assert_eq!(l.transporte.chamadas, 2);
    }

    #[test]
    fn chave_ausente_nao_vira_valor_nem_erro() {
        let mut l = LeitorSmc::novo(Falso::default());
        assert_eq!(l.valor("Tp00"), None);
        assert_eq!(l.ultimo_erro(), None);
        assert_eq!(l.valor("Tp0"), None);
    }

    #[test]
    fn sentinelas_e_rotacao_passam_pelo_filtro_certo() {
        let mut l = LeitorSmc::novo(
            Falso::default()
                .com("Tzer", "flt ", &[0, 0, 0, 0])
                .com("T128", "flt ", &[0, 0, 0, 0x43])
                .com("F0Ac", "flt ", &[0, 64, 169, 68]),
        );
        assert_eq!(l.temperatura("Tzer"), None);
        assert_eq!(l.temperatura("T128"), None);
        assert_eq!(l.valor("F0Ac"), Some(1354.0));
        assert_eq!(l.temperatura("F0Ac"), None, "1354 não é temperatura");
    }

    struct Fecha;

    impl TransporteSmc for Fecha {
        fn abrir(&mut self) -> Result<(), ErroSmc> {
            Err(ErroSmc::Indisponivel(
                "AppleSMC IOServiceOpen recusado: 0xe00002e2.".to_string(),
            ))
        }

        fn chamar(&mut self, _: &Mensagem) -> Result<Mensagem, ErroSmc> {
            Err(ErroSmc::Chamada("falha".to_string()))
        }
    }

    #[test]
    fn varredura_sem_conexao_leva_o_motivo_do_driver() {
        let mut l = LeitorSmc::novo(Fecha);
        let v = varrer(&mut l, "Apple M5 Pro", &mut || false);
        assert_eq!(
            v.estado,
            EstadoSmc::Indisponivel("AppleSMC IOServiceOpen recusado: 0xe00002e2.".to_string())
        );
        assert!(v.cpu.is_empty() && v.ventoinhas.is_none());
    }

    #[test]
    fn varredura_com_prazo_vencido_descarta_todas_as_temperaturas() {
        let falso = Falso::default()
            .com("Tp00", "flt ", &[0, 0, 0x50, 0x42])
            .com("Tg0U", "flt ", &[0, 0, 0x50, 0x42])
            .com("F0Ac", "flt ", &[0, 64, 169, 68]);
        let mut l = LeitorSmc::novo(falso);
        // O prazo vence depois de duas consultas: a varredura é descartada, a ventoinha fica.
        let mut n = 0;
        let v = varrer(&mut l, "Apple M5 Pro", &mut || {
            n += 1;
            n > 2
        });
        assert_eq!(v.estado, EstadoSmc::Excedeu);
        assert!(v.cpu.is_empty() && v.gpu.is_empty() && v.ssd.is_empty());
        assert_eq!(v.ventoinhas, Some(vec![1354.0]));
    }

    #[test]
    fn varredura_sem_mapa_ainda_le_as_ventoinhas() {
        let mut l = LeitorSmc::novo(Falso::default().com("F0Ac", "flt ", &[0, 64, 169, 68]));
        let v = varrer(&mut l, "Apple M10 Pro", &mut || false);
        assert_eq!(v.estado, EstadoSmc::SemMapa);
        assert_eq!(v.ventoinhas, Some(vec![1354.0]));
        assert!(v.cpu.is_empty());
    }

    #[test]
    fn gravador_e_reproducao_fazem_o_mesmo_caminho() {
        let falso = Falso::default()
            .com("Tp00", "flt ", &[0, 0, 0x50, 0x42])
            .com("TH0x", "sp78", &[0x27, 0x66]);
        let mut g = Gravador::novo(falso);
        let mut l = LeitorSmc::novo(&mut g);
        let ao_vivo = (
            l.temperatura("Tp00"),
            l.temperatura("TH0x"),
            l.valor("TH0a"),
        );
        let trocas = g.trocas().to_vec();
        assert_eq!(
            trocas.len(),
            5,
            "9 e 5 de cada chave presente, 9 da ausente"
        );
        let mut r = LeitorSmc::novo(Reproducao::novo(trocas));
        let gravado = (
            r.temperatura("Tp00"),
            r.temperatura("TH0x"),
            r.valor("TH0a"),
        );
        assert_eq!(ao_vivo, gravado);
        assert_eq!(gravado.0, Some(52.0));
        // sp78 0x2766 = 10086 / 256.
        assert_eq!(gravado.1, Some(10086.0 / 256.0));
        assert_eq!(gravado.2, None);
    }

    impl<T: TransporteSmc> TransporteSmc for &mut T {
        fn abrir(&mut self) -> Result<(), ErroSmc> {
            (**self).abrir()
        }

        fn chamar(&mut self, e: &Mensagem) -> Result<Mensagem, ErroSmc> {
            (**self).chamar(e)
        }
    }
}
