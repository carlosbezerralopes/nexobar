#!/usr/bin/env bash
# E2E do instalador do serviço de telemetria no Linux: systemd --user real, pastas de teste,
# nenhum cliente de IA (servico.json de teste com os cinco provedores em false).
#
# Uso: scripts/e2e-instalar-servico-linux.sh <caminho do binário nexobar>
#
# Cobre: instalar só o serviço sem ativar; migrar um `nexobar.service` de teste (sem ativar, para
# conferir que a unidade nova herda as pastas; e com o legado rodando de verdade, para conferir
# que ele para antes de o novo subir); verificar; reinstalar sem mudar nada; atualizar o binário;
# desinstalar (os dois nomes e o binário), sem apagar a telemetria nem a configuração.
# A seção 7 cobre a herança pelo gerenciador (`systemctl --user show`): a unidade antiga vinculada
# de OUTRA pasta de XDG, um drop-in que muda o `Environment`, `--imprimir` e `--verificar` com a
# mesma herança, e a desinstalação que acha o binário pelo `ExecStart` do serviço instalado
# (sem `--bin-dir`, numa `HOME` de teste), inclusive com a unidade vinculada de outra pasta.
#
# Segurança:
# - O espaço de nomes do systemd --user é um só por usuário: o script recusa rodar (código 3) se
#   o gerenciador já conhece alguma unidade `nexobar*`, para nunca parar um serviço real.
# - O serviço instalado sem `TELEMETRIA_DIR` e `NEXOBAR_CONFIG` gravaria na pasta real e criaria o
#   `servico.json` padrão (com provedores de IA ligados). Por isso todo passo que ATIVA um serviço
#   leva as pastas de teste por opção, ou só roda depois de um `--verificar` que prova a herança.
#   Mesmo assim, o script recusa rodar se já existe `servico.lock` na pasta real, e aborta (9) se
#   ele aparecer.
# - O `link` e o `enable` gravam symlinks na pasta real do systemd; o `trap` os remove. O drop-in
#   da seção 7 mora em `$XDG_RUNTIME_DIR/systemd/user` (tmpfs, no caminho de busca do gerenciador);
#   o script recusa rodar (3) se já existe `nexobar*.service.d` lá, e o `trap` o remove.
# - A cada checagem de vazamento, o script compara com o começo: os nomes `servico.*` e `estado.*`
#   na pasta real de telemetria, os nomes em `~/.config/nexobar` e o `~/.local/bin/nexobar-telemetria`
#   real. Qualquer diferença aborta (9). Se o binário real já
#   existe, o script recusa rodar (3): a desinstalação sem `--bin-dir` o tem na lista.
set -u -o pipefail

[ "$(uname -s)" = Linux ] || { echo "só Linux" >&2; exit 2; }
BIN=$(readlink -f "${1:?uso: $0 <caminho do binário nexobar>}")
[ -x "$BIN" ] || { echo "binário não executável: $BIN" >&2; exit 2; }

existentes="$(systemctl --user list-unit-files 'nexobar*' --no-legend 2>/dev/null)$(systemctl --user list-units --all 'nexobar*' --no-legend 2>/dev/null)"
if [ -n "$existentes" ]; then
  echo "RECUSADO: o systemd --user já conhece unidade nexobar*; nada foi tocado." >&2
  exit 3
fi
REAL_TEL="${TELEMETRIA_DIR:-$HOME/.local/state/telemetria}"
if [ -e "$REAL_TEL/servico.lock" ]; then
  echo "RECUSADO: já existe servico.lock na pasta real de telemetria; nada foi tocado." >&2
  exit 3
fi
REAL_CFG="${NEXOBAR_CONFIG:-$HOME/.config/nexobar}"
REAL_BIN="$HOME/.local/bin/nexobar-telemetria"
if [ -e "$REAL_BIN" ]; then
  echo "RECUSADO: já existe $REAL_BIN; nada foi tocado." >&2
  exit 3
fi
RUNTIME_UD="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/systemd/user"
if compgen -G "$RUNTIME_UD/nexobar*.service.d" >/dev/null; then
  echo "RECUSADO: já existe drop-in nexobar*.service.d em $RUNTIME_UD; nada foi tocado." >&2
  exit 3
fi

T=$(mktemp -d /tmp/nexobar-e2e-XXXXXX)
export XDG_CONFIG_HOME="$T/xdg"
UD="$XDG_CONFIG_HOME/systemd/user"
REAL_UD="${HOME}/.config/systemd/user"
NOVO=nexobar-telemetria.service
ANTIGO=nexobar.service
FALHAS=0

limpar() {
  for u in "$NOVO" "$ANTIGO"; do
    systemctl --user stop "$u" 2>/dev/null
    systemctl --user disable "$u" 2>/dev/null
    l="$REAL_UD/$u"
    if [ -L "$l" ]; then case "$(readlink "$l")" in "$T"/*) rm -f "$l" ;; esac; fi
    rm -rf "${RUNTIME_UD:?}/$u.d"
  done
  systemctl --user daemon-reload 2>/dev/null
  systemctl --user reset-failed 2>/dev/null
  rm -rf "$T"
}
trap limpar EXIT

ok() { # ok "descrição" comando...
  local d="$1"; shift
  if "$@" >/dev/null 2>&1; then echo "PASS  $d"; else echo "FALHA $d"; FALHAS=$((FALHAS + 1)); fi
}
# O que o serviço de teste nunca pode mudar: os arquivos `servico.*` e `estado.*` da pasta real de
# telemetria (o serviço real de uma máquina grava outros, como os `.jsonl` do dia), os nomes na
# configuração real e o binário real instalado.
instantaneo_real() {
  echo "tel:"; ls -A "$REAL_TEL" 2>/dev/null | grep -E '^(servico|estado)\.' | sort
  echo "cfg:"; ls -A "$REAL_CFG" 2>/dev/null | sort
  echo "bin:"; sha256sum "$REAL_BIN" 2>/dev/null || echo ausente
}
REAL_ANTES=$(instantaneo_real)
nao_vazou() { # o serviço de teste nunca pode gravar na pasta real
  if [ -e "$REAL_TEL/servico.lock" ]; then
    echo "ABORTADO: um serviço gravou na pasta real de telemetria ($REAL_TEL)" >&2
    exit 9
  fi
  if [ "$(instantaneo_real)" != "$REAL_ANTES" ]; then
    echo "ABORTADO: algo mudou nas pastas reais (telemetria, configuração ou binário):" >&2
    diff <(echo "$REAL_ANTES") <(instantaneo_real) >&2
    exit 9
  fi
}
ativo() { [ "$(systemctl --user is-active "$1" 2>/dev/null)" = active ]; }
pid_de() { systemctl --user show -p MainPID --value "$1"; }
carga() { systemctl --user show -p LoadState --value "$1"; }
espera() { # espera <segundos> comando...
  local n="$1"; shift
  for _ in $(seq 1 "$n"); do "$@" >/dev/null 2>&1 && return 0; sleep 1; done
  return 1
}
pid_do_estado() { python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["pid"])' "$T/tel/estado.json"; }
atual_novo_desde() { [ -s "$T/tel/atual.json" ] && [ "$(stat -c %Y "$T/tel/atual.json")" -ge "$1" ]; }
estado_do_servico() { [ "$(pid_do_estado)" = "$(pid_de "$1")" ]; }
unidade_antiga() { # unidade_antiga [pasta]: o nome antigo, rodando ou só vinculado
  local pasta="${1:-$UD}"
  mkdir -p "$pasta"
  cp "$BIN" "$T/old/nexobar"
  cat > "$pasta/$ANTIGO" <<EOF
[Unit]
Description=NexoBar de teste (nome antigo)

[Service]
Type=simple
ExecStart=$T/old/nexobar servico
Environment=TELEMETRIA_DIR=$T/tel
Environment=NEXOBAR_CONFIG=$T/cfg
Restart=always
RestartSec=5
RestartPreventExitStatus=2 3

[Install]
WantedBy=default.target
EOF
  systemctl --user link "$pasta/$ANTIGO" >/dev/null && systemctl --user daemon-reload
}
OPCOES=(--bin-dir "$T/bin" --telemetria-dir "$T/tel" --config-dir "$T/cfg")

mkdir -p "$T/tel" "$T/cfg" "$T/old" "$UD"
printf '%s\n' '{"v":1,"provedores":{"claude":false,"codex":false,"kiro":false,"antigravity":false,"copilot":false}}' > "$T/cfg/servico.json"

echo "== 1. só o serviço, sem ativar"
"$BIN" instalar-servico "${OPCOES[@]}" --sem-ativar
ok "instalar --sem-ativar sai com 0" test $? -eq 0
ok "unidade gravada" test -f "$UD/$NOVO"
ok "binário instalado igual ao executável" cmp -s "$BIN" "$T/bin/nexobar-telemetria"
ok "sem-ativar não ativa" test "$(systemctl --user is-active "$NOVO")" != active
"$BIN" instalar-servico "${OPCOES[@]}" --verificar
ok "verificar após instalar: em dia" test $? -eq 0
"$BIN" instalar-servico --modo completo --bin-dir "$T/bin"
ok "modo completo no Linux é recusado (2)" test $? -eq 2
"$T/bin/nexobar-telemetria" desinstalar-servico --bin-dir "$T/bin"
ok "desinstalar sai com 0" test $? -eq 0
ok "unidade e binário removidos" test ! -e "$UD/$NOVO" -a ! -e "$T/bin/nexobar-telemetria"
ok "o gerenciador esqueceu a unidade" test "$(carga "$NOVO")" = not-found
nao_vazou

echo "== 2. migração sem ativar: o nome antigo sai e a unidade nova herda as pastas"
unidade_antiga
ok "o nome antigo está vinculado" test "$(carga "$ANTIGO")" = loaded
"$BIN" instalar-servico --bin-dir "$T/bin" --sem-ativar | tee "$T/saida-heranca.txt"
ok "migrar --sem-ativar sai com 0" test "${PIPESTATUS[0]}" -eq 0
ok "o aviso diz que herdou as pastas" grep -q "herdado do serviço já instalado" "$T/saida-heranca.txt"
ok "a unidade nova herdou TELEMETRIA_DIR" grep -q "TELEMETRIA_DIR=$T/tel" "$UD/$NOVO"
ok "a unidade nova herdou NEXOBAR_CONFIG" grep -q "NEXOBAR_CONFIG=$T/cfg" "$UD/$NOVO"
ok "o arquivo do nome antigo foi removido" test ! -e "$UD/$ANTIGO"
ok "o gerenciador esqueceu o nome antigo" test "$(carga "$ANTIGO")" = not-found
"$T/bin/nexobar-telemetria" desinstalar-servico --bin-dir "$T/bin"
ok "desinstalar sai com 0" test $? -eq 0
nao_vazou

echo "== 3. migração com o nome antigo rodando de verdade"
unidade_antiga
systemctl --user enable --now "$ANTIGO" >/dev/null 2>&1
nao_vazou
ok "o nome antigo subiu e gravou atual.json" espera 30 test -s "$T/tel/atual.json"
ok "o nome antigo está ativo" ativo "$ANTIGO"
PID_ANTIGO=$(pid_de "$ANTIGO")
INICIO=$(date +%s)
"$BIN" instalar-servico "${OPCOES[@]}" | tee "$T/saida-migracao.txt"
ok "migração sai com 0" test "${PIPESTATUS[0]}" -eq 0
nao_vazou
ok "o novo está ativo" espera 15 ativo "$NOVO"
ok "o nome antigo não está ativo" test "$(systemctl --user is-active "$ANTIGO")" != active
ok "o arquivo do nome antigo foi removido" test ! -e "$UD/$ANTIGO"
ok "o gerenciador esqueceu o nome antigo" test "$(carga "$ANTIGO")" = not-found
ok "o processo do nome antigo morreu" test ! -d "/proc/$PID_ANTIGO"
ok "a unidade nova roda o binário instalado" grep -q "ExecStart=\"$T/bin/nexobar-telemetria\" servico" "$UD/$NOVO"
ok "o binário instalado é igual ao executável" cmp -s "$BIN" "$T/bin/nexobar-telemetria"
ok "o serviço novo gravou atual.json depois da migração" espera 30 atual_novo_desde "$INICIO"
ok "estado.json é do pid do serviço novo (só ele roda)" espera 15 estado_do_servico "$NOVO"
ok "a telemetria e o servico.json seguem no lugar" test -s "$T/tel/atual.json" -a -s "$T/cfg/servico.json"

echo "== 4. reinstalar sem mudar nada, sem opções (herda as pastas)"
PID1=$(pid_de "$NOVO")
"$BIN" instalar-servico --bin-dir "$T/bin" --verificar
GUARDA=$?
ok "verificar sem opções prova a herança: em dia" test "$GUARDA" -eq 0
if [ "$GUARDA" -eq 0 ]; then
  "$BIN" instalar-servico --bin-dir "$T/bin" | tee "$T/saida-reinstalar.txt"
  ok "reinstalar sai com 0" test "${PIPESTATUS[0]}" -eq 0
  ok "binário e unidade já estavam em dia" test "$(grep -c 'já estava em dia' "$T/saida-reinstalar.txt")" -eq 2
  ok "o serviço não reiniciou" test "$(pid_de "$NOVO")" = "$PID1"
fi
nao_vazou

echo "== 5. binário novo: copia e reinicia"
mkdir -p "$T/v2"; cp "$BIN" "$T/v2/nexobar"; printf '\0' >> "$T/v2/nexobar"
"$T/v2/nexobar" instalar-servico "${OPCOES[@]}"
ok "atualizar sai com 0" test $? -eq 0
nao_vazou
ok "o binário instalado é o novo" cmp -s "$T/v2/nexobar" "$T/bin/nexobar-telemetria"
ok "o serviço reiniciou" test "$(pid_de "$NOVO")" != "$PID1"
ok "o serviço segue ativo" espera 15 ativo "$NOVO"
ok "estado.json é do pid do serviço reiniciado" espera 15 estado_do_servico "$NOVO"

echo "== 6. desinstalar"
"$T/bin/nexobar-telemetria" desinstalar-servico --bin-dir "$T/bin"
ok "desinstalar sai com 0" test $? -eq 0
ok "o serviço parou" test "$(systemctl --user is-active "$NOVO")" != active
ok "a unidade e o binário foram removidos" test ! -e "$UD/$NOVO" -a ! -e "$T/bin/nexobar-telemetria"
ok "o gerenciador esqueceu a unidade" test "$(carga "$NOVO")" = not-found
ok "a telemetria e o servico.json foram preservados" test -s "$T/tel/atual.json" -a -s "$T/cfg/servico.json"
"$BIN" desinstalar-servico --bin-dir "$T/bin"
ok "desinstalar de novo (nada instalado) sai com 0" test $? -eq 0
nao_vazou

echo "== 7. herança pelo gerenciador: unidade de outro XDG, drop-in, --imprimir e desinstalar pelo ExecStart"
OUTRO_UD="$T/outro-xdg/systemd/user"
unidade_antiga "$OUTRO_UD"
ok "o nome antigo vem de outro XDG: o gerenciador o conhece e a pasta atual não tem o arquivo" \
  test "$(carga "$ANTIGO")" = loaded -a ! -e "$UD/$ANTIGO"
"$BIN" instalar-servico --bin-dir "$T/bin" --imprimir > "$T/imp.txt" 2> "$T/imp.err"
ok "--imprimir sai com 0" test $? -eq 0
ok "--imprimir herda TELEMETRIA_DIR do gerenciador" grep -qF "TELEMETRIA_DIR=$T/tel\"" "$T/imp.txt"
ok "--imprimir herda NEXOBAR_CONFIG do gerenciador" grep -qF "NEXOBAR_CONFIG=$T/cfg\"" "$T/imp.txt"
ok "o aviso de herança vai ao stderr" grep -q "herdado do serviço já instalado" "$T/imp.err"
ok "o stdout do --imprimir é só a unidade" test -z "$(grep herdado "$T/imp.txt")"
ok "o --imprimir não gravou nada" test ! -e "$UD/$NOVO" -a "$(carga "$ANTIGO")" = loaded
"$BIN" instalar-servico --bin-dir "$T/bin" --sem-ativar | tee "$T/saida-outro-xdg.txt"
ok "instalar herdando de outro XDG sai com 0" test "${PIPESTATUS[0]}" -eq 0
ok "a unidade nova herdou TELEMETRIA_DIR do gerenciador" grep -qF "TELEMETRIA_DIR=$T/tel\"" "$UD/$NOVO"
ok "a unidade nova herdou NEXOBAR_CONFIG do gerenciador" grep -qF "NEXOBAR_CONFIG=$T/cfg\"" "$UD/$NOVO"
ok "o nome antigo foi parado e esquecido" test "$(carga "$ANTIGO")" = not-found
"$BIN" instalar-servico --bin-dir "$T/bin" --verificar
ok "--verificar sem opções: em dia, com a mesma herança" test $? -eq 0
nao_vazou

if [ -d "$(dirname "$RUNTIME_UD")" ] && mkdir -p "$RUNTIME_UD/$NOVO.d"; then
  printf '[Service]\nEnvironment=TELEMETRIA_DIR=%s\n' "$T/tel-dropin" > "$RUNTIME_UD/$NOVO.d/o.conf"
  systemctl --user daemon-reload
  ok "o gerenciador vê o drop-in" test "$(systemctl --user show -p DropInPaths --value "$NOVO")" = "$RUNTIME_UD/$NOVO.d/o.conf"
  "$BIN" instalar-servico --bin-dir "$T/bin" --imprimir > "$T/imp2.txt" 2> "$T/imp2.err"
  ok "--imprimir herda o ambiente efetivo: o drop-in vence a unidade" grep -qF "TELEMETRIA_DIR=$T/tel-dropin\"" "$T/imp2.txt"
  ok "--imprimir mantém NEXOBAR_CONFIG da unidade" grep -qF "NEXOBAR_CONFIG=$T/cfg\"" "$T/imp2.txt"
  "$BIN" instalar-servico --bin-dir "$T/bin" --verificar
  ok "--verificar enxerga o drop-in: a unidade em disco diverge (1)" test $? -eq 1
  "$BIN" instalar-servico --bin-dir "$T/bin" --sem-ativar
  ok "reinstalar sai com 0" test $? -eq 0
  ok "a unidade grava o ambiente efetivo" grep -qF "TELEMETRIA_DIR=$T/tel-dropin\"" "$UD/$NOVO"
  "$BIN" instalar-servico --bin-dir "$T/bin" --verificar
  ok "--verificar depois da reinstalação: em dia" test $? -eq 0
  rm -rf "${RUNTIME_UD:?}/$NOVO.d"
  systemctl --user daemon-reload
  nao_vazou
else
  echo "PULADO: sem $RUNTIME_UD gravável; o drop-in não foi testado"
fi

# A unidade nova só existe em OUTRA pasta de XDG (vinculada): só o gerenciador sabe o ExecStart.
systemctl --user disable "$NOVO" >/dev/null 2>&1
mkdir -p "$OUTRO_UD"
mv "$UD/$NOVO" "$OUTRO_UD/$NOVO"
systemctl --user link "$OUTRO_UD/$NOVO" >/dev/null && systemctl --user daemon-reload
ok "a unidade nova vem de outro XDG" test "$(carga "$NOVO")" = loaded -a ! -e "$UD/$NOVO"
mkdir -p "$T/home"
HOME="$T/home" "$BIN" desinstalar-servico --imprimir > "$T/rm-imp.txt"
ok "desinstalar --imprimir lê só o arquivo da pasta atual (não acha o binário de outro XDG)" \
  test -z "$(grep -F "$T/bin/nexobar-telemetria" "$T/rm-imp.txt")"
HOME="$T/home" "$BIN" desinstalar-servico
ok "desinstalar sem --bin-dir sai com 0" test $? -eq 0
ok "o binário veio do ExecStart da unidade vinculada de outro XDG" test ! -e "$T/bin/nexobar-telemetria"
ok "o gerenciador esqueceu a unidade" test "$(carga "$NOVO")" = not-found
ok "o arquivo de outro XDG não é do instalador: fica" test -f "$OUTRO_UD/$NOVO"
ok "a telemetria e o servico.json foram preservados" test -s "$T/tel/atual.json" -a -s "$T/cfg/servico.json"
nao_vazou

echo "== resumo: $FALHAS falha(s)"
[ "$FALHAS" -eq 0 ]
