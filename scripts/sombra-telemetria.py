#!/usr/bin/env python3
"""Sombra do serviço Rust contra o coletor antigo (docs/SERVICO-TELEMETRIA.md; plano R1f, seção 5.2).

Compara a pasta do serviço novo (`--nova`) com a do coletor antigo (`--antiga`) e grava um
relatório Markdown em `--saida`. O portão é o do conferidor: `conferir-telemetria.py --comparar
--tolerancia 5`. Os campos instantâneos (cpu.uso, gpu.uso, ssd.ativo) entram pela média dos
últimos 5 min do `AAAA-MM-DD.jsonl` de cada lado, para que um pico não vire divergência. As
metas (temperatura ±2 °C, VRAM ±64 MB) só aparecem no relatório.

Não altera as pastas comparadas: grava um par temporário dentro de `--saida`.

Uso:
  sombra-telemetria.py --nova <pasta> --antiga <pasta> --saida <pasta> [--uma-vez]
                       [--intervalo 300] [--agora <epoch>] [--com-ia]

O `ia.json` não entra na comparação, a menos que se passe `--com-ia`.

Saída: 0 quando o conferidor passa; 1 quando ele aponta erro; 2 uso.
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import time
from datetime import datetime
from pathlib import Path

CONFERIDOR = Path(__file__).resolve().parent / "conferir-telemetria.py"
JANELA_S = 300
TOLERANCIA = "5"
# Campos instantâneos: a média dos últimos 5 min substitui o valor do instante.
INSTANTANEOS = (("cpu", "uso"), ("gpu", "uso"), ("ssd", "ativo"))
# Metas do relatório (não são portão).
METAS = (
    ("cpu.temp", ("cpu", "temp"), 2.0, "°C"),
    ("gpu.temp", ("gpu", "temp"), 2.0, "°C"),
    ("gpu.vram_mb", ("gpu", "vram_mb"), 64.0, "MB"),
)


def _numero(v):
    return isinstance(v, (int, float)) and not isinstance(v, bool)


def _pegar(doc, bloco, campo):
    b = doc.get(bloco)
    return b.get(campo) if isinstance(b, dict) else None


def ler_atual(pasta):
    caminho = pasta / "atual.json"
    if not caminho.exists():
        return None
    with caminho.open("r", encoding="utf-8") as f:
        return json.loads(f.readline())


def medias_da_janela(pasta, agora):
    """Média de cada campo instantâneo nas linhas do histórico com `ts` em [agora-5 min, agora]."""
    inicio = agora - JANELA_S
    dias = {datetime.fromtimestamp(t).strftime("%Y-%m-%d") for t in (inicio, agora)}
    somas = {campo: [0.0, 0] for campo in INSTANTANEOS}
    for dia in sorted(dias):
        arq = pasta / f"{dia}.jsonl"
        if not arq.exists():
            continue
        with arq.open("r", encoding="utf-8") as f:
            for linha in f:
                linha = linha.strip()
                if not linha:
                    continue
                try:
                    doc = json.loads(linha)
                except json.JSONDecodeError:
                    continue
                ts = doc.get("ts")
                if not _numero(ts) or not (inicio <= ts <= agora):
                    continue
                for bloco, campo in INSTANTANEOS:
                    v = _pegar(doc, bloco, campo)
                    if _numero(v):
                        somas[(bloco, campo)][0] += v
                        somas[(bloco, campo)][1] += 1
    return {k: (s / n, n) for k, (s, n) in somas.items() if n}


def _gravar_privado(caminho, texto):
    caminho.parent.mkdir(parents=True, exist_ok=True)
    fd = os.open(caminho, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8", newline="\n") as f:
        f.write(texto)


def montar_par(doc_nova, doc_antiga, medias_nova, medias_antiga, destino):
    """Grava o par temporário: atual.json com os instantâneos trocados pela média de 5 min."""
    par = {}
    for nome, doc, medias in (("nova", doc_nova, medias_nova), ("antiga", doc_antiga, medias_antiga)):
        d = json.loads(json.dumps(doc))
        for (bloco, campo), (media, _) in medias.items():
            if isinstance(d.get(bloco), dict) and _numero(d[bloco].get(campo)):
                d[bloco][campo] = round(media, 2)
        pasta = destino / nome
        pasta.mkdir(parents=True, exist_ok=True)
        if os.name == "posix":
            os.chmod(pasta, 0o700)
        _gravar_privado(pasta / "atual.json", json.dumps(d, ensure_ascii=False, separators=(",", ":")) + "\n")
        par[nome] = pasta
    return par["nova"], par["antiga"]


def rodar_conferidor(nova, antiga, agora):
    cmd = [
        sys.executable, str(CONFERIDOR),
        "--pasta", str(nova), "--comparar", str(antiga),
        "--tolerancia", TOLERANCIA, "--agora", str(agora),
    ]
    r = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8")
    return r.returncode, r.stdout + r.stderr


def conferir_pasta_nova(nova, agora):
    """Confere a pasta real do serviço novo (estado, complementos, histórico), sem comparação."""
    cmd = [sys.executable, str(CONFERIDOR), "--pasta", str(nova), "--agora", str(agora)]
    r = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8")
    return r.returncode, r.stdout + r.stderr


def metas(doc_nova, doc_antiga):
    """Linhas do quadro de metas: valor novo, antigo, diferença e situação."""
    linhas = []
    for nome, (bloco, campo), limite, unidade in METAS:
        a = _pegar(doc_nova, bloco, campo) if doc_nova else None
        b = _pegar(doc_antiga, bloco, campo) if doc_antiga else None
        if not _numero(a) or not _numero(b):
            situacao = "ausente no novo (aceito e contado)" if _numero(b) and not _numero(a) else "sem comparação"
            linhas.append((nome, a, b, "-", situacao))
            continue
        dif = abs(a - b)
        situacao = "dentro da meta" if dif <= limite else "fora da meta"
        linhas.append((nome, a, b, f"{dif:.1f} {unidade}", situacao))
    return linhas


def relatorio(agora, codigo, saida_conferidor, linhas_metas, medias_nova, medias_antiga):
    veredito = "APROVADA" if codigo == 0 else "REPROVADA"
    out = [
        f"# Sombra da telemetria, {datetime.fromtimestamp(agora).strftime('%Y-%m-%d %H:%M')}",
        "",
        f"Veredito: **{veredito}** (conferidor, tolerância {TOLERANCIA}, janela de {JANELA_S // 60} min).",
        "",
        "## Metas (só relatório)",
        "",
        "| Campo | Novo | Antigo | Diferença | Situação |",
        "|---|---|---|---|---|",
    ]
    for nome, a, b, dif, sit in linhas_metas:
        out.append(f"| {nome} | {a if a is not None else '—'} | {b if b is not None else '—'} | {dif} | {sit} |")
    out += ["", "## Médias da janela", "", "| Campo | Novo (n) | Antigo (n) |", "|---|---|---|"]
    for campo in INSTANTANEOS:
        n = medias_nova.get(campo)
        o = medias_antiga.get(campo)
        out.append(
            f"| {campo[0]}.{campo[1]} | "
            f"{'%.2f (%d)' % n if n else '—'} | {'%.2f (%d)' % o if o else '—'} |"
        )
    out += ["", "## Saída do conferidor", "", "```", saida_conferidor.rstrip(), "```", ""]
    return "\n".join(out)


def rodar_uma_vez(nova, antiga, saida, agora, com_ia=False):
    doc_nova = ler_atual(nova)
    doc_antiga = ler_atual(antiga)
    medias_nova = medias_da_janela(nova, agora)
    medias_antiga = medias_da_janela(antiga, agora)
    par = saida / "par"
    if par.exists():
        shutil.rmtree(par)
    if doc_nova is not None and doc_antiga is not None:
        pasta_nova, pasta_antiga = montar_par(doc_nova, doc_antiga, medias_nova, medias_antiga, par)
        # A seção 5.2 do plano roda o serviço novo com a IA desligada: o ia.json dele tem
        # `contas: []` e reprovaria sempre. A IA entra só com --com-ia.
        if com_ia:
            for origem, destino in ((nova, pasta_nova), (antiga, pasta_antiga)):
                if (origem / "ia.json").exists():
                    shutil.copyfile(origem / "ia.json", destino / "ia.json")
        codigo, texto = rodar_conferidor(pasta_nova, pasta_antiga, agora)
    else:
        codigo = 1
        texto = "atual.json ausente em uma das pastas: sem comparação\n"
    shutil.rmtree(par, ignore_errors=True)
    # O portão vale também para a pasta real do serviço novo: estado, complementos e histórico.
    codigo_real, texto_real = conferir_pasta_nova(nova, agora)
    texto += "\n-- pasta nova (real) --\n" + texto_real
    if codigo_real != 0:
        codigo = 1
    rel = relatorio(
        agora, codigo, texto, metas(doc_nova, doc_antiga), medias_nova, medias_antiga
    )
    saida.mkdir(parents=True, exist_ok=True)
    arq = saida / f"sombra-{datetime.fromtimestamp(agora).strftime('%Y%m%d-%H%M%S')}.md"
    _gravar_privado(arq, rel)
    print(arq)
    return codigo


def _sintetico(pasta, ts, cpu_medio):
    """Pasta de telemetria sintética: atual.json e histórico de 5 min com `cpu.uso` em torno de `cpu_medio`."""
    doc = {
        "v": 1, "rev": 2, "host": "host-exemplo", "ts": ts, "cadencia_s": 5,
        "produtor": "nexobar/0.0.0 (linux)",
        "cpu": {"uso": cpu_medio, "temp": 54}, "ram": {"usada_gb": 6.1, "total_gb": 16},
        "ssd": {"ativo": 3, "livre_gb": 140, "temp": 41},
        "gpu": {"uso": 7, "temp": 48, "vram_mb": 2100, "vram_total_mb": 24564},
    }
    pasta.mkdir(parents=True, exist_ok=True)
    _gravar_privado(pasta / "atual.json", json.dumps(doc, separators=(",", ":")) + "\n")
    linhas = []
    for k in range(0, JANELA_S + 1, 30):
        x = json.loads(json.dumps(doc))
        x["ts"] = ts - JANELA_S + k
        x["cpu"]["uso"] = cpu_medio + (5 if k % 60 == 0 else -5)
        linhas.append(json.dumps(x, separators=(",", ":")))
    dia = datetime.fromtimestamp(ts).strftime("%Y-%m-%d") + ".jsonl"
    _gravar_privado(pasta / dia, "\n".join(linhas) + "\n")


def autoteste():
    """Caso sintético: pares aprovado e divergente em pasta temporária; confere o veredito do conferidor."""
    import tempfile

    ts = 1797297838
    falhas = []
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        nova = base / "nova"
        _sintetico(nova, ts, 10)
        for nome, cpu in (("antiga-ok", 12), ("antiga-div", 40)):
            _sintetico(base / nome, ts, cpu)
        esperado = {"antiga-ok": 0, "antiga-div": 1}
        for nome, codigo_esperado in esperado.items():
            saida = base / ("saida-" + nome)
            codigo = rodar_uma_vez(nova, base / nome, saida, ts)
            rel = next(saida.glob("sombra-*.md")).read_text(encoding="utf-8")
            if codigo != codigo_esperado:
                falhas.append(f"{nome}: código {codigo}, esperado {codigo_esperado}")
            if "fora-da-tolerancia:cpu.uso" in rel and codigo_esperado == 0:
                falhas.append(f"{nome}: média de 5 min não suavizou cpu.uso")
        # Pasta nova quebrada (v 2): o portão reprova mesmo com o par aprovado.
        quebrada = base / "nova-quebrada"
        _sintetico(quebrada, ts, 10)
        doc = json.loads((quebrada / "atual.json").read_text(encoding="utf-8"))
        doc["v"] = 2
        _gravar_privado(quebrada / "atual.json", json.dumps(doc, separators=(",", ":")) + "\n")
        codigo = rodar_uma_vez(quebrada, base / "antiga-ok", base / "saida-quebrada", ts)
        if codigo != 1:
            falhas.append(f"nova-quebrada: código {codigo}, esperado 1")
        # Nova com IA desligada (contas vazias) contra antiga com contas: aprovado sem --com-ia.
        ia_nova = base / "nova-ia"
        ia_antiga = base / "antiga-ia"
        _sintetico(ia_nova, ts, 10)
        _sintetico(ia_antiga, ts, 12)
        _gravar_privado(ia_nova / "ia.json", json.dumps({"v": 1, "rev": 2, "ts": ts, "contas": []}) + "\n")
        _gravar_privado(ia_antiga / "ia.json", json.dumps({
            "v": 1, "rev": 2, "ts": ts,
            "contas": [{"cliente": "claude", "chave": "0123456789abcdef", "conta": "a***@x.com"}],
        }) + "\n")
        codigo = rodar_uma_vez(ia_nova, ia_antiga, base / "saida-ia", ts)
        if codigo != 0:
            falhas.append(f"ia-desligada: código {codigo}, esperado 0")
        codigo = rodar_uma_vez(ia_nova, ia_antiga, base / "saida-ia-ligada", ts, com_ia=True)
        if codigo != 1:
            falhas.append(f"ia-desligada --com-ia: código {codigo}, esperado 1")
    for falha in falhas:
        print("FALHA", falha)
    print("autoteste da sombra: " + ("OK" if not falhas else f"{len(falhas)} falha(s)"))
    return 1 if falhas else 0


def main(argv=None):
    p = argparse.ArgumentParser(description="Sombra do serviço Rust contra o coletor antigo.")
    p.add_argument("--teste", action="store_true", help="autoteste com pares sintéticos")
    p.add_argument("--nova", help="pasta de telemetria do serviço novo")
    p.add_argument("--antiga", help="pasta de telemetria do coletor antigo")
    p.add_argument("--saida", help="pasta dos relatórios (fora das pastas comparadas)")
    p.add_argument("--com-ia", action="store_true",
                   help="compara também o ia.json (padrão: não; a IA vai pelo diagnosticar-claude)")
    p.add_argument("--uma-vez", action="store_true", help="uma rodada e sai")
    p.add_argument("--intervalo", type=int, default=300, help="segundos entre rodadas (padrão 300)")
    p.add_argument("--agora", type=int, help="epoch de referência (padrão: agora; uso em testes)")
    a = p.parse_args(argv)
    if a.teste:
        return autoteste()
    if a.intervalo < 60:
        p.error("--intervalo mínimo: 60 s")
    if not (a.nova and a.antiga and a.saida):
        p.error("informe --nova, --antiga e --saida (ou --teste)")
    nova = Path(a.nova).expanduser()
    antiga = Path(a.antiga).expanduser()
    saida = Path(a.saida).expanduser()
    if a.uma_vez or a.agora is not None:
        agora = a.agora if a.agora is not None else int(time.time())
        return rodar_uma_vez(nova, antiga, saida, agora, a.com_ia)
    try:
        while True:
            codigo = rodar_uma_vez(nova, antiga, saida, int(time.time()), a.com_ia)
            time.sleep(a.intervalo)
    except KeyboardInterrupt:
        return 0
    return codigo


if __name__ == "__main__":
    sys.exit(main())
