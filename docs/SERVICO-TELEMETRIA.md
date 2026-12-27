# Serviço de telemetria do NexoBar: contrato

Este documento define o contrato do serviço de telemetria e dos leitores nas três plataformas (macOS, Windows, Linux). Ele descreve o desenho-alvo. A implementação chega por unidades; o que ainda não existe fica marcado como "primeira entrega".

As fixtures de `fixtures/telemetria/` são o exemplo normativo de cada arquivo. Elas usam nomes, e-mails e identificadores fictícios. Cada arquivo tem uma linha de JSON e termina em `\n`. A seção 8 lista o SHA-256 de cada uma. O `.gitattributes` marca `fixtures/telemetria/*.json` como `-text`: nenhuma conversão de fim de linha (`core.autocrlf`) altera os bytes nem o SHA-256. Os domínios de e-mail das fixtures são `example.com` (RFC 2606).

## 1. Princípios

1. **Um serviço por usuário e por máquina** mede o hardware, consulta os provedores e grava os arquivos. Nenhum outro processo consulta provedor nem mede hardware.
2. **Os visualizadores só leem arquivos.** São eles: barra de menus e widget WidgetKit (macOS), faixa, bandeja e WidBar (Windows), barra do GNOME, XFCE e conky (Linux). Eles não têm cadência própria: releem quando o arquivo muda.
3. **A configuração do serviço fica num arquivo.** Frequências, retenção, provedores, contas e remotos ficam em `servico.json`. O menu edita esse arquivo. O serviço recarrega sozinho.
4. **O pedido do usuário vai por arquivo.** "Atualizar agora" cria um arquivo em `pedidos/`; o serviço o consome. Visualizador nunca consulta.
5. **Esquema aditivo.** Todo arquivo de dados fica em `v: 1`. A revisão menor fica em `rev`. Leitor ignora campo que não conhece. Leitor existente exige `v == 1`.
6. **Dado ausente não é zero.** Campo sem leitura fica ausente ou `null`.

## 2. Processo por plataforma

| | macOS | Windows | Linux |
|---|---|---|---|
| Binário | `~/.local/bin/nexobar-telemetria` (cópia do binário Rust, gravada por `nexobar instalar-servico`; embutir no `NexoBar.app` fica para a N6) | `versions\<v>\nucleo\nexobar-telemetria.exe` (binário Rust sem janela) e `nucleo\nexobar.exe` (CLI) | `~/.local/bin/nexobar-telemetria servico` (cópia do binário Rust, glibc, gravada por `nexobar instalar-servico`) |
| Quem inicia | LaunchAgent do usuário `com.nexobar.telemetria` (`KeepAlive`), gravado por `nexobar instalar-servico` | Tarefa agendada do usuário "NexoBar Telemetria": no logon, sem janela, com reinício em falha. O app inicia o serviço se ele não responde. | Unidade `systemd --user` `nexobar-telemetria.service` (`Restart=always`), gravada por `nexobar instalar-servico` e removida por `nexobar desinstalar-servico` |
| Sensores | IOKit (SMC, IOReport, `IOBlockStorageDriver`) | `GetSystemTimes`, `GlobalMemoryStatusEx`, PDH, D3DKMT, NVML e IOCTL de disco, sem elevação; temperatura da CPU pelo pipe `NexoBar.Sensors.v1` do helper elevado (só leitura; .NET por padrão, ou o `nexobar-sensores-cpu` em Rust, que fala o mesmo protocolo) | `/proc`, `/sys/class/hwmon`, `/sys/block`, NVML por `dlopen` |
| IA | PTY `/usage` (só o Claude usa PTY), `codex app-server`, ACP do Kiro, `agy`, `gh api` | ConPTY `/usage`, `codex app-server`, ACP do Kiro, `agy`, `gh api` | PTY `/usage`, `codex app-server`, ACP do Kiro, `agy`, `gh api` |
| Instância única | `flock(LOCK_EX\|LOCK_NB)` em `servico.lock` | abertura exclusiva (`dwShareMode` 0) de `servico.lock` | `flock(LOCK_EX\|LOCK_NB)` em `servico.lock` |

- Um só código (binário Rust) serve as três plataformas. O contrato de arquivos é a única fronteira com os leitores: eles continuam em Swift, C#/WPF, GJS e conky, e só leem arquivos. Os produtores anteriores (Swift, C#, Python) gravam o mesmo contrato até a virada de cada máquina.
- `produtor` do binário Rust: `nexobar/<versão> (<so>)`, com `<so>` em `macos`, `windows` ou `linux` (exemplo: `nexobar/0.8.0 (windows)`). O valor é informativo: nenhum leitor decide por ele. No `estado.json`, o conferidor exige `produtor` não vazio; no `atual.json`, só texto. A versão vem de `NEXOBAR_VERSAO`, que o build de release define; sem ela, o binário grava a do crate (`0.0.0`, build de desenvolvimento). Valores antigos (`nexobar-windows/0.8.0`, `nexobar-macos/0.8.0`) continuam válidos.
- O serviço grava o texto no formato do contrato. Windows grava ASCII com `\uXXXX`; Linux e macOS gravam UTF-8. Os testes comparam a igualdade semântica com as fixtures, não os bytes.
- **Nome e migração.** O serviço de cada máquina é o "NexoBar Telemetria" (`nexobar-telemetria`; decisão D1 do [plano](PLANO-TELEMETRIA-NAS.md)). Os nomes anteriores são `nexobar.service` (Linux), `com.nexobar.servico` (macOS, só no contrato) e a tarefa "NexoBar Serviço" com `nexobar-servico.exe` (Windows 0.7.4). O instalador de cada plataforma remove o nome antigo **depois** de gravar o novo e **antes** de ativá-lo, porque os dois disputariam o `servico.lock`, e não toca na telemetria nem no `servico.json`. O binário do crate continua `nexobar` (é a CLI inteira); só o artefato instalado muda de nome. No Linux e no macOS a migração não tem volta automática: uma falha na ativação, depois da remoção do nome antigo, deixa a máquina sem serviço (falha ao gravar o novo deixa o antigo intacto) até o instalador rodar de novo (ele termina o que faltou; veja [BUILDING.md](BUILDING.md)). No Windows, a falha do registro da tarefa nova devolve a tarefa antiga quando a pasta da versão anterior ainda existe, e, quando a substituição da mesma versão a removeu, apaga a tarefa que ficaria apontando para um arquivo inexistente e manda rodar o instalador de novo ([windows/setup/README.md](../windows/setup/README.md)).
- **Modos de instalação.** `servico` instala só a telemetria, sem app nem barra (o caso de uma máquina sem tela); `completo` acrescenta o app. Linux só tem `servico`. Veja [BUILDING.md](BUILDING.md) e [windows/setup/README.md](../windows/setup/README.md).
- A segunda instância sai com código 3 e a mensagem "serviço já em execução (pid N)". O sistema solta a trava quando o processo morre. Não existe arquivo de PID como fonte de verdade.
- O serviço roda como o usuário, nunca como root, `LocalSystem` ou daemon de sistema. A consulta de IA usa a sessão do cliente desse usuário.
- A coleta de IA tem marca de processo: todo processo da coleta herda `IA_CONTAS_COLETA=1`, o Claude roda com `argv[0]` `ia-contas-claude` e a pasta de trabalho é `.ia-contas`. As três plataformas mantêm essa marca.
- `nexobar diagnosticar-claude` continua uma ferramenta manual. Ele espera a trava `ia.claude.lock`, consulta e não grava na pasta canônica.

## 3. Pastas e arquivos

| Caminho | Conteúdo | Quem escreve |
|---|---|---|
| `~/.config/nexobar/servico.json` | Configuração do serviço (seção 4) | Menu, `nexobar config set`, e o `~/.agents` (só a chave `remotos`) |
| `~/.local/state/telemetria/atual.json` | Leitura da máquina (seção 5) | Serviço |
| `~/.local/state/telemetria/ia.json` | Cotas e contas (seção 6) | Serviço |
| `~/.local/state/telemetria/estado.json` | Saúde do serviço: `pid`, `produtor`, `inicio`, `ultimo_tique`, cadências efetivas, `publicar`, erros recentes (até 20, sem saída de CLI), `proximo` de cada conta, `consultando` (lista de `id` de conta com consulta em andamento; ausente ou vazia = nenhuma); `v`, `pid` (inteiro positivo) e `produtor` são obrigatórios | Serviço |
| `~/.local/state/telemetria/AAAA-MM-DD.jsonl` | Histórico da máquina, uma linha a cada `historico_s` | Serviço |
| `~/.local/state/telemetria/complementos/<nome>.json` | Blocos de terceiros mesclados no `atual.json` (seção 7) | Ferramentas externas (hoje o `~/.agents`) |
| `~/.local/state/telemetria/pedidos/` | `ia-<cliente>.pedido` ou `ia-todos.pedido` | Visualizadores |
| `~/.local/state/telemetria/remotos/<nome>.json`, `<nome>.estado.json`, `<nome>/AAAA-MM-DD.jsonl` | Leitura de outra máquina (seção 9) | Serviço (módulo de remotos) |
| `~/.local/state/telemetria/logs/servico-AAAA-MM-DD.log` | Log do serviço, sem segredo | Serviço |

- `~` é a home do usuário nas três plataformas (`%USERPROFILE%` no Windows). No Linux, `XDG_STATE_HOME` e `XDG_CONFIG_HOME` trocam a base. `TELEMETRIA_DIR`, `NEXOBAR_CONFIG` e `NEXOBAR_VIVO` trocam as pastas nos testes (a privada: seção 4, decisão D4).
- O caminho canônico é o mesmo no Windows e no macOS, sem junction nem link: processos de apps empacotados (MSIX) veem um `%APPDATA%` virtualizado, e arquivo trocado entre processos fica fora dele.
- O widget do macOS roda em sandbox e lê só as pastas da exceção `home-relative-path.read-only`. A pasta canônica entra nessa lista.
- Preferências de exibição ficam nos visualizadores (`indicators.json` e `appearance.json` no macOS e no Windows; `~/.config/nexobar/barra.json` no Linux). Elas não têm frequência.
- Permissões: `0600` nos arquivos e `0700` nas pastas no POSIX (`umask 077`); ACL padrão do perfil no Windows.
- Na partida, com o `servico.lock` na mão, o serviço força no POSIX `0700` nas pastas que possui (a de telemetria, com `complementos/`, `pedidos/`, `logs/` e `remotos/`, e a da configuração), mesmo que já existam com outro modo (por exemplo `755`), e `0600` nos arquivos que grava (`atual.json`, `ia.json`, `estado.json`, `servico.json`, `*.lock`, `*.jsonl`, `logs/*.log`). Os arquivos de `complementos/` e `pedidos/` são de outros programas e ficam como estão. Links simbólicos não são seguidos. Se não conseguir ajustar, o serviço registra o erro no `estado.json` e segue. A pasta privada (`vivo`, usada com `publicar` falso) entra na mesma regra, com os arquivos `atual.json`, `ia.json` e `estado.json` dela.

## 4. Configuração do serviço (`servico.json`, `v: 1`)

Exemplo normativo: `servico-padrao.json`.

| Chave | Padrão | Faixa aceita | No menu |
|---|---|---|---|
| `maquina_s` (leitura do hardware e escrita do `atual.json`) | 5 | 2 a 15 | Sim |
| `ia_s` (cadência normal das cotas, por conta) | 300 | 120 a 3600 | Sim, em minutos |
| `retencao_dias` (histórico local, histórico dos remotos e logs) | 14 | 1 a 365 | Sim |
| `historico_s` | 30 | `maquina_s` a 300 | Sim, em "Avançado" |
| `publicar` | `true` | booleano | Sim: "Publicar telemetria em arquivo" |
| `provedores` | claude, codex, kiro e antigravity ligados; copilot desligado | booleano por provedor | Sim |
| `claude` | `pasta_trabalho`, `detectar_contas`, `contas[]`, `ignoradas[]` | — | Sim |
| `codex` | `pasta_trabalho` | — | Sim |
| `remotos` | `[]` | lista de entradas (seção 9); `nome` casa `^[A-Za-z0-9][A-Za-z0-9._-]{0,62}$` | Só mostra |

- Valor fora da faixa: o serviço usa o limite mais próximo e registra o ajuste no `estado.json`. Exemplo: `servico-fora-da-faixa.json` (`maquina_s` 1 vira 2, `ia_s` 60 vira 120, `retencao_dias` 999 vira 365, `historico_s` 1 vira 2). Os limites `maquina_s` 2 e `ia_s` 120 são propostas aguardando decisão; o teto de 15 s é decisão do usuário.
- JSON inválido: o serviço mantém a configuração anterior e registra o erro.
- Escrita: temporário e troca atômica. O serviço confere o `mtime` a cada tique e recarrega. A mudança vale em até `maquina_s`.
- Arquivo ausente: o serviço usa os padrões e cria o arquivo na primeira execução.
- `contas[].id` do Claude: `claude` para a principal; `claude:` mais 8 caracteres hexadecimais minúsculos do SHA-256 da pasta normalizada em minúsculas (vetor `idConta` em `vetor-chave-mascara.json`). Normalização (a do `ClaudeSources.Normalize` do Windows): tira os espaços das pontas e os separadores finais (`\` e `/`); `D:/x` vira `D:\x`; no Windows, o caminho completo também passa por `GetFullPath`. Caminho completo é `D:\x`, `D:/x`, `\\servidor\x` (e `/x` fora do Windows). Texto que não é caminho completo, tem controle ou passa de 260 caracteres entra como veio. `D:\Dados\Claude\`, `d:\dados\claude` e `D:/dados/claude/` dão o mesmo `id`. Nova pasta de conta: `~/.claude-<nome>`.
- Contas Claude com a mesma identidade (`chave` do `.claude.json`) viram uma só no `ia.json`. Vence a principal; sem principal com identidade, vence a primeira na ordem da config (declaradas, depois descobertas). A identidade vem do arquivo de configuração, antes de qualquer consulta: a conta escondida não gera `/usage`. O serviço registra no log, uma vez por par, `conta Claude <id> escondida: mesma identidade de <id>`, sem e-mail nem rótulo. Uma declarada não é publicada por ter o `id` que a config diz: o `id` é sempre o de `contas[].id` acima.
- `remotos` é a única chave que ferramentas externas escrevem. O menu a mostra, mas não a edita.
- `remotos[].acordar` (opcional): lista de argumentos do comando que acorda a máquina remota. O primeiro item é o executável; o visualizador o chama sem shell e acrescenta nada. Só o `~/.agents` grava. O comando vem só do `servico.json`, nunca de arquivo de dados: o visualizador ignora `acordar` que não estiver na configuração. Sem `acordar`, o visualizador não mostra "Acordar". Exemplo: `servico-remoto-acordar.json`. Até o gerador gravar o campo, o visualizador do macOS usa o `acordar.sh` atual como reserva.

**Publicar telemetria em arquivo (decisão D4: pasta privada).** Os visualizadores dependem dos arquivos; por isso o interruptor não desliga a escrita. Com `publicar` falso, o serviço grava `atual.json`, `ia.json` e `estado.json` numa pasta privada e não grava nada disso na pasta canônica. Sem histórico, sem complementos e sem remotos. As decisões D4:

1. **Qual é a pasta privada.** Uma só regra, igual no Rust e no C# (`ServicePaths.Resolve`), nesta ordem:
   1. `NEXOBAR_VIVO`, se definida (override explícito; variável vazia vale como ausente);
   2. com `TELEMETRIA_DIR` definida (teste), `<TELEMETRIA_DIR>-vivo`: a irmã da pasta de teste, com o nome dela mais `-vivo` (`/t` dá `/t-vivo`; a barra final não conta). Nunca a raiz do disco: a forma `<pai da canônica>/vivo` foi descartada porque, com `TELEMETRIA_DIR=/t`, dá `/vivo`. Uma pasta sem nome (raiz de disco) leva a privada dentro dela (`<raiz>/vivo`). O perfil isolado do app (`--data-directory`) vale como `TELEMETRIA_DIR=<perfil>\telemetria`;
   3. senão, o padrão do sistema: Windows `%LOCALAPPDATA%\NexoBar\vivo` (sem a variável, `<home>\AppData\Local\NexoBar\vivo`); macOS `~/Library/Caches/NexoBar/vivo`; Linux `$XDG_RUNTIME_DIR/nexobar`, e, sem `XDG_RUNTIME_DIR` (ou com valor não absoluto), a reserva `~/.local/state/nexobar-vivo`.
2. **Permissões.** A pasta privada nasce com `0700` no POSIX e, no Windows, com ACL só do usuário e sem herança (`icacls /inheritance:r`); os arquivos seguem `0600`.
3. **O que fica na canônica.** `servico.lock` e `logs/` (e o histórico antigo, que a retenção apaga). Eles não são dados da leitura: a trava do serviço precisa de um lugar fixo, que todo processo ache sem ler configuração, e o log é do processo, não da publicação.
4. **O que acompanha a pasta de saída em vigor.** `pedidos/` e a trava `ia.<cliente>.lock`: a privada com `publicar` falso.
5. **Quem lê qual pasta.** Os visualizadores do NexoBar leem a pasta ativa (`nexobar --linha`, `--json`, `estado`, `pedir` e `diagnosticar-claude` incluídos; no Windows, também a faixa, a página Serviço e o `/check` e a espera do `/silent` do instalador). A pasta ativa vem do `servico.json` legível (`publicar`; sem a chave, `true`). O leitor lê o `servico.json` com a mesma regra do serviço (`ler::<Servico>` no Rust; `ActiveFolder.ReadPublish` no C#). Se o `servico.json` não é legível (ausente, acima de 1 MiB, com BOM, JSON inválido, sem ser objeto, `v` diferente de 1 ou qualquer chave conhecida com valor de tipo errado, inclusive dentro de `provedores`, `claude`, `codex` e `remotos`, como `"maquina_s":"5"`), o serviço recusa o arquivo inteiro: na partida, fica nos padrões (`publicar` verdadeiro); no ar, mantém a configuração anterior. Por isso o leitor não segue o `publicar` desse arquivo: ele segue o **marcador do serviço**: o `estado.json` que ele grava na pasta ativa, que já traz `publicar`. Marcador válido: `v` 1, `produtor` não vazio e `publicar` que condiz com a pasta (na privada, `false`; na canônica, `true` ou a chave ausente, dos produtores antigos). Com os dois marcadores (troca em curso ou remoção recusada), vale o de `ultimo_tique` maior; empatados, a privada. Sem nenhum, a canônica. Outros processos (esteira, Mac por SSH) não acham arquivo na canônica e caem na reserva deles.

**Troca de `publicar`.** O serviço percebe a mudança no `servico.json`, grava `atual.json` e `estado.json` na pasta nova no mesmo passo, regrava o `ia.json` e só então apaga `atual.json`, `ia.json`, `estado.json` e os temporários da pasta velha (a canônica ou a privada). A pasta velha nunca fica com dado que pareça fresco. Remoção recusada (leitor aberto no Windows) repete a cada passo; na terceira vira erro no `estado.json`. Na partida, o serviço faz a mesma limpeza: sobra de uma execução anterior na pasta que não vale some. Pedidos que sobrarem na pasta velha ainda são atendidos até a limpeza terminar. Falha ao criar a pasta privada não faz o serviço cair para a canônica: ele registra o erro e não grava.

## 5. Ciclo do serviço e `atual.json`

**Tique da máquina (a cada `maquina_s`):**
1. Lê o hardware.
2. Mescla os complementos válidos (seção 7) e a cópia do `ia.json` no bloco `ia`.
3. Grava o `atual.json` por temporário e troca atômica (`rename`). No Windows, um leitor que não compartilha `DELETE` pode recusar a troca (códigos 5, 32 e 33): o arquivo fica com o conteúdo anterior, inteiro, e o tique seguinte grava. Destino somente leitura ou que é pasta também dá o código 5, mas é falha permanente e vira erro. Três trocas recusadas seguidas do mesmo arquivo viram erro no `estado.json`. Na partida, o serviço apaga os temporários que uma execução morta deixou (`.<nome>.<pid>.<n>.tmp`).
4. A cada `historico_s`, acrescenta uma linha ao `AAAA-MM-DD.jsonl`.
5. Consome os pedidos, confere o `mtime` da configuração e grava o `estado.json`.
6. Uma vez por hora, apaga `*.jsonl` e `logs/*.log` com mais de `retencao_dias` (também em `remotos/*/`).

**Agenda de IA (independente do tique).** Cada conta tem `proximo`.
- Leitura boa: `proximo = tentado + ia_s`.
- Falha de Codex, Kiro e Antigravity: espera de 60 s, dobrando até 1800 s; 900 s em limite de taxa.
- Falha do Claude: `tentado + ia_s`.
- Pedido: ignora o `proximo` e respeita 30 s desde o `tentado`.
- Uma consulta de Claude por vez, com trava por cliente `ia.<cliente>.lock` durante a consulta.
- Na partida, o serviço carrega o `ia.json` existente. Conta com `erro == null` e `agora < proximo` não é consultada de novo.

**`atual.json` (`v: 1`, `rev: 2`).** Uma linha de JSON, UTF-8 sem BOM, terminada em `\n`, até 64 KiB. Exemplos: `atual-rev1-linux.json` (formato anterior, sem `rev`), `atual-rev2-windows.json`, `atual-rev2-windows-volumes.json` (Windows, com `volumes[]`), `atual-rev2-windows-exportado.json` (saída do exportador opt-in do NexoBar Windows, conferida byte a byte pelo teste do core), `atual-rev2-gpu-pci.json` (duas GPUs com `pci`, `produtor` do binário Rust), `atual-rev2-complementos.json` (Linux, com os complementos `fila`, `zscaler` e `ltx` no formato do `telemetria.sh`; sem `perfil`, que não chega por complemento).

- Campos v1 que os leitores já usam: `v, host, ts, hora, cpu, ram, ssd, gpu, ventoinhas_rpm, perfil, top_cpu, claude_sessoes, uptime_s, fila, ia`.
- Campos novos e opcionais: `rev`, `produtor`, `cadencia_s`, `gpus[]`, `discos[]`, `volumes[]`.
- Adendo G01a (aditivo, `v: 1` e `rev: 2` ficam; exemplo: `atual-rev2-mac.json`). A UI só lê arquivo, por isso o contrato leva o que ela mostra:

| Campo | Tipo | Quem grava | Quem lê |
|---|---|---|---|
| `cpu.nome` | texto, 1 a 80 caracteres | serviço (modelo do processador) | rótulo do indicador de CPU |
| `gpus[].nome`, `discos[].nome` | texto, 1 a 80 caracteres | serviço (modelo do dispositivo). Windows e Linux já gravam `nome`; no Windows o disco segue `C:` | rótulo do indicador (`ssd` herda o primeiro item; `gpu`, a GPU principal) |
| `gpus[].pci` | texto no formato `<vendor>:<device>@<bus>:<dev>.<fn>`: `vendor` e `device` com 4 dígitos hexadecimais, `bus` e `dev` com 2, `fn` de 0 a 7; hexadecimal em minúsculas (exemplo: `10de:2684@01:00.0`) | serviço, quando o sistema informa o endereço PCI do adaptador | identidade estável da GPU. O `id` continua `gpu:<n>`, ordenado por endereço PCI crescente (o `<n>` pode mudar se o hardware mudar). O leitor usa `pci` para casar de novo um perfil salvo; ausente = sem identidade estável |
| `discos[].tipo` | texto, 1 a 24 caracteres (`ssd`, `hdd`, `nvme`, ...); sem enum fixo | serviço | detalhe |
| `discos[].temp` | número em °C ou `null` | serviço | detalhe |
| `volumes[]` | lista de objetos, na raiz e depois de `discos`, em ordem de letra; ausente sem nenhum volume válido (nunca `null` nem lista vazia) | só o Windows grava | leitor de volumes |
| `volumes[].nome` | texto, 1 a 80 caracteres, sem controle (`C:`) | serviço (letra do volume) | rótulo do volume |
| `volumes[].total_gb`, `volumes[].livre_gb` | número não negativo ou `null`, base 1024³, uma casa decimal; `livre_gb` não passa de `total_gb` | serviço (`GetDiskFreeSpaceExW`) | espaço do volume |
| `volumes[].uso` | inteiro de 0 a 100, ou `null`: `round((total - livre) / total * 100)` | serviço (calculado dos bytes) | % ocupado |
| `volumes[].sistema` | `true` só no volume da pasta do Windows (`GetSystemWindowsDirectoryW`); nos demais, ausente, nunca `false` | serviço | onde fica o Windows |
| `volumes[].disco` | `disk:<n>`, o `id` do item de `discos[]` que contém o volume | serviço | agrupa o volume ao disco |
| `volumes[].ativo`, `volumes[].leitura_bs`, `volumes[].escrita_bs` | atividade do **volume**, não do disco: `ativo` de 0 a 100; as taxas não negativas; `null` ou ausente na primeira amostra do volume | serviço (`IOCTL_DISK_PERFORMANCE` na alça do volume) | atividade por volume |
| `cpu.temp_media`, `gpu.temp_media`, `gpus[].temp_media` | número em °C ou `null`; nunca maior que `temp` do mesmo bloco | só o macOS grava (média dos sensores); Windows e Linux deixam ausente | detalhe. `temp` continua o máximo e vai à barra |
| `motivo` em `cpu`, `ram`, `ssd`, `gpu` e em itens de `gpus[]` e `discos[]` | texto, 1 a 120 caracteres, sem controle | serviço, quando um valor falta (ex.: `temp` `null`) | tooltip e detalhe, no lugar do valor |

- `motivo` é a causa em texto simples, sem caminho nem saída de comando (por exemplo, "Mapa AppleSMC ainda não validado" no macOS, ou "exige o serviço NexoBar Sensores" no Windows). Sem `motivo`, o leitor mostra só "indisponível". Valor ausente continua não sendo zero.
- O exportador opt-in do NexoBar Windows (`windows/core/TelemetryExport.cs`) grava em `discos[].nome` o nome do indicador (`SSD`, `HD`), não a letra da unidade, e não exporta `claude_sessoes`.
- `ssd` traz o primeiro dispositivo. `gpu` traz a GPU principal: o item de `gpus[]` com o maior `vram_total_mb`; sem `vram_total_mb` em nenhum item, ou em empate, o primeiro (menor endereço PCI). Os leitores legados leem só `gpu` e esperam a placa dedicada, por isso a iGPU só vira `gpu` quando é a única, ou quando as VRAM empatam. `gpus[]` e `discos[]` trazem todos, com o `id` do indicador.
- Campo opcional de bloco (`cpu`, `ram`, `ssd`, `gpu`, `ventoinhas_rpm`, `top_cpu`, `ia`, `processos[].pid`, `top_cpu[].pid`) pode vir `null` e o escritor o grava `null` quando o sensor não existe (`"gpu": null` numa máquina sem GPU). `null` e campo ausente são valores diferentes e voltam como foram lidos. O `id` segue `gpu:<n>` e `disk:<n>`; o conferidor recusa outro formato.
- Windows, primeira entrega: o que o coletor já lê, mais `uptime_s` e `claude_sessoes`. `top_cpu` e `ventoinhas_rpm` ficam ausentes.
- Windows, `cpu.load1`: o sistema não tem load average, então o serviço o **estima**; o contrato não tem campo para marcar a estimativa. A cada tique soma as threads em execução (`cpu.uso` × processadores lógicos ativos) à fila do processador (`\System\Processor Queue Length` do PDH, numa query própria) e aplica a média móvel exponencial do kernel Linux, com fator `exp(-dt/60)` pelo intervalo real entre tiques (`exp(-5/60)` com `maquina_s` 5). A primeira amostra vira a média, sem partir de 0. Sem `uso` ou sem a fila num tique, a média segue como está; sem amostra por 300 s, volta a `null`; sem o contador, fica `null`. Não conta as threads em espera de E/S, que o Linux inclui: compare o valor com a própria máquina, não com um Linux. O código está em `crates/nexobar-sensores/src/carga.rs`. `load5` e `load15` não existem no contrato.
- macOS, primeira entrega (`nexobar servico` sem `--sintetico`): `SensoresMacos` grava `cpu` (com `temp`, `temp_media` e `load1`), `ram`, `ssd` e `discos[]`, `gpu` e `gpus[]`, `ventoinhas_rpm`, `top_cpu`, `claude_sessoes` e `uptime_s`. O que o sistema não informa fica ausente, com `motivo` quando o contrato o prevê; um Mac sem ventoinha grava `ventoinhas_rpm: null`. Claude (`/usage` pelo pty Unix, o mesmo do Linux; a consulta real no macOS ainda não foi exercitada), Codex, Kiro, Antigravity e Copilot são consultados como no Windows e no Linux, conforme o `servico.json`. O host é o nome do computador do sistema. O LaunchAgent `com.nexobar.telemetria` da tabela da seção 2 é gravado por `nexobar instalar-servico`.
- Linux: `load1`, `swap_gb`, `top_cpu`, `gpu.processos`, `ventoinhas_rpm` e `claude_sessoes` vêm do serviço. Os blocos `fila`, `zscaler` e `ltx` são da infraestrutura do `~/.agents` e chegam por complementos, gravados pelo `telemetria.sh --complementos`. `perfil` é campo v1 de texto do serviço e não chega por complemento: é reservado (seção 7). No Linux ele fica ausente até a decisão D1 (leitura de `/sys/firmware/acpi/platform_profile`, issue [nexobar#58](https://github.com/carlosbezerralopes/nexobar/issues/58)).
- Só o Windows publica `volumes[]`. `ssd.livre_gb` e `discos[].livre_gb` somam os volumes do disco, e `volumes[]` traz o espaço de cada um. Linux e macOS não gravam o campo.
- Só entra em `volumes[]` e nas somas o volume com um extent de comprimento maior que zero; unidade virtual (como o Google Drive para computador) copia o espaço do disco do cache e fica de fora.
- No bloco opcional `usuarios`, o item `pessoa` pode trazer `disco_usado`, `disco_cota` (bytes) e `disco_ts` (epoch em segundos), todos inteiros. `disco_usado` é o espaço que a pessoa ocupa, `disco_cota` é o limite aplicado pelo sistema de arquivos e `disco_ts` é o instante da medição. Valor inválido (outro tipo, negativo, cota 0) vira ausente; sem `disco_usado`, os outros dois somem. Medição com mais de 72 h, ou mais de 5 min à frente da data da entrada, vira ausente; sem `disco_ts`, o valor vale. O resto do bloco está no [widget dos workers](WORKERS-WIDGET.md#fonte).
- `discos[].nome` no Windows é a letra com dois-pontos, sem barra (`C:`). `gpu.processos[].nome` leva só o nome base do executável, nunca o caminho. `top_cpu[].cmd` não leva caminho pessoal. O conferidor recusa caminho pessoal fora de URL: letra de unidade (`C:\`, `D:/`), `/home/` e `/Users/`. `~/` passa, porque não identifica o usuário. Um trecho com esquema `xxx://` não é caminho, por exemplo `https://x.com/Users/a` passa; `file:` é exceção, e `file:///C:/x` é recusado.
- Windows: o encoder padrão do `System.Text.Json` escreve ASCII com `\uXXXX`. O texto passa íntegro pelo SSH com `pwsh`.

## 6. `ia.json`

`v: 1`, `rev: 2`. Exemplos: `ia-rev1.json`, `ia-rev2-multiconta.json`, `ia-rev2-sem-sessao.json`, `ia-rev2-erro.json`, e do adendo G01a, `ia-rev2-copilot.json`, `ia-rev2-janela-modelo.json`, `ia-rev2-atividade.json`, e do adendo de sessões, `ia-rev2-sessoes.json`. Contraexemplo: `ia-invalido.json`. Tamanho máximo: 64 KiB.

`ia-rev1.json` reproduz o formato legado do `ia-contas.py`: sem `rev`, sem `id`, `chave`, `principal`, `tentado` e `proximo`, e com `conta` igual ao e-mail inteiro (ou ao `displayName`, ou ao `organizationName`). O e-mail da fixture é fictício. O conferidor aceita esse formato só na rev 1, com o aviso `rev1-email-inteiro`; na rev 2, o e-mail inteiro é erro.

| Campo | Regra |
|---|---|
| ordem | A conta `principal` de cada cliente vem primeiro. O leitor antigo, que guarda a primeira por cliente, continua certo. |
| `id` | `claude`, `claude:<hash8>`, `codex`, `kiro`, `antigravity`, `copilot`. |
| `chave` | 16 caracteres hexadecimais minúsculos: início do SHA-256 (UTF-8) de `(accountUuid ou "email:" + e-mail em minúsculas) + "\|" + (organizationUuid ou "")`. Texto vazio vale como ausente. O leitor casa a conta por `chave`, sem ver o e-mail. `null` se o cliente não informa conta. No Antigravity, `chave` é sempre `null`: o `agy login --status` dá só o e-mail. |
| `conta` | E-mail **mascarado**: primeiro caractere, `***` e o texto a partir do `@`. Sem `@` ou com `@` na posição 0: sem máscara (`null`). O e-mail inteiro nunca vai a arquivo. No Antigravity, a conta sai de `agy login --status`, só depois de uma leitura boa do `/usage`. |
| `lido`, `tentado`, `proximo`, `erro` | `lido` muda só em leitura boa. Com `erro`, `janelas` e `lido` são os da última leitura boa, sem janela de reset vencido. `erro` tem até 120 caracteres, sem saída de CLI. Com erro, `tentado` é posterior ao `lido` e `proximo = tentado + ia_s` (Claude). |
| `janelas[].id` | `session`, `weekly`, `credits`, `bonus`; no adendo G01a, também `primary`, `secondary`, `premium`, `chat`, `completions` e `weekly_<modelo>` (`<modelo>` em minúsculas, dígitos, `.`, `_` e `-`, até 48 caracteres; o id do modelo pode ter ponto, como `weekly_gpt-5.1-codex`). Sem `session`, com `weekly` e sem `erro`: a conta não tem janela de 5 h; não é falha. O leitor ignora, sem erro, janela com id que ele não conhece. |
| `janelas[].escopo` (G01a) | `modelo` nas janelas por modelo, e só nelas: o id `weekly_<modelo>` vai com `escopo: modelo`. Ausente = janela da conta. Outro valor é inválido. |
| `atividade` (G01a) | `ativo` ou `aguardando`. Ausente = a fonte não informa atividade; o leitor mostra "Atividade não informada pela fonte", nunca "inativo". |
| `atividade_ts` (G01a) | Epoch inteiro da última observação da atividade. Só faz sentido com `atividade`. |
| `fonte` (G01a) | Texto curto (1 a 40 caracteres) que diz de onde veio a atividade (ex.: `sessao-local`). Sem caminho, sem e-mail, sem texto de prompt. |
| `sessoes` | Inteiro de 0 em diante: as sessões abertas na conta agora. Ausente = a fonte não sabe contar; ausente nunca é zero. Não é `null`, nem texto, nem `bool`. Vale também com `erro`. Exemplo: `ia-rev2-sessoes.json`. |

Vetores da `chave`, da máscara e do `id` de conta: `vetor-chave-mascara.json`. Toda implementação deve reproduzi-los.

**Adendo G01a (aditivo).**
- **Cliente `copilot`** (`id` `copilot`): sem e-mail nem UUID; `conta` e `chave` ficam `null`. As janelas usam `premium`, `chat` e `completions`, com o `reset` que o provedor informa. Exemplo: `ia-rev2-copilot.json`. Quem grava: serviço, por `gh api copilot_internal/user`. Quem lê: faixa, bandeja, detalhe, cartão.
- **Janelas por modelo** (`weekly_<modelo>` com `escopo: modelo`): o limite semanal de um modelo, ao lado das janelas da conta. Exemplo: `ia-rev2-janela-modelo.json`. `primary` e `secondary` são as duas janelas do Codex (RPC); exemplo em `ia-rev2-atividade.json`.
- **Atividade de IA** (`atividade`, `atividade_ts`, `fonte`): estado da sessão local do cliente. Não leva texto de prompt, nome de arquivo nem caminho. Quem grava: serviço (sessão com pid vivo). Quem lê: faixa e detalhe (laranja = `ativo`, azul = `aguardando`). Exemplo: `ia-rev2-atividade.json`.
- **Sessões abertas** (`sessoes`): quantas sessões do cliente estão abertas na conta. O serviço lê a cada 10 s, junto com a atividade, só da lista de processos em cache (validade de 10 s) e de arquivos pequenos. Nunca abre processo, e o `ia.json` nunca leva caminho, nome de pasta, título nem texto de prompt. Sem lista de processos, todos os clientes ficam sem o campo. O valor de um `ia.json` anterior não volta depois do reinício.
  - **Dono do processo.** Só conta processo do usuário do serviço e fora de contêiner. No Linux, o `ps` mostra o uid e o `/proc/<pid>/status` mostra o `NSpid`: mais de um número quer dizer pid namespace filho, mesmo com o mesmo uid. No Windows, o serviço roda com token limitado: a linha de comando de um candidato só é legível se o processo é do próprio usuário. Sem ela, o dono é desconhecido. A coleta de contas do serviço e do app (processo com a marca `IA_CONTAS_COLETA=1` no Linux, filho do serviço, ou descendente de um processo `nexobar*`) nunca conta.
  - **Claude.** Conta os arquivos `<pasta da conta>/sessions/<pid>.json` cujo pid está vivo e é o mesmo processo que o gravou: `startedAt` de 2 s antes a 60 s depois do início do processo (o arquivo é gravado de 0,4 a 3,4 s depois dele, e um pid reciclado sempre começa depois do `startedAt` antigo). `status` desconhecido ou ausente é sessão aberta. O mesmo pid em duas pastas (junção, link) conta uma vez. As sessões do Claude Desktop (`entrypoint` `claude-desktop*`) vão para a conta que o app usa, lida do `config.json` dele (só `lastKnownAccountUuid` e `lastActiveOrgUuid`). Com uma conta só e identidade desconhecida, ela recebe a soma. Com várias contas, sessão do Desktop viva e identidade desconhecida (ou que não casa com uma conta sem `chave`), todas as contas do Claude ficam sem o campo. Pasta que não dá para ler, arquivo de pid vivo ilegível, ou mais de 100 arquivos de pid vivo na pasta: a conta fica sem o campo. Pasta `sessions` ausente só deixa a conta sem o campo se sobrar um processo `claude` do usuário vivo cujo pid não está em nenhum arquivo de sessão válido das outras pastas; senão, é 0. O processo `claude remote-control` é o servidor, não uma sessão: fica fora da contagem mesmo com arquivo (a `atividade` não muda). Sem o início do processo (a lista `tasklist`, de queda), a contagem não tem prova e fica ausente.
  - **Codex.** Conta só processos `codex` do usuário. Terminal (sem subcomando, `exec`, `review`, `resume`, `fork`, `agents`, ou prompt posicional): cada processo conta 1. Servidor (`app-server`, `exec-server`, `mcp-server`, `mcp`, `remote-control`): conta as conversas abertas nele; os outros subcomandos e `-h`/`--version` não contam. A conversa é do terminal, do servidor ou de subagente (que fica fora) pela `session_meta`, a primeira linha do `rollout-*.jsonl`. Um TUI pode se ligar ao `app-server` local, e a conversa dele fica no servidor, então ela não pode contar duas vezes. No Linux, o serviço lista os `rollout-*.jsonl` abertos (`/proc/<pid>/fd`) de cada servidor: `total = T + S + max(0, Ct − T0)`, com T os terminais, S as conversas de servidor abertas nos servidores, Ct as de terminal abertas nos servidores e T0 os terminais sem rollout próprio aberto. No Windows e no macOS não há `fd` para ler, então o serviço olha os 32 `rollout-*.jsonl` mais novos das pastas por data com `mtime` desde 2 s antes do início do servidor mais antigo. A conversa do servidor conta com turno em andamento (o último evento de turno é `task_started`) ou `mtime` há menos de 600 s. A de terminal só soma quando as duas coisas valem, e só além dos terminais já contados (`max(0, Ct − T)`). A janela de 10 min é a da atividade do Codex. O motivo: sem `fd`, o servidor não diz quais conversas mantém abertas, e o `mtime` com o turno é o sinal mais próximo. Uma conversa parada há mais de 10 min, sem turno em andamento, deixa de contar mesmo aberta. Conversas criadas há mais de 4 dias ficam de fora nesse caminho, porque o serviço só olha as pastas por data de 3 dias atrás a 1 dia à frente. Servidor sem `fd` legível (Linux) deixa o campo ausente; processo `codex` de dono desconhecido também, se nada mais prova que ele conta.
  - **Kiro e Antigravity.** Conta cada processo `kiro-cli`, `kiro-cli-chat` ou `agy` do usuário que é conversa ou sessão, sem os filhos do mesmo cliente (o `kiro-cli` abre `kiro-cli-chat`; `agy acp` abre `agy acp --worker`) e sem o argumento `/usage` nem `--worker`. Kiro: sem subcomando, `chat` e `acp` (menos `chat` com `--list-models`, `-l`, `--list-sessions`, `-d`, `--delete-session`). Antigravity: sem subcomando (também `-p`, `--print`, `--prompt`, `-i`), `acp` e `agentview`; o subcomando é sempre o primeiro argumento. Outro primeiro argumento, ajuda e versão não são sessão. O editor (Kiro IDE, Antigravity IDE) não conta. Processo do cliente de dono desconhecido e sem ancestral do mesmo cliente deixa o campo ausente.
  - **Processo elevado no Windows.** O processo elevado do mesmo usuário (por exemplo, o aberto por SSH) aparece sem caminho nem linha de comando, igual ao de outro usuário. Ele deixa o campo ausente no Kiro e no Antigravity (quando não tem ancestral do mesmo cliente) e no Codex (quando nenhuma conversa de servidor conta). O Claude segue contando pelo arquivo de sessão, que mora no perfil do usuário e traz o início do processo.
  - **Copilot** não informa o campo.
  - **`claude_sessoes`** (campo do `atual.json`) usa a mesma regra de `remote-control` do app do Mac: a palavra só descarta o processo quando é o primeiro argumento. Um prompt com a palavra não descarta a sessão.
- **`consultando`** fica no `estado.json` (seção 3), não no `ia.json`: o serviço grava os `id` das contas em consulta e remove o `id` quando a consulta termina ou falha. O leitor mostra "Consultando…" e não pede nova consulta dessa conta. Exemplo: `estado-consultando.json`.
- **Tempo limite da consulta por cliente (proposta, aguardando decisão DP5).** Hoje o `agy` leva 70 s (macOS), 20 s (Windows) e 45 s (Linux). A proposta unifica o Antigravity em 45 s, com medição no F2. Os outros clientes mantêm o limite atual até a decisão. O limite não é campo de arquivo: vale no serviço.

`ia-invalido.json` quebra duas regras: a conta principal não vem primeiro, e `conta` traz o e-mail inteiro.

## 7. Complementos

- Uma ferramenta externa grava `complementos/<nome>.json`: um objeto JSON numa linha, até 16 KiB, por troca atômica.
- O serviço mescla cada complemento válido no `atual.json` como chave de topo `<nome>`.
- O complemento tem de ser um objeto JSON. Ele não pode trazer `perfil` como valor de topo: o leitor do Mac decodifica `perfil` como texto, e um objeto nessa chave quebraria a leitura inteira.
- `<nome>` casa `^[a-z][a-z0-9_]{0,31}$` e não é chave reservada do esquema: `v, rev, host, ts, hora, produtor, cadencia_s, cpu, ram, ssd, gpu, gpus, discos, ventoinhas_rpm, top_cpu, claude_sessoes, uptime_s, ia, perfil, volumes`.
- Complemento com `mtime` acima de `3 × maquina_s` (mínimo 30 s), inválido, de nome reservado ou grande demais fica de fora e vai ao `estado.json`.
- O NexoBar não executa comando de complemento. Ele só lê arquivos.
- Exemplos: `atual-rev2-complementos.json` (resultado da mescla de `fila`, `zscaler` e `ltx`) e `complemento-reservado.json` (conteúdo que o serviço recusa se gravado como `cpu.json`).

## 8. Fixtures e SHA-256

| Arquivo | SHA-256 |
|---|---|
| `fixtures/telemetria/atual-rev1-linux.json` | `df9ed28cb0d938c6b60348574a21abad243ce248bdfeb480f0ac7bfe6c8e87d8` |
| `fixtures/telemetria/atual-rev2-complementos.json` | `febbe8cb9035d4029aede7fa5fc37e48d8051dfd005bf297190678ad280e7938` |
| `fixtures/telemetria/atual-rev2-gpu-pci.json` | `269155a620a507f768c7082861b1738d8abe5b46faac7c1f7ab6b6e29dee9d26` |
| `fixtures/telemetria/atual-rev2-mac.json` | `9139f6411880ad4ecf4815b29b2b9687450cb6797da4010ee41da2c234bb1301` |
| `fixtures/telemetria/atual-rev2-windows.json` | `45c4df8af59e20d204892978f3136b41f4c865e7385d550bbc5ba2b101ce825d` |
| `fixtures/telemetria/atual-rev2-windows-volumes.json` | `1c1a70c6a659f0cbd930cf24132234fbc305080284249d370cb4520aa66c6a73` |
| `fixtures/telemetria/atual-rev2-windows-exportado.json` | `11b5995647757200c8ac2604790b605296799a5be16eb33c919cf215a300f654` |
| `fixtures/telemetria/complemento-reservado.json` | `1b47a61cd5e6d994c548315fe3ae515fc0dc799dae4ac3f2e6fa33508025de61` |
| `fixtures/telemetria/estado-consultando.json` | `267fc229e26691c2a2826059c464e17a6d08a154a6c2166a6041ffddd1086db5` |
| `fixtures/telemetria/ia-invalido.json` | `df83704b1f8a7de52e8fa4aca39b7131b1fdaa1d37acc4349aab916596e346e6` |
| `fixtures/telemetria/ia-rev1.json` | `3aed0609f322e12cbae10755fec455bcd6b5538e18c9dea5ca1037a6115fc7e4` |
| `fixtures/telemetria/ia-rev2-atividade.json` | `2aaa8443503c78b2d8547d38296a0af526d85e672110b5854323e01d1ff90660` |
| `fixtures/telemetria/ia-rev2-copilot.json` | `cd32503106db948119528b29604c700667d94a3d950b62e607e0d46077bec643` |
| `fixtures/telemetria/ia-rev2-erro.json` | `69c8dad083ce5e0ad5d5572a7133f9620f0c53cb7799d315af887e0800f2d04e` |
| `fixtures/telemetria/ia-rev2-janela-modelo.json` | `aad9be7d435c94d315254b46bfa756949f25275c8dce16a4119745f6a7ea60f0` |
| `fixtures/telemetria/ia-rev2-multiconta.json` | `f670593da54025d865b69a4e5a82509e59cebf321ecd9ea6f6326eae7e6c60d9` |
| `fixtures/telemetria/ia-rev2-sem-sessao.json` | `d4a6fabef2065c0ae75ea14e9a92cf69132ebd25f213b9e42b370f07bbced07a` |
| `fixtures/telemetria/ia-rev2-sessoes.json` | `59d6b2c7fa33647124dcfd0c3eabccf05cd9d662b21c67f2e0201431fb3d3fbf` |
| `fixtures/telemetria/remoto-estado.json` | `2c6ade8f0e4a42489a16cf9f186a51bc15e8cc263f75da3805af2dd317430751` |
| `fixtures/telemetria/servico-fora-da-faixa.json` | `b2258c24343c37e7d10d7e5e7199f931bf2dc580351d78c874f33f4afb01bd6c` |
| `fixtures/telemetria/servico-padrao.json` | `205b035b33cb40b61adf5e83e0783ef7a243a4545448c5e3bd2e4655347c5009` |
| `fixtures/telemetria/servico-remoto-acordar.json` | `a114e36f7fa038e945b302241fbab9a19c5ead96afec8744016fb8dc0513cbaa` |
| `fixtures/telemetria/vetor-chave-mascara.json` | `de7c7dbc60064dbd7aa57a08d3865ad91d8a76bdf64a73928e04a83c55e02c58` |

Regenere o SHA-256 sempre que alterar uma fixture.

## 9. Remotos

Módulo do serviço, primeiro no macOS.

- Entrada: `{"nome":"host-exemplo-linux","rotulo":"note","sistema":"linux","ia":true,"tentativas":[["host-exemplo-linux"],["host-exemplo-linux-reserva"]]}`. Cada tentativa é a lista de argumentos do `ssh` antes do comando. O NexoBar acrescenta `-o BatchMode=yes -o ConnectTimeout=10 -o ServerAliveInterval=15 -o ServerAliveCountMax=3 -o ControlMaster=no -o ControlPath=none` e o ambiente `WORKER_NAO_ACORDAR=1`.
- Comando remoto por `sistema`:
  - POSIX: `f=~/.local/state/telemetria/atual.json; while :; do cat "$f" 2>/dev/null || echo; sleep <maquina_s>; done`.
  - Windows: `pwsh -NoProfile -Command "$f=\"$HOME/.local/state/telemetria/atual.json\"; while($true){try{[IO.File]::ReadAllText($f).TrimEnd()}catch{''}; Start-Sleep <maquina_s>}"`.
- Saída: `remotos/<nome>.json` com `recebido` e `rotulo` acrescentados; `ia: false` tira o bloco `ia`; histórico a cada `historico_s`; `<nome>.estado.json` com `estado` (`conectando`, `conectado` ou `desconectado`), o último erro e `desde`. Exemplo: `remoto-estado.json`. Máquina desligada: nova tentativa a cada 60 s.
- O `nome` não termina em `.json` (sem distinção de caixa) nem em `.estado`: `<nome>.json` viraria a pasta de histórico ou colidiria com o estado de outra máquina. O conferidor dá erro para pasta `*.json` em `remotos/`.
- O NexoBar não guarda credencial: o `ssh` usa o `~/.ssh/config` do usuário.
- Roteamento (salto, reserva, usuário próprio) é da infraestrutura. A ferramenta externa gera a lista e a grava na chave `remotos`.

## 10. Contrato dos leitores

Regra para todo leitor, nas três plataformas:
1. Leia a pasta canônica (`~/.local/state/telemetria`), ou a pasta que o `servico.json` indica (`publicar`: seção 4). Com o `servico.json` ilegível (a mesma regra do serviço: inclui chave conhecida com valor de tipo errado), siga o `estado.json` válido do serviço (decisão D4, item 5, na seção 4).
2. Confira `v == 1`. Ignore campo desconhecido.
3. Confira a idade. `atual.json` fresco: `ts` até `max(3 × cadencia_s, 15)` s. `ia.json`, por conta: `lido` até `cadencia_s + 120` s e sem `erro`.
4. Nunca escreva nos arquivos de dados. Peça leitura por `pedidos/`.
5. Arquivo velho ou ausente: mostre "indisponível" ou use a reserva própria do leitor. Nunca meça hardware nem consulte provedor no lugar do serviço.

| Leitor | Como lê |
|---|---|
| Barra de menus do macOS | `atual.json` e `ia.json`, por FSEvents, com releitura a cada `cadencia_s` como reserva |
| Widget WidgetKit do macOS | `atual.json` canônico e `remotos/*.json` |
| Faixa, bandeja e detalhe do Windows | Arquivos, por `FileSystemWatcher`, com releitura de reserva |
| WidBar (Windows) | Pipe do app, alimentado pelos arquivos. O companion não consulta. |
| Barra do GNOME, XFCE (genmon) e conky | Extensão `nexobar` e `nexobar --linha`/`--conky`, que só leem o arquivo |

## 11. Modo central (NAS)

`nexobar central [--config <arquivo>] [--uma-vez]` roda no NAS (container, fase N5 do [plano](PLANO-TELEMETRIA-NAS.md); imagem e publicação em [NAS-CONTAINER.md](NAS-CONTAINER.md)). Ele busca a telemetria de cada máquina pelo perfil SSH `telemetria` e serve uma API HTTP só de leitura. Nenhuma máquina busca outra; os visualizadores leem a API.

- Sem `--config`, o arquivo é `<pasta de configuração>/central.json` (`~/.config/nexobar/central.json`; `NEXOBAR_CONFIG` troca a pasta).
- `--uma-vez`: um `atual` e um `lote` por máquina, em paralelo, com a última leitura gravada no `work`. Imprime o corpo de `GET /v1/maquinas` e sai.
- `--saude`: o `healthcheck` do container (a imagem não tem cliente HTTP). Lê só a `escuta` da configuração e pede `GET /v1/saude` ao central no ar, com prazo total de 3 s. Escuta `0.0.0.0` ou `[::]` vira o loopback da mesma família (loopback sempre passa no `403`); outro IP é usado como está e precisa estar em `clientes`. Não cria pasta nem sobe thread. Imprime o corpo e sai com `0` só com `200` e `"ok":true`; senão, `1` com o motivo no stderr.
- `--versao`: imprime `nexobar <versão>` (a de `NEXOBAR_VERSAO` no build; a tag da imagem do NAS é a mesma).
- Códigos de saída: `0` ok (no `--uma-vez`, todas as máquinas responderam); `1` falha de E/S, porta ocupada, no `--uma-vez` máquina sem resposta ou, no `--saude`, central sem saúde; `2` uso ou configuração inválida; `70` cão de guarda. Panic aborta o processo (`SIGABRT`).

### Configuração (`central.json`, `v: 1`)

Chave desconhecida, tipo errado ou valor fora da faixa recusa o arquivo inteiro (código 2): o central não sobe com uma configuração que não entendeu. Exemplo, com endereços de documentação:

```json
{
  "v": 1,
  "escuta": "0.0.0.0:8790",
  "clientes": ["192.168.0.0/16", "10.0.0.0/8"],
  "work": "/dados/work",
  "storage": "/dados/storage",
  "maquinas": [
    {"nome": "host-exemplo-linux", "destino": "telemetria@192.0.2.10", "chave": "/chaves/id_ed25519", "known_hosts": "/chaves/known_hosts"},
    {"nome": "host-exemplo-mac", "destino": "usuario@192.0.2.20", "porta": 22, "chave": "/chaves/id_ed25519", "known_hosts": "/chaves/known_hosts", "lote": true}
  ]
}
```

| Chave | Padrão | Regra |
|---|---|---|
| `escuta` | obrigatória | `<ip>:<porta>` |
| `clientes` | obrigatória | 1 a 64 faixas (`a.b.c.d/n`, `x::/n` ou um endereço). Loopback sempre passa (o `healthcheck`). Bits de host na faixa recusam (`10.0.0.1/8`). |
| `work` | obrigatória | Pasta absoluta da última leitura (SSD) |
| `storage` | obrigatória | Pasta absoluta do histórico e do OTel (RAID). `work` e `storage` não ficam uma dentro da outra. |
| `sockets` | `/tmp/nexobar-central` | Pasta dos sockets do `ControlMaster`, até 40 bytes (limite do `sun_path`) |
| `ssh`, `rsync` | `ssh`, `rsync` | Nome no `PATH` ou caminho absoluto |
| `intervalos.atual_s` | 5 | 2 a 60: entre duas leituras do `atual` |
| `intervalos.nova_tentativa_s` | 60 | 5 a 3600: depois de uma falha |
| `intervalos.lote_s` | 3600 | 60 a 86400: entre dois `lote` |
| `prazos.conexao_s` | 10 | 1 a 60: `ConnectTimeout` |
| `prazos.atual_s` | 20 | 2 a 120, maior que `conexao_s`: uma leitura do `atual` inteira |
| `prazos.lote_s` | 1800 | 30 a 86400: `rsync`, gravação e `confirmar` |
| `limites.arquivo_mib` | 256 | 1 a 4096: o maior arquivo que o `lote` recebe (`--max-size`) |
| `limites.rodada_mib` | 1024 | 1 a 1048576, não menor que `arquivo_mib`: o total que uma rodada do `lote` recebe de uma máquina |
| `retencao_dias` | 400 | 1 a 3650: histórico e OTel no `storage`, pelo dia do nome |
| `maquinas[]` | obrigatória | Até 64. `nome` como em `remotos` (seção 9), único sem distinção de caixa; `destino` `usuario@host` (ASCII, sem `-` inicial); `porta` 1 a 65535 (22); `chave` e `known_hosts` absolutos; `lote` (`true`) |

Caminhos não têm espaço, aspas, `\` nem controle: o `rsync` divide o `-e` em espaços. A configuração do central fica fora do repositório.

### Coleta

Cada máquina tem duas threads: a do `atual` e a do `lote`. Falha, prazo ou travamento de uma máquina não atrasa as outras nem o HTTP.

- O `ssh` recebe `-T -F none`, `BatchMode=yes`, `IdentitiesOnly=yes`, `IdentityAgent=none`, `StrictHostKeyChecking=yes` com o `known_hosts` da máquina, `ConnectTimeout`, `ServerAliveInterval=5`, `ServerAliveCountMax=3`, `ControlMaster=auto`, `ControlPath=<sockets>/%C`, `ControlPersist` (3 × `atual_s`, no mínimo 60 s), a chave (`-i`) e a porta (`-p`). Nenhum `ssh_config` entra. O master abre a conexão uma vez; cada leitura é uma sessão nele.
- `atual`: a cada `atual_s`, `ssh <destino> atual` com prazo `prazos.atual_s`. O envelope `telemetria-atual 1` (contrato no cabeçalho de `entregar-telemetria.sh` do `~/.agents`) é lido com ordem fixa, tamanho decimal até 1 MiB por arquivo, separador `\n` depois de cada conteúdo e nada depois do `fim`; envelope fora disso é recusado inteiro. Cada arquivo passa nas regras de bytes do contrato (uma linha de JSON, objeto, `v == 1`, até 64 KiB); arquivo inválido ou grande fica de fora sem invalidar os outros.
- Estado por máquina: `conectando` (sem resposta desde a partida), `conectado` ou `desconectado`, com `desde` (muda só quando o estado muda) e o último erro curto (a última linha do stderr do `ssh`, ou `sem resposta em N s`). Na queda, o central derruba o master (`ssh -O exit`) e mantém a última leitura. Depois de uma falha, a próxima tentativa vem em `atual_s` se a máquina estava conectada (falha passageira) e em `nova_tentativa_s` nas seguintes. Nada acorda a máquina.
- `lote`: só com a máquina `conectado`. O primeiro roda 30 s depois da partida; os seguintes a cada `lote_s`; em falha, espera `nova_tentativa_s`, dobrando até `lote_s`.
  1. `ssh <destino> lote` lista `<nome> <bytes>` do que está pendente na caixa de saída. O central ignora o nome que não é de telemetria nem de OTel.
  2. O plano escolhe os arquivos do dia mais antigo ao mais novo, dentro de `limites.rodada_mib`. Arquivo acima de `limites.arquivo_mib` não entra: a máquina o guarda, e o central nunca o recebe nem o confirma. O primeiro arquivo que passa do teto da rodada e todos depois dele ficam para a próxima rodada. Como `rodada_mib` não é menor que `arquivo_mib`, todo arquivo aceito cabe numa rodada vazia, e a fila sempre anda.
  3. `rsync -rt --timeout=120 --max-size=<bytes> --rsync-path=lote -e "<ssh>" --include-from=- --exclude=* <destino>: <storage>/.recebendo/<máquina>/`. Os nomes do plano (`/<nome>`, um por linha) vão no stdin. O disco só recebe o que o plano permitiu, e o `--max-size` (em bytes inteiros) é a segunda guarda. O filtro viaja pelo protocolo, e o `--max-size` fica no lado receptor: o `rrsync -ro` da máquina não vê nenhum dos dois como opção. A saída 24 (arquivo que sumiu na origem) conta como sucesso.
  4. Só arquivo regular com nome `AAAA-MM-DD.jsonl` ou `otel-AAAA-MM-DD.jsonl` segue; o resto sai com a pasta temporária.
  5. Cada arquivo vai a `<storage>/<máquina>/telemetria/` ou `<storage>/<máquina>/otel/` com `0600`, `fsync` do arquivo, `rename` e `fsync` da pasta. Destino já presente com o mesmo SHA-256 conta como gravado. Destino com outro SHA-256 fica como está, não é confirmado e vira erro do lote.
  6. O SHA-256 é relido do arquivo já no destino. Só esses arquivos vão ao `confirmar` (`<sha256>  <nome>`, até 1000 linhas por chamada). O central escreve as linhas e fecha o stdin; o script lê tudo até o EOF e só então responde. A resposta `ok` conta como confirmada; `diverge`, `ausente`, `invalido <n>`, `limite` e `tempo` viram erro do lote. Arquivo não gravado nunca é confirmado: a máquina apaga a origem 2 dias depois da confirmação.
  - Teto da rodada atingido não é falha: `ok` segue verdadeiro, `adiados` conta o que ficou e o próximo `lote` (em `lote_s`) continua de onde parou.
  - Arquivo acima de `arquivo_mib` é um erro que não passa sozinho: `ok` fica falso, `grandes` traz os primeiros 8 nomes e o `erro` traz a contagem. Como nunca é confirmado, a máquina nunca o apaga da caixa de saída. Resolva na máquina (a origem é maior que o limite) ou suba `arquivo_mib`.
- Retenção: a cada hora, a thread do `lote` apaga do `storage/<máquina>/` o histórico e o OTel com a data do nome a mais de `retencao_dias`. Ela só roda com a data do central em dia: `hoje` (UTC) no máximo 2 dias depois do arquivo mais novo de TODAS as máquinas e nunca antes dele (os nomes usam a data de cada máquina, e o arquivo fechado é o de antes de hoje, então um `storage` em dia fica de 0 a 2 dias atrás). Um relógio do central adiantado ou atrasado e um `storage` parado há mais de 2 dias suspendem a retenção de todas as máquinas; ela volta sozinha quando a data do central e os arquivos voltam ao esperado. Um arquivo com data no futuro (relógio adiantado numa máquina) também suspende, e a retenção só volta quando alguém remove esse arquivo do `storage`: a retenção nunca apaga data futura. O log registra a suspensão e a volta (só na mudança), com as duas datas na linha; `coleta.retencao` leva um texto fixo, para o `ETag` não mudar a cada hora. `storage` sem nenhum arquivo não tem o que apagar.

### API

Só `GET` e `HEAD`, HTTP/1.1, uma requisição por conexão (`Connection: close`). Todas as respostas levam `Content-Type: application/json; charset=utf-8`, `Cache-Control: no-cache` e `X-Content-Type-Options: nosniff`.

| Rota | Corpo |
|---|---|
| `GET /v1/saude` | `{"v":1,"ok":true,"inicio":<epoch>,"maquinas":<n>,"conectadas":<n>}` |
| `GET /v1/maquinas` | `{"v":1,"maquinas":[{"nome","estado","desde","recebido","antigo","erro"}]}`, em ordem de nome |
| `GET /v1/maquinas/<nome>` | `{"v":1,"nome","coleta":{"estado","desde","erro","recebido","antigo","gravacao","retencao","lote":{"fim","ok","gravados","confirmados","adiados","grandes","erro"}\|null},"pasta":"canonica"\|"privada"\|null,"arquivos":{"atual.json":…,"ia.json":…,"estado.json":…}\|null,"atual":{…}\|null,"ia":{…}\|null,"estado":{…}\|null}` |

- `recebido` é o epoch em que o conteúdo atual chegou. Leitura igual à anterior não o renova; a liveness fica no `estado`. O visualizador julga o frescor pelo `ts` do `atual`, como na seção 10.
- `antigo: true`: o conteúdo veio do `work` na partida e a coleta ainda não o renovou.
- `arquivos`: `ok`, `ausente` (`-` no envelope), `recusado` (`!`), `invalido` ou `grande`. `atual`, `ia` e `estado` trazem o JSON como veio da máquina, ou `null`.
- `gravacao`: o último erro ao gravar a última leitura no `work` (`null` quando grava).
- `retencao`: `null`, ou `"suspensa: data do central fora do esperado"` enquanto a retenção do `storage` está suspensa.
- `lote`: `adiados` é o número de arquivos que o teto da rodada deixou para a próxima (sem erro); `grandes` são os primeiros nomes acima de `limites.arquivo_mib` (com erro).
- `ETag` por máquina e da lista: `"<16 hex do SHA-256 do corpo>"`. Nada calculado na hora da requisição entra no corpo, então o mesmo conteúdo dá o mesmo `ETag`. `If-None-Match` que casa (lista, `*` e `W/` aceitos) dá `304` sem corpo. `HEAD` leva o mesmo `Content-Length` do `GET`.
- Respostas da memória: a coleta monta o corpo quando algo muda; a requisição não lê disco.
- Códigos: `200`, `304`, `400` (requisição malformada ou com corpo), `403` (cliente fora de `clientes`, decidido pelo IP de origem no accept, sem ler o cabeçalho), `404` (rota ou máquina desconhecida), `405` (outro método, com `Allow: GET, HEAD`), `408` (cabeçalho incompleto em 5 s), `431` (cabeçalho acima de 8 KiB ou 32 campos), `503` (pool e filas cheios), `505` (versão HTTP diferente de 1.0 e 1.1).
- Limites: 4 trabalhadores, cada um com fila de 4 conexões (16 à espera); prazo total de 5 s para ler o cabeçalho e prazo total de 5 s para escrever a resposta (um cliente que lê devagar não renova o prazo a cada byte).
- O cliente fora de `clientes` recebe o `403` e a conexão fecha na própria thread de accept, antes de qualquer leitura. Essa conexão nunca ocupa trabalhador nem vaga de fila: quem abre muitas conexões mudas de fora das faixas não causa `503` a um cliente permitido.

### Persistência

- `work/ultima/<nome>.leitura`: a última leitura de cada máquina. A primeira linha é um cabeçalho JSON (`v`, `nome`, `recebido`, `pasta`, `arquivos`); depois vem uma linha por arquivo `ok`, com os bytes como vieram. Escrita por temporário, `fsync` e `rename`, com `0600` no arquivo e `0700` nas pastas, no máximo a cada 30 s por máquina e só quando o conteúdo muda.
- Na partida, o central carrega cada arquivo válido e marca a leitura como antiga até a coleta seguinte. Arquivo ilegível é ignorado.
- `storage/<máquina>/telemetria/AAAA-MM-DD.jsonl` e `storage/<máquina>/otel/otel-AAAA-MM-DD.jsonl`: o histórico e o OTel recebidos pelo `lote`.

### Resiliência

- Cão de guarda: cada laço (o `atual` e o `lote` de cada máquina, o accept e os trabalhadores do HTTP) bate num relógio próprio, inclusive durante as esperas (em fatias) e a cada bloco de 16 KiB escrito numa resposta. 60 s sem batida de qualquer um registra o laço no log e encerra o processo com o código 70; o `restart: always` do container sobe de novo.
- Panic: o gancho do modo central aborta o processo, e o build da imagem usa o perfil `central` (`panic = "abort"`). Nada fica meio vivo.
- Falha de escrita no `work` ou no `storage` não derruba a coleta nem o HTTP. O erro do `work` vai à `coleta.gravacao` e ao log só quando muda; o do `storage`, ao resumo do lote.
- Disco cheio pelo `lote`: o `rsync` recebe só o plano, com teto por arquivo (`limites.arquivo_mib`) e por rodada (`limites.rodada_mib`). Uma máquina com semanas de atraso entrega no máximo `rodada_mib` por `lote_s`.
- Ganchos de teste: o `nexobar central` (`executar`) nunca lê variável de ambiente. O prazo curto do cão de guarda e o laço travado de propósito existem só no binário de teste do crate (`nexobar-central-teste`, pela entrada `executar_com`); a imagem do NAS não os inclui.
- Log: uma linha por evento no stderr (`AAAA-MM-DDTHH:MM:SSZ central: …`), com mudanças de estado, lotes e erros; leitura boa repetida não gera linha.

### Carga inicial do histórico legado

O histórico anterior ao rev 2 (`v: 1`, sem `rev`) entra no `storage` por uma carga única, feita por `scripts/converter-legado.py`. O conversor lê as fontes só para leitura e grava uma pasta nova com o mesmo desenho do `storage`: `<máquina>/telemetria/AAAA-MM-DD.jsonl`, `manifesto.json` e `SHA256SUMS`. Ele não envia nada ao central.

- **Dono único por dia.** O central não troca arquivo do `storage`: destino com outro SHA-256 vira erro do lote (seção 11, passo 5 do `lote`). Por isso, cada dia tem um só dono. A carga leva os dias até `ate` (último dia da máquina na carga). O `lote` leva os dias depois.
- **Marca `coletado/` nos dias legados vivos.** Dia legado ainda presente numa máquina do central é levado pela carga. Depois de conferir o SHA-256 desse dia no central, grave nele a marca `coletado/<nome>` com o SHA-256 da origem (o mesmo efeito de um `confirmar`). O `lote` não envia dia marcado, e a manutenção diária apaga a origem 2 dias depois da marca, só se o SHA-256 ainda bate. Faça a marca antes do primeiro `lote` da máquina.
- **`produtor`.** Linha convertida leva `produtor` `legado/telemetria.sh (convertido 1)` e o bloco `legado` (`fonte`, `conversor`). O prefixo `legado/` identifica a origem e não vira versão de binário. A linha rev 2 que já entra na carga mantém o `produtor` original e também ganha o bloco `legado` (`fonte`, `conversor`).
- **Como rodar.** O conversor usa só a biblioteca padrão:

  ```sh
  python3 scripts/converter-legado.py --entradas <entradas.json> --saida <pasta nova> [--ate AAAA-MM-DD]
  python3 scripts/converter-legado.py --teste
  ```

  `--saida` é uma pasta que não existe ou está vazia. O formato do `entradas.json` está na docstring do script. Saída: `0` ok, `1` falha de leitura ou escrita, `2` uso ou recusa (saída não vazia, saída dentro de fonte, fonte que é link). Duas execuções sobre a mesma entrada dão o mesmo `SHA256SUMS`.
- **Validação.** O modo `--historico` do conferidor confere só os `*.jsonl` de uma pasta, sem `atual.json`: cada linha passa pelas mesmas regras do `atual` (sem idade) e pela varredura de dados pessoais. Com `--exigir-rev N`, linha sem `rev >= N` é erro `rev-ausente`; pasta sem `*.jsonl` também é erro. Rode em cada `saida/<máquina>/telemetria`; o resultado esperado é saída `0`:

  ```sh
  python3 scripts/conferir-telemetria.py --historico <saida>/<máquina>/telemetria --exigir-rev 2
  ```
