#!/usr/bin/env bash
# Monta a imagem do NexoBar Telemetria central para o NAS (docs/NAS-CONTAINER.md).
#
#   deploy/nas/construir.sh --saida <pasta>
#
# Roda num Linux x86_64 com cargo (rustup, target x86_64-unknown-linux-musl) e podman.
# 1. Compila o nexobar estático (musl, perfil central, NEXOBAR_VERSAO=$VERSAO).
# 2. Monta a imagem localhost/nexobar-telemetria-central:$VERSAO (Containerfile).
# 3. Confere na imagem: versão do binário, rsync >= 3.4.0, usuário 10001 sem shell de login.
# 4. Exporta <saida>/nexobar-telemetria-central-$VERSAO.tar (docker-archive), o .sha256, e copia
#    compose.yaml, env.exemplo e central.exemplo.json. Imprime SHA-256 e tamanhos.
# A pasta de saída fica fora do repositório (o .tar nunca é versionado).
# Saída: 0 ok; 1 falha; 2 uso.
set -euo pipefail

VERSAO=0.1.0
IMAGEM=localhost/nexobar-telemetria-central:$VERSAO
ALVO=x86_64-unknown-linux-musl

uso() { echo "uso: deploy/nas/construir.sh --saida <pasta>" >&2; exit 2; }
falhar() { echo "construir.sh: $*" >&2; exit 1; }

saida=
while (($#)); do
  case $1 in
    --saida) (($# >= 2)) || uso; saida=$2; shift 2 ;;
    *) uso ;;
  esac
done
[[ -n $saida ]] || uso

AQUI=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
RAIZ=$(cd "$AQUI/../.." && pwd)
mkdir -p "$saida"
saida=$(cd "$saida" && pwd)
case $saida/ in "$RAIZ"/*) falhar "a saída precisa ficar fora do repositório" ;; esac

[[ $(uname -s) == Linux && $(uname -m) == x86_64 ]] || falhar "rode num Linux x86_64"
for c in cargo podman sha256sum tar python3; do
  command -v "$c" >/dev/null || falhar "falta $c no PATH"
done
if command -v rustup >/dev/null && ! rustup target list --installed | grep -qx "$ALVO"; then
  falhar "falta o target $ALVO: rustup target add $ALVO"
fi

# A tag do compose é a mesma da imagem e do binário.
tag_compose=$(sed -n 's/^ *image: *\([^ ]*\) *$/\1/p' "$AQUI/compose.yaml")
[[ $tag_compose == "$IMAGEM" ]] || falhar "compose.yaml usa '$tag_compose'; esperado '$IMAGEM'"

echo "==> cargo build ($ALVO, perfil central, NEXOBAR_VERSAO=$VERSAO)"
(cd "$RAIZ" && NEXOBAR_VERSAO=$VERSAO cargo build --locked --profile central --target "$ALVO" -p nexobar)
bin=${CARGO_TARGET_DIR:-$RAIZ/target}/$ALVO/central/nexobar
[[ -x $bin ]] || falhar "binário ausente: $bin"
if command -v file >/dev/null; then
  file -b "$bin" | grep -Eq 'statically linked|static-pie linked' || falhar "o binário não é estático: $(file -b "$bin")"
fi
[[ $("$bin" central --versao) == "nexobar $VERSAO" ]] || falhar "o binário não traz a versão $VERSAO"

ctx=$(mktemp -d "${TMPDIR:-/tmp}/nexobar-imagem.XXXXXX")
trap 'rm -rf "$ctx"' EXIT
cp "$AQUI/Containerfile" "$ctx/"
install -m 0555 "$bin" "$ctx/nexobar"

echo "==> podman build $IMAGEM"
podman build --platform linux/amd64 --pull=missing --build-arg "VERSAO=$VERSAO" \
  -f "$ctx/Containerfile" -t "$IMAGEM" "$ctx" | tee "$ctx/build.log"

echo "==> conferência na imagem"
rodar() { podman run --rm --network none --read-only --cap-drop ALL "$@"; }
[[ $(rodar "$IMAGEM" central --versao) == "nexobar $VERSAO" ]] || falhar "versão do binário na imagem difere de $VERSAO"
rsync_v=$(rodar --entrypoint rsync "$IMAGEM" --version | sed -n '1s/^rsync  *version  *\([0-9][0-9.]*\).*/\1/p')
awk -v v="$rsync_v" 'BEGIN { split(v, a, "."); exit !((a[1] > 3) || (a[1] == 3 && a[2] >= 4)) }' \
  || falhar "rsync $rsync_v na imagem; mínimo 3.4.0"
ssh_v=$(rodar --entrypoint ssh "$IMAGEM" -V 2>&1)
usuario=$(rodar --entrypoint /bin/sh "$IMAGEM" -c 'id -u; id -g; grep "^nexobar:" /etc/passwd')
grep -qx '10001' <<<"$(sed -n 1p <<<"$usuario")" || falhar "a imagem não roda como 10001"
grep -q ':/sbin/nologin$' <<<"$usuario" || falhar "o usuário 10001 tem shell de login"

nome=nexobar-telemetria-central-$VERSAO
tarf=$saida/$nome.tar
rm -f "$tarf"
echo "==> podman save --format docker-archive"
podman save --format docker-archive -o "$tarf" "$IMAGEM"
tags=$(tar -xOf "$tarf" manifest.json | python3 -c 'import json,sys; print(" ".join(t for m in json.load(sys.stdin) for t in (m.get("RepoTags") or [])))')
[[ $tags == "$IMAGEM" ]] || falhar "RepoTags do .tar ('$tags') difere de $IMAGEM"
(cd "$saida" && sha256sum "$nome.tar" > "$nome.tar.sha256")
cp "$AQUI/compose.yaml" "$AQUI/env.exemplo" "$AQUI/central.exemplo.json" "$saida/"

sha=$(cut -d' ' -f1 < "$tarf.sha256")
tam_tar=$(stat -c %s "$tarf")
tam_img=$(podman image inspect "$IMAGEM" --format '{{.Size}}')
{
  echo "imagem: $IMAGEM"
  echo "tar: $nome.tar"
  echo "sha256: $sha"
  echo "tamanho_tar_bytes: $tam_tar"
  echo "tamanho_imagem_bytes: $tam_img"
  echo "binario_bytes: $(stat -c %s "$bin")"
  echo "rsync: $rsync_v"
  echo "ssh: $ssh_v"
  echo "base: $(sed -n 's/^FROM //p' "$AQUI/Containerfile")"
  echo "pacotes:"
  sed -n '/^[a-z0-9][a-z0-9._+-]*-[0-9][^ ]*-r[0-9]*$/p' "$ctx/build.log" | sed 's/^/  /'
} | tee "$saida/$nome.txt"
echo "pronto: $tarf"
