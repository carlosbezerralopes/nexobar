//! Fixtures, vetores e regras do contrato (`docs/SERVICO-TELEMETRIA.md`).
//! A lista de fixtures é explícita: arquivo novo entra aqui por decisão, não por glob.

use nexobar_contrato::atual::{Atual, gpu_principal};
use nexobar_contrato::conta::{chave_conta, entrada_chave, id_conta_claude, mascarar_email};
use nexobar_contrato::estado::{Estado, EstadoRemoto, Pedido};
use nexobar_contrato::ia::Ia;
use nexobar_contrato::leitor::{atual_fresco, conta_fresca};
use nexobar_contrato::leitura::{
    Codificacao, ErroLeitura, TAM_ATUAL, TAM_IA, TAM_SERVICO, ler, ler_valor, para_linha,
    para_texto_indentado,
};
use nexobar_contrato::medida::Medida;
use nexobar_contrato::nulavel::Nulavel;
use nexobar_contrato::regras::{
    ErroComplemento, RESERVADAS, ViolacaoIa, admitir_complemento, complemento_velho,
};
use nexobar_contrato::servico::{Ajuste, Servico, ajustar_faixas};
use nexobar_contrato::texto::e_pci;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

const AGORA: i64 = 1_797_274_800;

macro_rules! fx {
    ($n:literal) => {
        include_str!(concat!("../../../fixtures/telemetria/", $n)).as_bytes()
    };
}

/// Igualdade semântica: chaves sem ordem, números pelo valor (12 e 12.0 são iguais).
fn igual(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| igual(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| igual(v, w)))
        }
        _ => a == b,
    }
}

fn ida_e_volta<T: DeserializeOwned + Serialize>(nome: &str, bytes: &[u8], linha_unica: bool) -> T {
    let original = ler_valor(bytes, linha_unica, None).unwrap_or_else(|e| panic!("{nome}: {e}"));
    let tipado: T = ler(bytes, linha_unica, None).unwrap_or_else(|e| panic!("{nome}: {e}"));
    let volta = serde_json::to_value(&tipado).unwrap();
    assert!(
        igual(&original, &volta),
        "{nome}: ida e volta mudou o documento\n  antes {original}\n  depois {volta}"
    );
    // Gravação UTF-8 e ASCII relidas dão o mesmo documento.
    for cod in [Codificacao::Utf8, Codificacao::AsciiEscapado] {
        let linha = para_linha(&tipado, cod, None).unwrap();
        let relido = ler_valor(&linha, true, None).unwrap();
        assert!(igual(&original, &relido), "{nome}: {cod:?} não relê igual");
        if cod == Codificacao::AsciiEscapado {
            assert!(linha.is_ascii(), "{nome}: ASCII com byte fora de 0..127");
        }
    }
    tipado
}

fn valor(bytes: &[u8]) -> Value {
    ler_valor(bytes, false, None).unwrap()
}

#[test]
fn atual_validos_fazem_ida_e_volta() {
    for (nome, bytes) in [
        ("atual-rev1-linux", fx!("atual-rev1-linux.json")),
        ("atual-rev2-windows", fx!("atual-rev2-windows.json")),
        ("atual-rev2-mac", fx!("atual-rev2-mac.json")),
        (
            "atual-rev2-complementos",
            fx!("atual-rev2-complementos.json"),
        ),
        ("atual-rev2-gpu-pci", fx!("atual-rev2-gpu-pci.json")),
        (
            "atual-rev2-windows-volumes",
            fx!("atual-rev2-windows-volumes.json"),
        ),
    ] {
        let t: Atual = ida_e_volta(nome, bytes, true);
        assert_eq!(t.v, 1, "{nome}");
        assert!(bytes.len() <= TAM_ATUAL, "{nome}");
    }
}

#[test]
fn atual_preserva_nulo_ausente_e_complementos() {
    let t: Atual = ler(fx!("atual-rev2-windows.json"), true, Some(TAM_ATUAL)).unwrap();
    let cpu = t.cpu.valor().unwrap();
    assert!(
        cpu.load1.presente() && cpu.load1.valor().is_none(),
        "load1 é null"
    );
    assert!(
        !cpu.temp_media.presente(),
        "temp_media ausente fica ausente"
    );
    assert_eq!(cpu.temp.valor(), Some(&Medida(54.0)));
    let c: Atual = ler(fx!("atual-rev2-complementos.json"), true, None).unwrap();
    for chave in ["fila", "zscaler", "ltx"] {
        assert!(c.extra.contains_key(chave), "complemento {chave} perdido");
    }
    let m: Atual = ler(fx!("atual-rev2-mac.json"), true, None).unwrap();
    let ssd = m.ssd.valor().unwrap();
    assert!(ssd.temp.valor().is_none() && ssd.motivo.valor().is_some());
    assert_eq!(
        m.cpu.valor().unwrap().temp_media.valor(),
        Some(&Medida(58.5))
    );
}

#[test]
fn volumes_leem_e_gravam_os_campos_do_windows() {
    let t: Atual = ler(
        fx!("atual-rev2-windows-volumes.json"),
        true,
        Some(TAM_ATUAL),
    )
    .unwrap();
    let v = t.volumes.as_ref().unwrap();
    let nomes: Vec<&str> = v.iter().map(|x| x.nome.as_str()).collect();
    assert_eq!(nomes, ["C:", "D:", "E:", "F:"]);
    assert_eq!(v[0].sistema, Some(true));
    assert!(v[1..].iter().all(|x| x.sistema.is_none()));
    assert_eq!(v[0].disco.valor().map(String::as_str), Some("disk:0"));
    assert_eq!(v[0].ativo.valor(), Some(&Medida(4.1)));
    assert_eq!(v[1].ativo.valor(), Some(&Medida(1.2)));
    assert!(!v[3].ativo.presente(), "F: sem amostra fica ausente");
    assert_eq!(
        t.discos.as_ref().unwrap()[0].livre_gb.valor(),
        Some(&Medida(815.4))
    );
}

#[test]
fn volumes_ausentes_nao_aparecem_na_gravacao() {
    let t: Atual = ler(fx!("atual-rev2-windows.json"), true, None).unwrap();
    assert!(t.volumes.is_none());
    let v = serde_json::to_value(&t).unwrap();
    assert!(v.get("volumes").is_none());
}

#[test]
fn gpus_pci_e_campo_opcional_que_volta() {
    let mut v = valor(fx!("atual-rev2-windows.json"));
    v["gpus"][0]["pci"] = json!("10de:2684@01:00.0");
    let t: Atual = serde_json::from_value(v.clone()).unwrap();
    assert_eq!(
        t.gpus.as_ref().unwrap()[0].pci.valor().map(String::as_str),
        Some("10de:2684@01:00.0")
    );
    assert!(igual(&v, &serde_json::to_value(&t).unwrap()));
}

#[test]
fn fixture_gpu_pci_tem_pci_e_gpu_principal() {
    let t: Atual = ida_e_volta("atual-rev2-gpu-pci", fx!("atual-rev2-gpu-pci.json"), true);
    let gpus = t.gpus.as_ref().unwrap();
    assert_eq!(
        gpus[0].pci.valor().map(String::as_str),
        Some("8086:a780@00:02.0")
    );
    for g in gpus {
        assert!(e_pci(g.pci.valor().unwrap()), "{:?}", g.pci);
    }
    // `gpu` descreve a principal: a de maior VRAM, não a primeira por endereço.
    let principal = gpu_principal(gpus).unwrap();
    assert_eq!(principal.id, "gpu:1");
    assert_eq!(t.gpu.valor().unwrap().uso, principal.uso);
    assert_eq!(
        t.gpu.valor().unwrap().vram_total_mb,
        principal.vram_total_mb
    );
}

#[test]
fn gpu_principal_regra() {
    use nexobar_contrato::atual::GpuItem;
    let item = |id: &str, vram: Option<f64>| GpuItem {
        id: id.into(),
        vram_total_mb: vram.map_or(Nulavel::Ausente, |v| Nulavel::Valor(Medida(v))),
        ..GpuItem::default()
    };
    assert!(gpu_principal(&[]).is_none());
    let sem_vram = [item("gpu:0", None), item("gpu:1", None)];
    assert_eq!(gpu_principal(&sem_vram).unwrap().id, "gpu:0");
    let duas = [item("gpu:0", Some(2048.0)), item("gpu:1", Some(24564.0))];
    assert_eq!(gpu_principal(&duas).unwrap().id, "gpu:1");
    let empate = [item("gpu:0", Some(8192.0)), item("gpu:1", Some(8192.0))];
    assert_eq!(gpu_principal(&empate).unwrap().id, "gpu:0");
    let so_uma_com = [item("gpu:0", None), item("gpu:1", Some(1.0))];
    assert_eq!(gpu_principal(&so_uma_com).unwrap().id, "gpu:1");
}

#[test]
fn pci_valido_e_invalido() {
    assert!(e_pci("10de:2684@01:00.0"));
    assert!(e_pci("8086:a780@00:02.7"));
    for ruim in [
        "10DE:2684@01:00.0",
        "10de:2684@01:00.8",
        "10de:2684@01:00",
        "10de:2684@1:00.0",
        "10de:2684 01:00.0",
        "",
    ] {
        assert!(!e_pci(ruim), "{ruim}");
    }
}

#[test]
fn nulos_do_escritor_fazem_ida_e_volta() {
    let mut v = valor(fx!("atual-rev2-windows.json"));
    for campo in [
        "cpu",
        "ram",
        "ssd",
        "gpu",
        "ia",
        "top_cpu",
        "ventoinhas_rpm",
    ] {
        v[campo] = Value::Null;
    }
    let t: Atual = serde_json::from_value(v.clone()).unwrap();
    assert_eq!(t.gpu, Nulavel::Nulo);
    assert_eq!(t.ia, Nulavel::Nulo);
    assert_eq!(t.top_cpu, Nulavel::Nulo);
    assert_eq!(t.ventoinhas_rpm, Nulavel::Nulo);
    assert!(igual(&v, &serde_json::to_value(&t).unwrap()));
    // `pid` nulo em `top_cpu[]` e em `gpu.processos[]`.
    let mut w = valor(fx!("atual-rev2-windows.json"));
    w["top_cpu"] = json!([{"pid": null, "nome": "x"}]);
    w["gpu"]["processos"] = json!([{"pid": null, "nome": "x"}]);
    let t: Atual = serde_json::from_value(w.clone()).unwrap();
    assert_eq!(t.top_cpu.valor().unwrap()[0].pid, Nulavel::Nulo);
    assert!(igual(&w, &serde_json::to_value(&t).unwrap()));
    // Ausente continua ausente.
    let mut a = valor(fx!("atual-rev2-windows.json"));
    a.as_object_mut().unwrap().remove("gpu");
    let t: Atual = serde_json::from_value(a.clone()).unwrap();
    assert_eq!(t.gpu, Nulavel::Ausente);
    assert!(igual(&a, &serde_json::to_value(&t).unwrap()));
}

#[test]
fn medidas_inteiras_gravam_sem_ponto_zero() {
    // Um leitor que tipasse a medida como inteiro recusaria `2100.0`.
    let t: Atual = ler(fx!("atual-rev2-windows.json"), true, None).unwrap();
    let texto = String::from_utf8(para_linha(&t, Codificacao::Utf8, None).unwrap()).unwrap();
    assert!(texto.contains("\"vram_mb\":2100,"), "{texto}");
    assert!(texto.contains("\"usada_gb\":21.4,"), "{texto}");
    assert!(texto.contains("\"uso\":12,"), "{texto}");
    assert!(!texto.contains(".0,") && !texto.contains(".0}"), "{texto}");
    assert_eq!(serde_json::to_string(&Medida(0.1)).unwrap(), "0.1");
    assert_eq!(serde_json::to_string(&Medida(-3.0)).unwrap(), "-3");
}

#[test]
fn ia_validos_fazem_ida_e_volta_sem_violacao() {
    for (nome, bytes) in [
        ("ia-rev1", fx!("ia-rev1.json")),
        ("ia-rev2-multiconta", fx!("ia-rev2-multiconta.json")),
        ("ia-rev2-sem-sessao", fx!("ia-rev2-sem-sessao.json")),
        ("ia-rev2-erro", fx!("ia-rev2-erro.json")),
        ("ia-rev2-copilot", fx!("ia-rev2-copilot.json")),
        ("ia-rev2-janela-modelo", fx!("ia-rev2-janela-modelo.json")),
        ("ia-rev2-atividade", fx!("ia-rev2-atividade.json")),
        ("ia-rev2-sessoes", fx!("ia-rev2-sessoes.json")),
    ] {
        let t: Ia = ida_e_volta(nome, bytes, true);
        assert!(bytes.len() <= TAM_IA);
        assert_eq!(t.violacoes(), [], "{nome}");
        assert!(t.principal_primeiro(), "{nome}");
    }
    let rev1: Ia = ler(fx!("ia-rev1.json"), true, None).unwrap();
    assert_eq!(
        rev1.contas[0].conta.valor().map(String::as_str),
        Some("carla@example.com")
    );
}

#[test]
fn ia_invalido_falha_nas_regras_certas() {
    let bytes = fx!("ia-invalido.json");
    let t: Ia = ida_e_volta("ia-invalido", bytes, true);
    let v = t.violacoes();
    assert_eq!(
        v,
        [
            ViolacaoIa::PrincipalForaDeOrdem {
                cliente: "claude".into()
            },
            ViolacaoIa::ContaNaoMascarada { indice: 0 },
        ]
    );
    assert!(!t.principal_primeiro());
    let mut o = t.clone();
    o.ordenar_principal_primeiro();
    assert!(o.principal_primeiro());
    assert_eq!(
        o.principal_de("claude").unwrap().id.as_deref(),
        Some("claude")
    );
    assert_eq!(o.contas.len(), t.contas.len());
    assert_eq!(o.violacoes(), [ViolacaoIa::ContaNaoMascarada { indice: 1 }]);
}

#[test]
fn estado_servico_e_remoto_validos() {
    let e: Estado = ida_e_volta("estado-consultando", fx!("estado-consultando.json"), true);
    assert_eq!(
        e.consultando.as_deref(),
        Some(&["claude".to_string(), "codex".to_string()][..])
    );
    let _: EstadoRemoto = ida_e_volta("remoto-estado", fx!("remoto-estado.json"), true);
    for (nome, bytes) in [
        ("servico-padrao", fx!("servico-padrao.json")),
        ("servico-remoto-acordar", fx!("servico-remoto-acordar.json")),
        ("servico-fora-da-faixa", fx!("servico-fora-da-faixa.json")),
    ] {
        let _: Servico = ida_e_volta(nome, bytes, false);
    }
    let t: Servico = ler(fx!("servico-remoto-acordar.json"), false, None).unwrap();
    assert_eq!(
        t.remotos.as_ref().unwrap()[0].acordar.valor().unwrap()[0],
        "acordar"
    );
    assert!(!t.remotos.as_ref().unwrap()[1].acordar.presente());
}

#[test]
fn servico_fora_da_faixa_ajusta_como_o_documento_manda() {
    let t: Servico = ler(fx!("servico-fora-da-faixa.json"), false, None).unwrap();
    let (ef, ajustes) = t.efetivo();
    let f = ef.faixas;
    assert_eq!(
        (f.maquina_s, f.ia_s, f.retencao_dias, f.historico_s),
        (2, 120, 365, 2)
    );
    let esperado = [
        ("maquina_s", 1, 2),
        ("ia_s", 60, 120),
        ("retencao_dias", 999, 365),
        ("historico_s", 1, 2),
    ]
    .map(|(campo, de, para)| Ajuste { campo, de, para });
    assert_eq!(ajustes, esperado);

    let (ef, ajustes) = ler::<Servico>(fx!("servico-padrao.json"), false, None)
        .unwrap()
        .efetivo();
    assert!(ajustes.is_empty());
    let f = ef.faixas;
    assert_eq!(
        (f.maquina_s, f.ia_s, f.retencao_dias, f.historico_s),
        (5, 300, 14, 30)
    );
    assert!(ef.publicar && ef.claude && ef.codex && ef.kiro && ef.antigravity && !ef.copilot);

    // historico_s é limitado pelo maquina_s já ajustado e pelo teto de 300.
    let (f, a) = ajustar_faixas(Some(10), None, None, Some(7));
    assert_eq!((f.historico_s, a.len()), (10, 1));
    assert_eq!(
        ajustar_faixas(None, None, None, Some(9999)).0.historico_s,
        300
    );
    assert_eq!(ajustar_faixas(Some(99), None, None, None).0.maquina_s, 15);
    assert!(Servico::padrao().efetivo().1.is_empty());
}

#[test]
fn vetores_de_chave_mascara_e_id_conta() {
    let doc = valor(fx!("vetor-chave-mascara.json"));
    let texto = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    let lista = |k: &str| doc[k].as_array().unwrap().clone();
    assert!(
        !lista("chave").is_empty() && !lista("mascara").is_empty() && !lista("idConta").is_empty()
    );
    for c in lista("chave") {
        let org = texto(&c, "organizationUuid");
        let chave = chave_conta(
            texto(&c, "accountUuid").as_deref(),
            org.as_deref(),
            texto(&c, "email").as_deref(),
        );
        assert_eq!(Some(chave), texto(&c, "chave"), "{c}");
    }
    for m in lista("mascara") {
        assert_eq!(
            texto(&m, "email").and_then(|e| mascarar_email(&e)),
            texto(&m, "mascara"),
            "{m}"
        );
    }
    for p in lista("idConta") {
        assert_eq!(
            Some(id_conta_claude(&texto(&p, "pasta").unwrap())),
            texto(&p, "id"),
            "{p}"
        );
    }
    assert_eq!(mascarar_email("@x.com"), None);
    assert_eq!(
        mascarar_email("édith@example.com").as_deref(),
        Some("é***@example.com")
    );
    assert_eq!(
        id_conta_claude("D:\\DADOS\\Claude-Trabalho"),
        "claude:1226f8b3"
    );
    // Mesma regra do C# (`ClaudeSources.Normalize`): espaço, barra final e maiúsculas.
    for igual_a_base in [
        "D:\\DADOS\\Claude-Trabalho\\",
        "D:\\dados\\claude-trabalho\\/",
        "  D:\\dados\\claude-trabalho \t",
        "D:/dados/claude-trabalho/",
    ] {
        assert_eq!(
            id_conta_claude(igual_a_base),
            "claude:1226f8b3",
            "{igual_a_base:?}"
        );
    }
    assert_ne!(id_conta_claude("D:\\dados\\outra"), "claude:1226f8b3");
}

#[test]
fn chave_trata_texto_vazio_como_ausente() {
    assert_eq!(
        entrada_chave(Some(""), Some(""), Some("A@B.com")),
        "email:a@b.com|"
    );
    assert_eq!(
        chave_conta(Some(""), None, Some("Outra.Pessoa@example.com")),
        "24adca8ee1170f3f"
    );
    assert_eq!(entrada_chave(Some("u"), Some(""), None), "u|");
    assert_eq!(entrada_chave(Some("u"), Some("o"), None), "u|o");
}

#[test]
fn regras_de_bytes_do_leitor() {
    let ok = fx!("atual-rev2-windows.json");
    assert!(ler::<Atual>(ok, true, Some(TAM_ATUAL)).is_ok());
    let bom = [&[0xEF, 0xBB, 0xBF][..], ok].concat();
    assert_eq!(
        ler::<Atual>(&bom, true, None).unwrap_err(),
        ErroLeitura::Bom
    );
    let crlf = String::from_utf8(ok.to_vec())
        .unwrap()
        .replace('\n', "\r\n");
    assert_eq!(
        ler::<Atual>(crlf.as_bytes(), true, None).unwrap_err(),
        ErroLeitura::FormatoLinha
    );
    assert_eq!(
        ler::<Atual>(&ok[..ok.len() - 1], true, None).unwrap_err(),
        ErroLeitura::FormatoLinha
    );
    assert_eq!(
        ler::<Atual>(&[ok, ok].concat(), true, None).unwrap_err(),
        ErroLeitura::FormatoLinha
    );
    assert_eq!(
        ler::<Atual>(ok, true, Some(10)).unwrap_err().codigo(),
        "tamanho"
    );
    assert_eq!(
        ler::<Atual>(b"{\"v\":1,\"host\":\"h\",\"ts\":NaN}\n", true, None)
            .unwrap_err()
            .codigo(),
        "json-invalido"
    );
    assert_eq!(
        ler::<Atual>(b"[1]\n", true, None).unwrap_err(),
        ErroLeitura::RaizNaoObjeto
    );
    for v in ["2", "true", "1.0", "\"1\"", "null"] {
        let b = format!("{{\"v\":{v},\"host\":\"h\",\"ts\":1}}\n");
        assert_eq!(
            ler::<Atual>(b.as_bytes(), true, None).unwrap_err(),
            ErroLeitura::Versao,
            "v={v}"
        );
    }
    assert_eq!(
        ler::<Atual>(b"{\"host\":\"h\",\"ts\":1}\n", true, None).unwrap_err(),
        ErroLeitura::Versao
    );
    // v 1 sem host: JSON válido, fora do tipo.
    assert_eq!(
        ler::<Atual>(b"{\"v\":1,\"ts\":1}\n", true, None)
            .unwrap_err()
            .codigo(),
        "estrutura-invalida"
    );
    // Campo desconhecido é ignorado e preservado.
    let a: Atual = ler(
        b"{\"v\":1,\"host\":\"h\",\"ts\":1,\"novo\":{\"x\":1}}\n",
        true,
        None,
    )
    .unwrap();
    assert_eq!(a.extra["novo"], json!({"x": 1}));
}

#[test]
fn gravacao_ascii_escapa_e_relê_pares_substitutos() {
    let a = Atual {
        v: 1,
        host: "máquina-😀".into(),
        ts: 1,
        ..Atual::default()
    };
    let linha = para_linha(&a, Codificacao::AsciiEscapado, Some(TAM_ATUAL)).unwrap();
    let texto = String::from_utf8(linha.clone()).unwrap();
    assert!(texto.is_ascii() && texto.ends_with("}\n"));
    assert!(texto.contains("m\\u00e1quina-\\ud83d\\ude00"), "{texto}");
    assert_eq!(ler::<Atual>(&linha, true, None).unwrap().host, "máquina-😀");
    let utf8 = para_linha(&a, Codificacao::Utf8, None).unwrap();
    assert!(String::from_utf8(utf8).unwrap().contains("máquina-😀"));
    assert!(para_linha(&a, Codificacao::Utf8, Some(5)).is_err());
}

#[test]
fn complementos_nome_reserva_e_tamanho() {
    let bytes = fx!("complemento-reservado.json");
    let obj = admitir_complemento("fila", bytes).unwrap();
    assert!(obj.get("fila").is_some());
    assert_eq!(
        admitir_complemento("cpu", bytes).unwrap_err(),
        ErroComplemento::NomeReservado
    );
    assert_eq!(
        admitir_complemento("perfil", bytes).unwrap_err(),
        ErroComplemento::NomeReservado
    );
    assert_eq!(
        admitir_complemento("volumes", bytes).unwrap_err(),
        ErroComplemento::NomeReservado
    );
    assert_eq!(
        admitir_complemento("Fila-X", b"{\"x\":1}\n").unwrap_err(),
        ErroComplemento::NomeInvalido
    );
    let grande = format!("{{\"x\":\"{}\"}}\n", "a".repeat(17_000));
    assert!(matches!(
        admitir_complemento("grande", grande.as_bytes()),
        Err(ErroComplemento::Conteudo(ErroLeitura::Tamanho { .. }))
    ));
    for r in RESERVADAS {
        assert_eq!(
            admitir_complemento(r, b"{}\n").unwrap_err(),
            ErroComplemento::NomeReservado,
            "{r}"
        );
    }
    assert!(complemento_velho(100_000.0, 5));
    assert!(!complemento_velho(30.0, 5));
    assert!(complemento_velho(46.0, 15));
}

#[test]
fn frescor_e_pedidos() {
    assert!(atual_fresco(AGORA - 15, Some(5), AGORA));
    assert!(!atual_fresco(AGORA - 16, Some(5), AGORA));
    assert!(atual_fresco(AGORA - 30, Some(10), AGORA));
    assert!(atual_fresco(AGORA - 15, None, AGORA), "rev 1: cadência 5");
    let ia: Ia = ler(fx!("ia-rev2-multiconta.json"), true, None).unwrap();
    let erro: Ia = ler(fx!("ia-rev2-erro.json"), true, None).unwrap();
    assert!(conta_fresca(&ia.contas[0], ia.cadencia_s, AGORA));
    assert!(!conta_fresca(&ia.contas[0], Some(300), AGORA + 10_000));
    assert!(
        !conta_fresca(&erro.contas[0], erro.cadencia_s, AGORA),
        "conta com erro não é fresca"
    );

    assert_eq!(
        Pedido::de_nome_arquivo("ia-claude.pedido"),
        Some(Pedido::Cliente("claude".into()))
    );
    assert_eq!(
        Pedido::de_nome_arquivo("ia-todos.pedido"),
        Some(Pedido::Todos)
    );
    assert_eq!(Pedido::de_nome_arquivo("ia-outro.pedido"), None);
    assert_eq!(Pedido::de_nome_arquivo("ia-claude.txt"), None);
    assert_eq!(
        Pedido::Cliente("kiro".into()).nome_arquivo(),
        "ia-kiro.pedido"
    );
    assert_eq!(
        nexobar_contrato::produtor("0.8.0", "linux"),
        "nexobar/0.8.0 (linux)"
    );
}

#[test]
fn formatos_de_texto() {
    use nexobar_contrato::texto::*;
    assert!(e_mascarado("c***@example.com") && !e_mascarado("c***@") && !e_mascarado("c***@a@b"));
    assert!(!e_mascarado("carla@example.com"));
    assert!(
        e_id_conta("claude")
            && e_id_conta("claude:1226f8b3")
            && !e_id_conta("claude:1226F8B3")
            && !e_id_conta("x")
    );
    assert!(e_chave("b3be10ca3d13aee8") && !e_chave("b3be10ca3d13aee"));
    assert!(
        e_janela_modelo("weekly_gpt-5.1-codex")
            && !e_janela_modelo("weekly_Sonnet 4")
            && !e_janela_modelo("weekly_")
    );
    assert!(
        e_nome_remoto("host-exemplo.1") && !e_nome_remoto("-a") && !e_nome_remoto(&"a".repeat(64))
    );
    assert!(
        e_nome_complemento("fila") && !e_nome_complemento("1fila") && !e_nome_complemento("Fila")
    );
    assert!(
        e_id_dispositivo("gpu:0", "gpu")
            && !e_id_dispositivo("gpu:", "gpu")
            && !e_id_dispositivo("disk:1", "gpu")
    );
}

// --- Oráculo independente: o conferidor Python aceita o que o crate grava. ---

fn python() -> Option<&'static str> {
    ["python3", "python"].into_iter().find(|p| {
        std::process::Command::new(p)
            .args([
                "-c",
                "import sys; sys.exit(0 if sys.version_info >= (3, 8) else 1)",
            ])
            .status()
            .is_ok_and(|s| s.success())
    })
}

#[cfg(unix)]
fn restringir(pasta: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let modo = |p: &std::path::Path, m| {
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap()
    };
    for e in std::fs::read_dir(pasta).unwrap() {
        modo(&e.unwrap().path(), 0o600);
    }
    modo(pasta, 0o700);
}

#[cfg(not(unix))]
fn restringir(_: &std::path::Path) {}

#[test]
fn conferidor_python_aceita_o_que_o_crate_grava() {
    let Some(py) = python() else {
        eprintln!("AVISO: Python 3 ausente; oráculo do conferidor não rodou");
        return;
    };
    let raiz = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let conferidor = raiz.join("scripts/conferir-telemetria.py");
    let pasta = std::env::temp_dir().join(format!("nexobar-contrato-teste-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&pasta);
    std::fs::create_dir_all(&pasta).unwrap();

    let atual: Atual = ler(fx!("atual-rev2-complementos.json"), true, None).unwrap();
    let ia: Ia = ler(fx!("ia-rev2-multiconta.json"), true, None).unwrap();
    let estado: Estado = ler(fx!("estado-consultando.json"), true, None).unwrap();
    std::fs::write(
        pasta.join("atual.json"),
        para_linha(&atual, Codificacao::Utf8, Some(TAM_ATUAL)).unwrap(),
    )
    .unwrap();
    std::fs::write(
        pasta.join("ia.json"),
        para_linha(&ia, Codificacao::AsciiEscapado, Some(TAM_IA)).unwrap(),
    )
    .unwrap();
    std::fs::write(
        pasta.join("estado.json"),
        para_linha(&estado, Codificacao::Utf8, None).unwrap(),
    )
    .unwrap();
    restringir(&pasta);

    let saida = std::process::Command::new(py)
        .arg(&conferidor)
        .args(["--pasta"])
        .arg(&pasta)
        .args(["--agora", &AGORA.to_string()])
        .output()
        .unwrap();
    let texto = String::from_utf8_lossy(&saida.stdout).into_owned()
        + &String::from_utf8_lossy(&saida.stderr);
    let _ = std::fs::remove_dir_all(&pasta);
    assert!(
        saida.status.success(),
        "conferidor recusou a pasta do crate:\n{texto}"
    );

    let servico = std::process::Command::new(py)
        .arg(&conferidor)
        .arg("--config")
        .arg(raiz.join("fixtures/telemetria/servico-fora-da-faixa.json"))
        .output()
        .unwrap();
    assert!(servico.status.success());
    // O conferidor recusa o `ia-invalido` pelas mesmas regras.
    let pasta_ruim =
        std::env::temp_dir().join(format!("nexobar-contrato-ruim-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&pasta_ruim);
    std::fs::create_dir_all(&pasta_ruim).unwrap();
    std::fs::write(
        pasta_ruim.join("atual.json"),
        fx!("atual-rev2-complementos.json"),
    )
    .unwrap();
    std::fs::write(pasta_ruim.join("ia.json"), fx!("ia-invalido.json")).unwrap();
    restringir(&pasta_ruim);
    let ruim = std::process::Command::new(py)
        .arg(&conferidor)
        .arg("--pasta")
        .arg(&pasta_ruim)
        .args(["--agora", &AGORA.to_string()])
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&pasta_ruim);
    let texto = String::from_utf8_lossy(&ruim.stdout).into_owned();
    assert!(!ruim.status.success());
    for cod in [
        "principal-fora-de-ordem",
        "email-inteiro",
        "conta-nao-mascarada",
    ] {
        assert!(
            texto.contains(&format!("[{cod}]")),
            "conferidor não citou {cod}:\n{texto}"
        );
    }
}

#[test]
fn texto_indentado_escapa_ascii_e_respeita_o_limite() {
    let doc = json!({"v": 1, "nome": "máquina 🚀", "n": [1, 2]});
    let utf8 = para_texto_indentado(&doc, Codificacao::Utf8, Some(TAM_SERVICO)).unwrap();
    assert!(utf8.ends_with(b"}\n") && utf8.contains(&b'\n') && !utf8.is_ascii());
    let ascii = para_texto_indentado(&doc, Codificacao::AsciiEscapado, None).unwrap();
    assert!(ascii.is_ascii());
    let texto = String::from_utf8(ascii.clone()).unwrap();
    assert!(texto.contains("m\\u00e1quina \\ud83d\\ude80"), "{texto}");
    // As duas relêem o mesmo documento (o servico.json aceita várias linhas).
    assert_eq!(valor_de(&utf8), doc);
    assert_eq!(valor_de(&ascii), doc);
    assert!(matches!(
        para_texto_indentado(&doc, Codificacao::Utf8, Some(10)),
        Err(nexobar_contrato::leitura::ErroEscrita::Tamanho { limite: 10, .. })
    ));
    assert_eq!(TAM_SERVICO, 1024 * 1024);
}

fn valor_de(bytes: &[u8]) -> Value {
    ler_valor(bytes, false, None).unwrap()
}
