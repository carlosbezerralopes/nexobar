#!/usr/bin/env bash
# Prova da imagem do central fora do NAS (docs/NAS-CONTAINER.md, "Prova fora do NAS"): podman
# sem root, as mesmas opções do compose.yaml, ssh e rsync reais contra o sshd desta máquina.
#
#   deploy/nas/testar-container.sh [--medir-s <s>] [--porta <p>] [--entregar <script>]
#
# Pré-requisitos: Linux x86_64, podman, a imagem do construir.sh, sshd em 127.0.0.1:22, o
# entregar-telemetria.sh do ~/.agents (padrão: $HOME/.agents/scripts/worker/entregar-telemetria.sh)
# com o rrsync, e cargo com o target x86_64-unknown-linux-musl (o binário de teste do cão de guarda).
#
# Mexe no ~/.ssh/authorized_keys só durante o teste: acrescenta uma linha com chave descartável,
#   restrict,from="127.0.0.1",command="<entregar> --estado <pasta de teste>"
# e a remove na saída (trap), conferindo que o SHA-256 do arquivo volta ao de antes.
# Nenhuma consulta de IA: a leitura vem do serviço sintético com todos os provedores desligados.
# Pastas em mktemp, containers com nome próprio, tudo removido na saída. Saída: 0 tudo ok; 1 falha; 2 uso.
set -euo pipefail

AQUI=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
RAIZ=$(cd "$AQUI/../.." && pwd)
VERSAO=$(sed -n 's/^VERSAO=//p' "$AQUI/construir.sh")
IMAGEM=localhost/nexobar-telemetria-central:$VERSAO
ALVO=x86_64-unknown-linux-musl
DIR_BIN=${CARGO_TARGET_DIR:-$RAIZ/target}/$ALVO/central

medir=300; porta=18790; entregar=$HOME/.agents/scripts/worker/entregar-telemetria.sh
uso() { echo "uso: testar-container.sh [--medir-s <s>] [--porta <p>] [--entregar <script>]" >&2; exit 2; }
while (($#)); do
  case $1 in
    --medir-s) (($# >= 2)) || uso; medir=$2; shift 2 ;;
    --porta) (($# >= 2)) || uso; porta=$2; shift 2 ;;
    --entregar) (($# >= 2)) || uso; entregar=$2; shift 2 ;;
    *) uso ;;
  esac
done
[[ $medir =~ ^[0-9]+$ && $porta =~ ^[0-9]+$ ]] || uso
[[ $entregar == /* && -x $entregar ]] || { echo "entregar-telemetria.sh ausente: $entregar" >&2; exit 2; }
for c in podman ssh-keyscan curl python3 sha256sum cargo ip; do
  command -v "$c" >/dev/null || { echo "falta $c" >&2; exit 2; }
done
podman image exists "$IMAGEM" || { echo "imagem ausente: rode deploy/nas/construir.sh" >&2; exit 2; }

falhas=0
ok() { echo "ok      $*"; }
falha() { echo "FALHOU  $*"; falhas=$((falhas + 1)); }
conferir() { local d=$1; shift; if "$@"; then ok "$d"; else falha "$d"; fi; }

AK=$HOME/.ssh/authorized_keys
[[ -f $AK && ! -L $AK ]] || { echo "authorized_keys ausente ou link" >&2; exit 2; }
[[ $(tail -c 1 "$AK" | od -An -c | tr -d ' ') == '\n' ]] || { echo "authorized_keys sem \\n no fim: recusado (a remoção mudaria o SHA)" >&2; exit 2; }
ak_antes=$(sha256sum < "$AK")

T=$(mktemp -d /tmp/nexobar-e2e.XXXXXX)
CTRS=(nexobar-e2e-uma nexobar-e2e-central nexobar-e2e-guarda)
LINHA=; concluido=0
limpar() {
  set +e
  ((concluido)) || { echo "FALHOU  o teste parou antes do fim"; falhas=$((falhas + 1)); }
  for c in "${CTRS[@]}"; do podman rm -f -t 0 "$c" >/dev/null 2>&1; done
  if [[ -n $LINHA ]]; then
    local tmp=$HOME/.ssh/.authorized_keys.e2e.$$
    grep -vxF -- "$LINHA" "$AK" > "$tmp"
    chmod --reference="$AK" "$tmp" && mv -f "$tmp" "$AK"
  fi
  if [[ $(sha256sum < "$AK") == "$ak_antes" ]]; then
    echo "ok      authorized_keys com o SHA-256 de antes"
  else
    echo "FALHOU  authorized_keys difere do original"; falhas=$((falhas + 1))
  fi
  podman unshare rm -rf "$T"
  echo "falhas: $falhas"
  ((falhas == 0)) || exit 1
}
trap limpar EXIT

echo "==> binários musl (nexobar e nexobar-central-teste, perfil central)"
(cd "$RAIZ" && NEXOBAR_VERSAO=$VERSAO cargo build -q --locked --profile central --target "$ALVO" \
  -p nexobar -p nexobar-central --bin nexobar --bin nexobar-central-teste)

echo "==> leitura sintética e caixa de saída"
EST=$T/estado
mkdir -p "$EST/telemetria" "$EST/otel" "$T/svc" "$T/work" "$T/storage" "$T/work2" "$T/storage2" "$T/chaves" "$T/config" "$T/config2"
echo '{"v":1,"provedores":{"claude":false,"codex":false,"kiro":false,"antigravity":false,"copilot":false}}' > "$T/svc/servico.json"
TELEMETRIA_DIR=$EST/telemetria NEXOBAR_CONFIG=$T/svc "$DIR_BIN/nexobar" servico --sintetico --uma-vez
dia() { date -d "-$1 day" +%F; }
gerar() {   # gerar <arquivo> <KiB>: linhas JSON até o tamanho
  python3 - "$1" "$2" <<'PY'
import sys
alvo = int(sys.argv[2]) * 1024
with open(sys.argv[1], "w") as f:
    n = 0
    while f.tell() < alvo:
        f.write('{"v":1,"n":%d,"x":"%s"}\n' % (n, "x" * 200)); n += 1
PY
}
GRANDE=$(dia 6).jsonl
gerar "$EST/telemetria/$GRANDE" 1536
gerar "$EST/telemetria/$(dia 5).jsonl" 600
gerar "$EST/telemetria/$(dia 4).jsonl" 600
gerar "$EST/telemetria/$(dia 3).jsonl" 600
gerar "$EST/telemetria/$(dia 1).jsonl" 200
gerar "$EST/otel/otel-$(dia 1).jsonl" 10
find "$EST/telemetria" "$EST/otel" -name '*.jsonl' ! -name "$(date +%F).jsonl" -exec touch -d '2 hours ago' {} +

echo "==> chave descartável (gerada na imagem, como no NAS) e known_hosts"
ssh-keyscan -t ed25519 -p 22 127.0.0.1 2>/dev/null > "$T/chaves/known_hosts"
[[ -s $T/chaves/known_hosts ]] || { echo "ssh-keyscan sem resposta em 127.0.0.1:22" >&2; exit 1; }
podman unshare chown -R 10001:10001 "$T/chaves" "$T/work" "$T/storage" "$T/work2" "$T/storage2"
podman run --rm --network none --read-only --cap-drop ALL --security-opt no-new-privileges \
  -v "$T/chaves:/chaves" --entrypoint ssh-keygen "$IMAGEM" -q -t ed25519 -N '' -C nexobar-central -f /chaves/id_ed25519
conferir "chave privada 0600 do uid 10001" test "$(podman unshare stat -c '%a %u' "$T/chaves/id_ed25519")" == "600 10001"
read -r tipo b64 _ < "$T/chaves/id_ed25519.pub"
LINHA="restrict,from=\"127.0.0.1\",command=\"$entregar --estado $EST\" $tipo $b64 nexobar-e2e-$$"
echo "$LINHA" >> "$AK"

eu=$(id -un)
config() {   # config <arquivo> <escuta> <lote_s> <máquinas JSON>
  python3 - "$@" <<'PY'
import json, sys
arq, escuta, lote_s, maquinas = sys.argv[1], sys.argv[2], int(sys.argv[3]), json.loads(sys.argv[4])
json.dump({"v": 1, "escuta": escuta, "clientes": ["198.51.100.0/24"],
           "work": "/dados/work", "storage": "/dados/storage",
           "intervalos": {"lote_s": lote_s, "nova_tentativa_s": 5},
           "limites": {"arquivo_mib": 1, "rodada_mib": 1},
           "maquinas": maquinas}, open(arq, "w"), indent=1)
PY
}
A="{\"nome\":\"maquina-a\",\"destino\":\"$eu@127.0.0.1\",\"chave\":\"/chaves/id_ed25519\",\"known_hosts\":\"/chaves/known_hosts\"}"
B="{\"nome\":\"maquina-b\",\"destino\":\"$eu@127.0.0.1\",\"porta\":1,\"chave\":\"/chaves/id_ed25519\",\"known_hosts\":\"/chaves/known_hosts\"}"
config "$T/config/uma.json" "127.0.0.1:$porta" 3600 "[$A]"
config "$T/config/central.json" "0.0.0.0:$porta" 60 "[$A,$B]"
config "$T/config2/central.json" "127.0.0.1:$((porta + 1))" 3600 "[${A%\}},\"lote\":false}]"

# As opções do compose.yaml (o log do podman não tem max-file).
OPC=(--network host --init --user 10001:10001 --read-only --tmpfs /tmp:size=8m,mode=1777
     --cap-drop ALL --security-opt no-new-privileges --memory 64m --memory-swap 64m --pids-limit 128
     --log-driver json-file --log-opt max-size=5m)
VOL=(-v "$T/work:/dados/work" -v "$T/storage:/dados/storage" -v "$T/chaves:/chaves:ro" -v "$T/config:/config:ro")

echo "==> e2e: central --uma-vez na imagem (atual e lote reais)"
rc=0
podman run --name nexobar-e2e-uma --rm "${OPC[@]}" "${VOL[@]}" "$IMAGEM" central --config /config/uma.json --uma-vez \
  > "$T/uma.out" 2> "$T/uma.err" || rc=$?
sed 's/^/        /' "$T/uma.err"
conferir "--uma-vez sai com 0" test "$rc" -eq 0
conferir "maquina-a conectado" grep -q '"estado":"conectado"' "$T/uma.out"
conferir "lote: 1 gravado, teto da rodada adia 4, grande listado" grep -q "lote gravou 1, confirmou 1; teto da rodada (1 MiB): 4 ficam para a próxima; acima do limite por arquivo: $GRANDE" "$T/uma.err"
sha_dest=$(podman unshare sha256sum "$T/storage/maquina-a/telemetria/$(dia 5).jsonl" | cut -d' ' -f1)
conferir "storage com o SHA-256 da origem" test "$sha_dest" == "$(sha256sum < "$EST/telemetria/$(dia 5).jsonl" | cut -d' ' -f1)"
conferir "storage com 0600" test "$(podman unshare stat -c %a "$T/storage/maquina-a/telemetria/$(dia 5).jsonl")" == 600
conferir "grande ficou na máquina" test -e "$EST/telemetria/$GRANDE"
conferir "grande fora do storage" podman unshare test ! -e "$T/storage/maquina-a/telemetria/$GRANDE"
conferir "confirmar marcou só o gravado" test "$(ls "$EST/telemetria/coletado")" == "$(dia 5).jsonl"
conferir "work com a última leitura" podman unshare test -s "$T/work/ultima/maquina-a.leitura"

echo "==> rrsync -ro recusa opção proibida"
rc=0
podman run --rm "${OPC[@]}" "${VOL[@]}" --entrypoint rsync "$IMAGEM" -rt --copy-devices --rsync-path=lote \
  -e "ssh -T -F none -o BatchMode=yes -o IdentitiesOnly=yes -o StrictHostKeyChecking=yes -o UserKnownHostsFile=/chaves/known_hosts -i /chaves/id_ed25519" \
  "$eu@127.0.0.1:" /tmp/x/ > "$T/rr.out" 2>&1 || rc=$?
sed 's/^/        /' "$T/rr.out" | head -3
conferir "--copy-devices recusado" test "$rc" -ne 0

echo "==> ssh recusa chave aberta, chave de outro dono e uid sem /etc/passwd"
uma_falha() {   # uma_falha <descrição> <texto esperado no erro> <pasta das chaves> <uid> <work> <storage>
  local d=$1 esperado=$2 rc=0
  podman run --rm "${OPC[@]}" --user "$4:$4" -v "$5:/dados/work" -v "$6:/dados/storage" -v "$3:/chaves:ro" \
    -v "$T/config:/config:ro" "$IMAGEM" central --config /config/uma.json --uma-vez > "$T/neg.out" 2>&1 || rc=$?
  local erro; erro=$(grep -o '"erro":"[^"]*"' "$T/neg.out" | head -1 || true)
  [[ -n $erro ]] || erro=$(tail -n 3 "$T/neg.out")
  echo "        $erro"
  conferir "$d: --uma-vez sai com 1" test "$rc" -eq 1
  conferir "$d: o ssh recusou ($esperado)" grep -q "$esperado" <<<"$erro"
}
mkdir -p "$T/work3" "$T/storage3" "$T/work4" "$T/storage4"
podman unshare chown 10001:10001 "$T/work3" "$T/storage3"
podman unshare chown 10002:10002 "$T/work4" "$T/storage4"
podman unshare cp -a "$T/chaves" "$T/chaves644"; podman unshare chmod 644 "$T/chaves644/id_ed25519"
uma_falha "chave 0644" "Permission denied" "$T/chaves644" 10001 "$T/work3" "$T/storage3"
podman unshare cp -a "$T/chaves" "$T/chavesoutro"; podman unshare chown 10002:10002 "$T/chavesoutro/id_ed25519"
uma_falha "chave de outro dono" "Permission denied" "$T/chavesoutro" 10001 "$T/work3" "$T/storage3"
# Chave, work e storage do uid 10002: só falta a linha no /etc/passwd.
uma_falha "uid sem passwd" "No user exists" "$T/chavesoutro" 10002 "$T/work4" "$T/storage4"

echo "==> central no ar (restart always), maquina-b com destino inválido"
podman run -d --name nexobar-e2e-central --restart always "${OPC[@]}" "${VOL[@]}" \
  --health-cmd '["/usr/local/bin/nexobar","central","--saude","--config","/config/central.json"]' \
  --health-interval 30s --health-timeout 5s --health-retries 3 --health-start-period 20s "$IMAGEM" >/dev/null
URL=http://127.0.0.1:$porta
http() { curl -s -o "$T/corpo" -w '%{http_code}' --max-time 3 "$1" || true; }
esperar() {   # esperar <s> <comando...>: repete a cada 0,2 s
  local fim=$((SECONDS + $1)); shift
  until "$@"; do ((SECONDS < fim)) || return 1; sleep 0.2; done
}
estado_de() { curl -s --max-time 3 "$URL/v1/maquinas" | python3 -c "import json,sys; print({m['nome']: m['estado'] for m in json.load(sys.stdin)['maquinas']}.get('$1'))" 2>/dev/null; }
conferir "saúde no ar" esperar 20 test "$(http "$URL/v1/saude")" == 200
conferir "maquina-a conectado" esperar 20 test "$(estado_de maquina-a)" == conectado
conferir "maquina-b desconectado, sem afetar a-e o HTTP" esperar 20 test "$(estado_de maquina-b)" == desconectado
conferir "healthcheck (central --saude) passa" podman healthcheck run nexobar-e2e-central
lan=$(ip -4 route get 192.0.2.1 2>/dev/null | sed -n 's/.* src \([0-9.]*\).*/\1/p')
if [[ -n $lan ]]; then
  conferir "IP da LAN fora de clientes recebe 403 (rede do host preserva a origem)" test "$(http "http://$lan:$porta/v1/saude")" == 403
fi

lote_de() { curl -s --max-time 3 "$URL/v1/maquinas/maquina-a" | python3 -c 'import json,sys; l=json.load(sys.stdin)["coleta"]["lote"]; print("" if l is None else "%s %s %s %s" % (l["confirmados"], l["adiados"], ",".join(l["grandes"]), l["ok"]))' 2>/dev/null; }
pid_central() { podman top nexobar-e2e-central hpid comm | awk '$2 == "nexobar" {print $1; exit}'; }
cg=/sys/fs/cgroup$(podman inspect nexobar-e2e-central --format '{{.State.CgroupPath}}')
[[ -f $cg/cpu.stat ]] || cg=$(dirname "$cg")
echo "==> medição por $medir s (podman stats e VmRSS a cada 5 s; CPU pelo cpu.stat do cgroup)"
cpu0=$(awk '/^usage_usec/ {print $2}' "$cg/cpu.stat"); t0=$(date +%s%N)
: > "$T/medidas"
fim_medir=$((SECONDS + medir))
while ((SECONDS < fim_medir)); do
  p=$(pid_central)
  rss=$(awk '/^VmRSS/ {print $2}' "/proc/$p/status" 2>/dev/null || echo 0)
  thr=$(awk '/^Threads/ {print $2}' "/proc/$p/status" 2>/dev/null || echo 0)
  st=$(podman stats --no-stream --no-reset --format '{{.MemUsage}}|{{.CPUPerc}}|{{.PIDs}}' nexobar-e2e-central 2>/dev/null || echo '-|-|-')
  echo "$rss $thr $st" >> "$T/medidas"
  sleep 5
done
cpu1=$(awk '/^usage_usec/ {print $2}' "$cg/cpu.stat"); t1=$(date +%s%N)
python3 - "$T/medidas" "$cpu0" "$cpu1" "$t0" "$t1" <<'PY'
import sys
linhas = [l.split(" ", 2) for l in open(sys.argv[1]) if l.strip()]
rss = [int(l[0]) for l in linhas if l[0] != "0"]
thr = [int(l[1]) for l in linhas]
cpu = (int(sys.argv[3]) - int(sys.argv[2])) / ((int(sys.argv[5]) - int(sys.argv[4])) / 1000)
print("        amostras: %d; VmRSS do nexobar: média %.1f MiB, máx. %.1f MiB; threads máx. %d" %
      (len(rss), sum(rss) / len(rss) / 1024, max(rss) / 1024, max(thr)))
print("        CPU média do container (cgroup): %.3f%% de um núcleo" % (cpu * 100))
print("        podman stats (memória do cgroup | CPU | PIDs), primeira e última: %s / %s" %
      (linhas[0][2].strip(), linhas[-1][2].strip()))
PY
echo "        imagem: $(podman image inspect "$IMAGEM" --format '{{.Size}}') bytes"

echo "==> lote nas rodadas seguintes (lote_s 60)"
sem_adiados() { [[ $(lote_de) =~ ^[0-9]+\ 0\ $GRANDE\ False$ ]]; }
conferir "fila do lote andou até o fim, só o grande ficou (adiados 0)" esperar 150 sem_adiados
echo "        último lote: $(lote_de) (confirmados adiados grandes ok)"
podman logs nexobar-e2e-central 2>&1 | grep 'lote gravou' | sed 's/^/        /' | head -4 || true
n=$(podman unshare find "$T/storage/maquina-a" -name '*.jsonl' | wc -l)
conferir "storage com os 5 arquivos do plano" test "$n" -eq 5

echo "==> kill -9 do processo (pelo PID do host)"
r0=$(podman inspect nexobar-e2e-central --format '{{.RestartCount}}')
p=$(pid_central); kill -9 "$p"; t=$SECONDS
sleep 0.5
conferir "voltou em até 10 s" esperar 10 test "$(http "$URL/v1/saude")" == 200
echo "        $((SECONDS - t)) s; RestartCount $r0 -> $(podman inspect nexobar-e2e-central --format '{{.RestartCount}}')"
conferir "PID novo" test "$(pid_central)" != "$p"

echo "==> reinício do container: a API responde com a última leitura do work"
antes=$(curl -s "$URL/v1/maquinas/maquina-a" | python3 -c 'import json,sys; print(json.load(sys.stdin)["coleta"]["recebido"])')
podman restart -t 5 nexobar-e2e-central >/dev/null
esperar 20 test "$(http "$URL/v1/maquinas/maquina-a")" == 200 || true
read -r rec antigo tem <<<"$(python3 -c 'import json,sys; c=json.load(open(sys.argv[1])); print(c["coleta"]["recebido"], c["coleta"]["antigo"], c["atual"] is not None)' "$T/corpo")"
echo "        primeira resposta: recebido $rec (antes $antes), antigo $antigo"
conferir "primeira resposta já traz a leitura do work" test "$tem" == True -a "$rec" == "$antes"

echo "==> podman kill -s KILL (informativo: o podman não aplica o restart depois do kill)"
podman kill -s KILL nexobar-e2e-central >/dev/null
sleep 12
echo "        estado 12 s depois: $(podman inspect nexobar-e2e-central --format '{{.State.Status}} (RestartCount {{.RestartCount}})')"

echo "==> cão de guarda (binário de teste montado, mesmas opções): sai com 70 e volta"
podman run -d --name nexobar-e2e-guarda --restart always "${OPC[@]}" \
  -v "$T/work2:/dados/work" -v "$T/storage2:/dados/storage" -v "$T/chaves:/chaves:ro" -v "$T/config2:/config:ro" \
  -v "$DIR_BIN/nexobar-central-teste:/opt/teste/nexobar-central-teste:ro" \
  -e NEXOBAR_CENTRAL_TESTE_GUARDA_MS=3000 -e NEXOBAR_CENTRAL_TESTE_TRAVAR=maquina-a \
  --entrypoint /opt/teste/nexobar-central-teste "$IMAGEM" --config /config/central.json >/dev/null
guarda_vezes() { podman logs nexobar-e2e-guarda 2>&1 | grep -c 'saindo com 70' || true; }
conferir "saiu com 70 e o restart subiu de novo (2 saídas)" esperar 30 test "$(guarda_vezes)" -ge 2
echo "        $(podman logs nexobar-e2e-guarda 2>&1 | grep -m1 'cão de guarda')"
echo "        RestartCount $(podman inspect nexobar-e2e-guarda --format '{{.RestartCount}}')"
concluido=1
