# Plano: NexoBar Telemetria com coleta central no NAS

Decisões do Carlos em 17/12/2026. Este plano complementa o plano do núcleo Rust (fases R1 a R7).

## Decisões

| # | Decisão |
|---|---|
| D1 | Um serviço só por máquina: **NexoBar Telemetria** (`nexobar-telemetria`). Módulos: máquina, cotas de IA e OTel dos agentes. Cada módulo isola as próprias falhas. |
| D2 | Instalador com dois modos em Mac, Windows e Linux: **só o serviço** ou **completo** (serviço + app/barra). O Latitude recebe só o serviço. |
| D3 | O NAS **busca** a telemetria (pull). Ele entra nas máquinas com o perfil SSH `telemetria`: chave dedicada, `restrict,from=<IPs do NAS>,command=<script de entrega>` e os verbos `atual`, `lote` e `confirmar`. Regra no `~/.agents` (PR em curso). |
| D4 | A limpeza local apaga só o que o NAS confirmou como coletado, com 2 dias ou mais. |
| D5 | Os visualizadores leem do NAS por **HTTP, só leitura**. Nenhuma máquina busca outra. Para usar o t2 como principal, aponte o t2 para o NAS. |
| D6 | O serviço central é **Rust, enxuto**, dentro do mesmo binário (modo `central`). A RAM do NAS é o recurso escasso. |
| D7 | No Linux, o setup do `~/.agents` mostra um resumo da telemetria local no login. |
| D8 | A diferença de 0,4 GB no SSD livre fica com a regra do Rust. |

## Arquitetura

```
máquina (Mac, Windows, Linux, servidores)        NAS (container)                   visualizadores
nexobar-telemetria                               nexobar-telemetria central        app Mac, widget,
  módulos: máquina, IA, OTel                       laço de coleta por SSH ──────▶   NexoBar t2,
  grava ~/.local/state/telemetria/                  (perfil telemetria)              resumo Linux
  saida/ (histórico, OTel fechado)  ◀── ssh ──     memória: última leitura          GET /v1/...
  script de entrega (atual|lote|confirmar)          disco: work (atual), storage     (ETag, 304)
                                                     (histórico)
```

### Serviço central (modo `central` do mesmo binário)
- **Coleta:** reaproveita o módulo de remotos (#29), com uma conexão `ssh` persistente por máquina e o verbo `atual` a cada 5 s. Máquina dormindo: nova tentativa a cada 60 s, sem acordar ninguém. O `lote` roda a cada hora: puxa a caixa de saída, confere o SHA-256, grava no `storage` e só depois chama `confirmar`.
- **HTTP:** servidor HTTP/1.1 mínimo na biblioteca padrão do Rust, sem framework: só `GET`, uma thread, respostas da memória.
  - `GET /v1/maquinas`: lista, com estado (`conectado`, `desconectado` e desde quando) e o `recebido` de cada uma.
  - `GET /v1/maquinas/<nome>`: `atual` + `ia` + `estado` da máquina.
  - `GET /v1/saude`.
  - `ETag` por máquina e `If-None-Match` → `304`. Os visualizadores consultam a cada 5 s e quase sempre recebem 304, sem corpo.
  - Só a LAN local (faixas privadas definidas na configuração, fora do repositório). Token de leitura opcional na fase 2.
- **Persistência:** a última leitura vai ao volume `work` (SSD), para o reinício não ficar vazio. O histórico e o OTel vão ao `storage` (RAID 1).
- **Container:** imagem mínima. O binário é estático (musl) e a imagem traz o `openssh-client`. Não há Python nem runtime.
- **Metas, medidas no NAS:** RSS de até 15 MB com 6 máquinas, CPU média abaixo de 1% de um núcleo e imagem de até 30 MB. Antes de fechar a fase, meça o RAM livre do NAS (o SSH do NAS recusou conexão em 17/12).

### Resiliência (requisito principal do Carlos, 17/12/2026)

Regra: o serviço fica no ar enquanto o NAS estiver ligado e coleta de toda máquina que estiver ligada. Cada camada cobre uma falha.

| Falha | Proteção | Aceite (teste na N5) |
|---|---|---|
| NAS reinicia | `restart: always` no Compose. O app Docker do UGOS sobe com o NAS e o daemon reinicia o container. | Reiniciar o NAS: `GET /v1/saude` responde até 3 min depois do boot, sem ação manual. |
| Processo cai (panic, OOM) | `restart: always`. `panic = "abort"` no perfil release: o processo morre e reinicia, e não fica meio vivo. | `kill -9` do processo por dentro do container (`docker exec ... kill -9 $(pidof nexobar)`): volta em até 10 s. O `docker kill` não serve: é parada manual, e o Docker não reinicia. |
| Processo trava (deadlock, laço preso) | Cão de guarda interno: uma thread confere o batimento do laço de coleta e do HTTP e encerra o processo (exit 70) após 60 s sem batimento. O restart sobe de novo. O `healthcheck` do Docker só marca `unhealthy`, porque o restart policy do Docker não reinicia container `unhealthy`. | Teste com batimento simulado parado: o processo sai e volta. |
| Máquina desligada, dormindo ou com SSH recusado | Cada máquina tem laço e estado próprios. Erro de uma não afeta as outras nem o HTTP. Nova tentativa a cada 60 s, sem limite. | Desligar o Latitude: as outras máquinas seguem; ele volta sozinho ao ligar. |
| Reinício com a API vazia | A última leitura de cada máquina persiste no volume `work` e é carregada na partida, marcada como antiga até a coleta seguinte. | Reiniciar o container: `/v1/maquinas` responde na hora com os últimos dados. |
| Disco cheio | Histórico só no `storage`, com retenção. O `lote` recebe só o plano: no máximo `limites.arquivo_mib` por arquivo (256) e `limites.rodada_mib` por rodada e por máquina (1024). A retenção só roda com a data do central em dia. Log do Docker com rotação (`max-size: 5m`, `max-file: 3`). Falha de escrita não derruba a coleta nem o HTTP. | Máquina com atraso maior que o teto: o `storage` cresce no máximo `rodada_mib` por `lote_s`, e o estado mostra `adiados`. Data do central 3 dias à frente do arquivo mais novo: a retenção não apaga nada e `coleta.retencao` avisa. |
| Falta de memória no NAS | `mem_limit: 64m` no Compose, para o serviço nunca pressionar o NAS. Meta de RSS: 15 MB. | Medir RSS por 24 h na N9. |
| Atualização da imagem | Tag com versão (sem `latest`) e troca pelo projeto no UGOS. Rollback: voltar à tag anterior. | Troca de versão sem perder os dados persistidos. |

Compose (esboço; o UGOS publica pela tela Projeto):
- uma imagem `nexobar-telemetria-central:<versão>` (binário musl estático + `openssh-client` + `rsync` 3.4.0 ou mais novo), entregue como `.tar` em "Adicionar imagem" ou por um registro. O `rsync` 3.4.0 corrige as falhas de segurança divulgadas em janeiro de 2025. Confira com `rsync --version` no build da imagem;
- `restart: always`, `init: true`, `mem_limit: 64m`, `read_only: true` com `tmpfs` para `/tmp`, usuário sem root, `cap_drop: [ALL]`;
  - `init: true` põe um `tini` como PID 1. Ele recolhe os filhos que o central deixa para trás (o master do `ssh` com `ControlPersist` e o `rsync` morto por prazo) e repassa o `SIGTERM`. Sem ele, o binário vira PID 1 e acumula zumbis;
  - o usuário do container precisa ter linha no `/etc/passwd` da imagem (com home gravável ou `HOME=/tmp`): versões antigas do cliente `ssh` recusam rodar com um uid sem entrada ("No user exists for uid"). Medido na N5 (17/12/2026): o OpenSSH 10.6p2 da imagem conecta com um uid sem entrada; a imagem mantém a linha (uid 10001);
  - a chave do perfil `telemetria` precisa de modo `0600` e do mesmo dono (uid) do processo do central. O `ssh` recusa chave com modo aberto e não lê chave de outro dono com `0600`. Ajuste dono e modo no host antes de subir o volume;
- `network_mode: host` ou porta publicada só na LAN (decidir na N5 pelo que o UGOS aceita);
- volumes: `work/nexobar-telemetria` (última leitura), `storage/telemetria` (histórico e OTel), a chave SSH só para leitura e o `known_hosts` das máquinas;
- `healthcheck` em `/v1/saude`; logging `json-file` com rotação.

### Visualizadores
- Fonte configurável: `local` (o próprio `atual.json`, padrão) ou `nas` (URL da API). No `nas`, a lista de máquinas vem da API, e não do coletor por SSH do Mac.
- O widget do Mac lê pelo app, que grava o que veio do NAS no container do widget, como faz hoje.
- O `telemetria-workers.sh` do Mac é aposentado quando o NAS estiver estável, depois da sombra.

### Teste e2e na N5

Antes de ligar o central às máquinas reais, rode um teste de ponta a ponta com a mesma imagem. Ele troca os falsos do repositório (`ssh` e `rsync` falsos) pelo caminho real:

1. Suba um `sshd` de teste que autentica só a chave de teste e força `command="<entregar-telemetria.sh> --estado <pasta de teste>"` (a mesma linha do `authorized_keys` que `instalar-chave-telemetria.ps1` grava, com `restrict`).
2. Ponha na pasta de estado arquivos `AAAA-MM-DD.jsonl` e `otel-AAAA-MM-DD.jsonl` de dias anteriores, com `mtime` de mais de 10 minutos, um deles maior que `limites.arquivo_mib` e vários que passam de `limites.rodada_mib`.
3. Rode `nexobar central --uma-vez` na imagem. O `lote` usa o `rsync` do container contra o `rrsync -ro` real da máquina (o mesmo `entregar-telemetria.sh`).
4. Confira: `exit 0`; só os arquivos do plano chegaram ao `storage`, com `0600` e o SHA-256 igual; o arquivo grande ficou na máquina e `lote.grandes` o lista; os adiados entram na rodada seguinte; `confirmar` marcou só o que foi gravado; uma opção que o `rrsync -ro` proíbe (por exemplo `--copy-devices`) é recusada.
5. Repita com a chave de outro dono ou com modo `0644` e com um uid sem linha no `/etc/passwd`: o `ssh` deve recusar, e o `lote` deve falhar sem derrubar o `atual` de outra máquina. Resultado na N5: a chave `0644` e a de outro dono são recusadas; o uid sem linha conecta com o OpenSSH 10.6p2 (`deploy/nas/testar-container.sh`).

Prova local desta fase (macOS, `rsync` 3.5.2, `rrsync -ro` real): sem `--max-size` o `lote` entrega os 4 arquivos de teste; com `--max-size` e o filtro, só o selecionado chega; o `--max-size` não aparece no argv que o servidor recebe (o lado receptor o aplica), e, injetado à mão no argv do servidor, o `rrsync -ro` o aceita.

## Fases

| Fase | Entrega | Onde | Depende de | Categoria |
|---|---|---|---|---|
| N0 | Regra do perfil `telemetria` (PR no `~/.agents`) | Mac | — | mecanica-plus (em curso) |
| N1 | Nome do serviço `nexobar-telemetria` (binário, unidade, LaunchAgent, serviço do Windows), com migração do nome atual | t2 | #28 a #30 mesclados | implementar-pleno |
| N2 | Instalador com os modos `servico` e `completo` (Mac, Windows, Linux) | t2 e Mac | N1 | implementar-pleno |
| N3 | Script de entrega (`atual`, `lote`, `confirmar`), instalador da chave do NAS e limpeza do que foi coletado | Mac (`~/.agents`) | N0 | implementar-complexo (segurança) |
| N4 | Modo `central`: coleta por SSH + HTTP mínimo + persistência | t2 (código), NAS (teste) | #29, N3 | implementar-complexo |
| N5 | Container no NAS: imagem, volumes `work` e `storage`, chave, medição de RAM e CPU | NAS (Carlos instala pelo painel do UGOS) | N4 | implementar-pleno |
| N6 | Visualizadores com fonte `nas` (app do Mac, widget, NexoBar Windows) | Mac e t2 | N4 | implementar-pleno |
| N7 | Resumo da telemetria no login do Linux (setup do `~/.agents`) | Latitude | N1 | implementar |
| N8 | Módulo OTel no serviço, no formato atual dos `otel-AAAA-MM-DD.jsonl`; aposenta o `coletor.py` (coordenar com a frente #AGENTS - #ROTEAMENTO) | t2 e Mac | N4 | implementar-pleno |
| N9 | Sombra de 24 h: NAS × coletor atual do Mac; depois, troca da fonte | todas | N5, N6 | diagnosticar |

Fora de escopo, com issue no `~/.agents`: o NAS buscando backups dos servidores e a sandbox descartável para as lanes.

## Pendências que entram antes

- #28: dois testes de Windows rodam no Linux; o `instalar-servico` não ativa com `XDG_CONFIG_HOME` de teste e não tem desinstalação.
- #30 e R5c: ligar os sensores do Mac ao serviço real. O modo real hoje recusa no macOS.
- #29: o teste de SSH real fica no N4.
