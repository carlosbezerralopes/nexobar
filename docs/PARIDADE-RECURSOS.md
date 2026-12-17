# Paridade de recursos do Mac: opção antiga → página nova

Lista de conferência do menu novo do Mac (unidade M4). A coluna "Antes" é a `SettingsView` única da base `f54063c` (uma janela de 760×740 com tudo empilhado). A coluna "Agora" é a página do `NavigationSplitView` em `Sources/NexoBar/Settings/`. Toda mudança vale na hora (`updateAppearance` e `update` gravam a cada edição); não há botão Aplicar.

A página **Serviço e telemetria** fica fora desta entrega: o serviço de telemetria ainda não existe no Mac, e a UI não cria controle sem serviço por trás. A linha "serviço de telemetria: ainda não disponível" aparece em Visão geral e em Sobre e diagnóstico.

## 1. Opções da `SettingsView` anterior

| # | Opção antiga (SettingsView) | Página nova | Código |
|---|---|---|---|
| 1 | Título "NexoBar", marca e frase de uso | Visão geral | `OverviewPage` |
| 2 | Prévia da barra de menus | Visão geral, Barra de menus e Formato dos valores | `MenuBarPreview` |
| 3 | Marca NexoBar (identidade) | Barra de menus | `MenuBarPage` |
| 4 | Ícones da barra: estilos nativos | Barra de menus | `MenuBarPage` |
| 5 | Ícones da barra: menu "Anteriores" (legados) | Barra de menus | `MenuBarPage` |
| 6 | Limites de IA: Horizontal ou Duas linhas | Formato dos valores | `FormatPage` |
| 7 | Mostrar tempo até renovar | Formato dos valores | `FormatPage` |
| 8 | Mostrar plano | Formato dos valores | `FormatPage` |
| 9 | Detalhar tempo restante | Formato dos valores | `FormatPage` |
| 10 | Avisar quando a cota renovar | Contas de IA | `AccountsPage` |
| 11 | Interação (monitor principal ou qualquer) | Barra de menus | `MenuBarPage` |
| 12 | Pastas das CLIs: Claude, Codex, Escolher e Limpar | Contas de IA | `AccountsPage` |
| 13 | Linha do indicador: ligar | Indicadores | `IndicatorsPage` |
| 14 | Linha: nome na barra (campo de texto) | Indicadores | `IndicatorsPage` |
| 15 | Linha: restaurar nome curto ou oficial | Indicadores | `IndicatorsPage` |
| 16 | Linha: Nome (mostrar na barra) | Indicadores | `IndicatorsPage` |
| 17 | Linha: Opções, Mostrar temperatura (CPU, GPU, SSD) | Indicadores | `IndicatorsPage` |
| 18 | Linha: Opções, Mostrar leitura/escrita (SSD) | Indicadores | `IndicatorsPage` |
| 19 | Linha: Opções, Mostrar espaço livre (SSD) | Indicadores | `IndicatorsPage` |
| 20 | Linha: formato da memória (GB ou percentual) | Formato dos valores | `FormatPage` |
| 21 | Linha: valor atual | Indicadores | `IndicatorsPage` |
| 22 | Linha: mover para cima e para baixo | Indicadores | `IndicatorsPage` |
| 23 | Erro de gravação (`saveError`) | Rodapé de todas as páginas, Visão geral e Sobre e diagnóstico (Avisos) | `SettingsView`, `SettingsStatus` |
| 24 | Rodapé "Preferências salvas ao editar…" | Indicadores (texto de apoio) | `IndicatorsPage` |

## 2. Recursos trazidos do PR #6 pelo M1 (matriz, seção M)

Cada linha traz o ID da matriz, o commit de origem (conferido no diff) e a página que mostra a opção.

| ID | Recurso do PR #6 | Commit | Página |
|---|---|---|---|
| M01 | Ordem padrão CPU, GPU, SSD, RAM e os nomes "RAM" e "SSD" | 5016da4 | Indicadores (ordem e nome) |
| M02 | `SSDMonitor`: tempo ativo e escolha do disco | 5016da4 | Indicadores (ligar, nome, ordem) |
| M03 | SSD: leitura/escrita e espaço livre (`showRates`, `showFreeSpace`; padrão desligado, fa25cd7) | 5016da4, fa25cd7 | Indicadores, Opções |
| M04 | Temperatura do SSD (indicador filho) | 5016da4 | Indicadores, Opções |
| M05 | Modelo do hardware como nome, com restaurar (`hardwareName`, `alternateLabel`) | 5016da4 | Indicadores (↺) |
| M06 | Migração 0.3 e hardware novo antes da RAM | 5016da4 | Sem tela (migração ao abrir) |
| M07 | RAM em GB e formato de percentual | já na base (B03); 5016da4 ajusta o texto da barra | Formato dos valores |
| M08 | "67°" na barra e linha com separador fino | 4b1a05b | Indicadores (Mostrar temperatura); prévia |
| M09 | Plano do cliente ao lado da marca; plano lido na tela inicial do Claude | 4b1a05b | Formato dos valores (Mostrar plano) |
| M10 | Opção "Mostrar plano" (`showPlan`) | 4b1a05b | Formato dos valores |
| M11 | Opção "Mostrar tempo até renovar" (`showQuotaReset`) | 5016da4 | Formato dos valores |
| M12 | Tempo restante ("0m" para vencido) | 5016da4 | Formato dos valores (Detalhar tempo restante) |
| M13 | Cores de 80% e 95% | 5016da4 | Sem opção; aparece na prévia |
| M14 | Largura e encaixe no notch (orçamento de 480 pt) | fa25cd7 | Sem opção; a prévia usa o mesmo desenho |
| M15 | Siglas em palavra (estilo "Anteriores", Siglas) e símbolo do SSD | fa25cd7 | Barra de menus (Ícones da barra) |
| M16 | Detalhe com plano e cartões do SSD; escala de temperatura | 5016da4, 4b1a05b | Fora da configuração (detalhe do indicador) |
| M17 | `DisplayParityTests` e ajustes de teste | 5016da4, fa25cd7, 4b1a05b, 9a488fb | Sem tela; rodam em `swift test` |
| (DP5) | Rótulo personalizado até 40 caracteres | 9a488fb | Indicadores (campo de nome) |

## 3. Lista de conferência pela matriz (seções A a F)

Só os recursos com código no Mac em `main`. "Sem tela" quer dizer que não é opção de configuração: é dado, coleta ou comportamento. "Fora" quer dizer que fica na barra, no detalhe ou no menu de contexto (M4b).

| ID | Página |
|---|---|
| A01 Lista de indicadores | Indicadores |
| A02 Símbolo de cada indicador | Indicadores (glifo da linha) e Barra de menus (estilo) |
| A03 Padrão de indicadores ligados | Indicadores (estado inicial) |
| A04, A05, A06 Normalização, `indicators.json`, `appearance.json` | Sem tela; gravados por Indicadores, Barra de menus e Formato |
| A07 Pastas das CLIs, Escolher e Limpar | Contas de IA |
| A08, A09 Estado de falhas e pausas | Sem tela; o texto da leitura aparece em Avisos e em Estado (Visão geral e Sobre e diagnóstico) |
| A10 "Consultando…" | Fora (botão Atualizar do detalhe) |
| B01, B02, B04 CPU, memória, GPU | Visão geral (Resumo) |
| B03 Memória em GB ou percentual | Formato dos valores |
| B05, B07 Temperaturas e "Mostrar temperatura" | Indicadores, Opções |
| B06 "Mapa AppleSMC ainda não validado" | Avisos e Estado (texto da leitura) |
| B08 Intervalos de coleta | Sem tela (fixos; dependem da página Serviço e telemetria) |
| B09, B10 Indisponível e leitura antiga | Avisos (Visão geral e Sobre e diagnóstico) |
| B11 Gráfico de 5 min | Fora (detalhe) |
| B12 Falha de sensor | Sem tela |
| C01 Valor e janelas reais na barra | Prévia (Visão geral, Barra de menus, Formato dos valores) |
| C02 Layout das cotas | Formato dos valores (DP13: só horizontal e duas linhas) |
| C03 Tempo até renovar | Formato dos valores |
| C04 Aviso de cota renovada | Contas de IA |
| C05 Regras do observador | Sem tela |
| C06 Detalhe das cotas | Fora (detalhe) |
| D01 a D16 Coleta de IA | Sem tela; a coleta não mudou. Estado de cada cliente em Contas de IA |
| E01 Marca do provedor | Indicadores (glifo) |
| E02, E03, E04 Acessibilidade | Rótulos dos controles em todas as páginas; barra fora |
| E05, E06 Estilos de ícone | Barra de menus |
| E07 Identidade da marca | Barra de menus |
| E08 Interação por monitor | Barra de menus |
| E09 a E12 Cliques e tooltip | Fora (barra) |
| E13 a E16 Menu de contexto | Menu de contexto (M4b, seção 6): "Personalizar…" abre as configurações na última página aberta |
| E17, E18 "+N" e estado vazio | Fora (barra); o estado vazio abre a Visão geral |
| E19 Lista de configuração | Indicadores (ligar, nome, ordem, temperatura) e Formato dos valores (memória) |
| E20 Renomear indicador | Indicadores |
| F04, F06 `--capture-window`, `--settings` | Linha de comando; aceitam `--settings-page` e `--appearance` |
| F01 a F03, F05 Diagnósticos e pasta de dados | Fora; a pasta de dados aparece em Sobre e diagnóstico |

## 4. Mudanças de comportamento do M4

| Mudança | Onde |
|---|---|
| `QuotaBarLayout.primary` removido (DP13). O valor salvo `primary` migra para o layout horizontal; os demais campos de `appearance.json` ficam. | `StatusStrip.swift`, `Appearance.swift`, `PreferencesTests` |
| `openSettings(page:)` abre numa página; `--settings-page <id>` e `--appearance light\|dark` servem às capturas. | `App.swift` |
| Contas de IA mostra o que o app já faz: pastas das CLIs, aviso de renovação e estado de cada cliente. Várias contas ficam para o serviço. | `AccountsPage` |
| Widgets é a página da ordem do app para os widgets dos workers sem escolha própria e do apelido e das contas de IA de cada PC, que valem em todos (`posicoes.json`). A escolha das máquinas é de cada widget, em Editar widget. Clicar num cartão abre esta página na posição ou na máquina clicada, em vez da janela `WorkerPositionView`, que saiu. | `WidgetsPage` (`Settings/WidgetsPage.swift`), `SettingsNavigation.openWidget(position:)` e `openWidget(machine:)` |

## 5. Pendências

- Página **Serviço e telemetria** (plano, seção 5): depende do core em Rust.
- Várias contas do Claude, "Nova conta" e "Remover do NexoBar": dependem do serviço.
- Opções do widget da fila: nenhuma existe no app (o widget não tem configuração). A página só o descreve.
- "Personalizar barra…" do botão da janela de detalhe (`Views.swift`) ainda usa o texto antigo; o menu de contexto já usa "Personalizar…".

## 6. M4b: página Widgets e menu de contexto

**Página Widgets.** Duas partes: o widget dos workers (posição de cada cartão, PC, apelido e contas de IA, e "Acordar" quando o PC está desligado) e o widget da fila, sem opções. A página não grava a cada tecla: o editor de posição tem **Salvar** (exceção à regra "sem Aplicar" da seção 1; sem ele, o apelido regravaria o arquivo e recarregaria o widget a cada letra). Salvar grava `posicoes.json` no formato de sempre e recarrega o widget dos workers. "Acordar" não fecha as configurações.

**Clique num cartão.** `nexobar://workers/posicao/<n>` seleciona a posição e abre a página Widgets (`openSettings(page: .widgets)`). `nexobar://workers/maquina/<nome>`, do cartão de um widget com escolha própria de máquinas, abre a mesma página com o apelido e as contas dessa máquina. A URL antiga, o `posicoes.json` e o widget sem escolha não mudam.

**Menu de contexto (`showContext`, `App.swift`).** Itens comuns no fim, nesta ordem: "Personalizar…", "Atualizar Claude", "Reler cotas", "Sair".

Antes (ordem de cima para baixo; os itens com `(…)` aparecem só em certos casos):

1. `(ocultos com valor, separador)`
2. "Personalizar barra…"
3. Submenus CPU, GPU e SSD: "Mostrar temperatura"; no SSD, também "Mostrar leitura/escrita" e "Mostrar espaço livre"
4. "Limites de IA: horizontal" e "Limites de IA: duas linhas"
5. "Mostrar plano", "Mostrar tempo até renovar", "Detalhar tempo restante", "Avisar quando a cota renovar"
6. separador
7. `(com indicador)` "Atualizar <nome>" (só IA), "Ocultar <nome>"
8. "Atualizar todas as cotas"
9. separador
10. "Sair do NexoBar"

Depois:

1. `(ocultos com valor, separador)`
2. Submenus CPU, GPU e SSD (sem mudança)
3. Os quatro de limites e formato (sem mudança)
4. separador
5. `(com indicador)` "Atualizar <nome>" (só IA diferente de Claude), "Ocultar <nome>"
6. "Personalizar…" (era "Personalizar barra…"; agora está no grupo dos comuns, no fim)
7. "Atualizar Claude" (novo; chama `refreshAI(id: .claude)`; desabilitado com o Claude desligado)
8. "Reler cotas" (era "Atualizar todas as cotas"; mesma ação, `refreshAI()`)
9. separador
10. "Sair" (era "Sair do NexoBar")

Nenhum atalho foi removido. Com o Claude selecionado, "Atualizar Claude" é o contextual de antes: aparece uma vez. Não há arquivo de pedido: "Atualizar Claude" e "Reler cotas" chamam a mesma ação de atualizar que o app já tinha.
