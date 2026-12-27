import AppIntents
import SwiftUI
import WidgetKit
import WorkersTelemetry
import os

private let log = Logger(subsystem: "com.carlosbezerralopes.nexobar.preview.workers", category: "users")

// MARK: configuração

/// Máquinas oferecidas no "Editar widget": só as que publicam `usuarios`. Texto, não `AppEntity` (veja `MachineOptions`).
struct UsersMachineOptions: DynamicOptionsProvider {
    func results() async throws -> ItemCollection<String> {
        let options = UsersSelection.options(WorkersTelemetry.loadAll(), config: WidgetLayoutConfig.load())
        log.info("opções: \(options.map(\.id).joined(separator: ","), privacy: .public)")
        return ItemCollection(sections: [ItemSection(items: options.map { Item($0.id, title: "\($0.name)") })])
    }
}

/// "Editar widget" do uso por usuário: uma máquina. Sem escolha, vale a primeira que publica `usuarios`.
struct UsersWidgetIntent: WidgetConfigurationIntent {
    static let title: LocalizedStringResource = "Uso por usuário"
    static let description = IntentDescription("Escolha a máquina deste widget. Sem escolha, vale a primeira que publica o uso por usuário.")

    @Parameter(title: "Máquina", optionsProvider: UsersMachineOptions())
    var machineID: String?
}

// MARK: timeline

struct UsersEntry: TimelineEntry {
    var date: Date
    /// Nil quando nenhuma máquina publica `usuarios`.
    var worker: WorkerSnapshot?
    /// Última hora da máquina, já lida: a view nunca abre arquivo.
    var history: UsageHistory?
    /// Página da tabela (e a ordem congelada), já resolvida pelo provider.
    var page: UserPaging.Page?
}

struct UsersProvider: AppIntentTimelineProvider {
    func placeholder(in context: Context) -> UsersEntry { UsersEntry(date: .now, worker: nil, history: nil, page: nil) }

    func snapshot(for configuration: UsersWidgetIntent, in context: Context) async -> UsersEntry {
        Self.read(configuration, now: Date(), size: UsersLayout(family: context.family).key)
    }

    /// Uma única entrada, como o widget dos workers: o app pede a recarga quando a telemetria muda, e a política cobre o
    /// momento em que a leitura passa de fresca a desatualizada.
    func timeline(for configuration: UsersWidgetIntent, in context: Context) async -> Timeline<UsersEntry> {
        let now = Date()
        let size = UsersLayout(family: context.family).key
        let entry = Self.read(configuration, now: now, size: size)
        log.info("timeline: escolha \(configuration.machineID ?? "-", privacy: .public), exibida \(entry.worker?.id ?? "-", privacy: .public), histórico \(entry.history?.points.count ?? 0) min")
        let next = entry.worker.flatMap { WorkersTelemetry.transitionDates([$0], after: now).first } ?? now.addingTimeInterval(WorkersTelemetry.staleAfter)
        var entries = [entry]
        // Página que não é a primeira: 5 minutos depois do último clique a tabela volta sozinha à primeira, sem esperar o app.
        if let expiry = entry.page?.expiresAt, expiry > now {
            entries.append(Self.read(configuration, now: expiry, size: size))
        }
        // "hoje" e "ontem" dos horários saem da data da entrada: a virada do dia tem entrada própria.
        if let midnight = UserActivity.nextDayStart(after: now) {
            entries.append(Self.read(configuration, now: midnight, size: size))
        }
        entries.sort { $0.date < $1.date }
        return Timeline(entries: entries, policy: .after(next))
    }

    static func read(_ configuration: UsersWidgetIntent, now: Date, size: String) -> UsersEntry {
        let worker = UsersSelection.resolve(WorkersTelemetry.loadAll(now: now), config: WidgetLayoutConfig.load(), choice: configuration.machineID)
        let page = worker.map { w -> UserPaging.Page in
            let live = UserTable.make(w.reading ?? .empty, colors: w.userColors, order: .alphabetical, now: now).allPeople.map(\.name)
            return UserPaging.resolve(live: live, state: UsersPageStore.load().state(machine: w.id, size: size), size: size, now: now)
        }
        return UsersEntry(date: now, worker: worker, history: worker.map { UsageHistory.load(worker: $0.id, now: now) }, page: page)
    }
}

struct UserUsageWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(kind: UsersWidget.widgetKind, intent: UsersWidgetIntent.self, provider: UsersProvider()) { entry in
            UsersWidgetView(entry: entry)
        }
        .configurationDisplayName("Uso por usuário")
        .description("Quem usa CPU, memória e disco de uma máquina compartilhada, e a última hora da máquina. Escolha a máquina em Editar widget.")
        .supportedFamilies(Self.families)
    }

    /// O extragrande vertical só existe a partir do macOS 27.
    static var families: [WidgetFamily] {
        var list: [WidgetFamily] = [.systemMedium, .systemLarge, .systemExtraLarge]
        if #available(macOS 27, *) { list.append(.systemExtraLargePortrait) }
        return list
    }
}

// MARK: tema e medidas

struct UsersTheme {
    var dark: Bool
    func color(_ hex: String) -> Color {
        let v = UInt32(hex.dropFirst(), radix: 16) ?? 0
        return Color(red: Double(v >> 16 & 0xff) / 255, green: Double(v >> 8 & 0xff) / 255, blue: Double(v & 0xff) / 255)
    }
    func person(_ index: Int?) -> Color { color(UserPalette.hex(index: index, dark: dark)) }
    var chart: Color { color(dark ? UserPalette.chartDark : UserPalette.chartLight) }
    /// Texto principal e fundo do widget; o contorno da curva de memória usa o fundo para não se misturar à área.
    var text: Color { dark ? Color(white: 0.96) : Color(white: 0.09) }
    var background: Color { dark ? Color(red: 0.115, green: 0.115, blue: 0.125) : .white }
    var hairline: Color { text.opacity(dark ? 0.16 : 0.12) }
    var track: Color { text.opacity(dark ? 0.14 : 0.08) }
    var box: Color { text.opacity(dark ? 0.09 : 0.06) }
    var container: Color { dark ? Color(white: 0.58) : Color(white: 0.50) }
    var system: Color { dark ? Color(white: 0.40) : Color(white: 0.70) }
    func machine(_ name: String) -> Color { name.lowercased().hasPrefix("sist") ? system : container }
}

enum UsersLayout {
    case medium, large, extraLarge, portrait

    /// Chave de tamanho do estado de páginas e do tamanho da página (`UserPaging.pageSize`).
    var key: String {
        switch self { case .portrait: return "portrait"; case .extraLarge: return "extraLarge"; case .large: return "large"; case .medium: return "medium" }
    }

    init(family: WidgetFamily) {
        if #available(macOS 27, *), family == .systemExtraLargePortrait { self = .portrait; return }
        switch family {
        case .systemMedium: self = .medium
        case .systemExtraLarge: self = .extraLarge
        default: self = .large
        }
    }

    /// Tamanhos de texto e espaços de cada layout.
    var title: CGFloat { switch self { case .portrait: return 15; case .extraLarge: return 14; case .large: return 13; case .medium: return 12 } }
    var row: CGFloat { switch self { case .portrait: return 10.5; case .extraLarge: return 11; case .large: return 10; case .medium: return 9.5 } }
    var small: CGFloat { switch self { case .portrait: return 10; case .extraLarge, .large: return 9; case .medium: return 8.5 } }
    var statValue: CGFloat { switch self { case .portrait: return 19; case .extraLarge: return 16; case .large: return 14; case .medium: return 12 } }
    var gap: CGFloat { self == .portrait ? 10 : 6 }
    /// Altura do gráfico; nil ocupa o que sobra (extragrande, em que ele fica à esquerda).
    var plotHeight: CGFloat? { switch self { case .portrait: return 120; case .large: return 46; default: return nil } }
    func width(_ metric: UserRanking.Metric) -> CGFloat {
        switch metric { case .cpu: return row * 4.0; case .memory: return row * 5.0; case .disk: return row * 5.8 }
    }
    /// Largura da coluna: a do valor mais o espaço até a coluna vizinha (as barras finas não se encostam).
    func column(_ metric: UserRanking.Metric) -> CGFloat { width(metric) + row * 0.9 }
    /// Variantes com horários antes das demais (`UserTable.variants(times:)`): onde a altura sobra, a barra fina vem antes do
    /// número de pessoas; no grande e no médio, só entram as que não tiram nada do que há hoje (espaço e barra).
    var timedVariants: Int { self == .medium || self == .large ? 2 : 4 }
    /// Tamanho da segunda linha dos horários.
    var timeFont: CGFloat { max(8, small - 2) }
    var sublineHeight: CGFloat { ceil(timeFont * 1.2) }
    func padding(_ spacing: UserTable.Spacing, times: Bool = false) -> CGFloat {
        spacing == .normal ? (self == .portrait ? 3 : 4.5) : (times ? 0.5 : (self == .medium ? 1 : 1.5))
    }
}

// MARK: widget

struct UsersWidgetView: View {
    @Environment(\.widgetFamily) private var family
    @Environment(\.colorScheme) private var scheme
    var entry: UsersEntry

    var body: some View {
        let theme = UsersTheme(dark: scheme == .dark)
        Group {
            if let worker = entry.worker {
                UsersBoard(worker: worker, now: entry.date, history: entry.history, layout: UsersLayout(family: family), page: entry.page)
                    .widgetURL(WorkersDeepLink.url(machine: worker.id))
            } else {
                VStack(spacing: 4) {
                    Image(systemName: "person.2").font(.title2).foregroundStyle(.secondary).accessibilityHidden(true)
                    Text("Nenhuma máquina publica o uso por usuário").font(.caption.weight(.semibold)).multilineTextAlignment(.center)
                    Text("Escolha outra em Editar widget quando houver.").font(.caption2).foregroundStyle(.secondary).multilineTextAlignment(.center)
                }
            }
        }
        .containerBackground(for: .widget) { theme.background }
    }
}

/// Conteúdo do widget, sem ambiente do WidgetKit além da cor: as prévias o desenham direto.
struct UsersBoard: View {
    @Environment(\.colorScheme) private var scheme
    var worker: WorkerSnapshot
    var now: Date
    var history: UsageHistory?
    var layout: UsersLayout
    /// Página e ordem congelada da tabela; nil desenha todas as pessoas (como numa prévia sem estado).
    var page: UserPaging.Page?

    private var theme: UsersTheme { UsersTheme(dark: scheme == .dark) }
    private var reading: WorkerReading? { worker.reading }
    private var status: UsersStatus { UsersStatus.of(worker, now: now) }
    private var model: UserTable.Model { UserTable.make(reading ?? .empty, colors: worker.userColors, order: .alphabetical, now: now) }

    var body: some View {
        VStack(alignment: .leading, spacing: layout.gap) {
            header
            switch layout {
            case .portrait: portrait
            case .large: large
            case .extraLarge: extraLarge
            case .medium: medium
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    // MARK: arranjos

    private var portrait: some View {
        Group {
            stats
            chart
            table(columns: UserRanking.Metric.allCases)
            footer
        }
        .opacity(status.isStale ? 0.45 : 1)
    }

    private var large: some View {
        Group {
            stats
            chart
            table(columns: UserRanking.Metric.allCases)
            footer
        }
        .opacity(status.isStale ? 0.45 : 1)
    }

    /// Gráfico à esquerda, tabela à direita; o rodapé na largura inteira.
    private var extraLarge: some View {
        Group {
            HStack(alignment: .top, spacing: 16) {
                VStack(alignment: .leading, spacing: layout.gap) {
                    stats
                    chart
                }
                .frame(width: 270)
                table(columns: UserRanking.Metric.allCases)
            }
            .frame(maxHeight: .infinity)
            footer
        }
        .opacity(status.isStale ? 0.45 : 1)
    }

    /// Só a tabela, com CPU e memória.
    private var medium: some View {
        table(columns: [.cpu, .memory]).opacity(status.isStale ? 0.45 : 1)
    }

    // MARK: cabeçalho e rodapé

    private var stateColor: Color {
        switch status.tone {
        case .ok: return .green
        case .stale, .waking: return .orange
        case .connecting: return .yellow
        case .disconnected: return .red
        }
    }

    /// Texto do status ("desatualizado", "desconectado"): cor de texto de alerta; a bolinha usa `stateColor`.
    private var stateTextColor: Color {
        switch status.tone {
        case .ok: return .green
        case .stale, .waking: return AlertStyle.text(.orange, scheme)
        case .connecting: return .yellow
        case .disconnected: return AlertStyle.text(.red, scheme)
        }
    }

    var header: some View {
        VStack(alignment: .leading, spacing: 1) {
            HStack(spacing: 6) {
                Circle().fill(stateColor).frame(width: layout.title * 0.6, height: layout.title * 0.6)
                Text(worker.displayName).font(.system(size: layout.title, weight: .semibold)).lineLimit(1).truncationMode(.middle)
                Spacer(minLength: 4)
                if let window = UserRanking.windowText(reading?.usuarios?.janela_s) {
                    Text("média de \(window)").font(.system(size: layout.small + 1)).foregroundStyle(.secondary).lineLimit(1).fixedSize()
                }
            }
            if let text = status.text {
                Text(text).font(.system(size: layout.small, weight: .medium)).foregroundStyle(stateTextColor).lineLimit(1)
            }
        }
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder var footer: some View {
        HStack {
            Text(WorkerFormat.time(worker.sampledAt)).monospacedDigit()
            Spacer(minLength: 4)
            if let reading, let up = UsersWidget.uptimeText(reading) { Text(up) }
        }
        .font(.system(size: layout.small + 1)).foregroundStyle(.secondary).lineLimit(1)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: "Leitura às \(WorkerFormat.time(worker.sampledAt))" + (reading.flatMap(UsersWidget.uptimeText).map { ", \($0)" } ?? "")))
    }

    // MARK: quadros

    var stats: some View {
        let s = UsageStats.make(reading ?? .empty)
        let compact = layout != .portrait
        return HStack(spacing: layout == .portrait ? 8 : 6) {
            statBox("CPU", s.cpu, s.load, compact: compact)
            statBox("Memória", s.memory, s.memoryTotal, compact: compact)
            statBox("Disco", s.disk, s.diskFree, compact: compact)
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    private func statBox(_ label: String, _ value: String, _ sub: String, compact: Bool) -> some View {
        VStack(alignment: .leading, spacing: compact ? 0 : 1) {
            Text(label).font(.system(size: layout.small + (compact ? 0 : 1))).foregroundStyle(.secondary)
            Text(value).font(.system(size: layout.statValue, weight: .medium)).monospacedDigit().lineLimit(1).minimumScaleFactor(0.7)
            Text(sub).font(.system(size: layout.small)).foregroundStyle(.secondary).lineLimit(1).minimumScaleFactor(0.8)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, compact ? 7 : 9).padding(.vertical, compact ? 4 : 7)
        .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(theme.box))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: "\(label) \(value), \(sub)"))
    }

    // MARK: gráfico

    @ViewBuilder var chart: some View {
        let h = history
        VStack(alignment: .leading, spacing: 3) {
            HStack(alignment: .firstTextBaseline) {
                Text("Máquina, última hora").font(.system(size: layout.row + 1, weight: .medium)).lineLimit(1)
                Spacer(minLength: 6)
                if let peak = h?.peakText() {
                    Text(peak).font(.system(size: layout.small + 1)).foregroundStyle(.secondary).lineLimit(1).minimumScaleFactor(0.8)
                }
            }
            if let h, !h.isEmpty {
                legend(h)
                UsersChart(history: h, theme: theme, small: layout.small)
                    .frame(maxWidth: .infinity, minHeight: layout.plotHeight ?? 60, maxHeight: layout.plotHeight ?? .infinity)
                    .layoutPriority(1)
                axis(h)
            } else {
                Text("sem histórico da última hora").font(.system(size: layout.small + 1)).foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, minHeight: layout.plotHeight ?? 60, maxHeight: layout.plotHeight ?? .infinity)
                    .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(theme.box))
            }
        }
        .frame(maxHeight: layout.plotHeight == nil ? .infinity : nil, alignment: .top)
        .opacity(1)
    }

    private func legend(_ h: UsageHistory) -> some View {
        HStack(spacing: 6) {
            if let cpu = h.cpuLegend {
                HStack(spacing: 4) {
                    RoundedRectangle(cornerRadius: 2).fill(theme.chart.opacity(0.3)).overlay(alignment: .top) { Rectangle().fill(theme.chart).frame(height: 1.5) }
                        .frame(width: 11, height: 8)
                    Text(cpu).foregroundStyle(.secondary)
                }
            }
            Spacer(minLength: 4)
            if let memory = h.memoryLegend {
                HStack(spacing: 4) {
                    Capsule().fill(theme.text).frame(width: 12, height: 2)
                    Text(memory).foregroundStyle(.secondary)
                }
            }
        }
        .font(.system(size: layout.small + 1)).lineLimit(1).minimumScaleFactor(0.8)
        .accessibilityHidden(true)
    }

    private func axis(_ h: UsageHistory) -> some View {
        let labels = h.axisLabels()
        return ZStack {
            HStack { Text(labels[0]); Spacer(); Text(labels[2]) }
            Text(labels[1])
        }
        .font(.system(size: layout.small + 1)).monospacedDigit().foregroundStyle(.secondary).lineLimit(1)
        .accessibilityHidden(true)
    }

    // MARK: tabela

    private func table(columns: [UserRanking.Metric]) -> some View {
        UsersTable(model: model, columns: columns, layout: layout, theme: theme, machineID: worker.id, page: page, now: now)
    }
}

/// CPU em área preenchida e memória em linha, cada uma na sua escala (o teto está na legenda). Falta de mais de 2 min interrompe a curva.
struct UsersChart: View {
    var history: UsageHistory
    var theme: UsersTheme
    var small: CGFloat

    var body: some View {
        let cpu = history.plot(.cpu), memory = history.plot(.memory)
        Canvas { context, size in
            let inset: CGFloat = 1.5
            let top = inset, bottom = size.height - inset
            func point(_ p: UsageHistory.Plot) -> CGPoint { CGPoint(x: p.x * size.width, y: bottom - p.y * (bottom - top)) }
            for fraction in [0.0, 0.5, 1.0] {
                var line = Path()
                let y = bottom - fraction * (bottom - top)
                line.move(to: CGPoint(x: 0, y: y)); line.addLine(to: CGPoint(x: size.width, y: y))
                context.stroke(line, with: .color(theme.hairline), lineWidth: 0.5)
            }
            for segment in cpu {
                guard let first = segment.first, let last = segment.last else { continue }
                if segment.count == 1 {
                    context.fill(Path(ellipseIn: CGRect(x: point(first).x - 1.5, y: point(first).y - 1.5, width: 3, height: 3)), with: .color(theme.chart))
                    continue
                }
                var line = Path()
                line.move(to: point(first)); for p in segment.dropFirst() { line.addLine(to: point(p)) }
                var area = line
                area.addLine(to: CGPoint(x: point(last).x, y: bottom)); area.addLine(to: CGPoint(x: point(first).x, y: bottom)); area.closeSubpath()
                context.fill(area, with: .color(theme.chart.opacity(theme.dark ? 0.32 : 0.26)))
                context.stroke(line, with: .color(theme.chart), style: StrokeStyle(lineWidth: 1.2, lineCap: .round, lineJoin: .round))
            }
            for segment in memory {
                guard let first = segment.first else { continue }
                if segment.count == 1 {
                    let c = point(first)
                    context.fill(Path(ellipseIn: CGRect(x: c.x - 2.3, y: c.y - 2.3, width: 4.6, height: 4.6)), with: .color(theme.background))
                    context.fill(Path(ellipseIn: CGRect(x: c.x - 1.5, y: c.y - 1.5, width: 3, height: 3)), with: .color(theme.text))
                    continue
                }
                var line = Path()
                line.move(to: point(first)); for p in segment.dropFirst() { line.addLine(to: point(p)) }
                // Contorno da cor do fundo, para a linha não se misturar à área da CPU.
                context.stroke(line, with: .color(theme.background), style: StrokeStyle(lineWidth: 3.6, lineCap: .round, lineJoin: .round))
                context.stroke(line, with: .color(theme.text), style: StrokeStyle(lineWidth: 1.6, lineCap: .round, lineJoin: .round))
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: history.summary()))
    }
}

/// Pessoa, CPU, Memória, Disco: uma linha por pessoa, com marca de cor e uma barra fina sob cada valor (proporcional ao maior da
/// coluna). "Da máquina" (contêineres e sistema) fica sempre, encostada embaixo; a sobra de altura fica entre as pessoas e ela.
/// Com mais pessoas que a página comporta (`UserPaging.pageSize`), mostra uma página e os botões de anterior e próxima. Pessoa com o
/// ambiente parado vem depois das ativas, sem números e sem barras.
/// Sem altura, o espaço entre as linhas diminui e some a barra; sem paginação, as pessoas de menor uso viram "mais N".
struct UsersTable: View {
    var model: UserTable.Model
    var columns: [UserRanking.Metric]
    var layout: UsersLayout
    var theme: UsersTheme
    var machineID: String
    var page: UserPaging.Page?
    /// Data da entrada da linha do tempo: "hoje" e "ontem" dos horários saem dela.
    var now: Date = Date()
    var calendar: Calendar = .current

    private var people: [UserTable.Row] { page.map { UserPaging.rows(model.allPeople, page: $0) } ?? model.allPeople }
    private var paged: Bool { page?.isPaged == true }
    private var timed: Int { model.hasActivity ? layout.timedVariants : 0 }

    private var variants: [UserTable.Variant] {
        // Página com altura exata: só o espaço e a barra cedem; "mais N" desmentiria o "1–10 de 14".
        let all = UserTable.variants(peopleCount: people.count, times: timed)
        return paged ? Array(all.prefix(timed + 3)) : all
    }

    var body: some View {
        ViewThatFits(in: .vertical) {
            ForEach(Array(variants.enumerated()), id: \.offset) { _, variant in content(variant) }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .clipped()
    }

    func content(_ variant: UserTable.Variant) -> some View {
        let split = UserTable.collapse(people, shown: variant.shown, space: space)
        // Com horários, as paradas (menos a `fixo`) têm subtítulo e colunas próprias; sem eles, "parado" como antes.
        let (active, parked) = variant.times != .none ? (split.rows.filter { !$0.isParked || $0.isPinned }, split.rows.filter { $0.isParked && !$0.isPinned }) : (split.rows, [])
        return VStack(alignment: .leading, spacing: 0) {
            headerRow(variant)
            ForEach(Array(active.enumerated()), id: \.offset) { _, row in line(row, variant) }
            if !parked.isEmpty {
                parkedHeader(variant)
                ForEach(Array(parked.enumerated()), id: \.offset) { _, row in line(row, variant) }
            }
            if let more = split.more { moreLine(more, variant) }
            Spacer(minLength: 0)
            if let page, page.isPaged { pager(page) }
            if !model.machine.isEmpty {
                HStack(spacing: 0) {
                    Text("Da máquina")
                    // As linhas da máquina seguem com a velocidade: o título diz o que a coluna do disco mostra ali.
                    if space != .none { Spacer(minLength: 4); Text("Velocidade") }
                }
                .font(.system(size: layout.small + 1)).foregroundStyle(.secondary).lineLimit(1)
                    .padding(.top, variant.spacing == .normal ? 6 : 3).padding(.bottom, variant.spacing == .normal ? 2 : 0)
                ForEach(Array(model.machine.enumerated()), id: \.offset) { _, row in line(row, variant) }
            }
        }
        .frame(maxHeight: .infinity, alignment: .top)
    }

    // MARK: páginas

    private static let buttonSide: CGFloat = 20

    /// "1–10 de 14" e os dois botões. Área de clique de 20 × 20 pt; o clique não abre o app (o resto do widget abre).
    private func pager(_ page: UserPaging.Page) -> some View {
        HStack(spacing: 2) {
            Text(page.rangeText).font(.system(size: layout.small + 1)).monospacedDigit().foregroundStyle(.secondary).lineLimit(1)
            Spacer(minLength: 4)
            pagerButton("chevron.left", enabled: page.hasPrevious, target: page.index - 1, page: page, label: page.previousAccessibilityLabel)
            pagerButton("chevron.right", enabled: page.hasNext, target: page.index + 1, page: page, label: page.nextAccessibilityLabel)
        }
        .frame(height: Self.buttonSide)
    }

    @ViewBuilder private func pagerButton(_ symbol: String, enabled: Bool, target: Int, page: UserPaging.Page, label: String) -> some View {
        let glyph = Image(systemName: symbol).font(.system(size: layout.small + 2, weight: .semibold))
            .frame(width: Self.buttonSide, height: Self.buttonSide).contentShape(Rectangle())
        if enabled {
            Button(intent: UsersPageIntent(machineID: machineID, size: layout.key, page: target, order: page.order)) { glyph }
                .buttonStyle(.plain).foregroundStyle(.primary).accessibilityLabel(Text(verbatim: label))
        } else {
            glyph.foregroundStyle(.tertiary).accessibilityHidden(true)
        }
    }

    // MARK: linhas

    private func headerRow(_ variant: UserTable.Variant) -> some View {
        HStack(spacing: 0) {
            Text("Pessoa").frame(maxWidth: .infinity, alignment: .leading)
            ForEach(columns, id: \.rawValue) { metric in
                if metric == .disk && space != .none {
                    Text(space == .free ? "Disco livre" : "Disco em uso").minimumScaleFactor(0.85).padding(.leading, 5).frame(width: layout.column(metric), alignment: .trailing)
                } else {
                    Text(UserRanking.title(metric)).frame(width: layout.column(metric), alignment: .trailing)
                }
            }
        }
        .font(.system(size: layout.small + 1)).foregroundStyle(.secondary).lineLimit(1)
        .padding(.bottom, variant.spacing == .normal ? 3 : 1)
        .accessibilityHidden(true)
    }

    private func mark(_ color: Color) -> some View {
        RoundedRectangle(cornerRadius: 2, style: .continuous).fill(color).frame(width: layout.row * 0.62, height: layout.row * 0.62)
    }

    private var columnsWidth: CGFloat { columns.reduce(0) { $0 + layout.column($1) } }
    /// As duas colunas das paradas ("Último prompt" e "Agente até"), com largura para "ontem 20:17".
    private var parkedWidth: CGFloat { max(columnsWidth, layout.row * 13) }
    /// Situação da coluna do disco nesta tabela: o médio não tem a coluna e fica como sem os campos.
    private var space: UserTable.Space { columns.contains(.disk) ? model.space : .none }
    /// Com espaço, as paradas ganham uma terceira coluna dentro de `parkedWidth`: o nome não perde largura.
    private var parkedSpaceWidth: CGFloat { space == .none ? 0 : layout.row * 5.0 }
    private var promptWidth: CGFloat { (parkedWidth - parkedSpaceWidth) * 0.5 }
    private var agentWidth: CGFloat { parkedWidth - parkedSpaceWidth - promptWidth }

    private func parkedHeader(_ variant: UserTable.Variant) -> some View {
        HStack(spacing: 0) {
            Text("Paradas").frame(maxWidth: .infinity, alignment: .leading)
            // Com três colunas, os dois rótulos de horário usam a fonte reduzida dos valores.
            Text("Último prompt").font(.system(size: (layout.small + 1) * timesScale)).frame(width: promptWidth, alignment: .trailing)
            Text("Agente até").font(.system(size: (layout.small + 1) * timesScale)).frame(width: agentWidth, alignment: .trailing)
            if space != .none { Text(space.parkedTitle).frame(width: parkedSpaceWidth, alignment: .trailing) }
        }
        .font(.system(size: layout.small + 1)).foregroundStyle(.secondary).lineLimit(1).minimumScaleFactor(0.8)
        .fixedSize(horizontal: false, vertical: true)
        .padding(.top, variant.spacing == .normal ? 5 : 1.5).padding(.bottom, variant.spacing == .normal ? 3 : 0.5)
        .accessibilityHidden(true)
    }

    private func line(_ row: UserTable.Row, _ variant: UserTable.Variant) -> some View {
        let color = row.isMachine ? theme.machine(row.name) : theme.person(row.colorIndex)
        // Horários: segunda linha sob o nome da pessoa ativa ou `fixo`; a parada comum os leva nas colunas "Paradas".
        let subline = variant.times == .full && !row.isMachine && (!row.isParked || row.isPinned)
        let parkedTimes = variant.times != .none && row.isParked && !row.isPinned
        return HStack(alignment: .top, spacing: 0) {
            VStack(alignment: .leading, spacing: subline ? 0.5 : 1.5) {
                HStack(spacing: layout.row * 0.5) {
                    mark(row.isParked ? color.opacity(0.4) : color).alignmentGuide(.firstTextBaseline) { $0[.bottom] }
                    Text(row.name).lineLimit(1).truncationMode(.middle)
                        .foregroundStyle(row.isMachine || row.isParked ? AnyShapeStyle(.secondary) : AnyShapeStyle(.primary))
                }
                if subline {
                    // A coluna do nome tem cerca de 124 pt (mais 8 do vão da coluna da CPU) no extragrande vertical: "prompt 20:17 · agente rodando" cabe; com "ontem" ou
                    // data nas duas, cai para os rótulos abreviados e, no limite, reduz até 85%.
                    ViewThatFits(in: .horizontal) {
                        timeLine(row.activityLine(reference: now, calendar: calendar)).fixedSize()
                        timeLine(row.activityLine(reference: now, calendar: calendar, compact: true)).minimumScaleFactor(0.85)
                    }
                    .frame(height: layout.sublineHeight, alignment: .leading)
                    // Entra no vão que cada coluna de valor tem à esquerda da barra (`layout.row * 0.9`).
                    .padding(.trailing, -layout.row * 0.75)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if parkedTimes {
                parkedValue(UserActivity.clock(row.prompt, reference: now, calendar: calendar), width: promptWidth, scale: timesScale)
                parkedValue(row.agentText(reference: now, calendar: calendar), width: agentWidth, scale: timesScale)
                if space != .none { parkedValue(row.spaceText(space), width: parkedSpaceWidth) }
            } else if row.isParked && row.isPinned && variant.times != .none && space != .none {
                // `fixo` parada: "parado" ocupa as outras colunas e o espaço fica na do disco.
                Text("parado").foregroundStyle(.secondary).lineLimit(1).frame(width: columnsWidth - layout.column(.disk), alignment: .trailing)
                    .padding(.bottom, subline ? 0 : (variant.bars ? 5 : 0))
                Text(row.spaceText(space)).monospacedDigit().foregroundStyle(.secondary).lineLimit(1).minimumScaleFactor(0.8)
                    .frame(width: layout.column(.disk), alignment: .trailing)
            } else if row.isParked {
                // O ambiente parado não tem números nem barras: "parado" ocupa o lugar deles, com a altura de uma linha com barra.
                Text("parado").foregroundStyle(.secondary).lineLimit(1).frame(width: columnsWidth, alignment: .trailing)
                    .padding(.bottom, subline ? 0 : (variant.bars ? 5 : 0))
            } else {
                ForEach(columns, id: \.rawValue) { metric in
                    if metric == .disk && space != .none && !row.isMachine {
                        spaceCell(row.spaceText(space), fraction: row.quotaFraction, speed: row.text(.disk), color: color, variant, subline: subline)
                    } else {
                        cell(row.text(metric), fraction: model.fraction(row.value(metric), metric), metric: metric, color: color, variant, subline: subline)
                    }
                }
            }
        }
        .font(.system(size: layout.row))
        // Altura ideal: sem isto, o VStack oferece menos que a linha com horários e o `minimumScaleFactor` do valor o encolhe.
        .fixedSize(horizontal: false, vertical: true)
        .padding(.vertical, layout.padding(variant.spacing, times: variant.times == .full))
        .overlay(alignment: .top) { Rectangle().fill(theme.hairline).frame(height: 0.5) }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: row.isMachine ? row.accessibilityLabel : row.accessibilityLabel(activity: model.hasActivity, reference: now, calendar: calendar, space: model.space)))
    }

    /// Com três colunas, os dois horários usam a mesma fonte menor, para "25/12 19:40" caber nas duas sem se encostar.
    private var timesScale: CGFloat { space == .none ? 1 : 0.92 }

    /// Valor das colunas das paradas. Com três colunas, o recuo à esquerda separa os vizinhos e o texto reduz até 85%.
    private func parkedValue(_ text: String, width: CGFloat, scale: CGFloat = 1) -> some View {
        Text(text).font(.system(size: layout.row * scale)).monospacedDigit().foregroundStyle(.secondary).lineLimit(1)
            .minimumScaleFactor(space == .none ? 1 : 0.85 / scale)
            .padding(.leading, space == .none ? 0 : 3)
            .frame(width: width, alignment: .trailing)
    }

    /// Coluna do disco de uma pessoa numa tabela com espaço: o espaço na linha de cima e, na altura da barra fina, a velocidade
    /// com a barra da cota na sobra à esquerda. Sem a segunda linha de horários, só o espaço e a barra da cota (ou o lugar dela).
    private func spaceCell(_ text: String, fraction: Double?, speed: String?, color: Color, _ variant: UserTable.Variant, subline: Bool) -> some View {
        VStack(alignment: .trailing, spacing: subline ? 0.5 : 1.5) {
            Text(text).monospacedDigit().lineLimit(1).minimumScaleFactor(0.8)
            if subline, let speed {
                // A barra some antes de o texto encolher. A largura reservada é a da maior velocidade, para as barras se alinharem.
                let value = ZStack(alignment: .trailing) {
                    timeLine("1.023 KB/s").hidden()
                    timeLine(speed)
                }
                .fixedSize()
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 3) {
                        if let fraction { quotaBar(fraction, color: color).frame(minWidth: 10, maxWidth: .infinity) } else { Spacer(minLength: 0) }
                        value
                    }
                    value
                }
                .frame(width: layout.width(.disk), height: layout.sublineHeight, alignment: .trailing)
            } else if variant.bars {
                if let fraction { quotaBar(fraction, color: color).frame(width: layout.width(.disk)) } else { Color.clear.frame(width: 1, height: 3) }
            }
        }
        .frame(width: layout.column(.disk), alignment: .trailing)
    }

    private func quotaBar(_ fraction: Double, color: Color) -> some View {
        GeometryReader { g in
            ZStack(alignment: .trailing) {
                Capsule().fill(theme.track)
                Capsule().fill(color).frame(width: max(2, g.size.width * fraction))
            }
        }
        .frame(height: 3)
    }

    private func timeLine(_ text: String) -> some View {
        Text(text).font(.system(size: layout.timeFont)).monospacedDigit().foregroundStyle(.secondary).lineLimit(1)
    }

    private func moreLine(_ more: UserTable.More, _ variant: UserTable.Variant) -> some View {
        HStack(alignment: .top, spacing: 0) {
            Text(more.title).foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading).padding(.leading, layout.row * 1.12)
            ForEach(columns, id: \.rawValue) { metric in
                if metric == .disk && space != .none {
                    spaceCell(more.spaceText, fraction: nil, speed: nil, color: theme.container, variant, subline: false)
                } else {
                    cell(more.text(metric), fraction: nil, metric: metric, color: theme.container, variant)
                }
            }
        }
        .font(.system(size: layout.row))
        .padding(.vertical, layout.padding(variant.spacing))
        .overlay(alignment: .top) { Rectangle().fill(theme.hairline).frame(height: 0.5) }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: more.accessibilityLabel(space: model.space)))
    }

    /// Com a segunda linha de horários (`subline`), a barra fina fica no meio da altura dela, sob o valor.
    private func cell(_ text: String, fraction: Double?, metric: UserRanking.Metric, color: Color, _ variant: UserTable.Variant, subline: Bool = false) -> some View {
        VStack(alignment: .trailing, spacing: subline ? 0.5 : 1.5) {
            Text(text).monospacedDigit().lineLimit(1).minimumScaleFactor(0.8)
            if variant.bars {
                ZStack(alignment: .trailing) {
                    Capsule().fill(theme.track)
                    if let fraction { Capsule().fill(color).frame(width: max(2, layout.width(metric) * fraction)) }
                }
                .frame(width: layout.width(metric), height: 3)
                .frame(height: subline ? layout.sublineHeight : 3)
            } else if subline {
                Color.clear.frame(width: 1, height: layout.sublineHeight)
            }
        }
        .frame(width: layout.column(metric), alignment: .trailing)
    }
}
