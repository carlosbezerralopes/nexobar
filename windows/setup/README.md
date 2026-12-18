# Instalador Windows — 0.7.5

`NexoBar-Setup-x64.exe` é um aplicativo WPF para Windows 11 x64, autocontido e de arquivo único. Não exige PowerShell, .NET SDK, Visual Studio ou SignTool na máquina de destino. Executa como usuário; somente a importação opcional e consentida do certificado público, o serviço de sensores e, só quando o Agendador recusa, a remoção da tarefa antiga da 0.7.4 (veja a [migração do nome](#núcleo-rust-e-serviço-de-telemetria)) usam um helper elevado do próprio EXE.

O usuário escolhe faixa, bandeja e WidBar independentemente (o WidBar e o companion vêm marcados em instalação nova; uma preferência `WidgetEnabled: false` é respeitada), revisa o destino e confirma a instalação. A inicialização automática é uma escolha separada: vem marcada em instalação nova; em atualização, segue o atalho Startup existente e, se ligada, é reapontada para a nova versão. O app também a liga ou desliga em **Iniciar com o Windows**. Em instalação nova, somente CPU/memória começam habilitadas; todos os indicadores de IA ficam desligados.

O aplicativo fica em `%LOCALAPPDATA%/Programs/NexoBar/versions/<versão>`. O recibo `install-state.json` e o atalho próprio no menu Iniciar identificam a instalação. Depois de confirmar a nova versão, a pasta da versão anterior mais recente fica por 14 dias **contados da substituição** (a primeira execução que a encontra como anterior grava `.substituida-em` nela); as mais antigas são removidas e a mais recente sai na primeira execução depois dos 14 dias. A pasta guarda os arquivos para apontar a tarefa de volta à mão: o setup da versão anterior não reinstala, porque o instalador recusa downgrade. Uma pasta existente da mesma versão que não seja idêntica ao pacote é substituída (movida de lado e restaurada se a instalação falhar). Uma versão superior não é substituída; um recibo de outro produto é recusado. Arquivos presos brevemente por antivírus/Explorer são tentados de novo por cerca de 5 s. Se o NexoBar estiver em execução na sessão (o `NexoBar.exe` da pasta de instalação; o `nucleo\nexobar.exe` não conta), o instalador o fecha antes da troca de versão e o reabre ao final.

As preferências em `%LOCALAPPDATA%/NexoBar/indicators.json` recebem somente os três booleanos de apresentação confirmados. Campos desconhecidos, ordem, nomes, pastas das CLIs, largura, posições, visibilidade de renovação e espaço entre linhas são preservados. JSON corrompido ou schema desconhecido permanece intacto e gera pendência; alteração concorrente exige nova revisão. Nenhuma CLI de IA, autenticação ou coletor é instanciado pelo instalador.

## Núcleo Rust e serviço de telemetria

`versions/<v>/nucleo/` recebe `nexobar.exe` (CLI: `estado`, `config`, `pedir`, leitores) e `nexobar-telemetria.exe` (a mesma imagem com o subsistema do PE em WINDOWS, para não abrir console; na 0.7.4 ela se chamava `nexobar-servico.exe`), os dois assinados com `CN=NexoBar` e carimbo de tempo, com a CRT estática, e `LICENCAS-RUST.txt`. O setup confere cada arquivo por SHA256 como o resto do pacote.

A tarefa agendada **NexoBar Telemetria** (Agendador de Tarefas, no perfil do usuário, **sem administrador**; na 0.7.4 o nome era **NexoBar Serviço**) roda `nucleo\nexobar-telemetria.exe servico` no logon do usuário: token interativo, privilégio mínimo, oculta, sem limite de tempo, vale na bateria, uma instância e reinício a cada 1 min em falha. O serviço é um por usuário e nunca roda elevado. O Agendador grava a tarefa com um descritor de segurança explícito (SYSTEM, Administradores e o próprio usuário com controle total), de modo que um setup rodado elevado não deixe uma tarefa que o mesmo usuário, com o token padrão, não consegue atualizar nem apagar. O nome da tarefa é fixo e fica na pasta raiz do Agendador: se existir uma tarefa com esse nome de **outro usuário do Windows** (acesso negado ou principal diferente), o instalador não a lê, não a para e não a sobrescreve; o serviço deste usuário fica pendente (aviso no log e saída `4`). Um nome por usuário (SID) segue pendente.

**Migração do nome (N1).** Se existir a tarefa **NexoBar Serviço** deste usuário, o instalador a trata como o serviço que o usuário já tem: lê se está habilitada e rodando, a **para** (junto com os processos `nexobar-servico.exe` e `nexobar-telemetria.exe` desta instalação) antes de mover qualquer pasta, registra a **NexoBar Telemetria** e só depois do commit remove a antiga. Uma tarefa antiga desabilitada gera uma nova desabilitada, não iniciada, também sem opção nenhuma: o padrão do `/silent` e da janela olha a tarefa nova e, se ela não existe, a antiga deste usuário; `/sem-servico` também migra a antiga, como já atualizava uma tarefa existente. Se a tarefa nova não registra, a antiga continua registrada e é reiniciada (com a versão anterior preservada); se a falha vem antes do commit, o rollback reinicia a antiga. A remoção tenta primeiro sem elevação. Se o Agendador responder `E_ACCESSDENIED` (0x80070005), a tarefa foi registrada por um processo elevado, por exemplo um setup rodado por SSH ou por uma lane como administrador: o dono dela é `BUILTIN\Administradores` e o usuário só lê, executa e para a tarefa, sem apagá-la nem desabilitá-la (medido na issue 61: `Enabled`, `RegisterTask` e `DeleteTask` negados, `schtasks /delete` com "Acesso negado"). Só esse passo pede administrador, uma vez, depois que a tarefa nova já está registrada e iniciada: o EXE reabre a si mesmo com `--remove-legacy-task` (UAC), e o helper só apaga a tarefa se ela é **deste usuário** e executa uma imagem `nucleo\` desta raiz de instalação. Com o UAC recusado ou sem área de trabalho interativa (`/silent` por SSH ou sem ninguém na máquina, que espera 5 min), o item fica pendente (saída `4`) com a mensagem que explica a causa e o comando `schtasks /delete /tn "NexoBar Serviço" /f` para um terminal aberto como administrador; rodar o instalador de novo e aprovar o UAC conclui a migração. **Um `/silent /sem-sensores` por uma sessão sem administrador não consegue chegar a `0` nesta máquina**: nenhuma chamada sem elevação apaga a tarefa. Uma falha de remoção por outro motivo mantém a mensagem com o comando e não pede administrador. A tarefa antiga de **outro usuário** do Windows não é lida, parada nem removida. Os arquivos de telemetria e o `servico.json` não são tocados. O `/check` falha enquanto a tarefa antiga existir, porque ela sobe um segundo serviço no logon (a segunda instância sai com 3).

Troca de versão com o serviço rodando (plano 5.4): o payload é conferido em uma pasta de preparo; o instalador **para a tarefa e os processos `nucleo\*.exe` desta instalação** e só então move as pastas; depois do commit, aponta a tarefa para a pasta nova, a executa e, por último, remove as versões antigas. Se algo falha antes do commit, a tarefa volta para a pasta antiga e é reiniciada. Se a tarefa não consegue apontar para a pasta nova, o app continua instalado, a execução fica incompleta e a versão anterior é preservada, mesmo depois dos 14 dias; a tarefa anterior volta a apontar para a versão anterior e é reiniciada. Um setup que reutiliza a mesma versão com a tarefa já correta e rodando não para nem reinicia nada.

**Substituição da mesma versão (Replace) e a tarefa antiga.** Quando a pasta da versão existe mas difere do pacote, ela é substituída, e uma tarefa antiga que aponta para dentro dela passa a apontar para a pasta nova, que só tem os arquivos do pacote novo (a pasta de uma 0.7.4 tinha `nexobar-servico.exe`; a nova tem `nexobar-telemetria.exe`). Por isso, se o registro da tarefa nova falha depois do commit, uma tarefa antiga cujo executável **não existe mais no disco** não é restaurada nem reiniciada: ela é **removida**, o serviço fica parado, e a mensagem diz para rodar o instalador de novo (a execução sai com `4`). Uma tarefa cujo executável está no pacote novo (o mesmo nome da imagem) é restaurada e reiniciada como antes, e uma tarefa cuja definição não pôde ser lida não é julgada. Assim a máquina não fica com uma tarefa reiniciando um `.exe` ausente a cada minuto. O único caso que sobra é a tarefa antiga que não pôde ser removida (o Agendador recusa e o administrador não foi obtido): ela fica com o comando `schtasks /delete /tn "NexoBar Serviço" /f` na mensagem. A cópia substituída (`.replaced-*`) é apagada em seguida, porque nenhuma tarefa aponta para ela. Uma máquina com a 0.7.4 não cai nesse caminho: a 0.7.5 é outra pasta (Upgrade), e a tarefa da 0.7.4 continua apontando para `versions\0.7.4\nucleo\nexobar-servico.exe`, que a retenção de 14 dias preserva.

Na janela, **Serviço de telemetria** vem marcado. Desmarcado (ou `/sem-servico`), uma tarefa que já existe é atualizada (nunca fica apontando para uma pasta removida), mas nenhuma é criada; a tarefa que o usuário desabilitou continua desabilitada e só é iniciada se estava rodando. Marcado, a tarefa é criada ou atualizada, habilitada e iniciada. Uma tarefa desabilitada nunca é iniciada (o `Run` falharia). O `/silent` sem `/sem-servico` segue a janela: com a tarefa desabilitada, a escolha do serviço começa desmarcada, a tarefa é só apontada para a versão nova e continua desabilitada; marcar a caixa (a janela) é o pedido explícito de habilitar. O registro e o início são passos separados: se só o início falhar, a tarefa nova continua registrada, a execução fica incompleta e o serviço sobe no próximo logon. Uma falha da tarefa também não impede a instalação do WidBar.

**Remover a tarefa.** O instalador não tem fluxo de desinstalação: apagar a pasta do NexoBar deixa a tarefa tentando executar um `.exe` ausente a cada logon (reinício a cada 1 min). Antes de apagar, remova-a: `Unregister-ScheduledTask -TaskName 'NexoBar Telemetria' -Confirm:$false` (ou `schtasks /delete /tn "NexoBar Telemetria" /f`). Se ainda restar a tarefa da 0.7.4, remova também `NexoBar Serviço`.

## Modos: completo e só o serviço (N2)

| Modo | Instala | Não instala |
|---|---|---|
| **Completo** (padrão) | `versions\<v>\` com o app e o `nucleo\`, atalho do menu Iniciar, chave `nexobar:`, preferências, companion do WidBar (opcional) e a tarefa do serviço | |
| **Só o serviço** (`/so-servico`, ou a caixa "Instalar só o serviço de telemetria" na janela) | `versions\<v>\nucleo\` e a tarefa "NexoBar Telemetria"; o serviço de sensores continua opcional (`/sem-sensores`) | `NexoBar.exe`, atalhos, chave do protocolo, preferências, companion e o pedido de UAC do certificado; não fecha nem reabre o app |

O recibo `install-state.json` ganha o campo `Mode` (`completo` ou `servico`); um recibo sem ele é completo. No modo só serviço o recibo nomeia `nucleo\nexobar-telemetria.exe` como executável, o manifesto continua exigindo todos os arquivos do pacote, e a extração confere nome e tamanho de cada entrada, mas grava e confere o hash só de `app/nucleo/**`.

Troca de modo, nos dois sentidos:

- **Só o serviço para completo:** vale. O instalador completo sobre uma instalação só serviço da mesma versão substitui a pasta (a mesma regra de qualquer pasta que difere do pacote) e acrescenta o app, os atalhos e a chave.
- **Completo para só o serviço:** **recusado** (saída `1`, "Já existe uma instalação completa"). Rebaixar deixaria atalhos, a chave do protocolo e as preferências apontando para um `NexoBar.exe` que sumiu. Para uma máquina que era completa e agora só coleta, desinstale o app à mão antes.
- **Só o serviço sobre só o serviço:** reutiliza a pasta íntegra, sem parar nem reiniciar a tarefa; uma versão nova faz o upgrade, com a migração da tarefa antiga.

**O modo padrão é o do recibo.** Numa máquina cujo recibo é `servico`, a janela abre com a caixa "Instalar só o serviço de telemetria" marcada, e um `/silent` sem `/so-servico` nem `/completo` continua só serviço (o log diz "Modo só serviço mantido"): uma máquina que só coleta nunca ganha aplicativo, atalhos e chave de protocolo por um `/silent` comum. Só um pedido explícito troca o modo para completo: `/completo` no `/silent`, ou a caixa desmarcada na janela (o resumo da revisão diz "Modo: completo — troca pedida"). Sem recibo, o padrão é completo. `/completo` não se combina com `/so-servico` nem com `/check` (saída `2`). Numa máquina só serviço, `/sem-widbar` e `/sem-autostart` são ignorados (não há app para eles), mas `/sem-servico` sem `/completo` é recusado com saída `2`, porque instalaria nada.

`/so-servico` não se combina com `/sem-servico`, `/sem-widbar` nem `/sem-autostart` (saída `2`): esses pedidos contradizem o modo. `/config` e `/sem-sensores` valem. Em `/check`, a instalação só serviço não exige a chave `nexobar:` (o item diz "não se aplica").

## Instalação silenciosa e conferência

```text
NexoBar-Setup-x64.exe /silent [/config <servico.json>] [/so-servico | /completo] [/sem-widbar] [/sem-autostart] [/sem-servico] [/sem-sensores] [/log <arquivo>]
NexoBar-Setup-x64.exe /check [/log <arquivo>]
```

`/silent` refaz o fluxo da janela sem interface e sem `MessageBox`; erros (inclusive o de uso, com a opção `/log` antes do erro) vão para o console de origem e para `/log`. O EXE é um programa de janela: o PowerShell e o cmd **não o aguardam** nem preenchem o código de saída quando ele é chamado direto. Use `$p = Start-Process -Wait -PassThru .\NexoBar-Setup-x64.exe -ArgumentList '/silent'; $p.ExitCode` (no cmd, `start /wait NexoBar-Setup-x64.exe /silent` e `%ERRORLEVEL%`); a saída no console só aparece quando o processo foi iniciado de um console, então prefira `/log`. Sem opção, vale o que a janela mostra: instalação nova liga faixa, WidBar e companion, o atalho de inicialização do app e o serviço; em atualização, as preferências de exibição e o atalho de inicialização existentes são mantidos (o arquivo de preferências só é regravado quando um valor muda).

| Opção | Efeito |
|---|---|
| `/config <arquivo>` | Copia o JSON (objeto com `"v": 1`, até 1 MiB) para `servico.json` **somente se ele não existe**; nunca sobrescreve. Sem esta opção, o próprio serviço grava os padrões na primeira partida (máquina 5 s, IA 5 min, retenção 14 dias, publicar ligado). A pasta é `NEXOBAR_CONFIG` ou `%USERPROFILE%\.config\nexobar`. |
| `/so-servico` | Instala só o serviço de telemetria (veja [Modos](#modos-completo-e-só-o-serviço-n2)): sem app, atalhos, chave do protocolo, preferências nem companion. Não se combina com `/sem-servico`, `/sem-widbar` e `/sem-autostart`. |
| `/completo` | Instala o aplicativo completo. É o padrão sem recibo; numa máquina com recibo só serviço, é o pedido explícito de trocar o modo. Não se combina com `/so-servico` nem com `/check`. |
| `/sem-widbar` | Não instala o companion e grava `WidgetEnabled: false`. |
| `/sem-autostart` | Remove (ou não cria) o atalho de inicialização do **app** em Startup. Não mexe na tarefa do serviço. |
| `/sem-servico` | Não cria a tarefa; uma existente é só atualizada. |
| `/sem-sensores` | Não instala o serviço de sensores e o driver PawnIO. |
| `/log <arquivo>` | Acrescenta as linhas, com data e hora, ao arquivo. |

Elevação: o certificado em `TrustedPeople` (só com o widget) e o serviço de sensores precisam de administrador. Já elevado, o EXE os executa no próprio processo; senão, abre o UAC, que o usuário aprova uma vez (sem resposta em 5 min, o item fica pendente). Qualquer falha ao abrir o UAC (recusado, sessão SSH, sem desktop) deixa o item pendente, nunca derruba a instalação. O `/silent` só pede administrador para os sensores quando o serviço `NexoBarSensors` não está rodando ou os arquivos em Arquivos de Programas diferem do manifesto.

Setup **elevado** não reabre o NexoBar (ele herdaria o token de administrador, e tudo o que ele abre): o log pede para abri-lo pelo menu Iniciar.

Códigos de saída de `/silent`: `0` tudo instalado e o serviço gravando arquivos novos (espera até 30 s); `1` falha antes ou durante a instalação do app, ou plano recusado (downgrade, recibo desconhecido); `2` argumento inválido; `4` app instalado com pendências (companion, certificado, sensores ou serviço), listadas no log. `3010` não é usado: nenhum passo exige reinício. `/check` só lê e sai `0` ou `1`.

`/check` confere, sem executar `nexobar estado` (a sonda da trava pode derrubar um serviço que está subindo):

1. recibo: produto, versão e hash do manifesto deste EXE;
2. arquivos da pasta da versão contra o manifesto (inclui `nucleo\`);
3. assinatura `CN=NexoBar` nos dois `.exe` do núcleo;
4. chave `nexobar:` apontando para o `NexoBar.exe` desta versão (não se aplica ao modo só serviço);
5. tarefa **NexoBar Telemetria** existente, habilitada e com a ação `versions\<v>\nucleo\nexobar-telemetria.exe servico`, e nenhuma tarefa **NexoBar Serviço** da versão anterior sobrando;
6. `estado.json`: `pid` vivo e com essa imagem, `produtor` `nexobar/<v> (windows)`, `ultimo_tique` com no máximo 3 × `maquina_s` (2 a 15, padrão 5; no mínimo 10 s);
7. `atual.json` gravado dentro da mesma janela.

O `/check` e a espera do `/silent` leem a **pasta ativa** do serviço, pela mesma regra do app e do serviço (contrato, seção 4, decisão D4): a pasta privada (`NEXOBAR_VIVO`; com `TELEMETRIA_DIR`, `<TELEMETRIA_DIR>-vivo`; senão `%LOCALAPPDATA%\NexoBar\vivo`) quando o `servico.json` diz `"publicar": false`, a canônica nos outros casos. Com o `servico.json` ausente ou ilegível, vale o `estado.json` válido que o serviço grava na pasta ativa (o de `ultimo_tique` maior, se houver dois). O detalhe dos itens `serviço` e `telemetria` informa a pasta lida. `pedidos/` e `ia.<cliente>.lock` ficam na pasta ativa; `servico.lock` e `logs/` ficam na canônica.

As pastas de telemetria e de configuração seguem `TELEMETRIA_DIR`, `NEXOBAR_CONFIG` (e `NEXOBAR_VIVO` para a privada) e, sem elas, `%USERPROFILE%\.local\state\telemetria` e `%USERPROFILE%\.config\nexobar`.

Teste isolado: `NEXOBAR_SETUP_DIR=<pasta>` move a raiz, as preferências, os atalhos e a chave `nexobar:` (um arquivo) para a pasta e **força desligados** o companion (Store, MSIX e certificado), o serviço de sensores (Program Files, `sc.exe`, PawnIO) e a tarefa do serviço, com ou sem as opções `/sem-*`. Nada toca o `%LOCALAPPDATA%`, o registro, o Agendador, a Store nem o driver reais. Use também `TELEMETRIA_DIR` e `NEXOBAR_CONFIG` para o `servico.json` e a telemetria.

**Protocolo `nexobar:`.** O instalador grava em `HKCU\Software\Classes\nexobar` o protocolo que aponta para o `NexoBar.exe` instalado, e preserva a chave quando ela pertence a outro aplicativo. O app instalado corrige o caminho ao subir, se a chave aponta para outra versão do NexoBar. Limite: a operação que remove a chave existe, mas o instalador ainda não tem fluxo de desinstalação que a chame. É a primeira chave de registro do NexoBar. O portátil não grava registro. Veja [linha de comando e protocolo](../README.md#linha-de-comando-e-protocolo).

WidBar é um produto separado, identificado pela [página oficial na Microsoft Store](https://apps.microsoft.com/detail/9PKLDNM83TP9). O instalador apresenta a página/termos antes da confirmação. Reutiliza o host compatível; se necessário, usa `winget` já existente com ID exato, fonte `msstore` e `--no-upgrade`. Sem winget, abre a Store e permite retomar. Um companion ausente ou mais antigo que o do pacote é trabalho pendente: toda nova execução do instalador o retoma, mesmo com o aplicativo já instalado nesta versão (a revisão mostra "Companion WidBar ausente ou desatualizado"). Resultado de processo não prova instalação: o pacote é consultado novamente. O instalador não inicia login nem aceita termos automaticamente.

O companion é instalado pelo `PackageManager.AddPackageAsync` com `ForceTargetApplicationShutdown` e `ForceApplicationShutdown`, que fecham o companion em uso. Se o WidBar ainda prender o pacote, o instalador fecha somente os processos do WidBar oficial e do companion, repete a atualização uma vez e reabre o WidBar. A instalação do aplicativo permanece válida se Store, confiança ou companion ficarem pendentes. Ao concluir, abra WidBar e adicione/arraste **NexoBar** pelo catálogo. Não há posicionamento automático: configurações privadas do host não são alteradas.

## Integridade e confiança

O manifesto e o ZIP são recursos internos do EXE, cobertos pela assinatura final do executável. Cada arquivo é conferido por tamanho/SHA256; caminhos absolutos, traversal, ADS, links, reparse points e duplicatas sem distinção de caixa são recusados. A assinatura CMS do MSIX é verificada e `WinVerifyTrust` com `WTD_HASH_ONLY_FLAG` comprova o digest via SIP separadamente da verificação normal de confiança. Uma falha de cadeia nunca é aceita como prova de integridade.

O certificado `CN=NexoBar` é autoassinado, de assinatura de código e vale 10 anos (versionado em `windows/setup/publisher.cer`, somente a parte pública; a chave privada fica no cofre do mantenedor). O MSIX leva carimbo de tempo RFC 3161, então a assinatura continua válida depois que o certificado vence. Se o certificado não for confiável, a tela de revisão mostra subject, validade e SHA256 do certificado, e **Instalar** é a autorização: não há segunda caixa de diálogo, só o UAC. A autorização permite importar **somente o certificado público DER incorporado** em `LocalMachine/TrustedPeople`, após UAC. O helper revalida payload, identidade, assinatura e certificado; não recebe caminhos, certificados ou destinos arbitrários. Não importa PFX/chaves, não copia o aplicativo e não altera preferências/Store sob outra identidade. Cancelamento mantém o companion pendente. A política local pode impedir a instalação; o instalador não muda essa política.

APIs documentadas: [WINTRUST_DATA](https://learn.microsoft.com/windows/win32/api/wintrust/ns-wintrust-wintrust_data), [AddPackageAsync](https://learn.microsoft.com/uwp/api/windows.management.deployment.packagemanager.addpackageasync). As verificações criptográficas usam somente o cache local de revogação, sem prometer verificação online de revogação.

## Compilar

Desenvolvimento exige Windows x64, PowerShell 7, SDK .NET 10 e acesso ao NuGet. Gere primeiro o portátil 0.7.5 e o companion MSIX 0.7.5.x assinado com `windows/widbar/sign.ps1` (certificado e carimbo de tempo; veja o [README do companion](../widbar/README.md#assinar)). A identidade exigida é `NexoBar.Widget`, publisher `CN=NexoBar`, arquitetura x64.

```powershell
pwsh -NoProfile -File windows/scripts/build-nucleo.ps1 `
  -OutputDirectory C:/build/nucleo `
  -CertificateThumbprint <thumbprint do certificado CN=NexoBar em Cert:\CurrentUser\My>
pwsh -NoProfile -File windows/setup/build.ps1 `
  -PortableDirectory C:/build/portable/publish `
  -NucleoDirectory C:/build/nucleo `
  -SignedCompanion C:/build/NexoBar-WidBar-x64-0.7.5-signed.msix `
  -PawnIODirectory C:/build/pawnio `
  -ArtifactsDirectory C:/build/setup
```

`build-nucleo.ps1` exige `cargo` (rustup; a toolchain vem de `rust-toolchain.toml`) e `signtool.exe` x64. Compila com `--locked`, CRT estática (`+crt-static`) e `NEXOBAR_VERSAO=0.7.5`, troca o subsistema da cópia `nexobar-telemetria.exe` para WINDOWS **antes** de assinar, recusa dependência de `VCRUNTIME140`/`MSVCP140`/`api-ms-win-crt`, roda um passo do serviço sintético em pastas temporárias em cada `.exe` e assina com o certificado indicado (o thumbprint nunca é um padrão do repositório). `setup/build.ps1 -NucleoDirectory` recusa `.exe` sem a assinatura do mesmo certificado do companion e roda o mesmo teste de fumaça.

**Serviço de sensores em Rust (opcional, desligado por padrão).** Sem `-SensoresRustDirectory`, o build publica o `NexoBar.Sensors` em .NET com o LibreHardwareMonitor, como antes. Com a opção, a pasta `sensors/` recebe o `nexobar-sensores-cpu` no lugar dele, com o mesmo nome (`NexoBar.Sensors.exe`), o mesmo serviço, o mesmo pipe `NexoBar.Sensors.v1`, a mesma ACL (leitura para usuários autenticados) e o mesmo protocolo. O `SensorInstaller` não muda. O serviço Rust lê a CPU pelo driver PawnIO, só por IOCTL, com os módulos `IntelMSR.bin` e `AMDFamily17.bin` conferidos pelo SHA-256 fixado em `crates/nexobar-sensores-cpu/src/modulos.rs`, e os discos por `IOCTL_STORAGE_QUERY_PROPERTY`. Não importa bibliotecas de rede. Monte a pasta assim:

```powershell
pwsh -NoProfile -File windows/scripts/extrair-modulos-pawnio.ps1 -LibreHardwareMonitorLib <LibreHardwareMonitorLib.dll 0.9.6> -OutputDirectory C:/build/modulos
# Copie para C:/build/modulos o COPYING (LGPL-2.1) de https://github.com/namazso/PawnIO.Modules.
pwsh -NoProfile -File windows/scripts/build-sensores-cpu.ps1 -OutputDirectory C:/build/sensores-rust `
  -ModulosDirectory C:/build/modulos -CertificateThumbprint <thumbprint do certificado CN=NexoBar>
# Acrescente ao build.ps1: -SensoresRustDirectory C:/build/sensores-rust
```

O `build.ps1` recusa o `.exe` com assinatura inválida, sem carimbo de tempo, de outro certificado que o do companion, com CRT dinâmica ou com DLL de rede, e recusa módulo com outro SHA-256. Ele também roda a fumaça do `--once` numa cópia sem os módulos (saída `3`). As conferências de CRT, rede e fumaça ficam em `windows/scripts/portao-sensores-rust.ps1`, a mesma porta do `build-sensores-cpu.ps1`. Para diagnóstico, `NexoBar.Sensors.exe --once` imprime uma amostra do pipe com os privilégios de quem chama (saída `0` com a CPU, `3` sem ela) e `--bruto` imprime os registradores lidos. Sem elevação, a CPU sai indisponível com `CpuStatus` "leitor sem elevação". Pendente de validação com administrador: leitura igual à do LibreHardwareMonitor (±1 °C por 1 h), escrita no pipe recusada com o serviço instalado e instalação pelo setup. A remoção do serviço não existe em nenhuma das variantes: o instalador não tem fluxo de desinstalação.

`-PublicCertificate` assume `windows/setup/publisher.cer`. Deve ser público DER e coincidir com o signatário. O build recusa MSIX sem carimbo de tempo. `-PawnIODirectory` precisa de `PawnIO_setup.exe` 2.2.0 (SHA256 `1f519a22…3032`), `COPYING.txt` e `README-PawnIO.txt`. O build recusa MSIX não assinado/confiável no ambiente de build e material privado; inclui app/runtime, documentação e licenças, excluindo harnesses, fonte, PDBs, caches, relatórios e scripts de diagnóstico. Gera `publish/NexoBar-Setup-x64.exe`, `build-result.json` e a verificação do recurso incorporado. A assinatura do EXE é etapa de distribuição separada, obrigatória antes da entrega final. O script não instala nem publica nada.

Um build de desenvolvimento sem `SetupPayloadDirectory` compila e mostra erro claro de recurso ausente; não instala arquivos fictícios. Os modos `--verify-embedded-payload` e `--verify-package <arquivo.msix>` são somente leitura e retornam JSON/exit code quando a saída é redirecionada.

```powershell
dotnet run --project windows/setup/tests/NexoBar.Setup.Tests.csproj -c Release `
  --artifacts-path C:/build/setup-tests -- C:/build/setup-fixtures
```

Acrescente `--tarefa-real` para exercitar o Agendador de Tarefas de verdade com uma tarefa descartável (nome único, apagada no fim, sem elevação) e `--nucleo <pasta>` para provar que `StopService` encerra só o serviço da raiz testada. Sem as opções, o Agendador não é tocado. Acrescente `--tarefa-negada <nome>` para provar, com o token padrão, o que o setup vê numa tarefa registrada por um processo elevado: a tarefa já deve existir, registrada como a 0.7.4 fazia (dono Administradores, sem descritor explícito) e apontando para `<pasta de fixtures>\denied-root\versions\0.7.4\nucleo\nexobar-servico.exe`; o teste roda a partir de uma tarefa agendada interativa com `RunLevel Limited` (um `ssh` de administrador tem token elevado e falha na primeira conferência). Ele confere que a leitura vale como do usuário, que a recusa vira `TaskAccessDeniedException` na remoção e na atualização, que o helper sem administrador não remove nada e que parar a tarefa continua permitido.

A versão 0.7.5 atualiza a 0.7.4, a 0.7.3, a 0.7.2, a 0.7.1 e a 0.7.0, e recusa downgrade. A instalação física é uma verificação separada das fixtures.

O harness utiliza diretórios exclusivos e serviços injetáveis. Store, MSIX, certificados e atalhos Windows são simulados; a transação e as gravações em arquivos são reais somente dentro do diretório de fixtures. Cobre hash/ZIP, versões, reuso, rollback, cancelamento, pendências, concorrência de preferências e ausência de escrita no Startup. Build e testes não comprovam instalação física, UAC, Store, aparência WPF ou descoberta no WidBar; essas verificações exigem execução nativa separada e autorização explícita. A gravação real da chave `nexobar:` e a abertura pelo shell também ficam para a verificação física.
