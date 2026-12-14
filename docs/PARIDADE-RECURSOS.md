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

## 2. Recursos trazidos do PR #6 pelo M1

Cada linha aponta o commit de origem e a página que mostra a opção.

| Recurso do PR #6 | Commit | Página |
|---|---|---|
| Indicador de SSD (tempo ativo; `SSDMonitor`) | 5016da4 (a103224) | Indicadores (ligar, nome, ordem) |
| Temperatura do SSD como indicador filho | 5016da4 | Indicadores, Opções |
| SSD: leitura/escrita opcional | 5016da4 | Indicadores, Opções |
| SSD: espaço livre opcional | 5016da4 | Indicadores, Opções |
| Nomes curtos e oficiais, com restaurar (nomes da Windows 0.7) | 5016da4 | Indicadores |
| Ordem padrão CPU, GPU, SSD, RAM e migração única da ordem antiga | 5016da4 | Indicadores (ordem) |
| Formato da memória como na Windows (GB em uso/total ou percentual) | 5016da4 | Formato dos valores |
| Tempo até renovar opcional, independente dos nomes | 5016da4 | Formato dos valores |
| Marca e ícones por agente ao lado do notch; siglas em palavra | fa25cd7 (92798bf) | Barra de menus (estilos de ícone) |
| Barra completa cabe no orçamento do notch | fa25cd7 | Barra de menus (prévia) |
| Plano do Claude ao lado da marca | 4b1a05b (52e5fda) | Formato dos valores (Mostrar plano) |
| Temperaturas da barra como 67° | 4b1a05b | Indicadores (Opções) e Formato dos valores (prévia) |
| Rótulo personalizado até 40 caracteres (DP5) | 9a488fb | Indicadores (campo de nome) |
| Testes `DisplayParityTests` e `NativeStatusImageTests` | 5016da4, fa25cd7, 4b1a05b, 9a488fb | Sem tela; rodam em `swift test` |

## 3. Mudanças de comportamento do M4

| Mudança | Onde |
|---|---|
| `QuotaBarLayout.primary` removido (DP13). O valor salvo `primary` migra para o layout horizontal; os demais campos de `appearance.json` ficam. | `StatusStrip.swift`, `Appearance.swift`, `PreferencesTests` |
| `openSettings(page:)` abre numa página; `--settings-page <id>` e `--appearance light\|dark` servem às capturas. | `App.swift` |
| Contas de IA mostra o que o app já faz: pastas das CLIs, aviso de renovação e estado de cada cliente. Várias contas ficam para o serviço. | `AccountsPage` |
| Widgets descreve os widgets de mesa; a posição dos workers continua no menu do widget (`WorkerPositionView`). | `WidgetsPage` |

## 4. Pendências

- Página **Serviço e telemetria** (plano, seção 5): depende do core em Rust.
- Várias contas do Claude, "Nova conta" e "Remover do NexoBar": dependem do serviço.
- Página Widgets com as posições dos workers e as opções da fila, e o menu de contexto com os quatro itens comuns: M4b.
