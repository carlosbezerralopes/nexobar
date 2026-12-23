#!/usr/bin/env python3
"""Conversor do histórico legado de telemetria (v 1, sem `rev`) para o formato rev 2.

Só biblioteca padrão; valida cada linha com `conferir-telemetria.py` (mesma pasta). Uso:
  converter-legado.py --entradas <entradas.json> --saida <pasta nova> [--ate AAAA-MM-DD]
  converter-legado.py --teste

Saída (`--saida`, pasta 0700 que não existe ou está vazia):
  saida/<máquina>/telemetria/AAAA-MM-DD.jsonl   (0600; mesmo desenho do `storage/` do central)
  saida/manifesto.json                          (contagens por fonte e por dia; sem caminho absoluto)
  saida/SHA256SUMS                              (só os `.jsonl`, `<sha>  <caminho relativo>`, em ordem;
                                                 `shasum -a 256 -c`)
Duas execuções sobre a mesma entrada dão o mesmo SHA256SUMS (o manifesto leva `gerado`).
Exit: 0 ok; 1 falha de leitura ou escrita; 2 uso ou recusa (saída não vazia, saída dentro de
fonte ou fonte dentro da saída, fonte que é link, entradas inválido).

`entradas.json` (`v` 1):
  {"v": 1,
   "maquinas": [
     {"nome": "worker-exemplo",          # pasta de saída (o `maquinas[].nome` do central)
      "ate": "2026-12-18",               # opcional; último dia (data de `hora`) que a carga leva
      "fontes": [
        {"rotulo": "backup",             # vai a `legado.fonte` e ao manifesto; [A-Za-z0-9._-]{1,40}
         "papel": "maquina",             # "maquina" (histórico da própria máquina) ou "coletor" (cópia do Mac)
         "prioridade": 2,                # número; maior vence conflito de `ts` entre fontes "maquina"
         "pasta": "/home/fulano/entrada/exemplo-backup"},   # só `AAAA-MM-DD.jsonl`, sem recursão
        {"rotulo": "mac", "papel": "coletor", "prioridade": 1,
         "pasta": "/home/fulano/entrada/exemplo-mac"}]}]}
`--ate` da CLI e `ate` da máquina: vale o menor.

Regras (mapa completo: plano da carga, seções 1 a 3):
- Chave de união: (máquina, `ts`). O dia da linha é a data de `hora`; linha inválida conta no dia do
  nome do arquivo. Linha inválida: JSON ruim, raiz que não é objeto, `v != 1`, `ts` não inteiro,
  `hora` ausente ou sem data.
- "coletor": descarta `recebido - ts > 60` (`velha`) e `ts` repetido (`dup_ts`). Entra só nos buracos
  maiores que 90 s do histórico "maquina" do dia (bordas do dia incluídas; intervalo aberto); dia
  sem histórico da máquina: o coletor inteiro.
- "maquina": `ts` igual e conteúdo igual conta `dup_ts`; conteúdo diferente conta `conflito_ts` e
  vence a fonte de maior prioridade. Duas fontes do mesmo papel na mesma máquina com a mesma
  prioridade são recusadas (exit 2): não há desempate.
- A união e os buracos são calculados antes da conversão e não são refeitos depois dos descartes:
  `linhas = p1_unicas + p2_nos_buracos - reprovada`.
- Linha com `rev >= 2` não é convertida: sai sem `recebido` e `rotulo`, com `legado`.
- Linha legada: `rev` 2, `produtor` `legado/telemetria.sh (convertido 1)`, `cadencia_s` 5, `legado`
  `{"fonte", "conversor"}`; some `gpu_intel`, `perfil` vazio e `fila`/`zscaler`/`ltx` nulos;
  `ia` v1 vira rev 2 (`id`, `principal`, `chave` pareada ou null, `conta` mascarada, `escopo` nas
  janelas `weekly_<modelo>`, `erro` saneado); `gpu.processos[].nome` vira o nome base; `top_cpu[].cmd`
  perde `/home/<u>`, `/Users/<u>`, `C:\\Users\\<u>` e e-mail.
- `cmd_cortado` conta o `cmd` que, mesmo saneado, ainda reprova (caminho, e-mail, token) e virou o `nome`.
- Linha que reprova no conferidor depois do saneamento é descartada (`reprovada`) e entra em
  `reprovadas_por_codigo` do manifesto.
- O `chave` só é pareado quando (`cliente`, máscara, `plano`) tem uma só `chave` rev 2 e um só e-mail
  legado no conjunto das entradas; senão fica null.
"""

import argparse
import bisect
import hashlib
import importlib.util
import json
import os
import re
import stat
import sys
import tempfile
import time
from collections import Counter
from datetime import date, datetime, timedelta, timezone
from pathlib import Path

VERSAO = 1
PRODUTOR = f"legado/telemetria.sh (convertido {VERSAO})"
BURACO_S = 90
VELHA_S = 60
ERRO_GENERICO = "erro na leitura (convertido)"
RE_ARQUIVO = re.compile(r"^(\d{4}-\d{2}-\d{2})\.jsonl$")
RE_DIA = re.compile(r"^\d{4}-\d{2}-\d{2}")
RE_ROTULO = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,39}$")
RE_MAQUINA = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,62}$")
RE_CAMINHO_HOME = re.compile(r"(?<![^\s\"'=:])/(?:home|Users)/[^/\s\"':]+")
RE_CAMINHO_WIN = re.compile(r"[A-Za-z]:[\\/]+Users[\\/]+[^\\/\s]+", re.IGNORECASE)
RE_CONTROLE = re.compile(r"[\x00-\x1f\x7f]")
CHAVES_TOPO = ("v", "rev", "host", "ts", "hora", "produtor", "cadencia_s", "cpu", "ram", "ssd",
               "gpu", "gpus", "discos", "volumes", "ventoinhas_rpm", "perfil", "top_cpu", "claude_sessoes",
               "uptime_s", "ia", "fila", "zscaler", "ltx", "legado")
DESCARTAR_TOPO = frozenset({"recebido", "rotulo", "gpu_intel"})
COMPLEMENTOS = ("fila", "zscaler", "ltx")
SANEADAS = ("cmd_caminho", "cmd_email", "cmd_cortado", "processo_nome", "conta_mascarada",
            "chave_pareada", "chave_nula", "erro_saneado")
DESCARTADAS = ("invalida", "velha", "dup_ts", "conflito_ts", "reprovada")


class Recusa(Exception):
    """Uso ou entrada recusada (exit 2)."""


def carregar_conferidor():
    caminho = Path(__file__).resolve().with_name("conferir-telemetria.py")
    spec = importlib.util.spec_from_file_location("conferir_telemetria", caminho)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


CONF = carregar_conferidor()


def _recusa_constante(nome):
    raise ValueError(f"constante {nome} não é JSON")


def serializar(doc):
    return json.dumps(doc, ensure_ascii=False, separators=(",", ":")) + "\n"


# ---------------------------------------------------------------- saneamento

def sanear_caminho(texto):
    """`/home/<u>` e `/Users/<u>` (regra de `cmd_saneado` do procfs.rs) e `C:\\Users\\<u>` viram `~`."""
    return RE_CAMINHO_WIN.sub("~", RE_CAMINHO_HOME.sub("~", texto))


def sanear_email(texto):
    return CONF.RE_EMAIL.sub(lambda m: CONF.mascarar(m.group(0)) or "***", texto)


def texto_aprovado(texto):
    rel = CONF.Relatorio()
    CONF.varrer({"x": texto}, "", "x", rel)
    return not rel.erros()


def sanear_cmd(cmd, nome, cont):
    s1 = sanear_caminho(cmd)
    s2 = sanear_email(s1)
    if s1 != cmd:
        cont["cmd_caminho"] += 1
    if s2 != s1:
        cont["cmd_email"] += 1
    if not texto_aprovado(s2) and isinstance(nome, str):
        cont["cmd_cortado"] += 1
        return nome
    return s2


def sanear_erro(erro, cont):
    if erro is None:
        return None
    novo = ERRO_GENERICO
    if isinstance(erro, str):
        t = RE_CONTROLE.sub(" ", erro)[:CONF.TAM_ERRO]
        if texto_aprovado(t):
            novo = t
    if novo != erro:
        cont["erro_saneado"] += 1
    return novo


def nome_base(nome):
    if not isinstance(nome, str):
        return nome
    base = re.split(r"[\\/]", nome.rstrip("\\/"))[-1]
    return base or nome


def mascara_conta(conta):
    """Máscara de `mascarar` do conferidor; sem `@` útil ou fora de `RE_MASCARADO`: None."""
    if not isinstance(conta, str):
        return None
    m = CONF.mascarar(conta)
    return m if m is not None and CONF.RE_MASCARADO.match(m) else None


# ---------------------------------------------------------------- conversão

def converter_conta(c, indice, cont, principais):
    if not isinstance(c, dict):
        return c
    cliente = c.get("cliente")
    mascara = mascara_conta(c.get("conta"))
    plano = c.get("plano")
    chave = None
    if mascara is not None:
        cont["conta_mascarada"] += 1
        par = (cliente, mascara, plano)
        if len(indice.chaves.get(par, ())) == 1 and len(indice.emails.get(par, ())) == 1:
            chave = next(iter(indice.chaves[par]))
    cont["chave_pareada" if chave else "chave_nula"] += 1
    primeira = cliente not in principais
    principais.add(cliente)
    out = {"cliente": cliente, "id": cliente, "principal": primeira, "chave": chave, "conta": mascara}
    for k in ("plano", "lido"):
        if k in c:
            out[k] = c[k]
    out["erro"] = sanear_erro(c.get("erro"), cont)
    if isinstance(c.get("janelas"), list):
        out["janelas"] = [converter_janela(j) for j in c["janelas"]]
    elif "janelas" in c:
        out["janelas"] = c["janelas"]
    for k, v in c.items():
        if k not in out and k not in ("conta", "erro"):
            out[k] = v
    return out


def converter_janela(j):
    if not isinstance(j, dict):
        return j
    jid = j.get("id")
    if isinstance(jid, str) and CONF.RE_JANELA_MODELO.match(jid) and "escopo" not in j:
        return dict(j, escopo="modelo")
    return j


def converter_ia(ia, indice, cont):
    out = {"v": 1, "rev": 2, "produtor": PRODUTOR, "cadencia_s": 600}
    contas = ia.get("contas")
    if isinstance(contas, list):
        principais = set()
        out["contas"] = [converter_conta(c, indice, cont, principais) for c in contas]
    elif "contas" in ia:
        out["contas"] = contas
    return out


def rev_da(doc):
    r = doc.get("rev")
    return r if type(r) is int else 1


def converter_linha(doc, rotulo, indice, cont):
    """Devolve a linha rev 2 (nova). `cont` recebe as contagens de saneamento."""
    legado = {"fonte": rotulo, "conversor": VERSAO}
    src = {k: v for k, v in doc.items() if k not in DESCARTAR_TOPO}
    if rev_da(doc) >= 2:
        src["legado"] = legado
        return src
    src["rev"] = 2
    src["produtor"] = PRODUTOR
    src["cadencia_s"] = 5
    if src.get("perfil") in ("", None):
        src.pop("perfil", None)
    for k in COMPLEMENTOS:
        if k in src and src[k] is None:
            del src[k]
    gpu = src.get("gpu")
    if isinstance(gpu, dict) and isinstance(gpu.get("processos"), list):
        procs = []
        for p in gpu["processos"]:
            if isinstance(p, dict) and isinstance(p.get("nome"), str) and nome_base(p["nome"]) != p["nome"]:
                p = dict(p, nome=nome_base(p["nome"]))
                cont["processo_nome"] += 1
            procs.append(p)
        src["gpu"] = dict(gpu, processos=procs)
    if isinstance(src.get("top_cpu"), list):
        tops = []
        for t in src["top_cpu"]:
            if isinstance(t, dict) and isinstance(t.get("cmd"), str):
                t = dict(t, cmd=sanear_cmd(t["cmd"], t.get("nome"), cont))
            tops.append(t)
        src["top_cpu"] = tops
    ia = src.get("ia")
    if isinstance(ia, dict) and rev_da(ia) < 2:
        src["ia"] = converter_ia(ia, indice, cont)
    src["legado"] = legado
    ordem = [k for k in CHAVES_TOPO if k in src]
    ordem += [k for k in src if k not in CHAVES_TOPO]
    return {k: src[k] for k in ordem}


# ---------------------------------------------------------------- leitura

class Indice:
    """(cliente, máscara, plano) -> chaves rev 2 e e-mails legados vistos em todas as entradas."""

    def __init__(self):
        self.chaves = {}
        self.emails = {}

    def ver(self, ia):
        if not isinstance(ia, dict) or not isinstance(ia.get("contas"), list):
            return
        rev2 = rev_da(ia) >= 2
        for c in ia["contas"]:
            if not isinstance(c, dict):
                continue
            mascara = mascara_conta(c.get("conta"))
            if mascara is None:
                continue
            par = (c.get("cliente"), mascara, c.get("plano"))
            if rev2:
                if isinstance(c.get("chave"), str) and CONF.RE_CHAVE.match(c["chave"]):
                    self.chaves.setdefault(par, set()).add(c["chave"])
            else:
                self.emails.setdefault(par, set()).add(c["conta"])


class Linha:
    __slots__ = ("ts", "dia", "papel", "rotulo", "raw", "recebido")

    def __init__(self, ts, dia, papel, rotulo, raw, recebido):
        self.ts, self.dia, self.papel, self.rotulo, self.raw, self.recebido = ts, dia, papel, rotulo, raw, recebido


def parse_linha(raw):
    """Objeto legível ou None."""
    try:
        doc = json.loads(raw.decode("utf-8"), parse_constant=_recusa_constante)
    except (UnicodeDecodeError, ValueError):
        return None
    if not isinstance(doc, dict) or type(doc.get("v")) is not int or doc["v"] != 1:
        return None
    if type(doc.get("ts")) is not int or not isinstance(doc.get("hora"), str) or not RE_DIA.match(doc["hora"]):
        return None
    return doc


def ler_fonte(f, ate, indice, dias_invalidos, apos_ate):
    """Lê `AAAA-MM-DD.jsonl` da pasta; devolve (linhas, arquivos do manifesto)."""
    linhas, arquivos = [], []
    for p in sorted(f["pasta"].iterdir()):
        m = RE_ARQUIVO.match(p.name)
        if not m or not p.is_file():
            continue
        with open(p, "rb") as fh:
            dados = fh.read()
        n = inval = 0
        for raw in dados.split(b"\n"):
            raw = raw.rstrip(b"\r")
            if not raw.strip():
                continue
            n += 1
            doc = parse_linha(raw)
            if doc is None:
                inval += 1
                if ate is None or m.group(1) <= ate:
                    dias_invalidos[m.group(1)] += 1
                continue
            indice.ver(doc.get("ia"))
            dia = doc["hora"][:10]
            if ate is not None and dia > ate:
                apos_ate[0] += 1
                continue
            rec = doc.get("recebido")
            linhas.append(Linha(doc["ts"], dia, f["papel"], f["rotulo"], raw,
                                rec if type(rec) is int else None))
        arquivos.append({"nome": p.name, "bytes": len(dados), "sha256": hashlib.sha256(dados).hexdigest(),
                         "linhas": n, "invalidas": inval})
    return linhas, arquivos


# ---------------------------------------------------------------- união

def unir(linhas_p1, linhas_p2, desc):
    """P1: um por `ts` (a primeira da ordem de prioridade vence). P2: velhas e repetidas saem."""
    p1 = {}
    for ln in linhas_p1:
        atual = p1.get(ln.ts)
        if atual is None:
            p1[ln.ts] = ln
        elif parse_linha(atual.raw) == parse_linha(ln.raw):
            desc[atual.dia]["dup_ts"] += 1
        else:
            desc[atual.dia]["conflito_ts"] += 1
    p2 = {}
    for ln in linhas_p2:
        if ln.recebido is not None and ln.recebido - ln.ts > VELHA_S:
            desc[ln.dia]["velha"] += 1
        elif ln.ts in p2:
            desc[ln.dia]["dup_ts"] += 1
        else:
            p2[ln.ts] = ln
    return p1, p2


def preencher(p1_dia, p2_dia):
    """P2 do dia que cai em buraco de P1 maior que BURACO_S. Sem P1: tudo."""
    if not p1_dia:
        return sorted(p2_dia)
    ts1 = sorted(p1_dia)
    todos = [*ts1, *p2_dia]
    ini, fim = min(todos), max(todos)
    buracos = [(a, b) for a, b in zip(ts1, ts1[1:]) if b - a > BURACO_S]
    if ts1[0] - ini > BURACO_S:
        buracos.append((ini - 1, ts1[0]))
    if fim - ts1[-1] > BURACO_S:
        buracos.append((ts1[-1], fim + 1))
    buracos.sort()
    inicios = [a for a, _ in buracos]
    achados = []
    for t in sorted(p2_dia):
        if t in p1_dia:
            continue
        i = bisect.bisect_left(inicios, t) - 1
        if i >= 0 and buracos[i][0] < t < buracos[i][1]:
            achados.append(t)
    return achados


# ---------------------------------------------------------------- execução

def validar_nome(valor, regex, o_que):
    if not isinstance(valor, str) or not regex.match(valor):
        raise Recusa(f"entradas: {o_que} inválido")
    return valor


def ler_entradas(caminho):
    try:
        doc = json.loads(Path(caminho).read_text(encoding="utf-8"), parse_constant=_recusa_constante)
    except (OSError, ValueError) as e:
        raise Recusa(f"entradas ilegível: {e}")
    if not isinstance(doc, dict) or doc.get("v") != 1 or not isinstance(doc.get("maquinas"), list) or not doc["maquinas"]:
        raise Recusa("entradas: precisa de {\"v\": 1, \"maquinas\": [...]}")
    maquinas, nomes = [], set()
    for m in doc["maquinas"]:
        if not isinstance(m, dict):
            raise Recusa("entradas: máquina precisa ser objeto")
        nome = validar_nome(m.get("nome"), RE_MAQUINA, "nome de máquina")
        if nome in nomes:
            raise Recusa(f"entradas: máquina repetida {nome}")
        nomes.add(nome)
        ate = m.get("ate")
        if ate is not None:
            try:
                date.fromisoformat(ate)
            except (TypeError, ValueError):
                raise Recusa(f"entradas: ate inválido em {nome}")
        fontes, rotulos = [], set()
        for f in m.get("fontes") or []:
            if not isinstance(f, dict):
                raise Recusa("entradas: fonte precisa ser objeto")
            rot = validar_nome(f.get("rotulo"), RE_ROTULO, "rótulo")
            if (nome, rot) in rotulos:
                raise Recusa(f"entradas: rótulo repetido em {nome}")
            rotulos.add((nome, rot))
            if f.get("papel") not in ("maquina", "coletor"):
                raise Recusa(f"entradas: papel de {rot} precisa ser maquina ou coletor")
            if type(f.get("prioridade")) is not int:
                raise Recusa(f"entradas: prioridade de {rot} precisa ser inteiro")
            if not isinstance(f.get("pasta"), str) or not f["pasta"]:
                raise Recusa(f"entradas: pasta de {rot} ausente")
            fontes.append({"rotulo": rot, "papel": f["papel"], "prioridade": f["prioridade"],
                           "pasta": Path(f["pasta"]).expanduser()})
        if not fontes:
            raise Recusa(f"entradas: {nome} sem fontes")
        pares = [(f["papel"], f["prioridade"]) for f in fontes]
        if len(set(pares)) != len(pares):
            raise Recusa(f"entradas: {nome} tem fontes do mesmo papel com a mesma prioridade")
        maquinas.append({"nome": nome, "ate": ate, "fontes": fontes})
    return maquinas


def conferir_caminhos(maquinas, saida):
    saida = Path(saida).expanduser()
    if saida.is_symlink():
        raise Recusa("a saída é um link")
    if saida.exists() and (not saida.is_dir() or any(saida.iterdir())):
        raise Recusa("a saída existe e não está vazia")
    rsaida = saida.resolve(strict=False)
    for m in maquinas:
        for f in m["fontes"]:
            p = f["pasta"]
            if p.is_symlink():
                raise Recusa(f"a fonte {f['rotulo']} é um link")
            if not p.is_dir():
                raise Recusa(f"a fonte {f['rotulo']} não é uma pasta")
            for j in p.glob("*.jsonl"):
                if j.is_symlink():
                    raise Recusa(f"a fonte {f['rotulo']} tem arquivo que é link")
            rp = p.resolve()
            if rsaida == rp or rsaida.is_relative_to(rp) or rp.is_relative_to(rsaida):
                raise Recusa(f"a saída e a fonte {f['rotulo']} se contêm")
    return saida


def escrever(caminho, dados):
    fd = os.open(caminho, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "wb") as fh:
        fh.write(dados)
    os.chmod(caminho, 0o600)


def pasta_privada(p):
    p.mkdir(parents=True, exist_ok=True)
    os.chmod(p, 0o700)


def converter(maquinas, saida, ate_cli=None, agora=None):
    """Roda a carga. Devolve o manifesto (dict)."""
    saida = conferir_caminhos(maquinas, saida)
    pasta_privada(saida)
    indice = Indice()
    lidas = []  # (maquina, linhas, arquivos por fonte, dias_invalidos, apos_ate)
    for m in maquinas:
        ate = min([a for a in (ate_cli, m["ate"]) if a], default=None)
        m["ate_efetivo"] = ate
        fontes = sorted(m["fontes"], key=lambda f: (-f["prioridade"], f["rotulo"]))
        linhas, arq_fontes = [], {}
        dias_inv, apos = Counter(), [0]
        for f in fontes:
            ln, arqs = ler_fonte(f, ate, indice, dias_inv, apos)
            linhas += ln
            arq_fontes[f["rotulo"]] = arqs
        lidas.append((m, fontes, linhas, arq_fontes, dias_inv, apos[0]))

    manifesto = {"v": 1, "conversor": {"nome": "converter-legado.py", "versao": VERSAO},
                 "gerado": int(time.time()) if agora is None else agora,
                 "regra": {"buraco_s": BURACO_S, "velha_s": VELHA_S,
                           "prioridade": "maior vence; mesma prioridade no mesmo papel é recusada"},
                 "fontes": [], "maquinas": [], "dias": [], "sem_fonte": [], "reprovadas_por_codigo": {}}
    sumas = []
    reprovadas_campos = Counter()
    for m, fontes, linhas, arq_fontes, dias_inv, apos in lidas:
        for f in fontes:
            manifesto["fontes"].append({"rotulo": f["rotulo"], "maquina": m["nome"], "papel": f["papel"],
                                        "prioridade": f["prioridade"], "arquivos": arq_fontes[f["rotulo"]]})
        desc = {}

        class _D(dict):
            def __missing__(self, k):
                self[k] = Counter()
                return self[k]
        desc = _D()
        p1, p2 = unir([x for x in linhas if x.papel == "maquina"], [x for x in linhas if x.papel == "coletor"], desc)
        por_dia_p1, por_dia_p2 = {}, {}
        for ln in p1.values():
            por_dia_p1.setdefault(ln.dia, {})[ln.ts] = ln
        for ln in p2.values():
            por_dia_p2.setdefault(ln.dia, {})[ln.ts] = ln
        saida_maq = saida / m["nome"] / "telemetria"
        dias_saida = []
        for dia in sorted(set(por_dia_p1) | set(por_dia_p2)):
            d1, d2 = por_dia_p1.get(dia, {}), por_dia_p2.get(dia, {})
            escolhidas = [d1[t] for t in d1] + [d2[t] for t in preencher(d1, d2)]
            n_p2 = len(escolhidas) - len(d1)
            escolhidas.sort(key=lambda x: x.ts)
            cont, saidas, por_fonte = Counter(), [], Counter()
            convertidas = passadas = 0
            for ln in escolhidas:
                doc = parse_linha(ln.raw)
                c = Counter()
                novo = converter_linha(doc, ln.rotulo, indice, c)
                rel = CONF.Relatorio()
                CONF.checar_atual(novo, "linha", rel, agora=None)
                if rel.erros():
                    desc[dia]["reprovada"] += 1
                    for _, _, cod, msg in rel.erros():
                        reprovadas_campos[(cod, re.sub(r"\[\d+\]", "[]", msg.split(":")[0])[:80])] += 1
                        manifesto["reprovadas_por_codigo"][cod] = manifesto["reprovadas_por_codigo"].get(cod, 0) + 1
                    continue
                cont.update(c)
                saidas.append((ln.ts, serializar(novo)))
                por_fonte[ln.rotulo] += 1
                if rev_da(doc) >= 2:
                    passadas += 1
                else:
                    convertidas += 1
            if not saidas:
                continue
            pasta_privada(saida_maq.parent)
            pasta_privada(saida_maq)
            dados = "".join(s for _, s in saidas).encode("utf-8")
            escrever(saida_maq / f"{dia}.jsonl", dados)
            tss = [t for t, _ in saidas]
            d = desc[dia]
            d["invalida"] = dias_inv.get(dia, 0)
            manifesto["dias"].append({
                "maquina": m["nome"], "dia": dia, "arquivo": f"{m['nome']}/telemetria/{dia}.jsonl",
                "bytes": len(dados), "sha256": hashlib.sha256(dados).hexdigest(), "linhas": len(saidas),
                "p1_unicas": len(d1), "p2_nos_buracos": n_p2, "por_fonte": dict(sorted(por_fonte.items())),
                "convertidas": convertidas, "rev2_passadas": passadas,
                "descartadas": {k: d[k] for k in DESCARTADAS},
                "saneadas": {k: cont[k] for k in SANEADAS},
                "ts_min": tss[0], "ts_max": tss[-1],
                "buracos_s": sum(b - a for a, b in zip(tss, tss[1:]) if b - a > BURACO_S)})
            dias_saida.append(dia)
            sumas.append((f"{m['nome']}/telemetria/{dia}.jsonl", hashlib.sha256(dados).hexdigest()))
        manifesto["maquinas"].append({"nome": m["nome"], "ate": m["ate_efetivo"], "apos_ate": apos})
        if dias_saida:
            d0, d1_ = date.fromisoformat(dias_saida[0]), date.fromisoformat(dias_saida[-1])
            presentes = set(dias_saida)
            for k in range((d1_ - d0).days + 1):
                dia = (d0 + timedelta(days=k)).isoformat()
                if dia not in presentes:
                    manifesto["sem_fonte"].append({"maquina": m["nome"], "dia": dia})
    sumas.sort()
    escrever(saida / "SHA256SUMS", "".join(f"{h}  {n}\n" for n, h in sumas).encode("utf-8"))
    manifesto["reprovadas_por_codigo_e_campo"] = [
        {"codigo": c, "campo": campo, "n": n} for (c, campo), n in sorted(reprovadas_campos.items())]
    escrever(saida / "manifesto.json", (json.dumps(manifesto, ensure_ascii=False, indent=2) + "\n").encode("utf-8"))
    return manifesto


def resumo(man):
    por_maq = {}
    for d in man["dias"]:
        t = por_maq.setdefault(d["maquina"], Counter())
        t["dias"] += 1
        t["linhas"] += d["linhas"]
        t["p1"] += d["p1_unicas"]
        t["p2"] += d["p2_nos_buracos"]
        for k, v in d["descartadas"].items():
            t[k] += v
    for nome, t in sorted(por_maq.items()):
        print(f"{nome}: {t['dias']} dia(s), {t['linhas']} linha(s) (p1 {t['p1']}, p2 nos buracos {t['p2']}); "
              + ", ".join(f"{k} {t[k]}" for k in DESCARTADAS))
    for r in man["reprovadas_por_codigo_e_campo"]:
        print(f"reprovada {r['codigo']} em {r['campo']}: {r['n']}")
    if man["sem_fonte"]:
        print(f"sem fonte: {len(man['sem_fonte'])} dia(s)")


# ---------------------------------------------------------------- teste

BASE = int(datetime(2026, 12, 1, 12, 0, 0, tzinfo=timezone(timedelta(hours=-3))).timestamp())
FUSO = timezone(timedelta(hours=-3))

LINHA_LEGADA = (
    '{"v":1,"host":"host-exemplo","ts":1796137200,"hora":"2026-12-01T12:00:00-03:00",'
    '"cpu":{"uso":10,"temp":50,"load1":0.5},"ram":{"usada_gb":4.8,"total_gb":15,"instalada_gb":16,"swap_gb":0.1},'
    '"ssd":{"uso":95,"livre_gb":25,"temp":44,"ativo":61,"leitura_bs":0,"escrita_bs":4},"gpu":null,'
    '"gpu_intel":{"uso":1},"ventoinhas_rpm":[3173],"perfil":"","top_cpu":[{"pid":10,"cpu":96.9,"ram_mb":1,"nome":"sh",'
    '"cmd":"sh -c /home/fulano/x"}],"ltx":null,"fila":{"item_atual":null,"itens_rodando":[],"ocupado":false},'
    '"zscaler":null,"claude_sessoes":1,"uptime_s":490531,'
    '"ia":{"v":1,"contas":[{"cliente":"claude","conta":"fulano@example.com","plano":"Max","lido":1796137100,'
    '"erro":null,"janelas":[{"id":"session","nome":"Sessão","uso":10.0,"reset":1796150000},'
    '{"id":"weekly_fable","nome":"Fable","uso":3,"reset":1796600000}]}]},"recebido":1796137205}'
)
ESPERADA = (
    '{"v":1,"rev":2,"host":"host-exemplo","ts":1796137200,"hora":"2026-12-01T12:00:00-03:00",'
    '"produtor":"legado/telemetria.sh (convertido 1)","cadencia_s":5,'
    '"cpu":{"uso":10,"temp":50,"load1":0.5},"ram":{"usada_gb":4.8,"total_gb":15,"instalada_gb":16,"swap_gb":0.1},'
    '"ssd":{"uso":95,"livre_gb":25,"temp":44,"ativo":61,"leitura_bs":0,"escrita_bs":4},"gpu":null,'
    '"ventoinhas_rpm":[3173],"top_cpu":[{"pid":10,"cpu":96.9,"ram_mb":1,"nome":"sh","cmd":"sh -c ~/x"}],'
    '"claude_sessoes":1,"uptime_s":490531,'
    '"ia":{"v":1,"rev":2,"produtor":"legado/telemetria.sh (convertido 1)","cadencia_s":600,'
    '"contas":[{"cliente":"claude","id":"claude","principal":true,"chave":null,"conta":"f***@example.com",'
    '"plano":"Max","lido":1796137100,"erro":null,"janelas":[{"id":"session","nome":"Sessão","uso":10.0,'
    '"reset":1796150000},{"id":"weekly_fable","nome":"Fable","uso":3,"reset":1796600000,"escopo":"modelo"}]}]},'
    '"fila":{"item_atual":null,"itens_rodando":[],"ocupado":false},'
    '"legado":{"fonte":"bk","conversor":1}}\n'
)


def autoteste():
    casos = []

    def reg(nome, ok, detalhe=""):
        casos.append((nome, bool(ok), detalhe))

    def hora(ts, fuso=FUSO):
        return datetime.fromtimestamp(ts, fuso).isoformat()

    def leg(ts, fuso=FUSO, **extra):
        """Linha legada mínima válida em `ts`."""
        d = {"v": 1, "host": "host-exemplo", "ts": ts, "hora": hora(ts, fuso),
             "cpu": {"uso": 1, "temp": 40, "load1": 0.1}, "ram": {"usada_gb": 1.0, "total_gb": 8},
             "ssd": {"uso": 1}, "gpu": None, "ventoinhas_rpm": [], "perfil": "", "top_cpu": [],
             "ltx": None, "fila": None, "zscaler": None, "claude_sessoes": 0, "uptime_s": 10}
        d.update(extra)
        return d

    with tempfile.TemporaryDirectory(prefix="converter-legado-") as tmp:
        tmp = Path(tmp)
        n = [0]

        def montar(fontes_por_maquina):
            """fontes_por_maquina: {maquina: {"ate":.., "fontes":[(rotulo, papel, prio, {arquivo: [linha|str|bytes]})]}}"""
            n[0] += 1
            raiz = tmp / f"cenario{n[0]}"
            maquinas = []
            for maq, spec in fontes_por_maquina.items():
                fs = []
                for rot, papel, prio, arquivos in spec["fontes"]:
                    pasta = raiz / "entrada" / maq / rot
                    pasta.mkdir(parents=True)
                    for nome, linhas in arquivos.items():
                        corpo = b""
                        for ln in linhas:
                            if isinstance(ln, dict):
                                ln = json.dumps(ln, ensure_ascii=False)
                            corpo += (ln.encode("utf-8") if isinstance(ln, str) else ln) + b"\n"
                        (pasta / nome).write_bytes(corpo)
                    fs.append({"rotulo": rot, "papel": papel, "prioridade": prio, "pasta": pasta})
                maquinas.append({"nome": maq, "ate": spec.get("ate"), "fontes": fs})
            return raiz, maquinas

        def rodar(spec, ate=None):
            raiz, maquinas = montar(spec)
            saida = raiz / "saida"
            man = converter(maquinas, saida, ate_cli=ate, agora=1)
            return saida, man

        def ler_saida(saida, maq, dia):
            p = saida / maq / "telemetria" / f"{dia}.jsonl"
            return [json.loads(x) for x in p.read_text(encoding="utf-8").splitlines()] if p.exists() else []

        def dia_de(ts):
            return hora(ts)[:10]

        D = dia_de(BASE)

        # 1. Linha legada completa -> linha rev 2 esperada, byte a byte (literal).
        saida, man = rodar({"m1": {"fontes": [("bk", "maquina", 1, {"2026-12-01.jsonl": [LINHA_LEGADA]})]}})
        obtido = (saida / "m1" / "telemetria" / "2026-12-01.jsonl").read_text(encoding="utf-8")
        reg("1 linha legada completa vira a linha rev 2 esperada, byte a byte", obtido == ESPERADA,
            f"obtido={obtido!r}")

        # 2. Máscara de conta, conta sem @, e-mail no cmd.
        ia = {"v": 1, "contas": [
            {"cliente": "claude", "conta": "fulano@example.com", "plano": "Max", "lido": BASE, "erro": None, "janelas": []},
            {"cliente": "codex", "conta": "Equipe Exemplo", "plano": "Pro", "lido": BASE, "erro": None, "janelas": []}]}
        top = [{"pid": 1, "cpu": 1.0, "ram_mb": 1, "nome": "x", "cmd": "x --user fulano@example.com"}]
        saida, man = rodar({"m2": {"fontes": [("bk", "maquina", 1, {f"{D}.jsonl": [leg(BASE, ia=ia, top_cpu=top)]})]}})
        o = ler_saida(saida, "m2", D)[0]
        contas = o["ia"]["contas"]
        reg("2 conta com e-mail vira máscara, sem @ vira null, e-mail no cmd vira máscara",
            contas[0]["conta"] == "f***@example.com" and contas[1]["conta"] is None
            and o["top_cpu"][0]["cmd"] == "x --user f***@example.com"
            and man["dias"][0]["saneadas"]["cmd_email"] == 1 and man["dias"][0]["saneadas"]["conta_mascarada"] == 1,
            json.dumps(o["ia"])[:200])

        # 3. Caminhos, token e nome base.
        top = [{"pid": 1, "cpu": 1.0, "ram_mb": 1, "nome": "a", "cmd": "a /home/fulano/x"},
               {"pid": 2, "cpu": 1.0, "ram_mb": 1, "nome": "b", "cmd": "b /Users/beltrano"},
               {"pid": 3, "cpu": 1.0, "ram_mb": 1, "nome": "c", "cmd": "c C:\\Users\\ciclano\\x"},
               {"pid": 4, "cpu": 1.0, "ram_mb": 1, "nome": "d", "cmd": "d --key sk-abcdefgh12345678"}]
        gpu = {"uso": 1, "temp": 40, "vram_mb": 10, "vram_total_mb": 100, "watts": 5.0,
               "processos": [{"pid": 9, "vram_mb": 5, "nome": "/usr/bin/python3"},
                             {"pid": 8, "vram_mb": 5, "nome": "C:\\Programas\\app.exe"}]}
        saida, man = rodar({"m3": {"fontes": [("bk", "maquina", 1, {f"{D}.jsonl": [leg(BASE, top_cpu=top, gpu=gpu)]})]}})
        o = ler_saida(saida, "m3", D)[0]
        cmds = [t["cmd"] for t in o["top_cpu"]]
        reg("3 cmd: /home, /Users, C:\\Users viram ~; token vira nome; gpu.processos[].nome vira nome base",
            cmds == ["a ~/x", "b ~", "c ~\\x", "d"]
            and [p["nome"] for p in o["gpu"]["processos"]] == ["python3", "app.exe"]
            and man["dias"][0]["saneadas"]["cmd_cortado"] == 1 and man["dias"][0]["saneadas"]["processo_nome"] == 2,
            str(cmds))

        # 3b. Limite à esquerda e usuário sem aspas nem `:`.
        reg("3b /home e /Users só viram ~ no início, após espaço, aspas, = ou :; aspas e : preservados",
            sanear_caminho("/var/home/u/x") == "/var/home/u/x" and sanear_caminho("/home/a:/home/b") == "~:~"
            and sanear_caminho('"/home/u/x"') == '"~/x"' and sanear_caminho("a=/Users/u b") == "a=~ b",
            str([sanear_caminho(x) for x in ("/var/home/u/x", "/home/a:/home/b", '"/home/u/x"')]))

        # 4. escopo, perfil vazio, blocos nulos, gpu_intel.
        ia = {"v": 1, "contas": [{"cliente": "claude", "conta": None, "plano": "Max", "lido": BASE, "erro": None,
                                  "janelas": [{"id": "weekly_fable", "nome": "F", "uso": 1, "reset": None}]}]}
        saida, man = rodar({"m4": {"fontes": [("bk", "maquina", 1, {f"{D}.jsonl": [leg(BASE, ia=ia, gpu_intel={"uso": 1})]})]}})
        o = ler_saida(saida, "m4", D)[0]
        reg("4 weekly_fable ganha escopo; perfil vazio, fila/zscaler/ltx nulos e gpu_intel somem",
            o["ia"]["contas"][0]["janelas"][0]["escopo"] == "modelo"
            and not ({"perfil", "fila", "zscaler", "ltx", "gpu_intel"} & set(o)), str(sorted(o)))

        # 5. Duas fontes P1 sobrepostas.
        a = leg(BASE, claude_sessoes=1)
        b = leg(BASE, claude_sessoes=2)
        saida, man = rodar({"m5": {"fontes": [
            ("novo", "maquina", 2, {f"{D}.jsonl": [a, leg(BASE + 30)]}),
            ("velho", "maquina", 1, {f"{D}.jsonl": [b, leg(BASE + 30), leg(BASE + 60)]})]}})
        o = ler_saida(saida, "m5", D)
        d = man["dias"][0]
        reg("5 P1 sobreposta: uma linha por ts; conteúdo diferente fica a de maior prioridade e conta conflito_ts",
            [x["ts"] for x in o] == [BASE, BASE + 30, BASE + 60] and o[0]["claude_sessoes"] == 1
            and d["descartadas"]["conflito_ts"] == 1 and d["descartadas"]["dup_ts"] == 1
            and o[0]["legado"]["fonte"] == "novo", str(d["descartadas"]))

        # 6. P2 só nos buracos; velha e repetida descartadas; dia sem P1 inteiro.
        p1 = [leg(BASE + k) for k in (0, 30, 60, 200, 230)]
        p2 = [leg(BASE - 100, recebido=BASE - 99), leg(BASE + 10), leg(BASE + 100, recebido=BASE + 101),
              leg(BASE + 100, recebido=BASE + 102), leg(BASE + 120, recebido=BASE + 120 + 61),
              leg(BASE + 330, recebido=BASE + 331)]
        outro = BASE + 86400
        p2_outro = [leg(outro + k * 30) for k in range(3)]
        saida, man = rodar({"m6": {"fontes": [
            ("bk", "maquina", 2, {f"{D}.jsonl": p1}),
            ("mac", "coletor", 1, {f"{D}.jsonl": p2, f"{dia_de(outro)}.jsonl": p2_outro})]}})
        o = ler_saida(saida, "m6", D)
        d = next(x for x in man["dias"] if x["dia"] == D)
        esperado = [BASE - 100, BASE, BASE + 30, BASE + 60, BASE + 100, BASE + 200, BASE + 230, BASE + 330]
        reg("6 P2 só nos buracos acima de 90 s (bordas incluídas); velha e ts repetido descartados; dia sem P1 inteiro",
            [x["ts"] for x in o] == esperado and d["descartadas"]["velha"] == 1 and d["descartadas"]["dup_ts"] == 1
            and d["p2_nos_buracos"] == 3 and len(ler_saida(saida, "m6", dia_de(outro))) == 3,
            f"{[x - BASE for x in (y['ts'] for y in o)]} {d['descartadas']}")

        # 7. Máquina em UTC: o dia vem de `hora`, não do nome do arquivo.
        utc = timezone.utc
        t_utc = int(datetime(2026, 12, 3, 0, 30, 0, tzinfo=utc).timestamp())
        saida, man = rodar({"m7": {"fontes": [("mac", "coletor", 1, {"2026-12-02.jsonl": [leg(t_utc, fuso=utc)]})]}})
        reg("7 relógio em UTC: o dia do arquivo de saída vem da data de hora",
            len(ler_saida(saida, "m7", "2026-12-03")) == 1 and not (saida / "m7" / "telemetria" / "2026-12-02.jsonl").exists(), "")

        # 8. Dia misto: rev 2 passa sem recebido/rotulo; ia rev 2 em linha legada passa como veio.
        r2 = json.loads(ESPERADA)
        r2.update(ts=BASE + 600, hora=hora(BASE + 600), recebido=BASE + 601, rotulo="x")
        r2.pop("legado")
        ia2 = {"v": 1, "rev": 2, "produtor": "nexobar/0.7.5 (linux)", "cadencia_s": 600, "contas": []}
        saida, man = rodar({"m8": {"fontes": [("mac", "coletor", 1, {f"{D}.jsonl": [leg(BASE, ia=ia2), r2]})]}})
        o = ler_saida(saida, "m8", D)
        reg("8 dia misto: rev 2 sem recebido/rotulo e com legado; ia rev 2 passa como veio",
            len(o) == 2 and o[0]["ia"] == ia2 and "recebido" not in o[1] and "rotulo" not in o[1]
            and o[1]["legado"]["fonte"] == "mac" and o[1]["produtor"] == "legado/telemetria.sh (convertido 1)"
            and man["dias"][0]["rev2_passadas"] == 1, str(o[1].get("legado")))

        # 9. Pareamento de chave.
        def contas_ia(*emails, rev2=False, chave=None):
            cs = []
            for e in emails:
                c = {"cliente": "claude", "conta": e, "plano": "Max", "lido": BASE, "erro": None, "janelas": []}
                if rev2:
                    c.update(id="claude", principal=True, chave=chave)
                cs.append(c)
            d = {"v": 1, "contas": cs}
            return dict(d, rev=2) if rev2 else d
        saida, man = rodar({"m9": {"fontes": [("bk", "maquina", 1, {f"{D}.jsonl": [
            leg(BASE, ia=contas_ia("fulano@example.com")),
            leg(BASE + 30, ia=contas_ia("f***@example.com", rev2=True, chave="0123456789abcdef"))]})]}})
        o = ler_saida(saida, "m9", D)
        unico = o[0]["ia"]["contas"][0]["chave"] == "0123456789abcdef"
        saida2, man2 = rodar({"m9": {"fontes": [("bk", "maquina", 1, {f"{D}.jsonl": [
            leg(BASE, ia=contas_ia("fulano@example.com")), leg(BASE + 30, ia=contas_ia("fabiano@example.com")),
            leg(BASE + 60, ia=contas_ia("f***@example.com", rev2=True, chave="0123456789abcdef"))]})]}})
        o2 = ler_saida(saida2, "m9", D)
        reg("9 chave: caso único preenche; dois e-mails com a mesma máscara dão null",
            unico and o2[0]["ia"]["contas"][0]["chave"] is None and o2[1]["ia"]["contas"][0]["chave"] is None
            and man["dias"][0]["saneadas"]["chave_pareada"] == 1 and man2["dias"][0]["saneadas"]["chave_nula"] == 2,
            "")

        # 10. JSON inválido contado sem abortar; --ate corta os dias; linha reprovada é descartada e contada.
        d2 = dia_de(BASE + 86400)
        ruim = leg(BASE + 15, top_cpu=[{"pid": 1, "cpu": 1.0, "ram_mb": 1, "nome": "x@example.com", "cmd": "x"}])
        corpo = [leg(BASE), '{"v":1,"ts":', "[1]", {"v": 2, "ts": 1, "hora": "2026-12-01"}, ruim, leg(BASE + 30)]
        saida, man = rodar({"m10": {"ate": D, "fontes": [("bk", "maquina", 1, {
            f"{D}.jsonl": corpo, f"{d2}.jsonl": [leg(BASE + 86400)]})]}})
        d = man["dias"][0]
        reg("10 inválidas contadas sem abortar; ate corta os dias; reprovada descartada e contada",
            d["descartadas"]["invalida"] == 3 and d["descartadas"]["reprovada"] == 1 and d["linhas"] == 2
            and not (saida / "m10" / "telemetria" / f"{d2}.jsonl").exists() and man["maquinas"][0]["apos_ate"] == 1
            and man["reprovadas_por_codigo"].get("email-inteiro") == 1, str(d["descartadas"]))
        saida, man = rodar({"m10": {"fontes": [("bk", "maquina", 1, {f"{D}.jsonl": [leg(BASE)], f"{d2}.jsonl": [leg(BASE + 86400)]})]}}, ate=D)
        reg("10b --ate da CLI corta os dias", len(man["dias"]) == 1, "")

        # 11. Recusas (código 2).
        raiz, maquinas = montar({"m11": {"fontes": [("bk", "maquina", 1, {f"{D}.jsonl": [leg(BASE)]})]}})
        entradas = raiz / "entradas.json"
        entradas.write_text(json.dumps({"v": 1, "maquinas": [{"nome": "m11", "fontes": [
            {"rotulo": "bk", "papel": "maquina", "prioridade": 1, "pasta": str(maquinas[0]["fontes"][0]["pasta"])}]}]}))
        cheia = raiz / "cheia"
        cheia.mkdir()
        (cheia / "x").write_text("x")
        dentro = maquinas[0]["fontes"][0]["pasta"] / "saida"
        reg("11a saída não vazia: código 2", main(["--entradas", str(entradas), "--saida", str(cheia)]) == 2)
        reg("11b saída dentro da fonte: código 2", main(["--entradas", str(entradas), "--saida", str(dentro)]) == 2)
        reg("11c fonte dentro da saída: código 2",
            main(["--entradas", str(entradas), "--saida", str(raiz / "entrada")]) == 2)
        if os.name == "posix":
            alvo = raiz / "alvo"
            alvo.mkdir()
            (alvo / f"{D}.jsonl").write_text(json.dumps(leg(BASE)) + "\n")
            elo = raiz / "elo"
            elo.symlink_to(alvo)
            ent2 = raiz / "entradas2.json"
            ent2.write_text(json.dumps({"v": 1, "maquinas": [{"nome": "m11", "fontes": [
                {"rotulo": "bk", "papel": "maquina", "prioridade": 1, "pasta": str(elo)}]}]}))
            reg("11d fonte que é link: código 2", main(["--entradas", str(ent2), "--saida", str(raiz / "s2")]) == 2)
            arq_elo = raiz / "arq-elo"
            arq_elo.mkdir()
            (arq_elo / f"{D}.jsonl").symlink_to(alvo / f"{D}.jsonl")
            ent3 = raiz / "entradas3.json"
            ent3.write_text(json.dumps({"v": 1, "maquinas": [{"nome": "m11", "fontes": [
                {"rotulo": "bk", "papel": "maquina", "prioridade": 1, "pasta": str(arq_elo)}]}]}))
            reg("11e arquivo da fonte que é link: código 2", main(["--entradas", str(ent3), "--saida", str(raiz / "s3")]) == 2)
        else:
            reg("11d/e link: pulado neste sistema (não é POSIX)", True)
        ent4 = raiz / "entradas4.json"
        pasta = str(maquinas[0]["fontes"][0]["pasta"])
        ent4.write_text(json.dumps({"v": 1, "maquinas": [{"nome": "m11", "fontes": [
            {"rotulo": "a", "papel": "maquina", "prioridade": 1, "pasta": pasta},
            {"rotulo": "b", "papel": "maquina", "prioridade": 1, "pasta": pasta}]}]}))
        reg("11g mesma prioridade no mesmo papel: código 2", main(["--entradas", str(ent4), "--saida", str(raiz / "s4")]) == 2)
        reg("11f entrada válida: código 0", main(["--entradas", str(entradas), "--saida", str(raiz / "ok")]) == 0)

        # 12. Duas execuções: mesmo SHA256SUMS; a saída passa em --historico --exigir-rev 2.
        spec = {"ma": {"fontes": [("bk", "maquina", 2, {f"{D}.jsonl": p1}), ("mac", "coletor", 1, {f"{D}.jsonl": p2})]},
                "mb": {"fontes": [("bk", "maquina", 1, {"2026-12-01.jsonl": [LINHA_LEGADA]})]}}
        raiz, maquinas = montar(spec)
        converter(maquinas, raiz / "s1", agora=1)
        converter(maquinas, raiz / "s2", agora=2)
        s1, s2 = (raiz / "s1" / "SHA256SUMS").read_bytes(), (raiz / "s2" / "SHA256SUMS").read_bytes()
        erros = 0
        for maq in ("ma", "mb"):
            rel = CONF.Relatorio()
            CONF.conferir_historico(raiz / "s1" / maq / "telemetria", rel, exigir_rev=2)
            erros += len(rel.erros())
        modos = True
        if os.name == "posix":
            modos = (stat.S_IMODE((raiz / "s1").stat().st_mode) == 0o700
                     and stat.S_IMODE((raiz / "s1" / "ma" / "telemetria").stat().st_mode) == 0o700
                     and stat.S_IMODE((raiz / "s1" / "ma" / "telemetria" / f"{D}.jsonl").stat().st_mode) == 0o600)
        reg("12 mesmo SHA256SUMS em duas execuções; 0 erro no conferidor (--historico --exigir-rev 2); modos 0700/0600",
            s1 == s2 and s1 and erros == 0 and modos, f"erros={erros} modos={modos}")
        sums_ok = all(
            hashlib.sha256((raiz / "s1" / nome).read_bytes()).hexdigest() == h
            for h, nome in (ln.split("  ", 1) for ln in s1.decode().splitlines()))
        reg("12b SHA256SUMS bate com os arquivos", sums_ok, "")

    for nome, ok, detalhe in casos:
        print(f"ok    {nome}" if ok else f"FALHA {nome} ({detalhe})")
    falhas = [c for c in casos if not c[1]]
    print(f"{len(casos)} caso(s), {len(falhas)} falha(s).")
    return 1 if falhas else 0


def main(argv=None):
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8")
    p = argparse.ArgumentParser(description="Converte o histórico legado de telemetria para rev 2.")
    p.add_argument("--entradas", help="entradas.json (ver a docstring)")
    p.add_argument("--saida", help="pasta de saída: não existe ou está vazia")
    p.add_argument("--ate", help="último dia (AAAA-MM-DD) que a carga leva")
    p.add_argument("--teste", action="store_true", help="autoteste com entradas sintéticas")
    a = p.parse_args(argv)
    if a.teste:
        return autoteste()
    if not (a.entradas and a.saida):
        p.error("informe --entradas e --saida, ou --teste")
    try:
        if a.ate:
            try:
                date.fromisoformat(a.ate)
            except ValueError:
                raise Recusa("--ate inválido (AAAA-MM-DD)")
        man = converter(ler_entradas(a.entradas), a.saida, a.ate)
    except Recusa as e:
        print(f"recusado: {e}", file=sys.stderr)
        return 2
    except OSError as e:
        print(f"falha de E/S: {e.strerror}", file=sys.stderr)
        return 1
    resumo(man)
    return 0


if __name__ == "__main__":
    sys.exit(main())
