import SwiftUI

struct SettingsView: View {
    @ObservedObject var model: Dashboard
    @ObservedObject var navigation: SettingsNavigation
    static let size = NSSize(width: 900, height: 720)

    var body: some View {
        NavigationSplitView {
            List(SettingsPage.allCases, selection: Binding<SettingsPage?>(get: { navigation.page }, set: { if let page = $0 { navigation.page = page } })) { page in
                Label(page.title, systemImage: page.symbol).tag(page)
            }
            .navigationSplitViewColumnWidth(min: 190, ideal: 200, max: 240)
        } detail: {
            VStack(spacing: 0) {
                page.frame(maxWidth: .infinity, maxHeight: .infinity)
                if let error = model.saveError {
                    Divider()
                    Text(error).font(.caption).foregroundStyle(.red).frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 20).padding(.vertical, 8)
                }
            }
            .navigationTitle(navigation.page.title)
        }
        .frame(minWidth: 780, minHeight: 520)
    }

    @ViewBuilder private var page: some View {
        switch navigation.page {
        case .overview: OverviewPage(model: model, open: { navigation.page = $0 })
        case .widgets: WidgetsPage()
        case .indicators: IndicatorsPage(model: model)
        case .menuBar: MenuBarPage(model: model)
        case .format: FormatPage(model: model)
        case .accounts: AccountsPage(model: model)
        case .about: AboutPage(model: model)
        }
    }
}

/// Aviso com ícone por nível; compartilhado por Visão geral e Sobre e diagnóstico.
struct NoticeRow: View {
    var notice: SettingsNotice
    var body: some View {
        let style: (String, Color) = switch notice.level {
        case .error: ("xmark.octagon.fill", .red)
        case .warning: ("exclamationmark.triangle.fill", .orange)
        case .info: ("clock.badge.exclamationmark", .secondary)
        }
        Label { Text(notice.text).fixedSize(horizontal: false, vertical: true) } icon: { Image(systemName: style.0).foregroundStyle(style.1) }.font(.callout)
    }
}

struct NoticesSection: View {
    @ObservedObject var model: Dashboard
    var notices: [SettingsNotice] { SettingsStatus.notices(items: model.items, readings: model.readings, cliDirectories: model.cliDirectories, saveError: model.saveError) }
    var body: some View {
        Section("Avisos") {
            if notices.isEmpty { Label("Nenhum aviso", systemImage: "checkmark.circle").foregroundStyle(.secondary).font(.callout) }
            else { ForEach(notices) { NoticeRow(notice: $0) } }
        }
    }
}

struct ServiceStatusRow: View {
    var body: some View {
        LabeledContent("Serviço de telemetria") {
            Text(SettingsStatus.service.replacingOccurrences(of: "serviço de telemetria: ", with: "")).foregroundStyle(.secondary)
        }.accessibilityLabel(SettingsStatus.service)
    }
}

struct OverviewPage: View {
    @ObservedObject var model: Dashboard
    var open: (SettingsPage) -> Void
    private var topLevel: [IndicatorConfiguration] { model.items.filter { !$0.id.isNested } }
    var body: some View {
        Form {
            Section {
                HStack(spacing: 12) {
                    IdentityMark(identity: model.appearance.identity).foregroundStyle(.teal)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("NexoBar").font(.title2.bold())
                        Text("Clique em um indicador para detalhes. Botão direito para opções.").font(.callout).foregroundStyle(.secondary)
                    }
                }
                ScrollView(.horizontal) { MenuBarPreview(model: model) }.frame(height: 42).padding(.horizontal, 10)
                    .background(.quaternary, in: RoundedRectangle(cornerRadius: 10))
            }
            Section("Apresentações") {
                LabeledContent("Barra de menus") {
                    HStack { Text("\(topLevel.filter(\.enabled).count) de \(topLevel.count) indicadores visíveis").foregroundStyle(.secondary)
                        Button("Ajustar") { open(.menuBar) }.buttonStyle(.link) }
                }
                LabeledContent("Widgets de mesa") {
                    HStack { Text("Workers e fila de trabalho, pela edição de widgets do macOS").foregroundStyle(.secondary)
                        Button("Ver") { open(.widgets) }.buttonStyle(.link) }
                }
            }
            NoticesSection(model: model)
            Section("Estado") { ServiceStatusRow() }
            Section("Resumo") {
                ForEach(topLevel.filter(\.enabled)) { item in
                    LabeledContent(item.label.isEmpty ? item.id.name : item.label) {
                        Text(model.readings[item.id]?.barValue(item: item, temperature: nil) ?? "—").monospacedDigit().foregroundStyle(.secondary)
                    }
                }
                if !topLevel.contains(where: \.enabled) { Text("Nenhum indicador ligado. Ligue em Indicadores.").foregroundStyle(.secondary).font(.callout) }
            }
        }.formStyle(.grouped)
    }
}

struct WidgetsPage: View {
    var body: some View {
        Form {
            Section("Widgets de mesa") {
                Text("O NexoBar oferece dois widgets para a mesa do Mac: o dos workers (CPU, GPU, SSD, RAM, temperaturas e processos) e o da fila de trabalho. Adicione-os pela edição de widgets do macOS.")
                    .font(.callout).fixedSize(horizontal: false, vertical: true)
                Text("A posição de cada máquina no widget dos workers continua sendo editada pelo menu de contexto do widget. Esta página receberá essas posições numa próxima etapa; nenhum controle é simulado aqui.")
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
        }.formStyle(.grouped)
    }
}

struct IndicatorsPage: View {
    @ObservedObject var model: Dashboard
    private var topLevel: [IndicatorConfiguration] { model.items.filter { !$0.id.isNested } }
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Escolha poucos indicadores para caberem na barra. As mudanças valem na hora.").font(.callout).foregroundStyle(.secondary)
            ScrollView {
                VStack(spacing: 0) {
                    ForEach(Array(topLevel.enumerated()), id: \.element.id) { index, item in
                        row(item, index: index).padding(.vertical, 7)
                        if index < topLevel.count - 1 { Divider() }
                    }
                }.padding(.trailing, 8)
            }
        }.padding(20).background(Color(nsColor: .windowBackgroundColor))
    }
    private func row(_ item: IndicatorConfiguration, index: Int) -> some View {
        VStack(alignment: .leading, spacing: 2) {
        HStack(spacing: 10) {
            Toggle("", isOn: model.itemBinding(item.id, \.enabled, default: item.enabled)).labelsHidden().toggleStyle(.switch).controlSize(.small).accessibilityLabel("Mostrar \(item.id.name)")
            IndicatorGlyph(id: item.id, style: model.appearance.iconStyle).frame(width: 28).foregroundStyle(item.id.isAI ? .purple : .teal)
            TextField(item.id.name, text: model.itemBinding(item.id, \.label, default: item.label)).textFieldStyle(.roundedBorder).frame(width: 150)
            Button { model.restoreLabel(item.id) } label: { Image(systemName: "arrow.counterclockwise") }
                .buttonStyle(.borderless).disabled(model.alternateLabel(for: item.id) == nil)
                .help(model.alternateLabel(for: item.id).map { "Usar “\($0)”" } ?? "Nome oficial em uso")
                .accessibilityLabel("Restaurar nome de \(item.id.name)")
            Toggle("Nome", isOn: model.itemBinding(item.id, \.showLabel, default: false)).font(.caption).frame(width: 65)
            if let child = item.id.temperatureChild {
                Menu("Opções") {
                    Toggle("Mostrar temperatura", isOn: Binding(get: { model.items.first(where: { $0.id == child })?.enabled ?? false }, set: { model.setTemperature(item.id, enabled: $0) }))
                    if item.id == .ssd {
                        Toggle("Mostrar leitura/escrita", isOn: model.itemBinding(.ssd, \.showRates, default: false))
                        Toggle("Mostrar espaço livre", isOn: model.itemBinding(.ssd, \.showFreeSpace, default: false))
                    }
                }.frame(width: 85)
            }
            Spacer(minLength: 4)
            Text(model.readings[item.id]?.barValue(item: model.items.first(where: { $0.id == item.id }) ?? item, temperature: nil) ?? "—")
                .font(.caption.monospacedDigit()).foregroundStyle(.secondary).lineLimit(1)
            Button { model.move(item.id, offset: -1) } label: { Image(systemName: "arrow.up") }.disabled(index == 0).accessibilityLabel("Mover \(item.id.name) antes")
            Button { model.move(item.id, offset: 1) } label: { Image(systemName: "arrow.down") }.disabled(index == topLevel.count - 1).accessibilityLabel("Mover \(item.id.name) depois")
        }
        // The data only appears after the person sets that agent up in the terminal; NexoBar never logs in.
        if (model.items.first(where: { $0.id == item.id }) ?? item).enabled, let note = item.id.setupNote {
            Text(note).font(.caption2).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true).padding(.leading, 30)
        }
        }
    }
}

struct MenuBarPage: View {
    @ObservedObject var model: Dashboard
    var body: some View {
        Form {
            Section { ScrollView(.horizontal) { MenuBarPreview(model: model) }.frame(height: 42).padding(.horizontal, 10).background(.quaternary, in: RoundedRectangle(cornerRadius: 10)) }
            Section("Marca NexoBar") {
                HStack(spacing: 8) {
                    ForEach(NexoIdentity.allCases) { identity in
                        Button { model.appearanceBinding(\.identity).wrappedValue = identity } label: {
                            VStack(spacing: 4) { IdentityMark(identity: identity, size: 24); Text(identity.title).font(.caption); Text(identity.subtitle).font(.system(size: 9)).foregroundStyle(.secondary) }
                                .frame(width: 83, height: 64).background(model.appearance.identity == identity ? Color.teal.opacity(0.15) : Color.clear, in: RoundedRectangle(cornerRadius: 8))
                        }.buttonStyle(.plain)
                    }
                }
            }
            Section("Ícones da barra") {
                HStack(spacing: 8) {
                    ForEach(IndicatorIconStyle.nativeStyles) { style in
                        Button { model.appearanceBinding(\.iconStyle).wrappedValue = style } label: {
                            VStack(spacing: 8) {
                                HStack(spacing: 6) { ForEach([IndicatorID.cpu, .memory, .gpu], id: \.self) { IndicatorGlyph(id: $0, style: style) } }
                                Text(style.title).font(.caption)
                                Text(style.subtitle).font(.system(size: 9)).foregroundStyle(.secondary)
                            }.frame(width: 104, height: 64).background(model.appearance.iconStyle == style ? Color.teal.opacity(0.15) : Color.clear, in: RoundedRectangle(cornerRadius: 8))
                        }.buttonStyle(.plain)
                    }
                    Menu {
                        ForEach(IndicatorIconStyle.legacyStyles) { style in
                            Button { model.appearanceBinding(\.iconStyle).wrappedValue = style } label: {
                                if model.appearance.iconStyle == style { Label(style.title, systemImage: "checkmark") } else { Text(style.title) }
                            }
                        }
                    } label: {
                        VStack(spacing: 6) {
                            HStack(spacing: 6) { ForEach([IndicatorID.cpu, .memory, .gpu], id: \.self) { IndicatorGlyph(id: $0, style: model.appearance.iconStyle.usesTemplateStatusImage ? .letters : model.appearance.iconStyle) } }
                            Text(model.appearance.iconStyle.usesTemplateStatusImage ? "Anteriores" : model.appearance.iconStyle.title).font(.caption)
                        }.frame(width: 88, height: 56)
                    }.menuStyle(.borderlessButton).frame(width: 104)
                }
                Text("Sistema e Instrumentos seguem a cor da barra do macOS.").font(.caption).foregroundStyle(.secondary)
            }
            Section("Interação por monitor") {
                Picker("Interação", selection: model.appearanceBinding(\.interactionDisplay)) {
                    ForEach(StatusInteractionDisplay.allCases) { Text($0.title).tag($0) }
                }
                Text("O macOS pode repetir o ícone nos monitores; esta opção limita os cliques. Principal é o monitor definido nos Ajustes de Telas. Reabra o NexoBar para acessar as configurações.")
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
        }.formStyle(.grouped)
    }
}

struct FormatPage: View {
    @ObservedObject var model: Dashboard
    var body: some View {
        Form {
            Section("Limites de IA") {
                Picker("Layout", selection: model.appearanceBinding(\.quotaLayout)) {
                    Text("Horizontal").tag(QuotaBarLayout.inline); Text("Duas linhas").tag(QuotaBarLayout.stacked)
                }.pickerStyle(.segmented)
                Toggle("Mostrar tempo até renovar", isOn: model.appearanceBinding(\.showQuotaReset))
                Toggle("Detalhar tempo restante", isOn: model.appearanceBinding(\.detailedTime)).disabled(!model.appearance.showQuotaReset)
                Toggle("Mostrar plano", isOn: model.appearanceBinding(\.showPlan))
                Text("Só aparecem os limites informados pelo plano. Um único limite ocupa uma linha. O tempo até renovar independe dos nomes. Compacto: 2h · 3d; detalhado: 2h13m · 3d4h.")
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            Section("Memória") {
                Picker("Formato", selection: model.itemBinding(.memory, \.memoryDisplay, default: .usedTotal)) {
                    ForEach(MemoryDisplay.allCases) { Text($0.title).tag($0) }
                }
            }
            Section { ScrollView(.horizontal) { MenuBarPreview(model: model) }.frame(height: 42).padding(.horizontal, 10).background(.quaternary, in: RoundedRectangle(cornerRadius: 10)) }
        }.formStyle(.grouped)
    }
}

struct AccountsPage: View {
    @ObservedObject var model: Dashboard
    var body: some View {
        Form {
            Section("Pastas das CLIs") {
                ForEach([IndicatorID.claude, .codex], id: \.self) { id in
                    HStack(spacing: 8) {
                        Text(id == .claude ? "Claude · obrigatória" : "Codex · opcional").frame(width: 140, alignment: .leading)
                        Text(model.cliDirectories.path(for: id) ?? (id == .claude ? "Escolha uma pasta já confiável na CLI" : "Automático — app-server não exige pasta confiável"))
                            .lineLimit(1).truncationMode(.middle).frame(maxWidth: .infinity, alignment: .leading)
                            .help(model.cliDirectories.path(for: id) ?? "")
                        Button("Escolher…") { choose(id) }
                        Button("Limpar") { model.setCLIDirectory(nil, for: id) }.disabled(model.cliDirectories.path(for: id) == nil)
                    }.font(.callout)
                }
                Text("A escolha não concede confiança à CLI. Pedidos de autorização ou login interrompem a consulta; nenhum será aceito automaticamente.")
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            Section("Cotas") {
                Toggle("Avisar quando a cota renovar", isOn: model.appearanceBinding(\.notifyResets))
                Text("O NexoBar consulta uma conta por cliente, com a sessão já autenticada. Várias contas ficam para quando o serviço de telemetria existir.")
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            Section("Estado das contas") {
                ForEach(model.items.filter { $0.id.isAI && !$0.id.isNested }) { item in
                    LabeledContent(item.id.name) {
                        VStack(alignment: .trailing, spacing: 2) {
                            Text(item.enabled ? (model.readings[item.id]?.value ?? "—") : "desligado").monospacedDigit()
                            if item.enabled, let detail = model.readings[item.id]?.detail, !detail.isEmpty { Text(detail).font(.caption).foregroundStyle(.secondary).lineLimit(2) }
                        }
                    }
                }
            }
        }.formStyle(.grouped)
    }
    private func choose(_ id: IndicatorID) {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false; panel.canChooseDirectories = true; panel.allowsMultipleSelection = false
        panel.prompt = "Usar pasta"
        panel.message = id == .claude ? "Escolha uma pasta já confiável no Claude Code." : "Pasta opcional para iniciar o Codex app-server."
        if let path = model.cliDirectories.path(for: id) { panel.directoryURL = URL(fileURLWithPath: path) }
        if panel.runModal() == .OK, let url = panel.url { model.setCLIDirectory(url, for: id) }
    }
}

struct AboutPage: View {
    @ObservedObject var model: Dashboard
    private var version: String { Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "desenvolvimento" }
    private var system: String { ProcessInfo.processInfo.operatingSystemVersionString.isEmpty ? "macOS" : "macOS \(ProcessInfo.processInfo.operatingSystemVersionString)" }
    private var notices: [SettingsNotice] { SettingsStatus.notices(items: model.items, readings: model.readings, cliDirectories: model.cliDirectories, saveError: model.saveError) }
    var body: some View {
        Form {
            Section("NexoBar") {
                LabeledContent("Versão", value: version)
                LabeledContent("Sistema", value: system)
                LabeledContent("Pasta de dados") { Text(model.directory.path).lineLimit(1).truncationMode(.middle).textSelection(.enabled).foregroundStyle(.secondary) }
                Text("Nasceu do Codenotch, de Vinz (MIT). Créditos e licenças em docs/ATTRIBUTION.md.").font(.caption).foregroundStyle(.secondary)
            }
            Section("Estado") {
                ServiceStatusRow()
                ForEach(model.items.filter { !$0.id.isNested }) { item in
                    LabeledContent(item.id.name) {
                        Text(item.enabled ? (model.readings[item.id]?.value ?? "—") + (model.readings[item.id]?.isStale == true ? " · antiga" : "") : "desligado")
                            .monospacedDigit().foregroundStyle(.secondary)
                    }
                }
            }
            NoticesSection(model: model)
            Section {
                Button("Copiar diagnóstico") {
                    let text = SettingsStatus.diagnostic(version: version, system: system, dataDirectory: model.directory.path,
                                                         items: model.items, readings: model.readings, notices: notices)
                    NSPasteboard.general.clearContents(); NSPasteboard.general.setString(text, forType: .string)
                }
            }
        }.formStyle(.grouped)
    }
}
