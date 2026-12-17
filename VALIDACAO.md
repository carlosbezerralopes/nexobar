# Estado de validação

Última verificação local: 08/11/2026. Esta matriz descreve evidências obtidas; não é uma garantia de compatibilidade com todas as máquinas ou versões dos clientes.

| Entrega | Evidência | Limite |
|---|---|---|
| macOS 0.4.0 · widget dos workers | 173 testes Swift aprovados (17 novos: leitor, posições e apelidos, leitura do Mac e SMC, com fixtures); bundle com extensão WidgetKit assinada localmente; galeria e mesa carregaram o widget e as timelines responderam às recargas a cada 5 s com dados reais de dois workers; cartão do Mac com leitura real (CPU, GPU, SSD, ventoinhas pelo SMC, Claude); clique no cartão abriu a escolha de PC e apelido (confirmado pelo Carlos); render da view revisado nos tamanhos médio e grande | Captura da mesa real não automatizada; limite de recargas do WidgetKit em uso longo ainda sem medição de horas |
| macOS 0.3.1 | 156 testes Swift aprovados; bundle arm64 assinado localmente; sensores e consulta Claude verificados em Apple M5 Pro | Outros chips, Intel, notarização e lojas não verificados |
| Claude macOS | PTY temporário consultou janelas reais e encerrou seus processos; parser, refresh, datas, bloqueios e lifecycle cobertos por fixtures | Painel textual depende da versão do cliente; não valida Windows |
| Windows 0.4.0 | 148 checks do núcleo; WPF win-x64 autocontido compilado no Mac | Execução física de GUI, sensores, ConPTY, transparência, maximização e bandeja pendente |
| Serviço de sensores em Rust (`nexobar-sensores-cpu`, opção do setup) | t2 (Core Ultra 9 285), sem elevação, 15/12/2026: testes do protocolo, do decodificador de MSR/SMN (vetores do SDM e do LHM, não gravados do hardware) e do pipe (DACL igual à do serviço .NET; `GENERIC_WRITE` recusado com acesso negado; leitor do núcleo e `SensorProtocol.Parse` aceitam a amostra); `--once` sem elevação sai 3 com "leitor sem elevação"; temperatura do disco 0 igual à do serviço .NET em 8 pares; sem DLL de rede | Com administrador e o serviço instalado: CPU ±1 °C do LHM por 1 h (pares por `CapturedAt`, p95 de \|Δ\| ≤ 1), escrita no pipe recusada, instalação pelo setup, `--bruto` elevado para gravar fixtures reais. AMD sem máquina. Remoção do serviço não implementada |
| Ponte WidBar | 20 checks de protocolo/política, incluindo pipe real do mesmo usuário e transições offline | ACL entre usuários e integração Windows precisam de validação nativa |
| Companion WidBar | Biblioteca C# compilada contra WidBar.SDK2.1.0 e WindowsAppSDK2.3.1 | XAML, MSIX, assinatura, instalação e host Windows pendentes |

O teste de comunicação por pipe requer um ambiente que permita sockets locais; o sandbox que bloqueou essa comunicação não foi tratado como sucesso. Os checks passaram fora dessa restrição, usando apenas dados sintéticos.

Os pacotes ficam em `dist/`, fora do controle de versão. O build produz manifesto SHA256 do conteúdo. No Windows, use [smoke-windows.ps1](windows/scripts/smoke-windows.ps1); consultas reais de Claude são opt-in, separadas dos testes sintéticos.

Detalhamento: [matriz Windows](windows/docs/VALIDATION.md), [Claude macOS](docs/CLAUDE-USAGE-MAC.md), [ConPTY](windows/docs/CLAUDE-CONPTY.md) e [WidBar](windows/widbar/README.md).

O aplicativo não altera a ocultação da barra do macOS. O problema histórico de reaparecimento do menu em tela cheia não é declarado corrigido.
