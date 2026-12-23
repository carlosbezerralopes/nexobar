#!/usr/bin/env python3
"""Conferidor do contrato de telemetria do NexoBar (docs/SERVICO-TELEMETRIA.md).

Só biblioteca padrão. Uso:
  conferir-telemetria.py --pasta <telemetria> [--comparar <pasta antiga>] [--tolerancia N]
  conferir-telemetria.py --config <servico.json>
  conferir-telemetria.py --historico <pasta> [--exigir-rev 2]
  conferir-telemetria.py --teste

--historico confere só os `*.jsonl` da pasta (sem `atual.json`): cada linha passa pelo
`checar_atual` inteiro (sem idade) e pela varredura. É o modo da carga do histórico legado.
Com --exigir-rev N, linha sem `rev >= N` é erro `rev-ausente`. Pasta sem `*.jsonl` é erro.

Saída: 0 sem erro (avisos podem existir); 1 com violação do contrato; 2 uso.
Erro é violação do contrato (inclui atual velho e ia velho: serviço parado).
Aviso é estado válido que merece atenção: conta com erro, valor fora da faixa,
rev desconhecida, complemento velho, estado ausente, conta nova na sombra.
"""

import argparse
import hashlib
import json
import math
import os
import re
import stat
import sys
import tempfile
import time
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent
FIXTURES = RAIZ / "fixtures" / "telemetria"
CONTRATO = RAIZ / "docs" / "SERVICO-TELEMETRIA.md"
REF_TESTE = 1797274800  # ts das fixtures; o --teste roda com este "agora"

TAM_ATUAL = 64 * 1024
TAM_COMPLEMENTO = 16 * 1024
TAM_IA = 64 * 1024
RE_NOME_REMOTO = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,62}$")
TAM_ERRO = 120
RESERVADAS = frozenset({
    "v", "rev", "host", "ts", "hora", "produtor", "cadencia_s", "cpu", "ram", "ssd",
    "gpu", "gpus", "discos", "volumes", "ventoinhas_rpm", "top_cpu", "claude_sessoes", "uptime_s",
    "ia", "perfil",
})
RE_NOME_COMPLEMENTO = re.compile(r"^[a-z][a-z0-9_]{0,31}$")
RE_ID_CONTA = re.compile(r"^(claude(:[0-9a-f]{8})?|codex|kiro|antigravity|copilot)$")
RE_CHAVE = re.compile(r"^[0-9a-f]{16}$")
RE_MASCARADO = re.compile(r"^.\*\*\*@[^@]+$")
RE_EMAIL = re.compile(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}")
# Letra de unidade vale só fora de token e não em esquema de URL: `https://` e `file:` não contam.
# `file:///C:/x` conta (o C vem depois de barra, não de letra). Ver docs/SERVICO-TELEMETRIA.md.
RE_CAMINHO = re.compile(r"(?<![A-Za-z0-9])[A-Za-z]:(?:\\|/(?!/))|/home/|/Users/")
# Trecho de URL com esquema `xxx://` (exceto `file:`): `/home/` e `/Users/` dentro dele não são caminho.
RE_URL = re.compile(r"(?<![A-Za-z0-9+.-])(?!file:)[A-Za-z][A-Za-z0-9+.-]*://\S*")
RE_TOKEN = re.compile(r"sk-[A-Za-z0-9_-]{8,}|gh[po]_[A-Za-z0-9]{8,}|Bearer\s|eyJ[A-Za-z0-9_-]{8,}")
RE_CONTROLE = re.compile(r"[\x00-\x1f\x7f]")
RE_DISCO = re.compile(r"^disk:\d+$")
PROIBIDAS = frozenset({
    "token", "access_token", "refresh_token", "password", "senha", "secret",
    "cookie", "apikey", "api_key", "authorization",
})
JANELAS = frozenset({"session", "weekly", "credits", "bonus",
                     "primary", "secondary", "premium", "chat", "completions"})
RE_JANELA_MODELO = re.compile(r"^weekly_[a-z0-9][a-z0-9._-]{0,47}$")  # id de modelo pode ter ponto
ESCOPOS = frozenset({"modelo"})  # ausente = janela da conta
ATIVIDADES = frozenset({"ativo", "aguardando"})  # ausente = não informada
TAM_FONTE = 40
TAM_NOME = 80
TAM_TIPO = 24
RE_PCI = re.compile(r"^[0-9a-f]{4}:[0-9a-f]{4}@[0-9a-f]{2}:[0-9a-f]{2}\.[0-7]$")
ESTADOS_REMOTO = frozenset({"conectando", "conectado", "desconectado"})
FAIXAS_SERVICO = {"maquina_s": (2, 15), "ia_s": (120, 3600), "retencao_dias": (1, 365)}
CAMPOS_PRESENCA = ("v", "host", "cpu", "ram", "ssd", "gpu", "ventoinhas_rpm",
                   "top_cpu", "claude_sessoes", "uptime_s", "ia")
CAMPOS_NUMERICOS = (("cpu.uso", "pontos"), ("ram.usada_gb", "gb"),
                    ("ssd.ativo", "pontos"), ("ssd.livre_gb", "gb"), ("gpu.uso", "pontos"))


class Relatorio:
    def __init__(self):
        self.itens = []  # (nivel, arquivo, codigo, mensagem)

    def erro(self, arq, cod, msg):
        self.itens.append(("ERRO", arq, cod, msg))

    def aviso(self, arq, cod, msg):
        self.itens.append(("AVISO", arq, cod, msg))

    def info(self, arq, msg):
        self.itens.append(("INFO", arq, "", msg))

    def erros(self):
        return [i for i in self.itens if i[0] == "ERRO"]

    def codigos(self, nivel=None):
        return {i[2] for i in self.itens if i[2] and (nivel is None or i[0] == nivel)}

    def imprimir(self):
        for nivel, arq, cod, msg in self.itens:
            marca = f"[{cod}] " if cod else ""
            print(f"{nivel:<5} {arq}: {marca}{msg}")
        avisos = sum(1 for i in self.itens if i[0] == "AVISO")
        print(f"Resultado: {len(self.erros())} erro(s), {avisos} aviso(s).")


def _recusa_constante(nome):
    raise ValueError(f"constante {nome} não é JSON")


def ler_json(caminho, rel, linha_unica=True, limite=None):
    """Lê um objeto JSON com as regras de bytes do contrato. Devolve None e registra erro."""
    arq = caminho.name
    try:
        b = caminho.read_bytes()
    except OSError as e:
        rel.erro(arq, "ausente", f"não lido: {e.strerror}")
        return None
    if b.startswith(b"\xef\xbb\xbf"):
        rel.erro(arq, "bom", "arquivo com BOM; o contrato pede UTF-8 sem BOM")
        return None
    if limite is not None and len(b) > limite:
        rel.erro(arq, "tamanho", f"{len(b)} bytes; o limite é {limite}")
        return None
    if linha_unica and (not b.endswith(b"\n") or b.count(b"\n") != 1 or b"\r" in b):
        rel.erro(arq, "formato-linha", "precisa ser uma linha de JSON terminada em LF, sem CR")
        return None
    try:
        doc = json.loads(b.decode("utf-8"), parse_constant=_recusa_constante)
    except (UnicodeDecodeError, ValueError) as e:
        rel.erro(arq, "json-invalido", f"não é JSON UTF-8 válido: {e}")
        return None
    if not isinstance(doc, dict):
        rel.erro(arq, "json-invalido", "a raiz precisa ser um objeto")
        return None
    return doc


def checar_versao(doc, arq, rel):
    v = doc.get("v")
    if type(v) is not int or v != 1:
        rel.erro(arq, "v-invalido", f"v precisa ser o inteiro 1 (veio {v!r})")
    if "rev" in doc:
        rev = doc["rev"]
        if type(rev) is not int or rev < 1:
            rel.erro(arq, "rev-invalido", "rev precisa ser inteiro positivo")
        elif rev not in (1, 2):
            rel.aviso(arq, "rev-desconhecida", f"rev {rev}: o leitor confere só as revisões 1 e 2")


def tem_caminho(texto):
    """Caminho pessoal fora de URL: tira os trechos `xxx://` (menos `file:`) antes de casar."""
    return RE_CAMINHO.search(RE_URL.sub(" ", texto)) is not None


def varrer(valor, caminho, arq, rel, caminhos=True):
    """Campos proibidos: chaves de credencial, e-mail inteiro, caminho pessoal e token.

    caminhos=False para o servico.json, que leva caminhos legítimos (pasta_trabalho).
    """
    if isinstance(valor, dict):
        for chave, sub in valor.items():
            onde = f"{caminho}.{chave}" if caminho else str(chave)
            if str(chave).lower() in PROIBIDAS:
                rel.erro(arq, "campo-proibido", f"chave '{chave}' em {caminho or 'raiz'}")
            varrer(sub, onde, arq, rel, caminhos)
    elif isinstance(valor, list):
        for i, sub in enumerate(valor):
            varrer(sub, f"{caminho}[{i}]", arq, rel, caminhos)
    elif isinstance(valor, str):
        if RE_EMAIL.search(valor):
            rel.erro(arq, "email-inteiro", f"e-mail inteiro em {caminho}")
        if caminhos and tem_caminho(valor):
            rel.erro(arq, "caminho-pessoal", f"caminho em {caminho}")
        if RE_TOKEN.search(valor):
            rel.erro(arq, "token", f"possível token em {caminho}")


def _texto_curto(v, limite):
    return isinstance(v, str) and 1 <= len(v) <= limite and not RE_CONTROLE.search(v)


def checar_bloco_hw(b, onde, arq, rel):
    """Campos do adendo G01a num bloco de hardware (cpu, ram, ssd, gpu, item de gpus[] ou discos[])."""
    if "motivo" in b and b["motivo"] is not None and not _texto_curto(b["motivo"], TAM_ERRO):
        rel.erro(arq, "motivo-invalido", f"{onde}.motivo: texto de 1 a {TAM_ERRO} caracteres, sem controle")
    if "nome" in b and not _texto_curto(b["nome"], TAM_NOME):
        rel.erro(arq, "nome-invalido", f"{onde}.nome: texto de 1 a {TAM_NOME} caracteres, sem controle")
    if "tipo" in b and not _texto_curto(b["tipo"], TAM_TIPO):
        rel.erro(arq, "tipo-invalido", f"{onde}.tipo: texto de 1 a {TAM_TIPO} caracteres, sem controle")
    for campo in ("temp", "temp_media"):
        v = b.get(campo)
        if v is not None and not _numero(v):
            rel.erro(arq, "temp-invalida", f"{onde}.{campo} precisa ser número ou null")
    t, m = b.get("temp"), b.get("temp_media")
    if _numero(t) and _numero(m) and m > t:
        rel.erro(arq, "temp-media-acima-do-maximo", f"{onde}: temp_media {m} maior que temp {t} (temp é o máximo)")


def _numero_finito_nao_negativo(v):
    return _numero(v) and math.isfinite(v) and v >= 0


def checar_volumes(lista, arq, rel, ids_discos):
    """`volumes` (só o Windows grava): ausente é válido; presente, é lista de objetos."""
    if not isinstance(lista, list):
        rel.erro(arq, "bloco-invalido", "volumes precisa ser lista")
        return
    if not lista:
        rel.erro(arq, "bloco-invalido", "volumes vazio: sem volume válido o campo fica ausente")
    sistemas = 0
    for i, item in enumerate(lista):
        onde = f"volumes[{i}]"
        if not isinstance(item, dict):
            rel.erro(arq, "bloco-invalido", f"{onde} precisa ser objeto")
            continue
        if not _texto_curto(item.get("nome"), TAM_NOME):
            rel.erro(arq, "nome-invalido", f"{onde}.nome: texto de 1 a {TAM_NOME} caracteres, sem controle")
        total, livre = item.get("total_gb"), item.get("livre_gb")
        for campo, valor in (("total_gb", total), ("livre_gb", livre)):
            if campo not in item or (valor is not None and not _numero_finito_nao_negativo(valor)):
                rel.erro(arq, "volume-invalido", f"{onde}.{campo} precisa ser número finito não negativo ou null")
        if _numero_finito_nao_negativo(total) and _numero_finito_nao_negativo(livre) and livre > total:
            rel.erro(arq, "volume-livre-acima-do-total", f"{onde}: livre_gb {livre} maior que total_gb {total}")
        if "uso" not in item or (item["uso"] is not None and not _numero_finito_nao_negativo(item["uso"])):
            rel.erro(arq, "volume-invalido", f"{onde}.uso precisa ser número finito não negativo ou null")
        elif _numero(item["uso"]) and item["uso"] > 100:
            rel.erro(arq, "volume-uso-fora-da-faixa", f"{onde}.uso {item['uso']}; faixa 0 a 100")
        # Campos opcionais: ausentes ou null são válidos; outros produtores não os gravam.
        if "sistema" in item:
            if item["sistema"] is not True:
                rel.erro(arq, "volume-invalido", f"{onde}.sistema, quando presente, é true (nunca false)")
            else:
                sistemas += 1
        if "disco" in item and not (isinstance(item["disco"], str) and RE_DISCO.match(item["disco"]) and item["disco"] in ids_discos):
            rel.erro(arq, "volume-disco-invalido", f"{onde}.disco precisa ser disk:<n> presente em discos[]")
        if item.get("ativo") is not None and not (_numero_finito_nao_negativo(item.get("ativo")) and item["ativo"] <= 100):
            rel.erro(arq, "volume-invalido", f"{onde}.ativo precisa ser número de 0 a 100 ou null")
        for campo in ("leitura_bs", "escrita_bs"):
            if item.get(campo) is not None and not _numero_finito_nao_negativo(item.get(campo)):
                rel.erro(arq, "volume-invalido", f"{onde}.{campo} precisa ser número não negativo ou null")
    if sistemas > 1:
        rel.erro(arq, "volume-sistema-repetido", "mais de um volume com sistema: true; a pasta do Windows está em um só volume")


def checar_atual(doc, arq, rel, agora=None):
    checar_versao(doc, arq, rel)
    varrer({k: v for k, v in doc.items() if k != "ia"}, "", arq, rel)  # "ia" é varrido por checar_ia
    if type(doc.get("ts")) is not int:
        rel.erro(arq, "ts-invalido", "ts precisa ser inteiro (epoch)")
    if not isinstance(doc.get("host"), str) or not doc["host"]:
        rel.erro(arq, "host-invalido", "host ausente ou vazio")
    cad = 5
    rev = doc.get("rev", 1)
    if type(rev) is int and rev >= 2:
        if not isinstance(doc.get("produtor"), str):
            rel.erro(arq, "produtor-invalido", "produtor ausente em rev 2")
        c = doc.get("cadencia_s")
        if type(c) is not int or not 2 <= c <= 15:
            rel.erro(arq, "cadencia-fora-da-faixa", f"cadencia_s {c!r}; faixa 2 a 15")
        else:
            cad = c
    for bloco in ("cpu", "ram", "ssd", "gpu"):
        # `null` é válido: o `telemetria.sh` e o serviço gravam `"gpu": null` sem GPU.
        if doc.get(bloco) is not None and not isinstance(doc[bloco], dict):
            rel.erro(arq, "bloco-invalido", f"{bloco} precisa ser objeto ou null")
    for bloco, prefixo in (("gpus", "gpu"), ("discos", "disk")):
        lista = doc.get(bloco)
        if lista is None:
            continue
        if not isinstance(lista, list):
            rel.erro(arq, "bloco-invalido", f"{bloco} precisa ser lista")
            continue
        for item in lista:
            if not isinstance(item, dict) or not re.match(rf"^{prefixo}:\d+$", str(item.get("id", ""))):
                rel.erro(arq, "id-invalido", f"{bloco}: id deve ser {prefixo}:N")
            if isinstance(item, dict):
                checar_bloco_hw(item, f"{bloco}[{item.get('id')}]", arq, rel)
                if bloco == "gpus" and "pci" in item and not (isinstance(item["pci"], str) and RE_PCI.match(item["pci"])):
                    rel.erro(arq, "pci-invalido", f"gpus[{item.get('id')}].pci: formato <vendor>:<device>@<bus>:<dev>.<fn>, hexadecimal minúsculo")
    if "volumes" in doc:
        discos = doc.get("discos")
        ids = {d.get("id") for d in discos if isinstance(d, dict)} if isinstance(discos, list) else set()
        checar_volumes(doc["volumes"], arq, rel, ids)
    for bloco in ("cpu", "ram", "ssd", "gpu"):
        if isinstance(doc.get(bloco), dict):
            checar_bloco_hw(doc[bloco], bloco, arq, rel)
    # `gpu` descreve a GPU principal de `gpus[]` (maior vram_total_mb); nome que não está na
    # lista indica um sensor que confundiu as duas (os leitores legados leem só `gpu`).
    if isinstance(doc.get("gpu"), dict) and isinstance(doc.get("gpus"), list):
        nome_gpu = doc["gpu"].get("nome")
        nomes_gpus = {i.get("nome") for i in doc["gpus"] if isinstance(i, dict) and isinstance(i.get("nome"), str)}
        if isinstance(nome_gpu, str) and nomes_gpus and nome_gpu not in nomes_gpus:
            rel.aviso(arq, "gpu-fora-de-gpus", f"gpu.nome {nome_gpu!r} não é o nome de nenhum item de gpus[]")
    if agora is not None and type(doc.get("ts")) is int:
        limite = max(3 * cad, 15)
        idade = agora - doc["ts"]
        if idade > limite:
            rel.erro(arq, "atual-velho", f"ts com {idade} s; limite {limite} s (serviço parado?)")
    if isinstance(doc.get("ia"), dict):
        checar_ia(doc["ia"], f"{arq}#ia", rel, agora)
    elif doc.get("ia") is not None:
        varrer(doc["ia"], "ia", arq, rel)


def checar_janela(j, rot, arq, rel):
    if not isinstance(j, dict):
        rel.erro(arq, "janela-invalida", f"{rot}: janela precisa ser objeto")
        return
    jid, esc = j.get("id"), j.get("escopo")
    if "escopo" in j and esc not in ESCOPOS:
        rel.erro(arq, "escopo-invalido", f"{rot}: escopo fora de {sorted(ESCOPOS)} (ausente = conta)")
        return
    por_modelo = isinstance(jid, str) and RE_JANELA_MODELO.match(jid) is not None
    if jid not in JANELAS and not por_modelo:
        rel.erro(arq, "janela-invalida", f"{rot}: id de janela {jid!r} fora de {sorted(JANELAS)} e de weekly_<modelo>")
    elif por_modelo != (esc == "modelo"):
        rel.erro(arq, "escopo-incoerente", f"{rot}: janela {jid!r}: escopo 'modelo' vai com id weekly_<modelo>, e só com ele")


def checar_ia(doc, arq, rel, agora=None):
    checar_versao(doc, arq, rel)
    rev = doc.get("rev", 1)
    rev2 = type(rev) is int and rev >= 2
    if not rev2 and isinstance(doc.get("contas"), list):
        # rev 1 (ia-contas.py): "conta" leva o e-mail inteiro, o displayName ou o organizationName.
        # É formato legado: vira aviso, não erro. O resto do documento segue as regras comuns.
        sem_conta = dict(doc, contas=[{k: v for k, v in c.items() if k != "conta"} if isinstance(c, dict) else c
                                      for c in doc["contas"]])
        varrer(sem_conta, "", arq, rel)
    else:
        varrer(doc, "", arq, rel)
    cad = doc.get("cadencia_s", 300)
    if type(cad) is not int:
        cad = 300
    contas = doc.get("contas")
    if not isinstance(contas, list):
        rel.erro(arq, "contas-invalidas", "contas precisa ser lista")
        return
    grupos = {}
    chaves = set()
    for i, c in enumerate(contas):
        rot = f"{arq}[{i}]"
        if not isinstance(c, dict):
            rel.erro(arq, "conta-invalida", f"{rot} não é objeto")
            continue
        grupos.setdefault(c.get("cliente"), []).append(c)
        if rev2:
            if not RE_ID_CONTA.match(str(c.get("id"))):
                rel.erro(arq, "id-invalido", f"{rot}: id {c.get('id')!r}")
            chave = c.get("chave")
            if chave is not None:
                if not (isinstance(chave, str) and RE_CHAVE.match(chave)):
                    rel.erro(arq, "chave-invalida", f"{rot}: chave precisa ser 16 hex minúsculos ou null")
                elif chave in chaves:
                    rel.erro(arq, "chave-duplicada", f"{rot}: chave repetida")
                else:
                    chaves.add(chave)
        conta = c.get("conta")
        if not rev2 and isinstance(conta, str):
            if RE_EMAIL.search(conta):
                rel.aviso(arq, "rev1-email-inteiro", f"{rot}: formato legado com e-mail inteiro; o serviço novo grava a máscara")
            elif tem_caminho(conta) or RE_TOKEN.search(conta):
                rel.erro(arq, "caminho-pessoal", f"{rot}: conta com caminho ou token")
        elif conta is not None and not (isinstance(conta, str) and RE_MASCARADO.match(conta)):
            rel.erro(arq, "conta-nao-mascarada", f"{rot}: conta precisa ser e-mail mascarado ou null")
        erro_c = c.get("erro")
        if erro_c is not None:
            if not isinstance(erro_c, str) or len(erro_c) > TAM_ERRO or RE_CONTROLE.search(erro_c):
                rel.erro(arq, "erro-invalido", f"{rot}: erro até {TAM_ERRO} caracteres, sem saída de CLI")
            rel.aviso(arq, "conta-com-erro", f"{rot}: consulta indisponível; o leitor mostra indisponível")
        elif agora is not None:
            lido = c.get("lido")
            if type(lido) is not int:
                rel.erro(arq, "lido-invalido", f"{rot}: sem erro, lido precisa ser epoch")
            elif agora - lido > cad + 120:
                rel.erro(arq, "ia-velho", f"{rot}: lido há {agora - lido} s; limite {cad + 120} s")
        if "atividade" in c and c["atividade"] not in ATIVIDADES:
            rel.erro(arq, "atividade-invalida", f"{rot}: atividade fora de {sorted(ATIVIDADES)} (ausente = não informada)")
        if "atividade_ts" in c and not (type(c["atividade_ts"]) is int and c["atividade_ts"] > 0):
            rel.erro(arq, "atividade-ts-invalido", f"{rot}: atividade_ts precisa ser epoch inteiro")
        if "fonte" in c and not _texto_curto(c["fonte"], TAM_FONTE):
            rel.erro(arq, "fonte-invalida", f"{rot}: fonte é texto de 1 a {TAM_FONTE} caracteres, sem controle")
        if "sessoes" in c and not (type(c["sessoes"]) is int and c["sessoes"] >= 0):
            rel.erro(arq, "sessoes-invalido", f"{rot}: sessoes precisa ser inteiro de 0 em diante (ausente = não informada)")
        janelas = c.get("janelas")
        if not isinstance(janelas, list):
            rel.erro(arq, "janelas-invalidas", f"{rot}: janelas precisa ser lista")
        else:
            for j in janelas:
                checar_janela(j, rot, arq, rel)
    if rev2:
        for cliente, itens in grupos.items():
            marcas = [i for i, c in enumerate(itens) if c.get("principal") is True]
            if marcas and marcas[0] != 0:
                rel.erro(arq, "principal-fora-de-ordem", f"a conta principal de '{cliente}' precisa vir primeiro")


def checar_servico(doc, arq, rel):
    checar_versao(doc, arq, rel)
    varrer(doc, "", arq, rel, caminhos=False)
    aplicado = {}
    for chave, (lo, hi) in FAIXAS_SERVICO.items():
        v = doc.get(chave)
        if v is None:
            continue
        if type(v) is not int:
            rel.erro(arq, f"tipo-invalido:{chave}", f"{chave} precisa ser inteiro")
            continue
        ajuste = min(max(v, lo), hi)
        if ajuste != v:
            rel.aviso(arq, f"fora-da-faixa:{chave}", f"{v} vira {ajuste} (faixa {lo} a {hi})")
        aplicado[chave] = ajuste
    maquina = aplicado.get("maquina_s", 5)
    hs = doc.get("historico_s", 30)
    if type(hs) is not int:
        rel.erro(arq, "tipo-invalido:historico_s", "historico_s precisa ser inteiro")
    else:
        ajuste = min(max(hs, maquina), 300)
        if ajuste != hs:
            rel.aviso(arq, "fora-da-faixa:historico_s", f"{hs} vira {ajuste} (faixa {maquina} a 300)")
    if "publicar" in doc and type(doc["publicar"]) is not bool:
        rel.erro(arq, "tipo-invalido:publicar", "publicar precisa ser booleano")
    prov = doc.get("provedores")
    if prov is not None and (not isinstance(prov, dict) or any(type(x) is not bool for x in prov.values())):
        rel.erro(arq, "provedores-invalidos", "provedores precisa mapear nome para booleano")
    claude = doc.get("claude")
    if isinstance(claude, dict):
        if not isinstance(claude.get("contas", []), list):
            rel.erro(arq, "contas-invalidas", "claude.contas precisa ser lista")
        for c in claude.get("contas", []) if isinstance(claude.get("contas", []), list) else []:
            if not isinstance(c, dict) or not re.match(r"^claude(:[0-9a-f]{8})?$", str(c.get("id"))):
                rel.erro(arq, "id-invalido", f"conta do Claude com id {c.get('id') if isinstance(c, dict) else c!r}")
    remotos = doc.get("remotos", [])
    if not isinstance(remotos, list):
        rel.erro(arq, "remotos-invalidos", "remotos precisa ser lista")
        return
    for r in remotos:
        ok = (isinstance(r, dict) and isinstance(r.get("nome"), str) and isinstance(r.get("sistema"), str)
              and isinstance(r.get("tentativas"), list)
              and all(isinstance(t, list) and all(isinstance(x, str) for x in t) for t in r["tentativas"]))
        if not ok:
            rel.erro(arq, "remoto-invalido", "entrada de remoto sem nome, sistema ou tentativas válidas")
        elif not RE_NOME_REMOTO.match(r["nome"]):
            rel.erro(arq, "remoto-nome-invalido", f"nome de remoto {r['nome']!r} fora de {RE_NOME_REMOTO.pattern}")
        if isinstance(r, dict) and "acordar" in r:
            a = r["acordar"]
            if not (isinstance(a, list) and a and all(isinstance(x, str) and x and not RE_CONTROLE.search(x) for x in a)):
                rel.erro(arq, "acordar-invalido", "acordar precisa ser lista não vazia de argumentos (texto), sem controle")


def checar_remoto_estado(doc, arq, rel):
    checar_versao(doc, arq, rel)
    varrer(doc, "", arq, rel)
    if doc.get("estado") not in ESTADOS_REMOTO:
        rel.erro(arq, "estado-invalido", f"estado precisa ser um de {sorted(ESTADOS_REMOTO)}")
    if type(doc.get("desde")) is not int:
        rel.erro(arq, "desde-invalido", "desde precisa ser epoch")


def checar_complemento(caminho, rel, agora=None, maquina_s=5, mtime=None):
    arq = caminho.name
    nome = caminho.stem
    if not RE_NOME_COMPLEMENTO.match(nome):
        rel.erro(arq, "nome-invalido", f"nome '{nome}' não casa ^[a-z][a-z0-9_]{{0,31}}$")
    elif nome in RESERVADAS:
        rel.erro(arq, "nome-reservado", f"'{nome}' é chave reservada do esquema")
    doc = ler_json(caminho, rel, True, TAM_COMPLEMENTO)
    if doc is None:
        return
    varrer(doc, "", arq, rel)
    if agora is not None and mtime is not None:
        limite = max(3 * maquina_s, 30)
        idade = agora - mtime
        if idade > limite:
            rel.aviso(arq, "complemento-velho", f"{idade:.0f} s; limite {limite} s: fica de fora da mescla")


def checar_estado(doc, arq, rel):
    checar_versao(doc, arq, rel)
    varrer(doc, "", arq, rel)
    if "consultando" in doc:
        c = doc["consultando"]
        if not (isinstance(c, list) and all(isinstance(x, str) and RE_ID_CONTA.match(x) for x in c)):
            rel.erro(arq, "consultando-invalido", "consultando precisa ser lista de ids de conta")
    if type(doc.get("pid")) is not int or doc["pid"] < 1:
        rel.erro(arq, "pid-invalido", "pid precisa ser inteiro positivo")
    if not isinstance(doc.get("produtor"), str) or not doc["produtor"]:
        rel.erro(arq, "produtor-invalido", "produtor ausente ou vazio")


def mascarar(email):
    if not email or "@" not in email or email.index("@") == 0:
        return None
    arroba = email.index("@")
    return email[0] + "***" + email[arroba:]


def checar_vetores(caminho, rel):
    arq = caminho.name
    doc = ler_json(caminho, rel, linha_unica=False)
    if doc is None:
        return
    for c in doc.get("chave", []):
        org = c.get("organizationUuid") or ""
        if c.get("accountUuid") is not None:
            base = f"{c['accountUuid']}|{org}"
        else:
            base = f"email:{(c.get('email') or '').lower()}|{org}"
        if base != c.get("entrada"):
            rel.erro(arq, "vetor-entrada", f"entrada esperada '{base}'")
        if hashlib.sha256(base.encode("utf-8")).hexdigest()[:16] != c.get("chave"):
            rel.erro(arq, "vetor-chave", f"chave de '{base}' não confere")
    for m in doc.get("mascara", []):
        if mascarar(m.get("email")) != m.get("mascara"):
            rel.erro(arq, "vetor-mascara", f"máscara de {m.get('email')!r} não confere")
    for p in doc.get("idConta", []):
        esperado = "claude:" + hashlib.sha256(p["pasta"].lower().encode("utf-8")).hexdigest()[:8]
        if esperado != p.get("id"):
            rel.erro(arq, "vetor-id-conta", f"id de conta de '{p['pasta']}' deveria ser {esperado}")


def checar_sha_contrato(rel):
    texto = CONTRATO.read_text(encoding="utf-8")
    declarados = dict(re.findall(r"\|\s*`fixtures/telemetria/([^`]+)`\s*\|\s*`([0-9a-f]{64})`", texto))
    presentes = {p.name for p in FIXTURES.glob("*.json")}
    for nome in sorted(presentes - set(declarados)):
        rel.erro(nome, "sha-ausente", "fixture sem SHA-256 na seção 8 do contrato")
    for nome, sha in declarados.items():
        p = FIXTURES / nome
        if not p.exists():
            rel.erro(nome, "sha-sem-fixture", "SHA-256 declarado, mas a fixture não existe")
        elif hashlib.sha256(p.read_bytes()).hexdigest() != sha:
            rel.erro(nome, "sha-divergente", "conteúdo não confere com o SHA-256 da seção 8")


def checar_permissoes(pasta, rel):
    if os.name != "posix":
        rel.info(str(pasta.name), "permissões: não aplicável neste sistema (conferência só POSIX)")
        return
    for p in [pasta, *pasta.rglob("*")]:
        modo = stat.S_IMODE(p.stat().st_mode)
        esperado = 0o700 if p.is_dir() else 0o600
        if modo != esperado:
            rel.erro(str(p.relative_to(pasta)), "permissao", f"modo {modo:o}; esperado {esperado:o}")


def checar_arquivo(caminho, tipo, rel, agora=None, maquina_s=5, mtime=None):
    arq = caminho.name
    if tipo == "atual":
        doc = ler_json(caminho, rel, True, TAM_ATUAL)
        if doc is not None:
            checar_atual(doc, arq, rel, agora)
    elif tipo == "ia":
        doc = ler_json(caminho, rel, True, TAM_IA)
        if doc is not None:
            checar_ia(doc, arq, rel, agora)
    elif tipo == "servico":
        doc = ler_json(caminho, rel, linha_unica=False)
        if doc is not None:
            checar_servico(doc, arq, rel)
    elif tipo == "complemento":
        checar_complemento(caminho, rel, agora, maquina_s, mtime)
    elif tipo == "remoto":
        doc = ler_json(caminho, rel, True, TAM_ATUAL)
        if doc is not None:
            checar_atual(doc, arq, rel, None)
            if type(doc.get("recebido")) is not int:
                rel.erro(arq, "recebido-invalido", "recebido precisa ser epoch")
    elif tipo == "remoto-estado":
        doc = ler_json(caminho, rel, True)
        if doc is not None:
            checar_remoto_estado(doc, arq, rel)
    elif tipo == "estado":
        doc = ler_json(caminho, rel, True)
        if doc is not None:
            checar_estado(doc, arq, rel)
    elif tipo == "vetor":
        checar_vetores(caminho, rel)
    else:
        raise ValueError(f"tipo desconhecido: {tipo}")


def conferir_pasta(pasta, rel, agora, permissoes=True):
    if not pasta.is_dir():
        rel.erro(pasta.name, "pasta-ausente", "a pasta de telemetria não existe")
        return
    maquina = 5
    atual = pasta / "atual.json"
    if not atual.exists():
        rel.erro("atual.json", "ausente", "atual.json não existe: serviço parado ou pasta errada")
    else:
        doc = ler_json(atual, rel, True, TAM_ATUAL)
        if doc is not None:
            checar_atual(doc, "atual.json", rel, agora)
            if type(doc.get("cadencia_s")) is int:
                maquina = doc["cadencia_s"]
    ia = pasta / "ia.json"
    if ia.exists():
        checar_arquivo(ia, "ia", rel, agora)
    else:
        rel.aviso("ia.json", "ia-ausente", "ia.json não existe (sem provedor ativo ou serviço recém-iniciado)")
    estado = pasta / "estado.json"
    if estado.exists():
        checar_arquivo(estado, "estado", rel, agora)
    else:
        rel.aviso("estado.json", "estado-ausente", "estado.json não existe")
    for p in sorted((pasta / "complementos").glob("*.json")):
        checar_arquivo(p, "complemento", rel, agora, maquina, p.stat().st_mtime)
    for p in sorted((pasta / "remotos").glob("*.json")):
        if p.is_dir():
            rel.erro(f"remotos/{p.name}", "remoto-nome-invalido", "pasta cujo nome termina em .json; nome de remoto não pode terminar em .json")
            continue
        if p.name.endswith(".estado.json"):
            checar_arquivo(p, "remoto-estado", rel)
        else:
            checar_arquivo(p, "remoto", rel)
    checar_historico(pasta, rel)
    checar_logs(pasta, rel)
    if permissoes:
        checar_permissoes(pasta, rel)


def checar_historico(pasta, rel):
    """Histórico (14 dias): cada linha é objeto JSON v 1 e passa pela varredura de campos."""
    for p in sorted([*pasta.glob("*.jsonl"), *pasta.glob("remotos/*/*.jsonl")]):
        arq = str(p.relative_to(pasta))
        b = p.read_bytes()
        if b.startswith(b"\xef\xbb\xbf"):
            rel.erro(arq, "historico-invalido", "arquivo com BOM; o contrato pede UTF-8 sem BOM")
            continue
        try:
            texto_todo = b.decode("utf-8")
        except UnicodeDecodeError as e:
            rel.erro(arq, "historico-invalido", f"não é UTF-8 válido: {e}")
            continue
        for n, texto in enumerate(texto_todo.split("\n"), 1):
            if not texto.strip():
                continue
            try:
                doc = json.loads(texto, parse_constant=_recusa_constante)
            except ValueError:
                rel.erro(arq, "historico-invalido", f"linha {n} não é JSON")
                continue
            if not isinstance(doc, dict) or type(doc.get("v")) is not int or doc.get("v") != 1:
                rel.erro(arq, "historico-invalido", f"linha {n}: v precisa ser 1")
                continue
            varrer(doc, "", f"{arq}:{n}", rel)


def conferir_historico(pasta, rel, exigir_rev=None):
    """Confere só os `*.jsonl` de `pasta` (sem remotos/ e sem exigir `atual.json`).

    Cada linha é objeto JSON v 1 e passa por `checar_atual` (agora=None: sem idade) e pela
    varredura. `exigir_rev=N`: linha sem `rev >= N` é erro `rev-ausente`.
    """
    if not pasta.is_dir():
        rel.erro(pasta.name, "pasta-ausente", "a pasta de histórico não existe")
        return
    arquivos = sorted(pasta.glob("*.jsonl"))
    if not arquivos:
        rel.erro(pasta.name, "historico-vazio", "nenhum *.jsonl na pasta")
        return
    for p in arquivos:
        arq = p.name
        b = p.read_bytes()
        if b.startswith(b"\xef\xbb\xbf"):
            rel.erro(arq, "historico-invalido", "arquivo com BOM; o contrato pede UTF-8 sem BOM")
            continue
        try:
            texto_todo = b.decode("utf-8")
        except UnicodeDecodeError as e:
            rel.erro(arq, "historico-invalido", f"não é UTF-8 válido: {e}")
            continue
        for n, texto in enumerate(texto_todo.split("\n"), 1):
            if not texto.strip():
                continue
            try:
                doc = json.loads(texto, parse_constant=_recusa_constante)
            except ValueError:
                rel.erro(arq, "historico-invalido", f"linha {n} não é JSON")
                continue
            if not isinstance(doc, dict):
                rel.erro(arq, "historico-invalido", f"linha {n}: a raiz precisa ser um objeto")
                continue
            rotulo = f"{arq}:{n}"
            if exigir_rev is not None:
                rev = doc.get("rev")
                if type(rev) is not int or rev < exigir_rev:
                    rel.erro(rotulo, "rev-ausente", f"rev precisa ser >= {exigir_rev} (veio {rev!r})")
            checar_atual(doc, rotulo, rel, agora=None)


def checar_logs(pasta, rel):
    """Logs do serviço: só e-mail inteiro e token (caminhos aparecem em logs de diagnóstico)."""
    for p in sorted((pasta / "logs").glob("*.log")):
        arq = str(p.relative_to(pasta))
        for n, texto in enumerate(p.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
            if RE_EMAIL.search(texto):
                rel.erro(f"{arq}:{n}", "email-inteiro", "e-mail inteiro no log")
            if RE_TOKEN.search(texto):
                rel.erro(f"{arq}:{n}", "token", "possível token no log")


def _pegar(doc, caminho):
    atual = doc
    for parte in caminho.split("."):
        if not isinstance(atual, dict):
            return None
        atual = atual.get(parte)
    return atual


def _numero(v):
    return type(v) in (int, float)


def _chave_ia(c):
    return c.get("chave") or f"{c.get('cliente')}|{c.get('conta') or '-'}"


def _rev(doc):
    rev = doc.get("rev", 1)
    return rev if type(rev) is int else 1


def _mascarar_se_email(conta):
    """Conta do coletor antigo: e-mail inteiro vira máscara; o resto (nome, null) fica como está."""
    if isinstance(conta, str) and "@" in conta and "***" not in conta:
        return mascarar(conta)
    return conta


def comparar(pasta, antiga, tolerancia, rel):
    """Sombra: o coletor novo (pasta) contra o antigo (antiga), campo a campo."""
    pa, pb = pasta / "atual.json", antiga / "atual.json"
    a = ler_json(pa, rel, True, TAM_ATUAL) if pa.exists() else None
    b = ler_json(pb, rel, True, TAM_ATUAL) if pb.exists() else None
    if not pa.exists():
        rel.erro("atual.json", "ausente", "atual.json da pasta nova não existe")
    if not pb.exists():
        rel.erro("atual.json", "ausente", "atual.json da pasta antiga não existe")
    if a is not None and b is not None:
        for campo in CAMPOS_PRESENCA:
            if campo in b and campo not in a:
                rel.erro("atual.json", f"campo-ausente:{campo}", f"{campo} existe no antigo e falta no novo")
        for caminho, unidade in CAMPOS_NUMERICOS:
            va, vb = _pegar(a, caminho), _pegar(b, caminho)
            if not (_numero(va) and _numero(vb)):
                continue
            limite = tolerancia if unidade == "pontos" else max(0.5, abs(vb) * tolerancia / 100)
            if abs(va - vb) > limite:
                rel.erro("atual.json", f"fora-da-tolerancia:{caminho}",
                         f"novo {va} e antigo {vb}; tolerância {limite:.2f}")
    ia_a = ler_json(pasta / "ia.json", rel, True) if (pasta / "ia.json").exists() else None
    ia_b = ler_json(antiga / "ia.json", rel, True) if (antiga / "ia.json").exists() else None
    if ia_a is not None and ia_b is not None:
        contas_a = [c for c in ia_a.get("contas", []) if isinstance(c, dict)]
        contas_b = [c for c in ia_b.get("contas", []) if isinstance(c, dict)]
        if _rev(ia_b) == 1:
            # O coletor antigo guardava só a primeira conta de cada cliente, sem chave, e
            # gravava o e-mail inteiro em "conta" (ia-contas.py). Mascara antes de casar.
            primeiras = {}
            for c in contas_b:
                primeiras.setdefault(c.get("cliente"), c)
            # Conta antiga que é e-mail casa por (cliente, máscara). Nome sem "@" (displayName,
            # organizationName) ou null não tem como casar com a máscara: casa só por cliente.
            usadas = set()  # índices das contas novas que casaram com uma conta antiga
            for c in primeiras.values():
                cli, conta = c.get("cliente"), c.get("conta")
                e_email = isinstance(conta, str) and "@" in conta
                alvo = _mascarar_se_email(conta)
                achou = next((i for i, n in enumerate(contas_a)
                              if n.get("cliente") == cli and (not e_email or n.get("conta") == alvo)), None)
                if achou is None:
                    rel.erro("ia.json", "conta-ausente", f"conta {(cli, alvo)} do coletor antigo falta no novo")
                else:
                    usadas.add(achou)
            for i, n in enumerate(contas_a):
                if i not in usadas:
                    rel.aviso("ia.json", "conta-extra",
                              f"conta {(n.get('cliente'), n.get('conta'))} só no novo (o antigo lia uma conta por cliente)")
        else:
            ka = {_chave_ia(c) for c in contas_a}
            kb = {_chave_ia(c) for c in contas_b}
            for k in sorted(kb - ka):
                rel.erro("ia.json", "conta-ausente", f"conta {k} existe no antigo e falta no novo")
            for k in sorted(ka - kb):
                rel.erro("ia.json", "conta-extra", f"conta {k} existe no novo e falta no antigo")


def autoteste():
    casos = []

    def registrar(nome, ok, detalhe=""):
        casos.append((nome, bool(ok), detalhe))

    def esperar(nome, rel, erros=(), avisos=(), sem_erro=False, sem_aviso=False):
        ce, ca = rel.codigos("ERRO"), rel.codigos("AVISO")
        ok = set(erros) <= ce and set(avisos) <= ca
        if sem_erro:
            ok = ok and not ce
        if sem_aviso:
            ok = ok and not ca
        registrar(nome, ok, f"erros={sorted(ce)} avisos={sorted(ca)}")

    def fixture(nome):
        return json.loads((FIXTURES / nome).read_text(encoding="utf-8"))

    def linha(obj):
        return (json.dumps(obj, ensure_ascii=False, separators=(",", ":")) + "\n").encode("utf-8")

    with tempfile.TemporaryDirectory(prefix="conferir-telemetria-") as tmp:
        tmp = Path(tmp)
        n = [0]

        def caso(nome, conteudo, tipo, rotulo=None, erros=(), avisos=(), sem_erro=False,
                 sem_aviso=False, agora=REF_TESTE, mtime=None):
            caminho = tmp / (rotulo or f"caso{n[0]}.json")
            n[0] += 1
            caminho.parent.mkdir(parents=True, exist_ok=True)
            caminho.write_bytes(conteudo)
            if mtime is not None:
                os.utime(caminho, (mtime, mtime))
            rel = Relatorio()
            checar_arquivo(caminho, tipo, rel, agora, mtime=mtime)
            esperar(nome, rel, erros, avisos, sem_erro, sem_aviso)

        def pasta_teste(nome, arquivos):
            d = tmp / nome
            for k, v in arquivos.items():
                (d / k).parent.mkdir(parents=True, exist_ok=True)
                (d / k).write_bytes(v)
            return d

        atual_w = fixture("atual-rev2-windows.json")
        ia_m = fixture("ia-rev2-multiconta.json")
        ia_bytes = linha(ia_m)

        # Positivos: fixtures válidas.
        caso("atual rev1 (Linux, ia legado com e-mail inteiro) aceito com aviso", (FIXTURES / "atual-rev1-linux.json").read_bytes(), "atual",
             avisos=("rev1-email-inteiro",), sem_erro=True)
        caso("atual rev2 (Windows) aceito", (FIXTURES / "atual-rev2-windows.json").read_bytes(), "atual", sem_erro=True)
        caso("atual rev2 com complementos aceito", (FIXTURES / "atual-rev2-complementos.json").read_bytes(), "atual", sem_erro=True)
        caso("ia rev1 (legado, e-mail inteiro) aceito com aviso", (FIXTURES / "ia-rev1.json").read_bytes(), "ia",
             avisos=("rev1-email-inteiro",), sem_erro=True)
        rev1_nome = fixture("ia-rev1.json")
        rev1_nome["contas"][0]["conta"] = "Equipe Exemplo"
        caso("ia rev1 com nome em vez de e-mail aceito sem aviso", linha(rev1_nome), "ia", sem_erro=True, sem_aviso=True)
        rev1_nome["contas"][0]["conta"] = "/home/fulano/x"
        caso("ia rev1 com caminho em conta recusado", linha(rev1_nome), "ia", erros=("caminho-pessoal",))
        caso("ia multiconta aceito", (FIXTURES / "ia-rev2-multiconta.json").read_bytes(), "ia", sem_erro=True, sem_aviso=True)
        caso("ia sem sessão de 5 h aceito", (FIXTURES / "ia-rev2-sem-sessao.json").read_bytes(), "ia", sem_erro=True, sem_aviso=True)
        caso("ia com erro é estado (aviso, não erro)", (FIXTURES / "ia-rev2-erro.json").read_bytes(), "ia",
             avisos=("conta-com-erro",), sem_erro=True)
        caso("servico padrão aceito sem aviso", (FIXTURES / "servico-padrao.json").read_bytes(), "servico",
             sem_erro=True, sem_aviso=True)
        caso("servico fora da faixa: avisos com o valor aplicado",
             (FIXTURES / "servico-fora-da-faixa.json").read_bytes(), "servico",
             avisos=("fora-da-faixa:maquina_s", "fora-da-faixa:ia_s", "fora-da-faixa:retencao_dias",
                     "fora-da-faixa:historico_s"), sem_erro=True)
        caso("remoto (estado) aceito", (FIXTURES / "remoto-estado.json").read_bytes(), "remoto-estado", sem_erro=True)
        caso("remoto (atual + recebido) aceito", linha(dict(atual_w, recebido=REF_TESTE, rotulo="note")),
             "remoto", sem_erro=True)
        caso("complemento reservado com nome válido (fila) aceito",
             (FIXTURES / "complemento-reservado.json").read_bytes(), "complemento",
             rotulo="complementos/fila.json", sem_erro=True)
        caso("complemento reservado gravado como cpu.json é recusado",
             (FIXTURES / "complemento-reservado.json").read_bytes(), "complemento",
             rotulo="complementos/cpu.json", erros=("nome-reservado",))
        caso("complemento perfil recusado como reservado",
             (FIXTURES / "complemento-reservado.json").read_bytes(), "complemento",
             rotulo="complementos/perfil.json", erros=("nome-reservado",))
        caso("complemento velho vira aviso (fica de fora)", linha({"pendentes": 2}), "complemento",
             rotulo="complementos/fila.json", avisos=("complemento-velho",), sem_erro=True,
             mtime=REF_TESTE - 100000)
        caso("complemento com nome inválido recusado", linha({"x": 1}), "complemento",
             rotulo="complementos/Fila-X.json", erros=("nome-invalido",))
        caso("complemento acima de 16 KiB recusado", linha({"x": "a" * 17000}), "complemento",
             rotulo="complementos/grande.json", erros=("tamanho",))
        rel = Relatorio()
        checar_arquivo(FIXTURES / "vetor-chave-mascara.json", "vetor", rel)
        esperar("vetores da chave, máscara e idConta conferem", rel, sem_erro=True)
        rel = Relatorio()
        checar_sha_contrato(rel)
        esperar("SHA-256 das fixtures conferem com a seção 8", rel, sem_erro=True)

        pos = pasta_teste("pasta-ok", {
            "atual.json": (FIXTURES / "atual-rev2-complementos.json").read_bytes(),
            "ia.json": ia_bytes,
            "estado.json": linha({"v": 1, "pid": 1234, "produtor": "nexobar-windows/0.8.0", "ultimo_tique": REF_TESTE}),
            "complementos/fila.json": linha({"pendentes": 2}),
            "remotos/host-exemplo-linux.json": linha(dict(atual_w, recebido=REF_TESTE, rotulo="note")),
            "remotos/host-exemplo-linux.estado.json": (FIXTURES / "remoto-estado.json").read_bytes(),
        })
        os.utime(pos / "complementos" / "fila.json", (REF_TESTE, REF_TESTE))
        rel = Relatorio()
        conferir_pasta(pos, rel, REF_TESTE, permissoes=False)
        esperar("pasta positiva (atual, ia, estado, complemento, remoto)", rel, sem_erro=True)

        rel = Relatorio()
        conferir_pasta(pasta_teste("pasta-sem-atual", {"ia.json": ia_bytes}), rel, REF_TESTE, permissoes=False)
        esperar("pasta sem atual.json: erro de serviço parado", rel, erros=("ausente",))

        # Negativos sintéticos.
        d = dict(atual_w, v=2)
        caso("v 2 recusado", linha(d), "atual", erros=("v-invalido",))
        d = dict(atual_w, v=True)
        caso("v true recusado (bool não é 1)", linha(d), "atual", erros=("v-invalido",))
        d = dict(atual_w, rev=9)
        caso("rev desconhecida vira aviso", linha(d), "atual", avisos=("rev-desconhecida",), sem_erro=True)
        caso("sem quebra de linha final recusado", linha(atual_w).rstrip(b"\n"), "atual", erros=("formato-linha",))
        caso("duas linhas recusado", linha(atual_w) * 2, "atual", erros=("formato-linha",))
        caso("BOM recusado", b"\xef\xbb\xbf" + linha(atual_w), "atual", erros=("bom",))
        caso("NaN recusado (não é JSON estrito)", b'{"v":1,"host":"h","ts":NaN}\n', "atual", erros=("json-invalido",))
        caso("atual acima de 64 KiB recusado", linha(dict(atual_w, extra="x" * TAM_ATUAL)), "atual", erros=("tamanho",))
        caso("token no texto recusado", linha(dict(atual_w, nota="sk-abcdefgh1234")), "atual", erros=("token",))
        caso("caminho pessoal recusado", linha(dict(atual_w, nota="/Users/exemplo/projeto")), "atual",
             erros=("caminho-pessoal",))
        # Caminho pessoal: tabela do helper. URL (`xxx://`, menos `file:`) não conta; caminho fora dela conta.
        casos_caminho = [
            ("C:\\Users\\x", True), ("D:/dados", True), ('"C:\\x"', True), ("--dir=C:\\x", True),
            ("file:///C:/x", True), ("file:///home/x", True), ("/home/x", True), ("/Users/x", True),
            ("https://x.com/a /Users/b", True), ("C:\\Users\\a", True), ("/home/work/x", True), ("/Users/a/x", True),
            (" ~/x", False), ("~/x", False), ("~/.local/opt/node/bin/node ~/workspace/x", False),
            ("https://x.com/~/a", False),
            ("--app=https://teams.microsoft.com", False), ("http://x", False), ("ftp://h/p", False),
            ("x://y", False), ("git+ssh://h", False), ("https://x.com/Users/a", False),
            ("--app=http://h/home/u", False), ("git+ssh://h/home/x", False),
        ]
        for texto, esperado in casos_caminho:
            obtido = tem_caminho(texto)
            registrar(f"tem_caminho({texto!r}) = {esperado}", obtido == esperado, f"obtido {obtido}")
        # Ponta a ponta sobre top_cpu, o campo que leva `cmd` de processo.
        base_cpu = fixture("atual-rev2-complementos.json")

        def com_cmd(cmd):
            d = json.loads(json.dumps(base_cpu))
            d["top_cpu"][0]["cmd"] = cmd
            return d

        caso("top_cpu: URL com /Users/ aceita", linha(com_cmd("python3 https://x.com/Users/a")), "atual", sem_erro=True)
        caso("top_cpu: /home/ fora de URL recusado", linha(com_cmd("python3 /home/x/a")), "atual",
             erros=("caminho-pessoal",))
        caso("top_cpu: ~/ aceito", linha(com_cmd("~/.local/opt/node/bin/node ~/workspace/x")), "atual", sem_erro=True)
        caso("top_cpu: caminho após URL recusado", linha(com_cmd("https://x.com/a /Users/b")), "atual",
             erros=("caminho-pessoal",))
        caso("chave de credencial recusada", linha(dict(atual_w, senha="x")), "atual", erros=("campo-proibido",))
        caso("atual velho recusado (serviço parado)", linha(dict(atual_w, ts=REF_TESTE - 10000)), "atual",
             erros=("atual-velho",))
        caso("cadência fora da faixa recusada", linha(dict(atual_w, cadencia_s=1)), "atual",
             erros=("cadencia-fora-da-faixa",))
        caso("disco com id inválido recusado", linha(dict(atual_w, discos=[{"id": "x"}])), "atual",
             erros=("id-invalido",))
        atual_v = fixture("atual-rev2-windows-volumes.json")
        vols = atual_v["volumes"]
        caso("atual com volumes (Windows) aceito", (FIXTURES / "atual-rev2-windows-volumes.json").read_bytes(),
             "atual", sem_erro=True)
        caso("volumes com uso nulo aceito", linha(dict(atual_v, volumes=[dict(vols[0], uso=None)])), "atual",
             sem_erro=True)
        caso("volumes null recusado (ausente é o caso válido)", linha(dict(atual_v, volumes=None)), "atual",
             erros=("bloco-invalido",))
        caso("volumes que não é lista recusado", linha(dict(atual_v, volumes={"C:": vols[0]})), "atual",
             erros=("bloco-invalido",))
        caso("volume sem nome recusado", linha(dict(atual_v, volumes=[{k: v for k, v in vols[0].items() if k != "nome"}])),
             "atual", erros=("nome-invalido",))
        caso("volume com livre maior que total recusado",
             linha(dict(atual_v, volumes=[dict(vols[0], livre_gb=vols[0]["total_gb"] + 0.1)])), "atual",
             erros=("volume-livre-acima-do-total",))
        caso("volume com uso 101 recusado", linha(dict(atual_v, volumes=[dict(vols[0], uso=101)])), "atual",
             erros=("volume-uso-fora-da-faixa",))
        caso("volume com total NaN recusado (JSON estrito, sem NaN)",
             linha(dict(atual_v, volumes=[dict(vols[0], total_gb=float("nan"))])), "atual", erros=("json-invalido",))
        caso("volumes lista vazia recusada (o campo fica ausente)", linha(dict(atual_v, volumes=[])), "atual",
             erros=("bloco-invalido",))
        caso("volume com total_gb e livre_gb nulos aceito",
             linha(dict(atual_v, volumes=[dict(vols[0], total_gb=None, livre_gb=None)])), "atual", sem_erro=True)
        caso("volume sem total_gb recusado",
             linha(dict(atual_v, volumes=[{k: v for k, v in vols[0].items() if k != "total_gb"}])), "atual",
             erros=("volume-invalido",))
        caso("volume só com nome, total, livre e uso aceito", linha(dict(atual_v, volumes=[{"nome": "G:", "total_gb": 10, "livre_gb": 4, "uso": 60}])),
             "atual", sem_erro=True)
        caso("volume com ativo, taxas nulas e disco válidos aceito",
             linha(dict(atual_v, volumes=[dict(vols[0], ativo=None, leitura_bs=None, escrita_bs=None)])), "atual", sem_erro=True)
        caso("volume com sistema false recusado (o campo some, não vira false)",
             linha(dict(atual_v, volumes=[dict(vols[0], sistema=False)])), "atual", erros=("volume-invalido",))
        caso("dois volumes com sistema true recusados",
             linha(dict(atual_v, volumes=[vols[0], dict(vols[1], sistema=True)])), "atual", erros=("volume-sistema-repetido",))
        caso("volume com disco fora de discos[] recusado",
             linha(dict(atual_v, volumes=[dict(vols[0], disco="disk:9")])), "atual", erros=("volume-disco-invalido",))
        caso("volume com disco fora do formato disk:<n> recusado",
             linha(dict(atual_v, volumes=[dict(vols[0], disco="C:")])), "atual", erros=("volume-disco-invalido",))
        caso("volume com ativo acima de 100 recusado",
             linha(dict(atual_v, volumes=[dict(vols[0], ativo=101)])), "atual", erros=("volume-invalido",))
        caso("volume com leitura_bs negativa recusada",
             linha(dict(atual_v, volumes=[dict(vols[0], leitura_bs=-1)])), "atual", erros=("volume-invalido",))
        caso("complementos/volumes.json recusado como reservado", (FIXTURES / "complemento-reservado.json").read_bytes(),
             "complemento", rotulo="complementos/volumes.json", erros=("nome-reservado",))
        caso("ia-invalido: principal fora de ordem e e-mail inteiro (as duas regras)",
             (FIXTURES / "ia-invalido.json").read_bytes(), "ia", erros=("principal-fora-de-ordem", "email-inteiro"))
        caso("chave com 15 hex recusada", linha(dict(ia_m, contas=[dict(ia_m["contas"][0], chave="b3be10ca3d13aee")] + ia_m["contas"][1:])),
             "ia", erros=("chave-invalida",))
        m = json.loads(json.dumps(ia_m))
        m["contas"][1]["chave"] = m["contas"][0]["chave"]
        caso("chave repetida recusada", linha(m), "ia", erros=("chave-duplicada",))
        m = json.loads(json.dumps(ia_m))
        m["contas"][0]["conta"] = "carla@example.com"
        caso("conta sem máscara recusada", linha(m), "ia", erros=("email-inteiro", "conta-nao-mascarada"))
        m = json.loads(json.dumps(ia_m))
        m["contas"][0]["id"] = "claude:XYZ"
        caso("id de conta inválido recusado", linha(m), "ia", erros=("id-invalido",))
        m = json.loads(json.dumps(ia_m))
        m["contas"][0]["lido"] = REF_TESTE - 10000
        caso("ia velho sem erro recusado", linha(m), "ia", erros=("ia-velho",))
        m = json.loads(json.dumps(ia_m))
        m["contas"][0]["erro"] = "x" * (TAM_ERRO + 1)
        caso("erro acima de 120 caracteres recusado", linha(m), "ia", erros=("erro-invalido",))
        m = json.loads(json.dumps(ia_m))
        m["contas"][0]["janelas"] = [{"id": "x", "uso": 1}]
        caso("janela com id desconhecido recusada", linha(m), "ia", erros=("janela-invalida",))
        caso("servico com tipo errado recusado", linha(dict(fixture("servico-padrao.json"), maquina_s="5")),
             "servico", erros=("tipo-invalido:maquina_s",))
        caso("remoto com estado desconhecido recusado",
             linha(dict(fixture("remoto-estado.json"), estado="online")), "remoto-estado", erros=("estado-invalido",))

        # Adendo G01a: fixtures novas aceitas.
        for nome_f, tipo_f in (("ia-rev2-copilot.json", "ia"), ("ia-rev2-janela-modelo.json", "ia"),
                               ("ia-rev2-atividade.json", "ia"), ("ia-rev2-sessoes.json", "ia"),
                               ("atual-rev2-mac.json", "atual"),
                               ("estado-consultando.json", "estado"), ("servico-remoto-acordar.json", "servico"),
                               ("atual-rev2-gpu-pci.json", "atual")):
            caso(f"G01a: {nome_f} aceito sem aviso", (FIXTURES / nome_f).read_bytes(), tipo_f,
                 sem_erro=True, sem_aviso=True)
        # Adendo G01a: negativos.
        def com_conta(**campos):
            d = json.loads(json.dumps(ia_m))
            d["contas"][0].update(campos)
            return d
        caso("G01a: atividade fora do conjunto recusada", linha(com_conta(atividade="ocupado")), "ia",
             erros=("atividade-invalida",))
        caso("G01a: atividade null recusada (ausente = não informada)", linha(com_conta(atividade=None)), "ia",
             erros=("atividade-invalida",))
        caso("G01a: atividade_ts que não é inteiro recusado", linha(com_conta(atividade="ativo", atividade_ts="agora")),
             "ia", erros=("atividade-ts-invalido",))
        caso("G01a: fonte com caminho recusada", linha(com_conta(atividade="ativo", fonte="/home/fulano/.claude/x")),
             "ia", erros=("caminho-pessoal",))
        caso("G01a: fonte acima do limite recusada", linha(com_conta(fonte="x" * (TAM_FONTE + 1))), "ia",
             erros=("fonte-invalida",))
        # Sessões abertas por conta: inteiro de 0 em diante, no ia.json e no bloco ia do atual.json.
        for valor_s in (0, 3):
            caso(f"sessoes {valor_s} aceito", linha(com_conta(sessoes=valor_s)), "ia", sem_erro=True)
            caso(f"sessoes {valor_s} aceito no bloco ia do atual.json",
                 linha(dict(atual_w, ia=com_conta(sessoes=valor_s))), "atual", sem_erro=True)
        for rotulo_s, valor_s in (("-1", -1), ('"3"', "3"), ("true", True), ("null", None), ("3.0", 3.0)):
            caso(f"sessoes {rotulo_s} recusado", linha(com_conta(sessoes=valor_s)), "ia", erros=("sessoes-invalido",))
            caso(f"sessoes {rotulo_s} recusado no bloco ia do atual.json",
                 linha(dict(atual_w, ia=com_conta(sessoes=valor_s))), "atual", erros=("sessoes-invalido",))
        jm = fixture("ia-rev2-janela-modelo.json")
        jm["contas"][0]["janelas"][2]["escopo"] = "global"
        caso("G01a: escopo desconhecido recusado", linha(jm), "ia", erros=("escopo-invalido",))
        jm = fixture("ia-rev2-janela-modelo.json")
        del jm["contas"][0]["janelas"][2]["escopo"]
        caso("G01a: janela de modelo sem escopo recusada", linha(jm), "ia", erros=("escopo-incoerente",))
        jm = fixture("ia-rev2-janela-modelo.json")
        jm["contas"][0]["janelas"][1]["escopo"] = "modelo"
        caso("G01a: escopo modelo em janela de conta recusado", linha(jm), "ia", erros=("escopo-incoerente",))
        jm = fixture("ia-rev2-janela-modelo.json")
        jm["contas"][0]["janelas"][2]["id"] = "weekly_Sonnet 4"
        caso("G01a: id de modelo fora do padrão recusado", linha(jm), "ia", erros=("janela-invalida",))
        caso("G01a: motivo com 121 caracteres recusado",
             linha(dict(atual_w, cpu=dict(atual_w["cpu"], temp=None, motivo="m" * (TAM_ERRO + 1)))), "atual",
             erros=("motivo-invalido",))
        caso("G01a: motivo com 120 caracteres aceito",
             linha(dict(atual_w, cpu=dict(atual_w["cpu"], temp=None, motivo="m" * TAM_ERRO))), "atual", sem_erro=True)
        caso("G01a: motivo que não é texto recusado em item de discos[]",
             linha(dict(atual_w, discos=[dict(atual_w["discos"][0], motivo=5)])), "atual", erros=("motivo-invalido",))
        caso("G01a: temp_media acima de temp recusada",
             linha(dict(atual_w, cpu=dict(atual_w["cpu"], temp=50, temp_media=60.0))), "atual",
             erros=("temp-media-acima-do-maximo",))
        caso("G01a: temp_media que não é número recusada",
             linha(dict(atual_w, gpu=dict(atual_w["gpu"], temp_media="morno"))), "atual", erros=("temp-invalida",))
        caso("G01a: nome de dispositivo vazio recusado",
             linha(dict(atual_w, cpu=dict(atual_w["cpu"], nome=""))), "atual", erros=("nome-invalido",))
        gp = fixture("atual-rev2-gpu-pci.json")
        for rotulo_p, valor_p in (("maiúsculo", "10DE:2684@01:00.0"), ("sem função", "10de:2684@01:00"),
                                  ("função 8", "10de:2684@01:00.8"), ("número", 5), ("vazio", ""),
                                  ("vendor curto", "10d:2684@01:00.0")):
            gp["gpus"][1]["pci"] = valor_p
            caso(f"pci {rotulo_p} recusado", linha(gp), "atual", erros=("pci-invalido",))
        gp = fixture("atual-rev2-gpu-pci.json")
        gp["gpus"][1]["id"] = "gpu:pci-10de:2684@01:00.0"
        caso("gpus[].id no formato gpu:pci-... recusado (id continua gpu:<n>)", linha(gp), "atual", erros=("id-invalido",))
        gp = fixture("atual-rev2-windows.json")
        gp.update(gpu=None, ia=None, top_cpu=None, ventoinhas_rpm=None, cpu=None, ram=None, ssd=None)
        caso("blocos opcionais null (máquina sem GPU nem IA): sem erro", linha(gp), "atual", sem_erro=True)
        gp = fixture("atual-rev2-windows.json")
        gp["gpu"] = "x"
        caso("gpu que não é objeto nem null recusado", linha(gp), "atual", erros=("bloco-invalido",))
        gp = fixture("atual-rev2-windows.json")
        gp["gpu"]["nome"] = "Outra GPU"
        caso("gpu.nome fora de gpus[]: aviso, não erro", linha(gp), "atual", avisos=("gpu-fora-de-gpus",), sem_erro=True)
        gp = fixture("atual-rev2-windows.json")
        caso("gpu.nome igual a um item de gpus[]: sem aviso", linha(gp), "atual", sem_erro=True, sem_aviso=True)
        gp = fixture("atual-rev2-windows.json")
        gp["gpu"]["pci"] = "x"
        caso("pci só vale em gpus[]: bloco gpu não é conferido", linha(gp), "atual", sem_erro=True)
        caso("G01a: tipo de disco que não é texto recusado",
             linha(dict(atual_w, discos=[dict(atual_w["discos"][0], tipo=1)])), "atual", erros=("tipo-invalido",))
        caso("G01a: consultando com id inválido recusado", linha({"v": 1, "pid": 1, "produtor": "p", "consultando": ["claude", "x"]}),
             "estado", erros=("consultando-invalido",))
        caso("G01a: consultando que não é lista recusado", linha({"v": 1, "pid": 1, "produtor": "p", "consultando": "claude"}),
             "estado", erros=("consultando-invalido",))
        ra = fixture("servico-remoto-acordar.json")
        for rotulo_a, valor_a in (("texto", "acordar host"), ("lista com número", ["acordar", 1]),
                                  ("lista vazia", []), ("null", None)):
            d = json.loads(json.dumps(ra))
            d["remotos"][0]["acordar"] = valor_a
            caso(f"G01a: acordar {rotulo_a} recusado", linha(d), "servico", erros=("acordar-invalido",))

        # --comparar (sombra).
        antiga = dict(atual_w, cpu=dict(atual_w["cpu"], uso=14), ram=dict(atual_w["ram"], usada_gb=21.0),
                      ssd=dict(atual_w["ssd"], ativo=4), gpu=dict(atual_w["gpu"], uso=9))
        nova_dir = pasta_teste("cmp-nova", {"atual.json": linha(atual_w), "ia.json": ia_bytes})
        antiga_dir = pasta_teste("cmp-antiga", {"atual.json": linha(antiga), "ia.json": ia_bytes})
        rel = Relatorio()
        comparar(nova_dir, antiga_dir, 10.0, rel)
        esperar("comparar: dentro da tolerância", rel, sem_erro=True)
        rel = Relatorio()
        comparar(nova_dir, pasta_teste("cmp-fora", {"atual.json": linha(dict(atual_w, cpu=dict(atual_w["cpu"], uso=60))),
                                                    "ia.json": ia_bytes}), 10.0, rel)
        esperar("comparar: CPU fora da tolerância", rel, erros=("fora-da-tolerancia:cpu.uso",))
        sem_ssd = {k: v for k, v in atual_w.items() if k != "ssd"}
        rel = Relatorio()
        comparar(pasta_teste("cmp-sem-ssd", {"atual.json": linha(sem_ssd), "ia.json": ia_bytes}), antiga_dir, 10.0, rel)
        esperar("comparar: campo do antigo ausente no novo", rel, erros=("campo-ausente:ssd",))
        trocada = json.loads(json.dumps(ia_m))
        trocada["contas"][0]["chave"] = "0123456789abcdef"
        rel = Relatorio()
        comparar(nova_dir, pasta_teste("cmp-contas", {"atual.json": linha(atual_w),
                                                      "ia.json": linha(trocada)}), 10.0, rel)
        esperar("comparar: contas de IA diferentes por chave", rel, erros=("conta-ausente", "conta-extra"))

        caso("CRLF recusado (o contrato pede LF)", linha(atual_w).replace(b"\n", b"\r\n"), "atual",
             erros=("formato-linha",))

        # Sombra: coletor antigo (rev1, uma conta por cliente) contra o novo.
        antiga_rev1 = pasta_teste("cmp-rev1", {"atual.json": linha(atual_w),
                                               "ia.json": linha(fixture("ia-rev1.json"))})
        rel = Relatorio()
        comparar(nova_dir, antiga_rev1, 10.0, rel)
        esperar("sombra: antigo rev1 contra novo multiconta (conta extra é aviso)", rel,
                avisos=("conta-extra",), sem_erro=True)
        mudada = json.loads(json.dumps(ia_m))
        mudada["contas"][0]["conta"] = "x***@example.com"
        rel = Relatorio()
        comparar(pasta_teste("cmp-rev1-mudada", {"atual.json": linha(atual_w), "ia.json": linha(mudada)}),
                 antiga_rev1, 10.0, rel)
        esperar("sombra: conta do antigo sumiu no novo é erro", rel, erros=("conta-ausente",))

        com_email = fixture("ia-rev1.json")
        com_email["contas"][0]["conta"] = "carla@example.com"
        rel = Relatorio()
        comparar(nova_dir, pasta_teste("cmp-rev1-email", {"atual.json": linha(atual_w),
                                                          "ia.json": linha(com_email)}), 10.0, rel)
        esperar("sombra: antigo com e-mail inteiro casa com o novo mascarado", rel,
                avisos=("conta-extra",), sem_erro=True)

        # Sombra: conta antiga sem e-mail (displayName) casa só por cliente.
        antiga_nome = pasta_teste("cmp-rev1-nome", {"atual.json": linha(atual_w), "ia.json": linha(rev1_nome | {
            "contas": [dict(rev1_nome["contas"][0], conta="Equipe Exemplo")]})})
        rel = Relatorio()
        comparar(nova_dir, antiga_nome, 10.0, rel)
        esperar("sombra: antigo com displayName casa por cliente", rel, avisos=("conta-extra",), sem_erro=True)
        sem_claude = json.loads(json.dumps(ia_m))
        sem_claude["contas"] = [c for c in sem_claude["contas"] if c["cliente"] != "claude"]
        rel = Relatorio()
        comparar(pasta_teste("cmp-sem-claude", {"atual.json": linha(atual_w), "ia.json": linha(sem_claude)}),
                 antiga_nome, 10.0, rel)
        esperar("sombra: antigo com displayName sem o cliente no novo é erro", rel, erros=("conta-ausente",))
        com_livre = dict(atual_w, ssd=dict(atual_w["ssd"], livre_gb=10))
        rel = Relatorio()
        comparar(pasta_teste("cmp-livre", {"atual.json": linha(com_livre), "ia.json": ia_bytes}), antiga_dir, 10.0, rel)
        esperar("comparar: ssd.livre_gb fora da tolerância", rel, erros=("fora-da-tolerancia:ssd.livre_gb",))

        # Contrato: estado, copilot, remotos, tamanho do ia.json.
        caso("estado sem pid e produtor recusado", linha({"v": 1}), "estado", erros=("pid-invalido", "produtor-invalido"))
        cop = json.loads(json.dumps(ia_m))
        cop["contas"].append(dict(cop["contas"][2], cliente="copilot", id="copilot"))
        caso("ia com copilot aceito", linha(cop), "ia", sem_erro=True)
        caso("ia acima de 64 KiB recusado", linha(dict(ia_m, extra="x" * TAM_IA)), "ia", erros=("tamanho",))
        sp = fixture("servico-padrao.json")
        caso("remoto com nome inválido recusado",
             linha(dict(sp, remotos=[{"nome": "a b/c", "sistema": "linux", "tentativas": [["a"]]}])), "servico",
             erros=("remoto-nome-invalido",))
        caso("claude.contas que não é lista recusado",
             linha(dict(sp, claude=dict(sp["claude"], contas="x"))), "servico", erros=("contas-invalidas",))

        # Histórico e logs.
        hist_ok = pasta_teste("pasta-hist-ok", {"atual.json": linha(atual_w),
                                                "2026-12-14.jsonl": linha(atual_w)})
        rel = Relatorio()
        conferir_pasta(hist_ok, rel, REF_TESTE, permissoes=False)
        esperar("histórico válido aceito", rel, sem_erro=True)
        hist_ruim = pasta_teste("pasta-hist-ruim", {"atual.json": linha(atual_w),
                                                    "2026-12-14.jsonl": linha(dict(atual_w, v=2)),
                                                    "logs/servico-2026-12-14.log":
                                                        "ok\nconta carla@example.com falhou\n".encode("utf-8")})
        rel = Relatorio()
        conferir_pasta(hist_ruim, rel, REF_TESTE, permissoes=False)
        esperar("histórico com v 2 e log com e-mail recusados", rel,
                erros=("historico-invalido", "email-inteiro"))
        hist_bom = pasta_teste("pasta-hist-bom", {
            "atual.json": linha(atual_w),
            "2026-12-14.jsonl": b"\xef\xbb\xbf" + linha(atual_w),
            "remotos/host-exemplo-linux/2026-12-14.jsonl": linha(dict(atual_w, v=2)),
            "remotos/host-exemplo-linux/2026-12-15.jsonl": b"\xff\xfe invalido\n",
        })
        rel = Relatorio()
        conferir_pasta(hist_bom, rel, REF_TESTE, permissoes=False)
        esperar("histórico com BOM, v 2 em remoto e UTF-8 inválido recusados", rel,
                erros=("historico-invalido",))
        rel_bom = [i for i in rel.erros() if i[2] == "historico-invalido"]
        caso_bom = len(rel_bom) >= 3 and any("remotos" in i[1] for i in rel_bom)
        registrar("histórico: glob remotos/*/*.jsonl foi percorrido", caso_bom,
                  f"achados={[i[1] for i in rel_bom]}")

        # --historico / --exigir-rev: só *.jsonl, sem atual.json.
        r2 = linha(atual_w)
        r1 = linha(json.loads((FIXTURES / "atual-rev1-linux.json").read_text(encoding="utf-8")))
        ruim = dict(atual_w, top_cpu=[{"pid": 1, "cpu": 1.0, "ram_mb": 1, "nome": "x",
                                       "cmd": "x fulano@example.com"}])
        h_ok = pasta_teste("hist-ok", {"2026-12-14.jsonl": r2 + r2})
        rel = Relatorio()
        conferir_historico(h_ok, rel, exigir_rev=2)
        esperar("--historico: rev 2 válida aceita, sem atual.json", rel, sem_erro=True)
        h_r1 = pasta_teste("hist-r1", {"2026-12-14.jsonl": r1})
        rel = Relatorio()
        conferir_historico(h_r1, rel, exigir_rev=2)
        esperar("--exigir-rev 2: linha rev 1 dá rev-ausente", rel, erros=("rev-ausente",))
        rel = Relatorio()
        conferir_historico(h_r1, rel)
        esperar("--historico sem --exigir-rev: rev 1 passa", rel, sem_erro=True)
        # splitlines() quebraria em U+2028 dentro de string JSON; a quebra é só \n.
        h_u2028 = pasta_teste("hist-u2028", {"2026-12-14.jsonl": linha(dict(atual_w, nota="a\u2028b"))})
        rel = Relatorio()
        conferir_historico(h_u2028, rel, exigir_rev=2)
        esperar("--historico: U+2028 numa string JSON não quebra a linha", rel, sem_erro=True)
        h_cort = pasta_teste("hist-cort", {"2026-12-14.jsonl": r2 + r2[:40] + b"\n"})
        rel = Relatorio()
        conferir_historico(h_cort, rel, exigir_rev=2)
        esperar("--historico: linha cortada dá historico-invalido", rel, erros=("historico-invalido",))
        h_mail = pasta_teste("hist-mail", {"2026-12-14.jsonl": linha(ruim)})
        rel = Relatorio()
        conferir_historico(h_mail, rel, exigir_rev=2)
        esperar("--historico: e-mail inteiro no cmd dá email-inteiro", rel, erros=("email-inteiro",))
        ia_esc = fixture("ia-rev2-janela-modelo.json")
        for c in ia_esc["contas"]:
            for j in c["janelas"]:
                j.pop("escopo", None)
        h_esc = pasta_teste("hist-esc", {"2026-12-14.jsonl": linha(dict(atual_w, ia=ia_esc))})
        rel = Relatorio()
        conferir_historico(h_esc, rel, exigir_rev=2)
        esperar("--historico: weekly_<modelo> sem escopo dá escopo-incoerente", rel, erros=("escopo-incoerente",))
        h_vazia = tmp / "hist-vazia"
        h_vazia.mkdir()
        rel = Relatorio()
        conferir_historico(h_vazia, rel, exigir_rev=2)
        esperar("--historico: pasta sem *.jsonl dá erro", rel, erros=("historico-vazio",))
        rel = Relatorio()
        conferir_historico(tmp / "nao-existe", rel)
        esperar("--historico: pasta ausente dá erro", rel, erros=("pasta-ausente",))

        # Permissões POSIX: só há como testar em POSIX; no Windows fica registrado como pulado.
        if os.name == "posix":
            pdir = tmp / "perm"
            pdir.mkdir()
            (pdir / "atual.json").write_bytes(linha(atual_w))
            os.chmod(pdir / "atual.json", 0o644)
            rel = Relatorio()
            conferir_pasta(pdir, rel, REF_TESTE, permissoes=True)
            esperar("permissões POSIX: 0644 recusado", rel, erros=("permissao",))
            pok = tmp / "perm-ok"
            pok.mkdir()
            (pok / "atual.json").write_bytes(linha(atual_w))
            os.chmod(pok / "atual.json", 0o600)
            os.chmod(pok, 0o700)
            rel = Relatorio()
            conferir_pasta(pok, rel, REF_TESTE, permissoes=True)
            esperar("permissões POSIX: 0700 pasta e 0600 arquivo aceitos", rel, sem_erro=True)
        else:
            registrar("permissões POSIX: pulado neste sistema (não é POSIX)", True)

    for nome, ok, detalhe in casos:
        if ok:
            print(f"ok    {nome}")
        else:
            print(f"FALHA {nome} ({detalhe})")
    falhas = [c for c in casos if not c[1]]
    print(f"{len(casos)} caso(s), {len(falhas)} falha(s).")
    return 1 if falhas else 0


def main(argv=None):
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8")
    p = argparse.ArgumentParser(description="Confere a telemetria do NexoBar contra docs/SERVICO-TELEMETRIA.md.")
    p.add_argument("--pasta", help="pasta de telemetria (ex.: ~/.local/state/telemetria)")
    p.add_argument("--comparar", metavar="PASTA",
                   help="pasta do coletor antigo (sombra) para comparar com --pasta")
    p.add_argument("--tolerancia", type=float, default=10.0,
                   help="tolerância da comparação: pontos absolutos para cpu, ssd e gpu; "
                        "para RAM em GB, esta mesma tolerância em por cento do valor antigo "
                        "(mínimo 0,5 GB). Padrão: 10")
    p.add_argument("--config", help="servico.json a conferir (faixas e ajustes)")
    p.add_argument("--historico", metavar="PASTA",
                   help="pasta só com *.jsonl (sem atual.json): confere cada linha pelo contrato")
    p.add_argument("--exigir-rev", type=int, metavar="N",
                   help="com --historico: linha sem rev >= N é erro rev-ausente")
    p.add_argument("--agora", type=int, help="epoch de referência para as idades (padrão: agora)")
    p.add_argument("--teste", action="store_true",
                   help="autoconferência com as fixtures e casos sintéticos")
    a = p.parse_args(argv)
    if a.teste:
        return autoteste()
    if not (a.pasta or a.config or a.historico):
        p.error("informe --pasta, --config, --historico ou --teste")
    if a.exigir_rev is not None and not a.historico:
        p.error("--exigir-rev precisa de --historico")
    if a.comparar and not a.pasta:
        p.error("--comparar precisa de --pasta")
    agora = a.agora if a.agora is not None else int(time.time())
    rel = Relatorio()
    if a.pasta:
        pasta = Path(a.pasta).expanduser()
        conferir_pasta(pasta, rel, agora)
        if a.comparar:
            comparar(pasta, Path(a.comparar).expanduser(), a.tolerancia, rel)
    if a.historico:
        conferir_historico(Path(a.historico).expanduser(), rel, a.exigir_rev)
    if a.config:
        checar_arquivo(Path(a.config).expanduser(), "servico", rel, agora)
    rel.imprimir()
    return 1 if rel.erros() else 0


if __name__ == "__main__":
    sys.exit(main())
