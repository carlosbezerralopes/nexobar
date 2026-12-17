# Avisos de terceiros

O NexoBar credita o **[Codenotch original, de Vinz](https://github.com/vinzdg/codenotch)**, e o **[fork usado como referência](https://github.com/carlosbezerralopes/codenotch)** como inspiração e ponto de partida. O registro abaixo preserva a proveniência das adaptações e a licença MIT original. A implementação própria da interface não elimina a atribuição dos parsers, vetores e demais trechos reutilizados.

Este inventário descreve a origem do código, incluindo componentes históricos ainda presentes no código-fonte e nas fixtures. Não é uma lista de permissões do runtime: descoberta de credenciais mencionada no registro não é fonte autorizada de cotas no modo atual. As consultas habilitadas seguem a [política de sessão existente](docs/SESSION-ONLY.md), sem extração de credenciais, login ou renovação OAuth pelo NexoBar.

Outros componentes têm avisos próprios:

- [Stats / sensores macOS](docs/HARDWARE-NOTICES.md), MIT, com texto completo.
- [Bibliotecas Windows](windows/docs/THIRD-PARTY-NOTICES.md), incluindo fontes correspondentes MPL-2.0, Apache-2.0 e avisos Microsoft/Mono.
- [WidBar.SDK](windows/widbar/LICENSE-WidBar-SDK.txt), MIT; WindowsAppSDK e seus componentes mantêm os avisos dos pacotes distribuídos.
- [Mapa de atribuição e obrigações de distribuição](docs/ATTRIBUTION.md).

## Serviço de sensores em Rust, PawnIO e LibreHardwareMonitor

O instalador tem duas variantes do serviço elevado `NexoBar Sensores`. O padrão continua o `NexoBar.Sensors` em .NET, que distribui o LibreHardwareMonitorLib 0.9.6 sob a **MPL-2.0** ([avisos das bibliotecas Windows](windows/docs/THIRD-PARTY-NOTICES.md)). A variante Rust (`crates/nexobar-sensores-cpu`, opção `-SensoresRustDirectory` do `windows/setup/build.ps1`) tira o LibreHardwareMonitor e o runtime .NET do serviço: o pacote dessa variante não leva os avisos MPL-2.0 nem os do runtime .NET na pasta `sensors/`. O app de desktop ainda distribui o LibreHardwareMonitor até a troca do lado do usuário.

A variante Rust usa dois componentes do autor namazso, sem alteração:

| Componente | Licença | Como o NexoBar o usa |
|---|---|---|
| Driver [PawnIO](https://github.com/namazso/PawnIO/tree/2.2.0) 2.2.0 (`PawnIO_setup.exe`, assinado por namazso.eu) | GPL-2.0-or-later, com exceção | Instalado pelo setup oficial. O serviço abre `\Device\PawnIO` e usa só dois IOCTL do dispositivo: carregar módulo e executar função. Não liga com a `PawnIOLib.dll`. |
| Módulos [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) `IntelMSR.bin` e `AMDFamily17.bin` | LGPL-2.1 | Arquivos separados em `C:\Program Files\NexoBar\Sensores\`, com o texto da licença em `licenses/PawnIO.Modules-COPYING.txt`. São os recursos `LibreHardwareMonitor.Resources.PawnIo.*` do LibreHardwareMonitorLib 0.9.6 ([revisão](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/tree/3d331e3370efb858411f19511373eff65a218701)), que vêm da release 0.2.2 do PawnIO.Modules (PR 2174 do LHM). Código-fonte correspondente: [PawnIO.Modules, tag 0.2.2](https://github.com/namazso/PawnIO.Modules/tree/0.2.2). |

**Exceção GPL do PawnIO, revisada no README da tag 2.2.0.** O texto diz que ligar o PawnIO a outros módulos forma uma obra combinada coberta pela GPL. A exceção permite combinar o PawnIO com programas livres, com bibliotecas sob a LGPL e com módulos independentes que se comunicam com o PawnIO somente pela interface de IO control do dispositivo. A exceção não inclui programas que se comunicam pela interface Pawn: todo módulo carregado no PawnIO tem de ser compatível com a licença, e o autor recomenda a LGPL-2.1. O enquadramento do NexoBar:

1. O serviço Rust (MIT) fala com o driver só por `DeviceIoControl` no dispositivo. Ele é um módulo independente na definição da exceção.
2. Os dois módulos são código Pawn sob a LGPL-2.1, a licença que a exceção recomenda. O NexoBar os distribui sem alteração e com a licença.
3. O driver vai no instalador oficial, sem alteração, com `PawnIO-COPYING.txt` e `README-PawnIO.txt` (versão, hash, assinatura e link do código-fonte).

**SHA-256 fixado e a LGPL.** O serviço confere o SHA-256 de cada módulo antes de carregá-lo (`crates/nexobar-sensores-cpu/src/modulos.rs`). O build oficial do driver também confere a assinatura do autor antes de carregar um módulo (`PawnIO/src/vm.cpp`, tag 2.2.0). Para usar outra versão de um módulo, troque o hash nesse arquivo e recompile o serviço: o código é MIT e público, e `windows/scripts/build-sensores-cpu.ps1` refaz o pacote.

## Registro detalhado Codenotch

`windows/widbar/ProviderIconPaths.cs` ports the same nine provider outlines from the local `Sources/ProviderGlyphs/ProviderOutlines.swift`, following the mapping in `Sources/ProviderGlyphs/ProviderMark.swift` (Codex uses OpenAI). `windows/scripts/generate-provider-icons.py` reproduces these point arrays without executing Swift. The Windows renderer preserves every loop with even-odd fill and fits the full bounding box. These vectors retain the Codenotch MIT copyright and license below. Provider trademarks belong to their respective owners; their use identifies integrations and does not imply endorsement.

AIProviders.swift adapts usage parsing from [Codenotch](https://github.com/carlosbezerralopes/codenotch), commit `1a33306a1fbd32d0dc185c1ca2507072365bd417`, originally [vinzdg/codenotch](https://github.com/vinzdg/codenotch). ProviderOutlines.swift (in the shared `ProviderGlyphs` module, used by the menu bar and the macOS desktop widget) also adapts the Claude, OpenAI/Codex and Kiro vector outlines from Sources/Providers/GlyphOutline.swift in that same revision (lines 17–147 and 450–565). The provider outline reuse now includes Cursor, Grok, GitHub Copilot, OpenCode, Antigravity and GLM from the same source GlyphOutline.swift. The new application UI and runtime are independent.

AIProviderParsers.swift adapts the following Swift file from that same Codenotch revision: the GitHubCopilotUsage portion of GitHubCopilotProvider.swift. AIProviderCompatibility.swift provides the narrow model/localization/SQLite compatibility boundary. AIProviderIntegrations.swift adapts transport and credential-discovery behavior while omitting OAuth renewal and interactive keychain prompts. AIActivity.swift adapts passive status semantics from ClaudeSessionRecord.swift, CodexActivityMonitor.swift, CursorActivityMonitor.swift, GrokActivityMonitor.swift and AntigravityActivityMonitor.swift. AIQuotaResetWatcher.swift adapts windows/codenotch/src/reset_watch.rs (Windows per-window thresholds and cooldown). The Claude forward-compatible limits[]/legacy merge follows windows/codenotch/src/usage.rs in the same revision. Local modifications bound reads, validate numbers, separate exact quantities from percentages, preserve read-only WAL access, and retain the new independent UI.

MIT License

Copyright (c) 2026 Vinz

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
