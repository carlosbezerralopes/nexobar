# Compilar e diagnosticar o NexoBar

Execute os comandos na raiz do código-fonte. Os builds usam diretórios temporários contextualizados, não instalam o aplicativo nem publicam arquivos.

## macOS

Requisitos: macOS 14+, Xcode (toolchain Swift 6 e `appintentsmetadataprocessor`; as Command Line Tools sozinhas não bastam) e PowerShell 7. O pacote padrão usa a arquitetura do host; o preview distribuível atual é arm64.

```powershell
pwsh -NoProfile -File scripts/build.ps1
```

O script executa os testes Swift, compila release, monta `NexoBar.app` com a extensão do [widget dos workers](WORKERS-WIDGET.md) em `Contents/PlugIns`, gera o `Metadata.appintents` da extensão (compila o widget com `swiftc` e roda o `appintentsmetadataprocessor` do Xcode; sem ele o "Editar widget" não mostra a escolha das máquinas, e o build falha; confere os dois intents, `WorkersWidgetIntent` e `UsersWidgetIntent`), aplica assinatura local e verifica o bundle antes de gerar `dist/NexoBar-macOS-preview.zip`. Essa assinatura não equivale a notarização Apple. Build e bundle ficam fora de pastas sincronizadas para evitar metadados do File Provider que invalidam a assinatura. O backend nativo do SwiftPM é uma contingência do toolchain atual.

Opções de `NexoBar.app/Contents/MacOS/NexoBar`:

| Opção | Efeito |
|---|---|
| `--settings` | Abre a personalização. |
| `--data-directory <pasta>` | Isola preferências e estado para testes. |
| `--diagnose` | Diagnostica sensores. |
| `--diagnose-ai` | Mostra disponibilidade, janelas e antiguidade, sem credenciais ou valores de cotas. |
| `--diagnose-claude` | Executa a consulta real temporária; retorna resultado sanitizado, percentuais/resets, duração e contagem de processos próprios após encerramento. Requer sessão existente e pasta configurada. |
| `--capture-window <arquivo.png>` | Produz render do próprio aplicativo para revisão. |
| `--capture-detail cpu` | Seleciona o detalhe para captura. |
| `--capture-delay 45` | Aguarda leituras antes da captura. |

Nenhuma opção de diagnóstico concede trust ou realiza login. Capturas podem conter leituras reais: revise o conteúdo antes de compartilhar.

## Windows

Requisitos de compilação: PowerShell 7, .NET SDK 10 e acesso ao NuGet oficial.

```powershell
pwsh -NoProfile -File windows/scripts/build.ps1
```

O build executa os testes do núcleo e de pipe, compila WPF e publica `win-x64 --self-contained` em `dist/NexoBar-Windows-x64-preview.zip` por padrão; `-OutputZip` permite um nome versionado, como `NexoBar-Windows-x64-0.7.5-preview.zip`. O harness sintético ConPTY só é executado em Windows. Compilação cruzada não valida interface, sensores, CLIs autenticadas ou ciclo de processos no Windows.

O ZIP inclui app portátil para faixa/bandeja e kit-fonte WidBar. O construtor do companion restaura e localiza as ferramentas Windows do NuGet para gerar o MSIX; assinatura e implantação são etapas separadas. Visual Studio e Windows SDK completos não foram necessários no build nativo verificado. Veja [compilar WidBar](../windows/widbar/README.md#compilar).

Com os slots do WidBar (14/12/2026, Windows 11 x64, .NET SDK 10), passaram 482 checks do núcleo, 168 de ponte, instância e frames, 83 de ConPTY sintético e 108 do instalador. Rode-os por `dotnet run --project windows/tests/NexoBar.Core.Tests.csproj -c Release -- <pasta temporária existente>` e `dotnet run --project windows/widbar/tests/Bridge.Tests.csproj -c Release`. O build do app, do MSIX e do instalador, e a validação visual da janela e do host, são etapas separadas. Na validação anterior 0.5, em Windows 11 x64, .NET SDK 10.0.402, passaram 226 checks de núcleo, 60 de ponte/configuração/vetores e 63 de ConPTY com processos sintéticos. O WPF 0.5 foi publicado localmente e empacotado em ZIP; WinUI/XAML e MSIX 0.5 compilaram, a assinatura de teste foi verificada e o companion foi instalado. O preset 2+3 foi aplicado com cinco IDs e largura preservada; o host reabriu em execução e as opções de largura herdada/própria foram exercitadas. Taskbar real, rotação, cliques e auditoria final de distribuição são etapas separadas. O diagnóstico leu CPU/RAM reais; consultas nativas Codex e Kiro retornaram uma janela cada. Claude interrompeu em setup/trust e Copilot estava ausente. Veja a [matriz Windows](../windows/docs/VALIDATION.md).

O [instalador Windows](../windows/setup/README.md#compilar) tem build separado que incorpora o portátil, o companion assinado e, quando necessário, o certificado público. Produz `publish/NexoBar-Setup-x64.exe`, autocontido e de arquivo único; não exige ferramentas de desenvolvimento no destino. Autostart é opt-in. Na versão 0.5 passaram 81 checks, build e verificação de integridade/confiança do payload; o candidato foi assinado e verificado com SignTool. A UI abriu, preservou as opções existentes e bloqueou a revisão com o NexoBar em execução. A instalação física 0.5 foi confirmada no [registro nativo](../windows/docs/INSTALLATION-VALIDATION.md); a 0.6 tem validação separada. A assinatura local de teste não comprova reputação pública do preview. Esses resultados anteriores não comprovam build, UI ou instalação da 0.6; os recursos e limites atuais estão na [matriz 0.6](../windows/docs/PARITY-0.6.md).

**Dois modos de instalação.** O instalador instala o aplicativo completo (faixa, bandeja, WidBar e o serviço de telemetria) ou só o serviço: `NexoBar-Setup-x64.exe /silent /so-servico`, ou a caixa "Instalar só o serviço de telemetria" na janela. O modo só serviço grava só `versions\<v>\nucleo\` e a tarefa "NexoBar Telemetria"; não cria atalhos, chave do protocolo, preferências nem companion, e não fecha o aplicativo aberto. Ele recusa uma instalação completa já existente. O serviço da versão anterior (tarefa "NexoBar Serviço", `nexobar-servico.exe`) é migrado e removido. Veja [windows/setup/README.md](../windows/setup/README.md). A prova do harness (`windows/setup/tests`) roda só em Windows: `dotnet run --project windows/setup/tests/NexoBar.Setup.Tests.csproj -c Release -- <pasta temporária>`.

Linha de comando, protocolo `nexobar:` e clique do WidBar estão em [linha de comando e protocolo](../windows/README.md#linha-de-comando-e-protocolo). Para assinar o companion, use a mesma `-ArtifactsDirectory` em `windows/widbar/build.ps1` e em `windows/widbar/sign.ps1`; veja [Assinar](../windows/widbar/README.md#assinar). O build cria a pasta de fixtures do core sozinho.

Após extrair no Windows, `pwsh -NoProfile -File smoke-windows.ps1 -OpenUI` diagnostica sensores e abre a GUI com preferências isoladas. `-TestConPty` executa clientes sintéticos; a consulta real `-QueryClaude` é opt-in e exige `-ClaudeFolder` já confiável. Leia os [parâmetros e verificações completas](../windows/README.md#compilar-e-verificar) antes da execução. O smoke padrão não consulta Claude.

## Núcleo Rust (workspace)

O workspace Cargo fica na raiz. Os crates `nexobar-contrato`, `nexobar-armazem` e `nexobar-motor` formam o serviço de telemetria do [contrato](SERVICO-TELEMETRIA.md); o binário `nexobar` (`crates/nexobar`) o executa. O crate `nexobar-remotos` é o módulo de remotos da seção 9 do contrato: uma thread por máquina da chave `remotos` do `servico.json`, que lê o `atual.json` dela pelo `ssh` do sistema e grava `remotos/<nome>.json`, o estado e o histórico. Ele ainda não está ligado ao `nexobar servico`. O binário `nexobar` tem estes comandos:

- `servico`: o serviço de telemetria. Com `--sintetico`, usa sensores e provedores fictícios. Sem ele, usa os sensores e os clientes de IA reais no Windows, no Linux e no macOS; em outro sistema recusa (código 2). Cada sistema usa os sensores do seu crate, que só compilam nele: `SensoresWindows` (PDH, D3DKMT, NVML, IOCTL de disco), `SensoresLinux` (`/proc`, `/sys`, `statvfs`, NVML) e `SensoresMacos` (AppleSMC, IOReport, IOKit, Metal, mach).
- `--linha`, `--conky` e `--json`: leitores que só leem `atual.json`. Sem arquivo válido e fresco, mostram `indisponível`; nunca medem o hardware.
- `estado`: situação do serviço (pela trava `servico.lock`) e o resumo de `estado.json` (da pasta que o `servico.json` indica).
- `config get [chave]` e `config set <chave> <valor>`: as chaves do menu (`publicar`, `maquina_s`, `ia_s`, `retencao_dias`, `historico_s` e `provedores.<cliente>`). `remotos` e `acordar` ficam de fora: só o `~/.agents` os grava.
- `pedir <claude|codex|kiro|antigravity|copilot|todos>`: cria o pedido de consulta em `pedidos/`.
- `central [--config <arquivo>] [--uma-vez]`: o modo central (crate `nexobar-central`), que roda no NAS. Ele busca a telemetria das máquinas pelo perfil SSH `telemetria` e serve uma API HTTP só de leitura. Só Unix: no Windows o subcomando sai com código 2 e o `nexobar.exe` não inclui o crate. Contrato, configuração e API: [seção 11 do contrato](SERVICO-TELEMETRIA.md#11-modo-central-nas).

O `--linha` e o `--conky` seguem o `telemetria.sh` para a mesma leitura, com as larguras em bytes do bash. Diferenças: valor ausente vira `—` (o script imprimia vazio ou `null`), e `--json` devolve o `atual.json` como está, sem medir o hardware de novo (o `telemetria.sh --json` mede). Para comparar a sombra com o coletor antigo, `python3 scripts/sombra-telemetria.py --nova <pasta> --antiga <pasta> --saida <pasta>` grava um relatório Markdown (ver o cabeçalho do script). A sombra roda o serviço novo com a IA desligada, então ela não compara o `ia.json`; `--com-ia` o inclui. Em build de release, defina `NEXOBAR_VERSAO` (por exemplo `NEXOBAR_VERSAO=0.8.0 cargo build --release`) para o `produtor` levar a versão do app; sem ela, vale `0.0.0`.

O crate `nexobar-pty` abre o `/usage` do Claude Code num terminal temporário: no Windows, ConPTY com o processo suspenso num Job que mata a árvore ao fechar (porta de `windows/app/ClaudeConPty.cs`); no Unix (Linux e macOS), pty do sistema (`posix_openpt`) com o cliente em sessão e grupo próprios, `SIGKILL` ao grupo e drenagem por `poll` (unidade R2c). Ele só envia o pedido fixo `/usage`. O teste `cargo test -p nexobar-pty --test ciclo` porta o `windows/native-tests`: clientes e descendentes sintéticos, descoberta do `claude.exe`, contagem de handles, 50 consultas sem órfão e um provedor de teste do motor. Nenhum cliente de IA real roda nele. Fora do Windows, ele sai com SKIP. O `cargo test -p nexobar-pty --test ciclo_unix` faz o mesmo ciclo no Linux e no macOS (modos success, trust, login, setup, timeout, cancel, shutdown, excess, root-exit, startup-failure e 50 consultas sem órfão, conferidos pelo `ps`); no Windows ele sai com SKIP.

O crate `nexobar-sensores-cpu` é o serviço elevado `NexoBarSensors` em Rust (R7), alternativa opcional ao `NexoBar.Sensors` em .NET: lê a temperatura da CPU pelo driver PawnIO (só IOCTL) e a dos discos pelo `IOCTL_STORAGE_QUERY_PROPERTY` do `nexobar-sensores`, e publica a amostra no pipe `NexoBar.Sensors.v1`, com o mesmo protocolo e a mesma ACL. Só o Windows o executa: nos outros sistemas o binário sai com 2 e só compilam os módulos puros (`amostra`, `modulos`, `registradores`), que o `cargo test -p nexobar-sensores-cpu` roda em qualquer sistema. Os testes do pipe e do serviço rodam só no Windows, sem elevação, com nomes de pipe de teste únicos. O build e a montagem do `.exe` estão em [compilar o instalador](../windows/setup/README.md#compilar) (`-SensoresRustDirectory`, desligado por padrão).

Requisitos: `rustup` e Python 3 (`python3` ou `python`) para o conferidor do contrato. A raiz fixa a toolchain em `rust-toolchain.toml`; o `rustup` a instala sozinho. No Windows, o linker MSVC vem do Visual Studio 2022 Build Tools (carga de trabalho C++ e Windows SDK).

```powershell
cargo build --locked
cargo xtask conferir
```

`cargo xtask conferir` roda, nesta ordem e parando na primeira falha: `cargo fmt --all --check`, `clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo deny check` e `python3 scripts/conferir-telemetria.py --teste`. Ele precisa do `cargo-deny` instalado (`cargo install cargo-deny --locked`) e de rede para atualizar a base de avisos.

`nexobar servico [--uma-vez] [--sintetico]`:

| Opção | Efeito |
|---|---|
| `--uma-vez` | Roda um passo (consultas vencidas, tique, histórico, retenção, `estado.json`) e sai. |
| `--sintetico` | Usa sensores e provedores fictícios. Exige `TELEMETRIA_DIR` e `NEXOBAR_CONFIG` com pastas de teste: sem as duas, o serviço recusa e nada é gravado. Sem `--sintetico`, o serviço lê o hardware real e consulta os clientes de IA ligados no `servico.json`, no Windows, no Linux e no macOS; em outro sistema ele recusa (código 2, nada é gravado). Sem as duas variáveis, o serviço real grava na pasta canônica que os visualizadores leem. |

Códigos de saída: `0` ok, `1` falha de gravação ou de pasta, `2` uso, `3` serviço já em execução (`serviço já em execução (pid N)`). Para conferir o que o serviço grava, use pastas novas e rode o conferidor do contrato:

```powershell
$env:TELEMETRIA_DIR = "<pasta de teste>/tel"
$env:NEXOBAR_CONFIG = "<pasta de teste>/cfg"
cargo run --locked -p nexobar -- servico --uma-vez --sintetico
python3 scripts/conferir-telemetria.py --pasta $env:TELEMETRIA_DIR --config "$env:NEXOBAR_CONFIG/servico.json"
```

Teste que roda o serviço sem `--sintetico` grava antes um `servico.json` de teste com os cinco provedores (`claude`, `codex`, `kiro`, `antigravity`, `copilot`) em `false`: o padrão liga quatro deles e abriria os clientes de IA reais. O teste do binário (`crates/nexobar/tests/servico.rs`) também aponta `HOME` para a pasta de teste. Não rode o serviço real sem esse arquivo numa máquina com os clientes instalados.

Deixe o serviço criar `tel` e `cfg`: ele grava `0700` nas pastas e `0600` nos arquivos, e o conferidor exige isso no POSIX. Rode o serviço duas vezes seguidas para ver que a segunda execução, dentro de `proximo`, não consulta de novo.

O crate `nexobar-sensores` traz os sensores do macOS (`SensoresMacos`: AppleSMC, IOReport, IOKit, `IOBlockStorageDriver`, Metal, mach e `sysctl`), porta de `HardwareSensors.swift`, `GPUEnergy.swift`, `MachineMonitor.swift`, `SSDMonitor.swift` e `MacTelemetry.swift`. Todo o `unsafe` fica em `macos::sys`; o resto (chaves do AppleSMC, canais do IOReport, estatísticas do registro, montagem da leitura) é código puro. Compilação cruzada e testes têm três níveis de prova:

- `cargo test -p nexobar-sensores --test macos_decodificacao` roda em qualquer sistema, com os dados de `crates/nexobar-sensores/tests/fixtures/macos` (vetores derivados dos testes do app Swift e das medições de [HARDWARE-NOTICES](HARDWARE-NOTICES.md), não capturas novas; o campo `origem` de cada arquivo diz isso). `cargo run -p nexobar-sensores --example gravar-smc` num Mac grava as trocas reais do AppleSMC no mesmo formato, para trocar a fixture.
- `cargo check` e `cargo clippy -p nexobar-sensores --all-targets --target aarch64-apple-darwin` (e `x86_64-apple-darwin`) conferem tipos, `cfg` e lints. Não conferem símbolos, ligação nem valores.
- `cargo test -p nexobar-sensores --test nativo_macos -- --ignored --nocapture --test-threads=1` roda só num Mac, sem root, e compara a leitura com `sysctl`, `vm_stat`, `ioreg`, `df`, `ps` e, se `NEXOBAR_SWIFT_BIN` apontar para o executável do app, com o `--diagnose` do Swift. `cargo run -p nexobar-sensores --example ler -- <pasta>` grava um `atual.json` para o conferidor do contrato.

No macOS, `nexobar servico` sem `--sintetico` usa `SensoresMacos` (R5c): CPU, memória, GPU, SSD, ventoinhas, temperaturas, os três processos mais ocupados, `claude_sessoes` e `uptime_s`. O nome do host é o nome do computador (`scutil --get ComputerName`, o mesmo do app Swift), com o nome de rede local como reserva. Com `--uma-vez`, o serviço lê uma vez, espera 2 s e lê de novo, porque CPU, SSD e a potência da GPU medem por diferença. O serviço consulta os clientes Claude, Codex, Kiro, Antigravity e Copilot ligados no `servico.json`, como no Windows e no Linux. O `/usage` do Claude roda no pty Unix de `nexobar-pty`, o mesmo do Linux; a consulta real no macOS ainda não foi exercitada. O LaunchAgent `com.nexobar.telemetria` é instalado por `nexobar instalar-servico` (seção abaixo). Para provar no Mac sem tocar na pasta canônica e sem consultar IA, use pastas de teste e desligue os provedores:

```bash
umask 077
t=$(mktemp -d) && mkdir -p "$t/tel" "$t/cfg"
printf '%s\n' '{"v":1,"provedores":{"claude":false,"codex":false,"kiro":false,"antigravity":false,"copilot":false}}' > "$t/cfg/servico.json"
TELEMETRIA_DIR="$t/tel" NEXOBAR_CONFIG="$t/cfg" cargo run --locked -p nexobar -- servico --uma-vez
python3 scripts/conferir-telemetria.py --pasta "$t/tel" --config "$t/cfg/servico.json"
cargo test --locked -p nexobar --test servico -- --ignored
```

O último comando roda `sem_sintetico_le_o_hardware_real_sem_consultar_ia`, que lê o hardware real e exige `cpu.uso`, `ram`, `ssd.ativo`, `gpu` e `gpus`. `ventoinhas_rpm` deve ser `null` (Mac sem ventoinha) ou uma lista de números. Nenhum provedor de IA abre nesse teste.

### Modo central (NAS)

O build da imagem do NAS usa o perfil `central` da raiz: `release` com `panic = "abort"`, LTO, uma unidade de código e símbolos removidos.

```bash
cargo build --locked --profile central -p nexobar        # target/central/nexobar
cargo build --locked --profile central -p nexobar --target x86_64-unknown-linux-musl   # binário estático da imagem: fase N5, ainda não compilado
```

O `panic = "abort"` fica só nesse perfil. O `release` das máquinas mantém o unwind, porque o motor isola os provedores de IA com `catch_unwind` (`nexobar-motor`, `consultar`, `atividade` e `sessoes`); com abort, o panic de um parser derrubaria o serviço inteiro da máquina. O `nexobar central` instala ainda um gancho de panic que aborta o processo, então a regra "panic derruba o processo e o container reinicia" vale em qualquer perfil. O Cargo ignora o `panic` nos alvos de teste.

Os testes do central (`cargo test -p nexobar-central`) não abrem SSH nem rede fora do `127.0.0.1`. Eles são só Unix: no Windows o crate apenas compila (coberto pelo `cargo clippy --workspace`), e os testes de integração, de `config`, de `ssh` e da gravação do lote não rodam. Eles usam quatro binários do próprio crate: `nexobar-central-ssh-falso` (os verbos `atual`, `lote`, `confirmar` e `-O exit`, com máquina desligada, lenta e `confirmar` que cai), `nexobar-central-rsync-falso` e `nexobar-central-teste` (o `nexobar central` para os testes de processo: `--uma-vez`, configuração inválida e o cão de guarda saindo com 70). O teste `lote_com_o_rsync_do_sistema` usa o `rsync` 3.x do `PATH` atrás do `ssh` falso; sem ele, imprime `PULADO`. O prazo curto do cão de guarda e o laço travado de propósito só existem no binário `nexobar-central-teste`, que lê `NEXOBAR_CENTRAL_TESTE_GUARDA_MS` e `NEXOBAR_CENTRAL_TESTE_TRAVAR` e chama `nexobar_central::executar_com`. O `nexobar central` de produção (`executar`) nunca lê essas variáveis; o teste `producao_nao_le_as_variaveis_de_teste` o prova com o binário auxiliar `nexobar-central-producao`. O `rsync` falso respeita `--max-size`, `--include-from=-` e `--exclude=*`, e o `ssh` falso lista a caixa de saída no verbo `lote`.

O crate `nexobar-remotos` ganhou o módulo `unico` (comando curto com prazo, teto de saída e batida por fatia), que o central usa no `ssh` e no `rsync`.

Regras do workspace:

- `Cargo.lock` é versionado. Use `--locked` em toda compilação e teste.
- Código novo fica sem `unsafe`. O lint `unsafe_code` é `deny`. Um módulo `sys` que precise de FFI declara o próprio `allow` e documenta a razão.
- Crates puros declaram `#![forbid(unsafe_code)]` na raiz.
- `deny.toml` aceita só as licenças listadas. Licença GPL fica fora da política.

## Preferências e interação

No Mac, a barra do Antigravity mostra o percentual usado das janelas retornadas por `agy --print /usage`. O layout de duas linhas se aplica quando há exatamente duas janelas. Ative **Mostrar tempo até renovar** para ver a contagem regressiva nas janelas que trazem uma data de renovação. O detalhe mostra a data fornecida pela CLI.

| Plataforma | Preferências |
|---|---|
| macOS | `~/Library/Application Support/NexoBar/indicators.json` e `appearance.json`. |
| Windows | `%LOCALAPPDATA%\NexoBar\indicators.json`. |

As gravações são atômicas. `--data-directory` permite separar testes do uso normal, incluindo pastas das CLIs. Fechar a janela de configuração mantém a coleta; **Sair** encerra o aplicativo.

No Mac, o clique esquerdo abre o detalhe do indicador e o direito abre as opções. As setas alteram a ordem dentro do grupo NexoBar. Os estilos Sistema, Instrumentos, Contorno, Preenchido e Siglas são selecionáveis; a atualização preserva preferências. Nomes e ordem padrão seguem o Windows: CPU · GPU · SSD · RAM, depois Claude · Codex · Kiro; o botão ↺ ao lado do nome alterna entre o nome curto e o do hardware (modelo da CPU/GPU/SSD) ou restaura o nome oficial. Temperaturas são opções filhas de CPU/GPU/SSD, sem ícone extra; o SSD tem ainda leitura/escrita e espaço livre, que começam desligados para a barra caber ao lado do notch (orçamento de 480 pt). Mostrar o tempo até renovar é opcional e independe dos nomes. O plano do Claude, lido do cabeçalho da mesma sessão `/usage` ("Opus 5.5 · Claude Max"), aparece ao lado do ícone (opção "Mostrar plano"); sem cabeçalho, nada é mostrado. Na barra a temperatura aparece como "67°"; o detalhe mantém °C. Preferências salvas antes do indicador de SSD migram uma vez: "Memória" vira "RAM" e a ordem padrão antiga passa à nova; nomes e ordens personalizados ficam como estavam, e os indicadores novos (SSD e temperatura do SSD) entram desligados. Numa instalação nova valem os padrões. Todos os indicadores ocultos mantêm acesso às opções; excedentes ficam em **+N**.

**Interação nos monitores**, no macOS, permite cliques no principal ou em todos; a duplicação da barra é controlada pelo sistema. Métricas não ativam o aplicativo; detalhes fecham ao trocar de Space. Essas escolhas não alteram a configuração de ocultação da barra do macOS.

## O que os números significam

| Medição | macOS | Windows |
|---|---|---|
| CPU | Delta de ticks user + system + nice sobre total. | Delta de `GetSystemTimes`. |
| Memória | Páginas ativas + wired + compressor, sobre RAM física; exclui cache inativo e pode diferir do Monitor de Atividade. | Total físico menos disponível de `GlobalMemoryStatusEx`. |
| GPU | Maior percentual publicado pelo driver entre aceleradores; não soma GPUs. | Cada GPU do LibreHardwareMonitor tem leitura e identidade próprias. |
| SSD | Tempo ativo e leitura/escrita pelo delta das estatísticas `IOBlockStorageDriver` do disco interno de estado sólido (o leitor SD interno é ignorado); espaço livre do volume de inicialização em unidades decimais, como o Finder. A atividade aparece a partir da segunda amostra. | Contadores `IOCTL_DISK_PERFORMANCE` por disco físico. |
| Temperatura | Máximo entre sensores válidos CPU/GPU/SSD (NAND); média e quantidade no detalhe. | Somente leituras fornecidas pelo backend e permitidas pelo driver. |

A primeira amostra de CPU é desconhecida. Memória é exibida em GB (base 1.073.741.824 bytes), em uso/total por padrão; percentual é uma opção. Sensores atualizam a cada três segundos. Gráficos mantêm até cinco minutos em RAM e expiram mesmo se o sensor parar de responder. Não há controle de ventoinha, tensão, frequência ou potência.

Os mapas AppleSMC contemplam gerações documentadas, mas somente Apple M5 Pro teve teste físico nesta entrega. Outros chips e Intel exigem validação. Leia [fontes e restrições dos sensores](HARDWARE-NOTICES.md).

Cotas mostram somente janelas informadas pela fonte. Layout horizontal é padrão; duas linhas e tempo restante detalhado são opções. No Windows 0.6, mostrar tempo até a renovação é uma opção independente dos nomes; duas linhas exigem duas janelas reais e uma semanal Codex aparece sozinha. O WidBar tem três slots de até 12 indicadores, em 1 ou 2 linhas, sem páginas nem rotação, e espaço de 0–12 px entre linhas (padrão 4). Altura/largura dependem da taskbar e do host. Um reset vencido não confirma renovação. O aviso opcional exige uma nova leitura que confirme mudança, conforme a política do provedor. Não há associação entre consumo físico da máquina e consumo de uma tarefa de IA.

## Linux (R3a)

- Sensores: `nexobar-sensores` lê `/proc`, `/sys` (hwmon, `block`, `bus/pci`) e `statvfs`, e a NVML por `libloading` (só caminhos absolutos do driver; sem a biblioteca, a GPU NVIDIA some e o resto segue). Os parsers são puros (`procfs`, `disco_linux`), com fixtures sintéticas em `crates/nexobar-sensores/tests/fixtures/linux/`, e rodam em qualquer sistema. O binário não liga a nenhuma biblioteca da NVIDIA em tempo de build, então roda com glibc igual ou posterior à da máquina que o compilou (compile na mais antiga que se queira suportar).
- Prova no Windows: `cargo check --target x86_64-unknown-linux-gnu --workspace --all-targets` e `cargo clippy --target x86_64-unknown-linux-gnu --workspace --all-targets -- -D warnings`. Isso compila; não prova a leitura nativa.
- `nexobar instalar-servico [--modo servico|completo] [--imprimir | --verificar] [--sem-ativar] [--telemetria-dir <pasta>] [--config-dir <pasta>] [--bin-dir <pasta>]` instala o serviço de telemetria da máquina, o **NexoBar Telemetria** (`nexobar-telemetria`). Copia o executável em uso para `<bin-dir>/nexobar-telemetria` (padrão `~/.local/bin`, por arquivo temporário e troca atômica; o serviço aponta para essa cópia e não para a pasta de build), grava a unidade `systemd --user` `nexobar-telemetria.service` em `$XDG_CONFIG_HOME/systemd/user` (padrão `~/.config/systemd/user`) e a ativa (`daemon-reload`, `enable --now`; com binário ou unidade mudados, `enable` sem `--now` e `restart`). `--imprimir` mostra a unidade sem tocar no sistema; `--verificar` sai com 1 se o arquivo falta ou difere, ou se o nome antigo ainda existe. Rodar de novo com o mesmo binário e as mesmas opções não muda nada. Para a sombra do `telemetria.sh`, use `--telemetria-dir` e `--config-dir` com pastas de teste.
- **Modos.** No Linux só existe o modo `servico` (o padrão): binário e unidade, sem app nem barra. `--modo completo` é recusado com saída 2, porque não há app para o Linux. O mesmo comando e as mesmas opções valem no macOS e no Windows (veja abaixo e em [windows/setup/README.md](../windows/setup/README.md)).
- **Pastas herdadas.** Sem `--telemetria-dir` e `--config-dir`, a reinstalação e a migração leem `TELEMETRIA_DIR` e `NEXOBAR_CONFIG` do serviço já instalado (o nome novo; na migração, o antigo) e as repetem na unidade nova, com um aviso. Assim um serviço que roda numa pasta de teste não volta para a pasta real. A origem é o gerenciador: `systemctl --user show` (`FragmentPath`, `DropInPaths` e `Environment`) devolve o ambiente efetivo da unidade carregada, com a unidade vinculada de **outra** pasta de `XDG_CONFIG_HOME` e os drop-ins já somados (a última atribuição vale, e um `Environment=` vazio num drop-in zera a lista); o arquivo da pasta atual só vale quando o gerenciador não conhece o nome, ou não responde (sem `systemd --user` na sessão); nele, `%h` (a home, do `HOME`) e `%%` são resolvidos, e um valor com outro especificador não é herdado. A opção da chamada vence a herança, pasta por pasta; entre os nomes, o novo vence o antigo. `--imprimir`, `--verificar` e a instalação aplicam a mesma regra, e as três só **leem** do gerenciador. No `--imprimir` o aviso vai ao `stderr`, para que o `stdout` seja só a unidade; `--imprimir --para macos` num Linux não herda nada, porque o serviço instalado aqui não diz nada sobre a outra máquina. Um drop-in que muda `TELEMETRIA_DIR` passa a valer também no arquivo da unidade reinstalada.
- **Migração do nome antigo.** A unidade `nexobar.service` (o nome anterior) só é parada, desabilitada e removida **depois** de a nova ser gravada (binário, unidade e, se preciso, `link`) e **antes** de ela ser ativada: as duas rodariam `nexobar servico` e brigariam pelo `servico.lock` (a segunda sai com 3, e a unidade, com `RestartPreventExitStatus=2 3`, não volta). Disco cheio ou falha na cópia ou na gravação deixam o nome antigo intacto, e rodar de novo herda as pastas dele. A telemetria e o `servico.json` não são tocados. **Não há volta automática depois da remoção:** se o `daemon-reload` ou o `enable` do novo falhar nesse ponto, a máquina fica **sem serviço** até a instalação rodar de novo; ela termina o que faltou, porque cada passo é idempotente e o nome antigo já não existe. O mesmo vale no macOS. O `systemd --user` tem um espaço de nomes só por usuário e não separa unidades por `XDG_CONFIG_HOME`: rode a instalação de teste numa máquina sem `nexobar*` (o `scripts/e2e-instalar-servico-linux.sh` recusa rodar se o gerenciador já conhece alguma).
- **Pasta fora do caminho de busca.** O `systemd --user` só procura unidades nas pastas do ambiente com que ele subiu; um `XDG_CONFIG_HOME` diferente na sua sessão não chega a ele, e o `enable` falharia com `Unit file nexobar-telemetria.service does not exist`. A instalação pergunta ao gerenciador vivo (`systemctl --user show --property=UnitPath`). Se a pasta da unidade não está na lista, ela roda `systemctl --user link <arquivo>` antes do `enable`: o `link` cria um symlink para o arquivo em `~/.config/systemd/user` (a pasta que o gerenciador lê). Isso vale também com `--sem-ativar`. Repetir o `link` não muda nada. Se já existe ali um arquivo comum com o mesmo nome, o `systemctl` recusa e a instalação para com o erro dele; nada é sobrescrito. Sem `systemd --user` ativo na sessão (por exemplo, SSH sem sessão de usuário), a instalação falha antes de gravar.
- `nexobar desinstalar-servico [--imprimir] [--bin-dir <pasta>]` desfaz a instalação: para, desabilita e remove os **dois** nomes (`nexobar-telemetria.service` e `nexobar.service`) e o binário instalado; o `disable` também desfaz o symlink do `link`; no fim, um `daemon-reload`. Rodar de novo, ou sem nada instalado, sai com 0. `--imprimir` mostra os passos e não toca no sistema. Rode com o mesmo `XDG_CONFIG_HOME` da instalação, para que o arquivo certo seja removido; a unidade vinculada de outra pasta perde o vínculo, mas o arquivo original, fora de `XDG_CONFIG_HOME`, fica. A telemetria e a configuração (`servico.json`) ficam onde estão.
- **Binário da desinstalação.** Sem `--bin-dir`, ela remove o binário da pasta padrão (`~/.local/bin`) **e** o que o serviço instalado executa: o primeiro item do `ExecStart` da unidade nova (pelo gerenciador, que acha a unidade vinculada de outra pasta; sem ele, pelo arquivo da pasta atual; o `--imprimir` lê só o arquivo), porque o serviço pode ter sido instalado com outro `--bin-dir`. Só sai um arquivo de nome exato `nexobar-telemetria`: o `ExecStart` do nome antigo (o CLI `nexobar` ou uma pasta de build) nunca é removido. Com `--bin-dir`, a opção manda e só o binário dessa pasta sai.
- **Prova.** `scripts/e2e-instalar-servico-linux.sh <nexobar>` roda o ciclo inteiro com `systemd --user` real e pastas de teste: só o serviço sem ativar, migração com o `nexobar.service` de teste parado e removido antes de o novo subir, herança das pastas, reinstalação sem reinício, binário novo com reinício e desinstalação dos dois nomes. A seção 7 cobre a unidade antiga vinculada de outra pasta de XDG, um drop-in em `$XDG_RUNTIME_DIR/systemd/user` que muda o `Environment`, o `--imprimir` e o `--verificar` com a mesma herança e a desinstalação pelo `ExecStart` (sem `--bin-dir`, numa `HOME` de teste). O script recusa rodar (3) se o gerenciador já conhece `nexobar*`, se existe drop-in `nexobar*.service.d` no runtime ou o `~/.local/bin/nexobar-telemetria` real, e aborta (9) se a pasta real de telemetria (`servico.*`, `estado.*`), a configuração real ou esse binário mudarem. O `servico.json` de teste liga nenhum provedor de IA. Os testes de `cargo test -p nexobar` rodam o binário com `HOME` de teste e um `systemctl`, um `launchctl` e um `id` de mentira no `PATH` (registram a chamada e recusam o que não esperam); cobrem os planos, a herança, a desinstalação pelo `ExecStart` e, no macOS, a recusa de root.

## macOS: serviço de telemetria (LaunchAgent)

`nexobar instalar-servico` no macOS grava o LaunchAgent do usuário `com.nexobar.telemetria` em `~/Library/LaunchAgents/com.nexobar.telemetria.plist` (`RunAtLoad`, `KeepAlive`, `ThrottleInterval` 10, log em `~/Library/Logs/nexobar-telemetria.log`) e o carrega com `launchctl enable` e `launchctl bootstrap gui/<uid>`; com binário ou plist mudados, `bootout` antes do `bootstrap`. O `bootstrap` repete até 5 vezes, com 1 s de espera, porque o `launchd` o recusa ("Bootstrap failed: 5") enquanto ainda desmonta o serviço depois do `bootout`. O binário vai para `<bin-dir>/nexobar-telemetria` (padrão `~/.local/bin`). As opções são as do Linux, mais `--app <NexoBar.app>`.

- **Modo `servico` (padrão).** Só o serviço, sem o app nem a barra: o caso de um Mac que só coleta.
- **Modo `completo`.** O mesmo serviço, com o `NexoBar.app` exigido em `--app`, em `~/Applications` ou em `/Applications`. O app continua instalado como hoje (extrair o zip e abrir): este comando não o copia, e o bundle ainda não embute o binário Rust. Sem o app, o modo `completo` recusa e não instala nada.
- **`--imprimir`** mostra o plist (e, com `--para`, o texto de outra plataforma) sem tocar no sistema, em qualquer sistema. **`--verificar`** compara o plist e o binário instalados com o que a chamada geraria e sai com 1 se divergem ou se o rótulo antigo existe.
- **Migração.** O rótulo antigo `com.nexobar.servico` (só existia no contrato; nenhum comando o gravava) é descarregado (`bootout`) e removido só depois de o novo estar gravado (binário e plist) e antes de ele ser carregado: disco cheio ou falha na cópia deixam o antigo intacto. **Não há volta automática depois da remoção:** se o `enable` ou o `bootstrap` do novo falhar nesse ponto, a máquina fica **sem serviço** até a instalação rodar de novo, que termina o que faltou. **Desinstalar** (`desinstalar-servico`) remove os dois rótulos e o binário: o da pasta padrão e o do primeiro item de `ProgramArguments` do plist instalado, só se o arquivo se chama `nexobar-telemetria`; com `--bin-dir`, só o dessa pasta.
- **Pastas herdadas.** No macOS a herança de `TELEMETRIA_DIR` e `NEXOBAR_CONFIG` vem do plist instalado (o novo; na migração, o antigo), e as três ações (`--imprimir`, `--verificar` e a instalação) usam a mesma regra, com o aviso no `stderr` do `--imprimir`.
- **Sem root.** `instalar-servico` e `desinstalar-servico` recusam rodar como root (uid 0, inclusive por `sudo`), com saída 2 e antes de gravar qualquer arquivo: o LaunchAgent é do domínio `gui/<uid>` do usuário, e como root o binário e o plist ficariam com dono root na pasta pessoal do usuário e o `bootstrap gui/0` não carregaria nada. `--imprimir` e `--verificar` não gravam e seguem valendo.
- **Limite.** O `KeepAlive` do launchd reinicia o serviço em qualquer saída; não há equivalente do `RestartPreventExitStatus` do systemd. Um segundo serviço (saída 3, por causa do `servico.lock`) é reiniciado a cada `ThrottleInterval`, sem efeito além do log.
- **Um espaço de nomes por usuário.** O launchd, como o `systemd --user`, não separa serviços por `HOME`: `desinstalar-servico` com um `HOME` de teste descarrega o rótulo real se ele estiver carregado na sessão. Teste só onde o rótulo não existe, ou use `--imprimir`.
- **Prova.** `cargo test -p nexobar --test instalar_servico` (no Mac) roda o binário com `HOME` de teste, `--sem-ativar` e um `launchctl` de mentira no `PATH`: `macos_instala_em_home_de_teste_sem_ativar_e_o_plist_passa_no_plutil` grava o plist e copia o binário numa pasta de teste, migra o plist do rótulo antigo, confere o plist com `/usr/bin/plutil -lint` (pulado se o `plutil` não existe), prova que o `launchctl` só recebeu consultas `print` (nunca `bootstrap`, `bootout` nem `enable`), reinstala em dia e passa no `--verificar`; `macos_recusa_root_antes_de_gravar_qualquer_arquivo` usa um `id` de mentira com uid 0. O `launchctl bootstrap`/`bootout` de verdade só roda no Mac do usuário, com a conta real: nenhum teste os chama.

## Pendências da fase 6 (empacotamento)

- Avisos de licença dos crates Rust (MIT/Apache-2.0): gerar com `cargo about` no empacotamento (R6w/R6m/R6l) e ligar o arquivo em `THIRD_PARTY_NOTICES.md` e `docs/ATTRIBUTION.md`. Hoje nenhum arquivo de avisos os traz.
- Prova da R5a no Mac M5 Pro: `NEXOBAR_SWIFT_BIN=... cargo test -p nexobar-sensores --test nativo_macos -- --ignored --nocapture --test-threads=1` e `cargo run -p nexobar-sensores --example gravar-smc` para trocar a fixture derivada por captura.
