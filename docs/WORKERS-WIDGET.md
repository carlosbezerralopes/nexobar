# Widget de mesa dos workers — macOS 0.4.0

Widget WidgetKit (**NexoBar Workers**) que mostra, na mesa do Mac, o próprio Mac e os workers Ubuntu. Dos workers, só lê o que o coletor `telemetria-workers` já grava; o Mac é lido pelo NexoBar e gravado no mesmo formato.

## Fonte

`~/Library/Application Support/workers-telemetria/`, atualizada a cada 5 s pelo agente launchd do coletor:

| Arquivo | Uso no widget |
|---|---|
| `<worker>.json` | Última leitura (formato v1): CPU, RAM, SSD, GPU (`null` sem NVIDIA), ventoinhas, processos. No SSD, o widget usa `ativo` (% do tempo com E/S), `leitura_bs` e `escrita_bs` (bytes/s), como o disco no Windows; `uso` é espaço ocupado e não é exibido. RAM: o total exibido é `ram.instalada_gb` (soma dos pentes), não o `total_gb` utilizável. Também lê `claude_sessoes` (sessões do Claude Code abertas no worker, sem contar o processo `remote-control`), exibido só no cartão do Mac, e `uptime_s` (segundos desde o boot, de `/proc/uptime`). Bloco opcional `fila` (item rodando ou último item, `manter_ate`, `desliga_em`; ausente ou `null` em coletor antigo): o cartão do worker mostra o item ("rodando <id>" ou "<id> · há N min") e o desligamento ("desliga às HH:mm", ou "mantido até HH:mm" enquanto `manter_ate` está no futuro; fora do dia de hoje, "dd/MM HH:mm"). Sem `ocioso_min`, não há linha de desligamento; o Mac não tem o bloco. Tipo trocado num campo da `fila` vira ausente e não derruba o resto da leitura. Bloco opcional `ia` (esquema v1): as contas de IA da máquina, uma por cliente, na ordem `claude`, `codex`, `kiro`, `antigravity`. Cada conta traz `conta` (rótulo não secreto), `plano`, `lido` (epoch da última leitura boa) e `erro`. Traz também `janelas`, com `id`, `nome`, `uso` (% usado) e `reset` (epoch). O widget descarta cliente desconhecido e repetido. Tipo trocado em qualquer nível do `ia` vira ausente e não derruba a leitura. Bloco opcional `usuarios` (esquema v1, máquina compartilhada): `janela_s` e `itens`, com `nome`, `tipo` (`pessoa`, `conteineres` ou `sistema`), `cpu` (% da máquina inteira), `ram_mb` (MiB, sem o cache de arquivos), `leitura_bs` e `escrita_bs` (bytes/s); as médias cobrem os últimos `janela_s` segundos, e `null` é "sem amostra". Bloco opcional `volumes` (NAS): lista com `nome`, `total_gb`, `livre_gb` (base 1024³) e `uso` (% ocupado), na ordem de exibição; nesse caso `ssd` traz só `ativo`, `leitura_bs` e `escrita_bs`, e `gpu` e `ia` são `null`. Os dois blocos seguem a regra do `ia`: ausente ou `null` é "a máquina não publica", tipo trocado vira ausente sem derrubar a leitura, e item sem `nome` é descartado. No grande, a fila ocupa linhas de processo (processos + fila ≤ 3); no médio, o desligamento ocupa a linha do maior processo; o extragrande mantém 3 processos. Campos ausentes, como num worker com coletor antigo, aparecem como "—". |
| `<worker>.estado.json` | `conectando`, `conectado` ou `desconectado`, com o detalhe do SSH. |
| `<worker>/AAAA-MM-DD.jsonl` | Histórico de 30 s. Ainda não exibido; o caminho está em `WorkersTelemetry.historyURL`. |

## Comportamento

- Um cartão por worker, na ordem CPU · GPU · SSD · RAM, com temperaturas, watts da GPU, ventoinha, tempo ligado ("ligado 3d 4h"; no cartão do Mac, as sessões do Claude, porque as sessões do Claude Desktop nos workers ficam presas ao Mac), os três processos que mais usam CPU, só os que arredondam para 1% ou mais (só o maior no tamanho médio; % do `top`, em que 100% é um núcleo) e o maior processo na GPU, quando houver. A memória da GPU fica numa linha própria (VRAM), logo abaixo da GPU, nos tamanhos grande e extragrande; as taxas do SSD só aparecem quando cabem.
- **Fila no rodapé:** nos workers com bloco `fila`, o rodapé ganha a linha do item ("rodando <id>", "<id> · há N min" ou "<id> · <estado>") e a do desligamento ("desliga às HH:MM" ou "mantido até HH:MM"; "dd/MM HH:MM" fora do dia de hoje; nada sem `desliga_em`). No grande, processos e linhas da fila somam no máximo 3. No médio, o desligamento ocupa o lugar do maior processo. O extragrande mantém 3 processos. O Mac não tem esse bloco.
- **Quem está usando** (máquina com `usuarios`): três listas, "CPU", "Memória" e "Disco", com o nome à esquerda (trunca no meio) e o valor à direita (nunca trunca). O título leva "média de 1 min" (a `janela_s`). Cada lista vai do maior para o menor, com empate pelo nome, e mostra no máximo 5. Entram CPU a partir de 0,05%, memória a partir de 1 MiB e disco a partir de 1 KiB/s; `null` não é zero e deixa o item fora da lista. Lista vazia mostra "—". Contêineres e sistema aparecem em cor secundária, e as pessoas na principal. **Disco é leitura + gravação em bytes/s, não espaço ocupado**: medir espaço por usuário exigiria percorrer as pastas como administrador, e o NexoBar só lê o que o coletor já publica. A quantidade por lista (5 a 1) se adapta à altura, sem cortar linha. Sem espaço para uma por lista, vira três linhas compactas ("CPU ana 12%"). Sem altura nem para elas, a seção some.
- **Volumes** (máquina com `volumes`): uma linha por volume, com o nome e o espaço ("690 GB livres de 1,8 TB", ou "690 GB · 62%" quando falta largura), e uma barra fina de ocupação. 90% ou mais fica em vermelho e 80% ou mais em laranja; leitura desatualizada fica sem cor e esmaecida. Sem altura, saem volumes do fim da lista. Nessa máquina, a linha SSD vira "E/S" (% de tempo ativo e taxas, sem espaço livre) e a linha da GPU some; nas outras máquinas, "sem GPU" continua.
- **Onde ficam as duas seções:** no lugar das contas de IA, isto é, na coluna da direita do cartão largo (extragrande vertical e grande com uma máquina) e abaixo das métricas no cartão alto e estreito (extragrande horizontal). Máquina sem contas de IA e com um dos blocos não mostra "Contas de IA —". Com todas as contas desmarcadas no PC, some só a seção de contas. Nos outros cartões (grande 2×2 e semelhantes), a forma compacta (três linhas de usuários, ou uma linha por volume) ocupa a sobra entre as métricas e o rodapé, só se couber e sem tirar processos, fila ou hora. No médio, nada muda. Cartão sem os blocos novos fica como antes.
- **Contas de IA** (nos dois extragrandes): cada cliente ocupa duas linhas.
  - **Primeira linha:** a marca da IA, a mesma da barra do Mac, sem o nome do cliente. Depois vêm o plano (Team, Pro, Ultra…) e a conta. A conta trunca no fim e mostra o começo do e-mail ("prefiro@domin…"). Sem plano nem conta, a linha mostra "—".
  - **Segunda linha:** os limites no formato da barra do Mac, sem rótulo, como "28%·1h14m  100%·1d4h": % usado e tempo detalhado até o reset. Sem reset, só o %. A sessão vem antes da semanal. Sem janela de sessão, só a semanal aparece, sem espaço reservado. As cores seguem a barra: 95% ou mais em vermelho, 80% ou mais em laranja. Leitura antiga fica sem cor. O tempo é sempre detalhado, porque o widget não lê a opção "Detalhar tempo restante" da barra. Janela que não é de conta, como créditos e bônus do Kiro, mantém o rótulo curto ("créd 40%"). Sem janelas, a linha mostra o `erro` ou "—".
  - **Ausências:** sem o bloco `ia`, a seção mostra "—". Conta com `lido` há mais de 30 min, ou nunca lida, aparece esmaecida.
  - **Contas desmarcadas** no clique do cartão: o cartão daquele PC não as mostra. A coleta e a leitura não mudam. Se só uma parte estiver desmarcada e nenhuma conta marcada estiver na leitura, a seção mostra "—". Com as quatro desmarcadas, a seção some do cartão: no vertical, as métricas voltam à largura cheia; no horizontal, o cartão fica como nos outros tamanhos.
  - **Extragrande vertical:** a coluna fica à direita das métricas, meio a meio com elas. As métricas podem cair no texto reduzido.
  - **Extragrande horizontal:** a seção fica abaixo das métricas, no espaço vazio do cartão alto, com os processos, a fila e a hora abaixo dela. Sem altura, a seção cede primeiro: as contas saem inteiras, do fim da lista para o começo, sem cortar uma linha no meio.
  - Nos tamanhos médio e grande, com a grade cheia, a seção não aparece. Com menos máquinas, os cartões maiores a mostram (veja [Escolha das máquinas por widget](#escolha-das-máquinas-por-widget)).
- A hora da leitura fica sempre visível, na última linha do cartão, para o apelido ocupar a largura do cabeçalho. Leitura recebida há mais de 150 s, worker desconectado ou conectando aparece esmaecido como desatualizado. A timeline tem uma só entrada e pede nova leitura (`.after`) na próxima transição de fresco para desatualizado; com o app fechado, é essa recarga que esmaece o cartão.
- Ausência não é zero: campo sem leitura aparece como "—"; worker sem NVIDIA mostra "sem GPU".
- Tamanhos: médio (até 2 cartões, sem load/watts/swap), grande (até 4), extragrande (até 4 lado a lado) e, a partir do macOS 27, extragrande vertical (4 cartões numa coluna, um sobre o outro, cada um largo e com cerca de 1/4 da altura; segue as regras do grande). Com menos máquinas, a grade se adapta ([abaixo](#escolha-das-máquinas-por-widget)).
- **Atividade:** no cabeçalho, à direita do nome, um ícone roxo (`cube.fill`) com a GPU acima de 10% e um azul (`cpu.fill`) com a CPU a partir de 50%. Valem juntos e também no Mac. O cartão ganha uma borda fina na cor ativa (gradiente roxo e azul com os dois). Dado ausente não é atividade, e o cartão desatualizado não mostra nada. Os limiares ficam em `WorkerActivity`.
- **Grande com trabalho:** com item da fila ou GPU/CPU ativa, o grande mostra só o maior processo de CPU, além do processo da GPU. Sem trabalho, mostra até 3, dentro do teto de 3 linhas com a fila. O extragrande mantém 3. No extragrande vertical, a linha do desligamento sobe para o cabeçalho, à direita do apelido e à esquerda dos ícones de atividade, e o rodapé ganha essa linha (sem trabalho rodando, cabe um processo a mais). O texto não trunca: se não couber, vira "até 03:00" ou "às 16:51", depois só o horário, e por fim o apelido trunca no meio. Nas próximas 24 h o horário não leva dd/MM; além disso, leva. Nos outros tamanhos, inclusive no extragrande horizontal, a linha continua no rodapé. O vertical segue o grande, porque cada cartão tem a altura dele.
- **Clique num cartão**: o NexoBar abre a página Widgets. Cartão de widget sem escolha própria de máquinas (a ordem do app) abre a posição (`nexobar://workers/posicao/<n>`), para escolher o PC (ou Automático), o apelido e as contas de IA que o cartão mostra (Claude, Codex, Kiro e Antigravity, todas marcadas por padrão). Cartão de widget com escolha própria abre a máquina (`nexobar://workers/maquina/<nome>`), só com o apelido e as contas. A janela indica as contas que aparecem hoje na telemetria do PC, mas aceita marcar qualquer uma. O apelido e as contas pertencem ao PC e o acompanham se ele mudar de posição; no Automático, os dois ficam desabilitados. Escolher um PC que já está em outra posição troca as duas. No automático, o Mac vem primeiro e os workers depois, em ordem alfabética. As contas são só um filtro de exibição: nem o NexoBar nem os workers coletam de outro jeito. As escolhas ficam em `~/Library/Application Support/NexoBar/widget-workers/posicoes.json`. Nele, `contasOcultas` guarda as contas desmarcadas de cada PC; PC sem a chave, como num arquivo antigo, mostra todas.
- **Acordar**: se o worker do cartão clicado estiver desconectado, a janela oferece acordá-lo; o botão fecha a janela e o NexoBar roda `~/.agents/scripts/worker/acordar.sh <worker>` (Wake-on-LAN pela LAN de casa e espera do SSH, até 4 min); enquanto o script roda, o cartão fica "acordando" em laranja (marca em `NexoBar/widget-workers/acordando.json`, que vence em 5 min); sem o script, a opção não aparece. Worker sem WoL recebe do script a explicação de como liga.
- O app NexoBar verifica a pasta a cada 5 s e grava o `mac.json`, mas limita as recargas do WidgetKit, porque cada uma faz o sistema arquivar de novo as views (custo de CPU da extensão). Mudança estrutural recarrega na hora: estado de conexão dos workers (`*.estado.json`), `posicoes.json`, `acordando.json`, worker novo ou removido e cartão que passa de fresco a desatualizado. Leitura nova (`mac.json`, `<worker>.json`) só recarrega se mudar algum texto que o cartão exibe (`WorkersTelemetry.displaySignature`, que espelha as chamadas `WorkerFormat.*` de `WorkerCard`; a hora da amostra conta), no máximo a cada 15 s (`WorkersTelemetry.minReloadInterval`, sempre abaixo dos 150 s de `staleAfter`). Mudou o que a view exibe? Atualize `displaySignature`. Salvar posições recarrega na hora.

## Escolha das máquinas por widget

Cada widget dos workers tem a própria lista de máquinas. Clique com o botão direito no widget, escolha **Editar widget** e selecione as máquinas na ordem em que devem aparecer. O editor não limita a quantidade: o widget mostra só as primeiras N, 2 no médio e 4 nos outros (corte em `WorkersSelection.resolve`, pela capacidade do tamanho). A escolha mora no widget (WidgetKit), não no `posicoes.json`: mudar um widget não muda os outros.

- **Sem escolha** (widget novo, ou que já tinha configuração e nenhuma máquina escolhida): vale a ordem das posições do app (página Widgets, "Ordem do app"), como sempre. O cartão leva a posição, e o clique abre a posição. Widget adicionado nas versões 12 a 15 não tem configuração guardada: na 16 o WidgetKit recusa a requisição sem configuração (`CHSErrorDomain` 1103, "Intent configuration is required but was not provided"), e ele precisa ser removido e adicionado de novo. A escolha feita na 16 e na 17 (parâmetro `machines`, de entidades) não vale na 18: o parâmetro novo (`machineIDs`) chega vazio e o widget segue a ordem do app até as máquinas serem escolhidas de novo.
- **Com escolha:** só essas máquinas, na ordem escolhida, sem repetição. O apelido e as contas de IA ocultas continuam do PC e valem em todos os widgets. O clique abre a máquina, com o apelido e as contas.
- **Máquina que saiu da pasta do coletor** (sem `<nome>.json` nem `<nome>.estado.json`) é omitida, não ocupa vaga, e a escolha não é reescrita: se o PC voltar, o cartão volta. Se nenhuma das escolhidas existir mais, o widget segue a ordem do app em vez de ficar vazio. Máquina desconectada continua na pasta e aparece como cartão desconectado.
- **Grade que ocupa o espaço** (`WorkersGridPlan`, cartões por linha, de cima para baixo). O estilo de cada cartão vem do espaço dele; os tamanhos com a grade cheia não mudam.

| Tamanho | 1 máquina | 2 | 3 | 4 |
|---|---|---|---|---|
| Médio | [1] | [2] | | |
| Grande | [1] | [2] | [2, 1] | [2, 2] |
| Extragrande | [1] | [2] | [3] | [4] |
| Extragrande vertical | [1] | [1, 1] | [1, 1, 1] | [1, 1, 1, 1] |

  - **Largo** (largura de dois cartões do grande ou mais): no médio com uma máquina, a linha da CPU ganha o load e a da RAM, o swap. Fora do médio, o cartão largo é o do extragrande vertical: desligamento no cabeçalho e contas de IA à direita das métricas.
  - **Alto** (altura de dois cartões do grande ou mais): três processos e a linha da VRAM. Se também é estreito, as contas de IA ficam abaixo das métricas, como no extragrande horizontal.
  - No grande com três máquinas, o terceiro cartão ocupa a largura inteira da segunda linha, sem buraco. Nenhum dado novo é lido: só aparecem linhas que o cartão já tinha em outro tamanho.

## Fila de trabalho

Segundo widget da mesma extensão (**Fila de trabalho**), só nos tamanhos grande e extragrande. Mostra a fila distribuída de GPU do `~/.agents` numa visualização:

- **Contadores:** rodando, na fila (livre e chegando), falhas e feitos. Dos feitos, só a contagem e quantos faltam buscar.
- **Máquinas, na ordem da fila:** vaga livre de GPU e CPU (barra cheia = livre; não é o uso do hardware) e RAM livre, com o que roda em cada uma e a idade da batida. Batida há 3 min ou mais fica laranja; na idade de órfão (`orfao_min`), vermelha. Sem batimento recente (`vivo_s`), a máquina aparece desligada.
- **Na fila**, na ordem de entrada, e **falhas**, da mais recente. O grande mostra até 7 linhas de itens e o extragrande até 8 por coluna; o resto vira "+N".
- **Extragrande vertical** (macOS 27 em diante): cabeçalho, os quatro contadores em 2×2 e uma coluna com as máquinas (até 4 itens rodando por máquina), a fila e as falhas (até 3). A fila ocupa as linhas que sobram, descontada a altura de cada máquina.
- **Clique:** lê a fila na hora (`nexobar://fila`).
- **Janela de 48 h:** itens concluídos (`feito`) e com falha (`falha`) que entraram no estado há mais de 48 h não entram na leitura: somem das listas e dos contadores (falhas, feitos, "a buscar", "+N"). A idade vem do `t` do painel (entrada no estado; em `feito` buscado, a hora da busca) contra a hora da entrada da timeline. Itens rodando ou na fila nunca são cortados. O filtro é só do NexoBar; o `fila.ps1` não muda.

O NexoBar roda `pwsh ~/.agents/scripts/worker/fila.ps1 painel` a cada minuto, só com o widget na mesa, e grava `~/Library/Application Support/NexoBar/widget-fila/fila.json`. A consulta vai com `WORKER_NAO_ACORDAR=1`: não acorda o mestre desligado. Falha mantém o último painel, esmaecido, com o motivo no cabeçalho; painel com mais de 3 min também esmaece. Sem o script, nada roda.

## Mac

O NexoBar grava `~/Library/Application Support/NexoBar/widget-workers/mac.json` a cada 5 s: CPU, memória, GPU e temperaturas do coletor do app; RAM instalada (`hw.memsize`), swap, SSD interno (tempo ativo e taxas do `IOBlockStorageDriver`, espaço livre do volume), ventoinhas (AppleSMC `F0Ac`…), três processos do `ps` (média recente do macOS, não a amostra instantânea do `top`) e sessões do Claude Code, incluindo as do app Claude. Da GPU, também: watts pelo IOReport (canal "GPU Energy", interface privada da Apple usada sem root, como no macmon; se mudar num macOS novo, os watts ficam ausentes) e memória em uso (IOAccelerator) sobre o limite que o macOS dá à GPU (`recommendedMaxWorkingSetSize`, cerca de 3/4 da RAM unificada, ex.: 37 de 48 GB). A temperatura do SSD não tem fonte sem root e fica fora.

O bloco `ia` do `mac.json` vem das leituras de IA que a barra já tem em memória. Entram só Claude, Codex, Kiro e Antigravity, quando ligados na barra. O NexoBar não faz consulta nova, login nem leitura de credencial para esse bloco.

- **Janelas:** as mesmas da barra. Claude e Codex dão sessão e semanal, sem as janelas por modelo. No Codex, o id vem da duração informada. Sem duração, a janela fica `primary` ou `secondary`, nunca `session`; o widget a mostra na posição da sessão ou da semanal, sem rótulo. O Kiro dá créditos e bônus. O Antigravity dá a primeira janela de cada duração: 5 h vira `session`, 7 dias vira `weekly`, e outra duração mantém o id.
- **Falha:** o bloco mantém as janelas da última leitura boa, com o `lido` dela. O motivo vai em `erro`.
- **Conta do Claude:** vem do `oauthAccount` do `~/.claude.json`: `emailAddress`, senão `displayName`. O plano vem do `organizationType`. O NexoBar relê o arquivo só quando a data de modificação muda.
- **Plano do Kiro e do Codex:** o do Kiro vem do `planName` da consulta de uso. O do Codex vem do `planType` da resposta de limites, quando o `codex app-server` o publica.
- **Sem conta:** Codex, Kiro e Antigravity. A consulta existente não informa a conta, e o NexoBar não lê arquivo de token.

## Sandbox e assinatura

A extensão é sandbox e lê as três pastas (coletor, `widget-workers` e `widget-fila`) pela exceção `com.apple.security.temporary-exception.files.home-relative-path.read-only` ([entitlements](../scripts/macos/WorkersWidget.entitlements)), sem app group nem cópia pelo app. Funciona com a assinatura local (ad-hoc) do preview; uma distribuição pela App Store exigiria outra estratégia.

O executável da extensão precisa entrar por `_NSExtensionMain` (`-e _NSExtensionMain` em `Package.swift`), como o Xcode faz. Com o `main` comum do Swift, o ExtensionFoundation para em `EXC_BREAKPOINT` antes de desenhar e o widget não aparece na galeria.

## Build

O [build.ps1](../scripts/build.ps1) monta a extensão em `Contents/PlugIns` e registra o esquema `nexobar://` no app, usado pelo clique (`nexobar://workers/posicao/<n>` e `nexobar://workers/maquina/<nome>`).

O chronod só refaz o descritor de um widget quando o `CFBundleVersion` muda. Reinstalar a mesma versão não refaz. Toda mudança de configuração do widget (intent, famílias) exige subir `CFBundleVersion`. Se a extensão antiga estiver viva quando o LaunchServices registra a nova, ela responde a consulta e o descritor errado fica preso nessa versão (caso da 16: `intentType = 0x0` e `hasDefaultIntent = NO`, sem "Editar widget"). A versão 12 trocou o "Editar widget" (App Intents) pelo clique; widgets adicionados antes precisam ser removidos e adicionados de novo. A 13 juntou o widget da fila. A 14 acrescentou o extragrande vertical ao widget dos workers. A 15 fez o mesmo no widget da fila. A 16 volta ao App Intents (`WorkersWidgetIntent`), com o mesmo `kind`, para a escolha das máquinas por widget. A 17 refaz o descritor da 16, que ficou sem intent. O editor só mostra as opções se a extensão tiver `Contents/Resources/Metadata.appintents`. O `build.ps1` o gera: compila o widget com `swiftc` (const values) e roda o `appintentsmetadataprocessor` do Xcode, e falha se o metadado não sair. O build do macOS volta a exigir o Xcode, que a versão 12 dispensava. Widget adicionado nas versões 12 a 15 não tem configuração e dá o erro 1103 a cada recarga (medido em 17/12/2026: na 15 a mesma requisição sem configuração terminava em sucesso); remova-o e adicione-o de novo. Widget adicionado antes de a versão com intent ser reconhecida fica sem configuração (erro 1103): remova-o e adicione-o de novo. Widget que já tinha configuração (adicionado na 16, ou que o chronod já guardava com um intent) segue renderizando. Mudar `min` de `IntentCollectionSize` para 0 não evita o erro.

A 18 troca o parâmetro `[WorkerEntity]` por `[String]` (`machineIDs`) com `DynamicOptionsProvider` (`MachineOptions`). Motivo, medido em 17/12/2026: o app tem assinatura ad-hoc, sem Team ID, e a extensão não reidratava as `WorkerEntity` salvas (`linkd: Unable to get teamId`, `Failed to build EntityIdentifier ... is not a registered AppEntity identifier`). O editor gravava `mac` e `vps-ci`, mas a timeline recebia `machines` vazio e caía na ordem do app. Texto não depende de `AppEntity`. `size:` por família não combina com `optionsProvider:`, então o editor não limita a quantidade. O `build.ps1` falha se o `extract.actionsdata` trouxer entidade no parâmetro do widget ([check-widget-intent.ps1](../scripts/macos/check-widget-intent.ps1)).

## Diagnóstico

```bash
pluginkit -m -v -p com.apple.widgetkit-extension | grep nexobar
/usr/bin/log show --last 5m --style compact --predicate 'process == "NexoBarWorkersWidget"'
```

A extensão registra, em texto público, as máquinas que o editor lista (`opções: mac,vps-ci,...`, categoria `options`) e, a cada timeline, a escolha do widget e as máquinas exibidas (`timeline: 2 workers, escolha mac,vps-ci, exibidas mac,vps-ci`). `escolha` vazio com o editor já preenchido indica que a configuração não chegou à extensão.

Ao reinstalar o app, siga esta ordem:

```bash
pkill -x NexoBarWorkersWidget
# troque o bundle em /Applications/NexoBar.app
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f /Applications/NexoBar.app
pkill -x NexoBarWorkersWidget
```

O primeiro `pkill` impede que a extensão antiga responda a consulta do chronod. Depois de instalar, a verificação é obrigatória. Espere `intentType = appintent:WorkersWidgetIntent` e, cerca de 20 s depois, `hasDefaultIntent = YES`. Se vier `0x0`, suba a versão e reinstale.

```bash
/usr/bin/log show --last 3m --info --debug --predicate 'process == "chronod" AND category == "database" AND eventMessage CONTAINS "kind = workers-telemetria"' | grep -E "intentType|hasDefaultIntent"
```

Sem isso, o widget pode ficar parado com o erro "Bundle version did not match; LaunchServices DB may need to be rebuilt" no log do `chronod` (ocorreu em 08/11/2026 após duas reinstalações seguidas). Não reinicie o `chronod` nem a Central de Notificações para isso. Após reinstalar, a galeria pode manter a lista antiga até ser reaberta.
