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
#
# Segurança:
# - O espaço de nomes do systemd --user é um só por usuário: o script recusa rodar (código 3) se
#   o gerenciador já conhece alguma unidade `nexobar*`, para nunca parar um serviço real.
# - O serviço instalado sem `TELEMETRIA_DIR` e `NEXOBAR_CONFIG` gravaria na pasta real e criaria o
#   `servico.json` padrão (com provedores de IA ligados). Por isso todo passo que ATIVA um serviço
#   leva as pastas de teste por opção, ou só roda depois de um `--verificar` que prova a herança.
#   Mesmo assim, o script recusa rodar se já existe `servico.lock` na pasta real, e aborta (9) se
#   ele aparecer.
# - O `link` e o `enable` gravam symlinks na pasta real do systemd; o `trap` os remove.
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
nao_vazou() { # o serviço de teste nunca pode gravar na pasta real
  if [ -e "$REAL_TEL/servico.lock" ]; then
    echo "ABORTADO: um serviço gravou na pasta real de telemetria ($REAL_TEL)" >&2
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
unidade_antiga() { # unidade_antiga: o nome antigo, rodando ou só vinculado
  cp "$BIN" "$T/old/nexobar"
  cat > "$UD/$ANTIGO" <<EOF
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
  systemctl --user link "$UD/$ANTIGO" >/dev/null && systemctl --user daemon-reload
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

echo "== resumo: $FALHAS falha(s)"
[ "$FALHAS" -eq 0 ]
