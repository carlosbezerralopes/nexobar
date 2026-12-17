# NexoBar Telemetria no NAS (container)

Fase N5 do [plano](PLANO-TELEMETRIA-NAS.md). O modo central (`nexobar central`, [SERVICO-TELEMETRIA.md, seção 11](SERVICO-TELEMETRIA.md#11-modo-central-nas)) roda num container no NAS. Os artefatos ficam em [`deploy/nas/`](../deploy/nas/):

| Arquivo | Uso |
|---|---|
| `Containerfile` | Imagem: Alpine oficial fixada por digest, `openssh-client`, `rsync` 3.4.0 ou mais novo e o `nexobar` estático (musl). Usuário `nexobar` (uid 10001), sem shell de login. |
| `compose.yaml` | Projeto do UGOS: `restart: always`, `init`, `mem_limit: 64m`, raiz só leitura, `cap_drop: [ALL]`, `healthcheck` e log com rotação. |
| `env.exemplo` | Caminhos do host para os volumes (vira o `.env` do projeto). |
| `central.exemplo.json` | Exemplo do `central.json`, com nomes e endereços de documentação. |
| `construir.sh` | Compila, monta a imagem, exporta o `.tar` e grava o SHA-256. |
| `testar-container.sh` | Prova da imagem fora do NAS, com `podman`, `ssh` e `rsync` reais. |

## 1. Gerar o pacote

Rode num Linux x86_64 com `podman` e o Rust do `rust-toolchain.toml`:

```bash
rustup target add x86_64-unknown-linux-musl
deploy/nas/construir.sh --saida <pasta fora do repositório>
```

O script grava na saída:

- `nexobar-telemetria-central-<versão>.tar` (formato `docker-archive`) e o `.tar.sha256`;
- `nexobar-telemetria-central-<versão>.txt`: SHA-256, tamanhos, versões do `rsync`, do `ssh` e dos pacotes, e a base;
- `compose.yaml`, `env.exemplo` e `central.exemplo.json`.

O script falha se o `rsync` da imagem for anterior a 3.4.0, se o binário não for estático, se a versão do binário for diferente da tag ou se a tag do `compose.yaml` for diferente da imagem. A versão fica em `VERSAO=` no início do `construir.sh`. Para uma versão nova, mude `VERSAO` e a linha `image:` do `compose.yaml` juntas.

A base é atualizada à mão: troque a tag e o digest no `FROM` do `Containerfile` e registre de onde veio o digest e a data. Leia o digest com `podman manifest inspect docker.io/library/alpine:<tag>` (o índice multiplataforma) e confira o `rsync` no log do build.

## 2. Preparar as pastas no NAS

O container roda como uid 10001. Ele precisa ser dono do `work`, do `storage` e da chave. Rode no shell do NAS (no UGOS, ligue o SSH em Painel de controle > Terminal só durante a preparação):

```bash
B=/volume2/nexobar-telemetria          # SSD
S=/volume1/nexobar-telemetria/storage  # RAID 1
sudo mkdir -p "$B/work" "$B/chaves" "$B/config" "$S"
sudo chown 10001:10001 "$B/work" "$B/chaves" "$S"
sudo chmod 700 "$B/work" "$B/chaves" "$S"
```

Os caminhos são exemplos. Use os volumes do seu NAS. Caminhos sem espaço.

## 3. Carregar a imagem

1. Confira o SHA-256 do `.tar` contra o `.tar.sha256` (`sha256sum -c` no Linux, `shasum -a 256 -c` no macOS).
2. No UGOS, abra Docker > Imagem > Adicionar imagem e importe o `.tar`. No shell: `docker load -i <arquivo>.tar`.
3. Confira a imagem `localhost/nexobar-telemetria-central:<versão>` na lista.

## 4. Gerar a chave do NAS dentro do volume

A chave privada nasce no volume e nunca sai dele. Só a pública sai.

```bash
docker run --rm --network none --user 10001:10001 -v "$B/chaves:/chaves" \
  --entrypoint ssh-keygen localhost/nexobar-telemetria-central:<versão> \
  -q -t ed25519 -N '' -C nexobar-telemetria-nas -f /chaves/id_ed25519
cat "$B/chaves/id_ed25519.pub"
```

A chave fica com modo `0600` e dono 10001. O `ssh` recusa chave com modo aberto ou de outro dono; a prova fora do NAS confirma as duas recusas.

Instale a pública em cada máquina com o perfil `telemetria` do `~/.agents` (`instalar-chave-telemetria.ps1`, com os IPs do NAS no `from=`). A linha do `authorized_keys` força o `entregar-telemetria.sh`.

## 5. Montar o `known_hosts`

O central usa `StrictHostKeyChecking=yes`: máquina fora do `known_hosts` não conecta. Leia a chave de host de cada máquina pelo NAS e confira a impressão digital na própria máquina:

```bash
docker run --rm --network host --user 10001:10001 -v "$B/chaves:/chaves" \
  --entrypoint sh localhost/nexobar-telemetria-central:<versão> \
  -c 'ssh-keyscan -t ed25519 192.0.2.10 192.0.2.20 >> /chaves/known_hosts'
docker run --rm --network none -v "$B/chaves:/chaves:ro" \
  --entrypoint ssh-keygen localhost/nexobar-telemetria-central:<versão> -lf /chaves/known_hosts
```

Na máquina, `ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub` (no Windows, `C:\ProgramData\ssh\ssh_host_ed25519_key.pub`) tem de dar a mesma impressão digital. A entrada usa o mesmo host do `destino` (nome ou IP). Com porta diferente de 22, a entrada é `[host]:porta`.

## 6. Escrever o `central.json`

Copie `central.exemplo.json` para `$B/config/central.json` e troque os nomes, os destinos e as faixas de `clientes`. Deixe `work`, `storage`, `chave` e `known_hosts` com os caminhos de dentro do container (`/dados/work`, `/dados/storage`, `/chaves/...`). O arquivo precisa ser legível pelo uid 10001 (`chmod 644`). As regras de cada chave estão na [seção 11](SERVICO-TELEMETRIA.md#configuração-centraljson-v-1).

## 7. Publicar no UGOS

1. Copie `env.exemplo` para `.env` na pasta do projeto e ponha os caminhos do host.
2. Em Docker > Projeto > Criar, dê o nome `nexobar-telemetria`, escolha a pasta do `.env` e cole o `compose.yaml`.
3. Implante. O container `nexobar-telemetria-central` fica `healthy` no primeiro `healthcheck`, cerca de 30 s depois de subir.
4. De uma máquina da LAN: `curl http://<IP do NAS>:8790/v1/saude`.

O `compose.yaml` usa `pull_policy: never`: a imagem vem só do `.tar`.

### Rede: `network_mode: host`

O central decide o `403` pelo IP de origem da conexão. Com porta publicada, o proxy do Docker pode entregar a conexão com o IP do gateway da rede interna, e uma faixa privada larga em `clientes` passaria a liberar qualquer cliente. A rede do host preserva a origem, não cria o processo `docker-proxy` (RAM) e usa o mesmo IP do NAS no `ssh` de saída (o `from=` das máquinas). Custo: a porta da `escuta` (8790) fica ocupada no NAS. Troque a porta na `escuta` se ela colidir com um serviço do UGOS.

## 8. Atualizar e voltar

1. Carregue o `.tar` da versão nova (passo 3).
2. No projeto, troque a tag em `image:` e reimplante. O `work` e o `storage` ficam nos volumes.
3. Para voltar, ponha a tag anterior e reimplante. Apague a imagem velha só depois da sombra (N9).

## 9. Roteiro de resiliência no NAS

Rode depois do passo 7. Cada linha é um aceite da tabela "Resiliência" do plano.

| Falha | Como provocar | Aceite |
|---|---|---|
| NAS reinicia | Reinicie o NAS pelo UGOS. | `GET /v1/saude` responde até 3 min depois do boot, sem ação manual. |
| Processo cai | `docker exec nexobar-telemetria-central sh -c 'kill -9 $(pidof nexobar)'` | `docker inspect -f '{{.RestartCount}}'` sobe e `/v1/saude` responde 200 em até 10 s. |
| Processo trava | Só com o binário de teste (a produção não lê variável de ambiente): prova fora do NAS, seção 10. | Sai com 70 e volta. |
| Máquina indisponível | Desligue uma máquina. | As outras seguem `conectado`; ela volta sozinha ao ligar (nova tentativa a cada 60 s). |
| Reinício do container | `docker restart nexobar-telemetria-central` | `/v1/maquinas` responde na hora com os dados do `work` (`antigo: true` até a coleta seguinte). |
| Memória | `docker stats --no-stream nexobar-telemetria-central` por 24 h (N9). | RSS até 15 MB com 6 máquinas; o limite é 64 MiB. |
| Log | `docker inspect -f '{{.HostConfig.LogConfig}}' nexobar-telemetria-central` | `json-file`, `max-size 5m`, `max-file 3`. |

Antes de ligar o central às máquinas reais, meça o RAM livre do NAS.

## 10. Prova fora do NAS

`deploy/nas/testar-container.sh` sobe a imagem com o `podman` sem root e as mesmas opções do `compose.yaml` (rede do host, `--init`, uid 10001, raiz só leitura, `tmpfs` de 8 MiB no `/tmp`, `--cap-drop ALL`, `no-new-privileges`, 64 MiB sem swap, 128 PIDs). Ele usa o `sshd` da própria máquina com uma chave descartável e a linha `restrict,from="127.0.0.1",command="<entregar-telemetria.sh> --estado <pasta de teste>"`, removida no fim (o script confere o SHA-256 do `authorized_keys` antes e depois). Ele confere:

- o `--uma-vez` com `atual` e `lote` reais: só o plano chega ao `storage`, com `0600` e o mesmo SHA-256; o arquivo grande fica na máquina; o teto da rodada adia o resto; o `confirmar` marca só o gravado;
- o `rrsync -ro` recusa `--copy-devices`;
- o `ssh` recusa a chave `0644` e a chave de outro dono;
- uma segunda máquina com destino inválido fica `desconectado` sem afetar a primeira nem o HTTP;
- o `403` para o IP da LAN fora de `clientes` (a rede do host preserva a origem);
- o `healthcheck` (`nexobar central --saude`);
- `kill -9` do processo pelo PID do host e pelo comando do roteiro da seção 9 (`exec` com `kill -9 $(pidof nexobar)`): volta em até 10 s e o `RestartCount` sobe;
- `podman kill -s KILL`: o container fica parado (parada manual);
- reinício do container: a primeira resposta já traz a leitura do `work`;
- cão de guarda: o binário de teste do crate, montado só neste teste, sai com 70, e o `restart: always` o sobe de novo;
- RSS, threads e CPU por `--medir-s` segundos (padrão 300).

Diferenças do `podman` sem root para o Docker do NAS:

- O `podman` e o Docker não aplicam o `restart` depois de `kill` ou `stop` do container: é parada manual (no Docker, `daemon/kill.go` do moby). Por isso o roteiro e a prova matam o processo, não o container.
- O `podman` não tem `max-file` no log `json-file`.
- No `podman` sem root, os donos dos volumes passam pelo mapa de uids (`podman unshare chown`). No NAS, use `chown 10001:10001`.
- No `podman` sem root, o `healthcheck` periódico depende do systemd do usuário; a prova roda `podman healthcheck run`.

O reinício do NAS só é provado no NAS.
