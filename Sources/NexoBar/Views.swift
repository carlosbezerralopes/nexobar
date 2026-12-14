import SwiftUI
import Charts

struct IndicatorDetailView: View {
    @ObservedObject var model: Dashboard
    let id: IndicatorID
    var customize: () -> Void
    @State private var showActivity = false
    private var item: IndicatorConfiguration { model.items.first(where: { $0.id == id }) ?? .init(id: id, enabled: true, label: id.name) }
    private var reading: IndicatorReading? { model.readings[id] }
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                IndicatorGlyph(id: id, style: model.appearance.iconStyle).foregroundStyle(.teal)
                Text((item.label.isEmpty ? id.name : item.label) + (reading?.plan.map { " " + $0 } ?? "")).font(.title2.bold())
                Spacer()
                Text(reading?.displayValue(memory: item.memoryDisplay) ?? "—").font(.system(.title2, design: .monospaced).weight(.semibold))
                    .lineLimit(1).minimumScaleFactor(0.6)
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    Text(reading?.detail ?? "Aguardando primeira leitura").font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    if id == .memory, let reading, let used = reading.usedBytes, let total = reading.totalBytes {
                        HStack {
                            memoryValue("Em uso", bytes: used); Spacer(); memoryValue("Total", bytes: total); Spacer()
                            VStack(alignment: .leading) { Text("Uso").font(.caption).foregroundStyle(.secondary); Text(reading.value).font(.title3.monospacedDigit()) }
                        }.padding(12).background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 10))
                    }
                    if id == .ssd, let reading {
                        HStack {
                            VStack(alignment: .leading) { Text("Leitura/escrita").font(.caption).foregroundStyle(.secondary); Text(reading.ratesText ?? "—").font(.title3.monospacedDigit()) }
                            Spacer()
                            VStack(alignment: .leading) { Text("Espaço livre").font(.caption).foregroundStyle(.secondary); Text(reading.freeSpaceText ?? "—").font(.title3.monospacedDigit()) }
                        }.padding(12).background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 10))
                    }
                    if reading?.isStale == true { Label("Leitura antiga · aguardando atualização", systemImage: "clock.badge.exclamationmark").font(.caption).foregroundStyle(.orange) }
                    if let sampledAt = reading?.sampledAt { Text("Leitura: \(sampledAt.formatted(date: .abbreviated, time: .shortened))").font(.caption2).foregroundStyle(.secondary) }
                    if let child = id.temperatureChild, let temperature = model.readings[child] {
                        VStack(alignment: .leading, spacing: 6) {
                            HStack { Text("Temperatura").fontWeight(.semibold); Spacer(); Text(temperature.value).monospacedDigit() }
                            Text(temperature.detail).font(.caption).foregroundStyle(.secondary)
                            Toggle("Mostrar temperatura junto da \(id.name)", isOn: Binding(get: { model.items.first(where: { $0.id == child })?.enabled ?? false }, set: { enabled in model.setTemperature(id, enabled: enabled) })).font(.caption)
                        }.padding(12).background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 10))
                    }
                    if let points = model.history[id], points.count > 1 {
                        Chart(points) { point in LineMark(x: .value("Hora", point.time), y: .value("Leitura", point.value)).foregroundStyle(.teal) }
                            .chartYScale(domain: 0...(id.isNested ? 120.0 : 100.0))
                            .chartYAxisLabel(id.isNested ? "°C" : "%").frame(height: 120)
                        Text("Últimos 5 minutos · somente nesta execução").font(.caption2).foregroundStyle(.secondary)
                    }
                    ForEach(Array((reading?.windows ?? []).enumerated()), id: \.offset) { _, window in
                        VStack(alignment: .leading, spacing: 6) {
                            HStack { Text(window.name).fontWeight(.semibold); Spacer(); Text(window.usedPercent.map(IndicatorReading.percent) ?? "—").monospacedDigit() }
                            if let percent = window.usedPercent, percent.isFinite { ProgressView(value: min(max(percent, 0), 100), total: 100).tint(percent >= 95 ? .red : percent >= 80 ? .orange : .teal) }
                            if let used = window.used, let limit = window.limit { Text("\(used.formatted(.number.precision(.fractionLength(0...2)))) / \(limit.formatted(.number.precision(.fractionLength(0...2)))) \(window.unit ?? "")").monospacedDigit() }
                            if let date = window.resetsAt { Text("Renovação prevista: \(date.formatted(date: .abbreviated, time: .shortened))").foregroundStyle(.secondary) }
                            if !window.detail.isEmpty { Text(window.detail).foregroundStyle(.secondary) }
                        }.font(.caption).padding(12).background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 10))
                    }
                    if let activity = reading?.activity {
                        Label(activity.summary, systemImage: activity.state == "working" ? "ellipsis.circle" : activity.state == "waiting" ? "hand.raised" : "circle.dotted").font(.caption)
                        if let detail = activity.detail { DisclosureGroup("Detalhes da atividade", isExpanded: $showActivity) { Text(detail).font(.caption).foregroundStyle(.secondary).textSelection(.enabled) } }
                    }
                }.frame(maxWidth: .infinity, alignment: .leading)
            }.frame(maxHeight: 430)
            if id.isAI { Text("Percentuais utilizados. A renovação é confirmada por uma nova leitura.").font(.caption2).foregroundStyle(.secondary) }
            Divider()
            HStack {
                Button("Personalizar barra…", action: customize); Spacer()
                if id.isAI { Button(model.isRefreshing(id) ? "Consultando…" : "Atualizar \(id.name)") { model.refreshAI(id: id) }.disabled(model.isRefreshing(id)) }
            }
        }.padding(18).frame(width: 420).background(Color(nsColor: .windowBackgroundColor))
    }
    private func memoryValue(_ label: String, bytes: Double) -> some View {
        VStack(alignment: .leading) { Text(label).font(.caption).foregroundStyle(.secondary); Text("\(BarText.decimal(bytes / 1_073_741_824)) GB").font(.title3.monospacedDigit()) }
    }
}

struct MenuBarPreview: NSViewRepresentable {
    @ObservedObject var model: Dashboard
    func makeNSView(context: Context) -> StatusStripPreviewView {
        let view = StatusStripPreviewView(frame: .zero)
        update(view)
        return view
    }
    func updateNSView(_ view: StatusStripPreviewView, context: Context) { update(view) }
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: StatusStripPreviewView, context: Context) -> CGSize? { nsView.intrinsicContentSize }
    private func update(_ view: StatusStripPreviewView) {
        view.configure(items: model.items, readings: model.readings, appearance: model.appearance)
    }
}

@MainActor
final class StatusStripPreviewView: NSImageView {
    private let strip = StatusStrip(frame: NSRect(x: 0, y: 0, width: 0, height: 26))
    private var previewSize = NSSize(width: 0, height: 26)
    override var intrinsicContentSize: NSSize { previewSize }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        imageScaling = .scaleNone
        imageAlignment = .alignLeft
        contentTintColor = .labelColor
        isEditable = false
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func configure(items: [IndicatorConfiguration], readings: [IndicatorID: IndicatorReading], appearance: BarAppearance) {
        let width = strip.update(items: items, readings: readings, appearance: appearance,
                                 layout: appearance.quotaLayout, detailedTime: appearance.detailedTime)
        previewSize = NSSize(width: width, height: 26)
        frame.size = previewSize
        invalidateIntrinsicContentSize()
        renderImage()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        renderImage()
    }

    private func renderImage() {
        // Keep the drawing canvas detached: NSImageView supplies the settings window's template tint.
        image = strip.renderStatusImage(width: previewSize.width, height: previewSize.height,
                                        appearance: effectiveAppearance, highlighted: false)
        needsDisplay = true
    }
}

extension IndicatorID {
    /// What each AI indicator needs before it shows data, matching what the collectors really run (AISessionPolicy, ClaudePTY).
    var setupNote: String? {
        switch self {
        case .claude: return "Só mostra dados depois de você fazer login no Claude Code pelo terminal uma vez (rode `claude`, escolha o tema e use /login); o login do Claude Desktop não conta. Depois, escolha acima uma pasta já confiável nele. O NexoBar apenas lê o /usage; não faz login nem aceita confiança. Se aparecer a escolha de tema, rode `claude` uma vez no terminal e conclua a configuração inicial."
        case .codex: return "Só mostra dados depois de você instalar a CLI codex e entrar na conta pelo terminal. A pasta é opcional. O NexoBar apenas lê os limites de uso; não faz login."
        case .kiro: return "Só mostra dados depois de você instalar a kiro-cli e entrar na conta pelo terminal. O NexoBar apenas lê o uso; não faz login."
        case .copilot: return "Só mostra dados depois de você instalar o GitHub CLI (gh) e entrar com `gh auth login` numa conta com Copilot. O NexoBar usa a sessão do gh; não lê nem exporta o token."
        case .antigravity: return "Só mostra dados depois de você instalar a CLI do Antigravity (agy) e entrar na conta pelo terminal. O NexoBar executa apenas `agy --print /usage`; não faz login."
        case .cursor, .grok, .opencode, .glm: return "Ainda não há leitura para este agente neste modo (sem interface de sessão segura validada): o indicador aparece como indisponível, mesmo com login feito."
        default: return nil
        }
    }
}
