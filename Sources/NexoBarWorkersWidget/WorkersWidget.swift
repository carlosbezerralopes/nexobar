import AppIntents
import ProviderGlyphs
import SwiftUI
import WidgetKit
import WorkersTelemetry
import os

private let log = Logger(subsystem: "com.carlosbezerralopes.nexobar.preview.workers", category: "timeline")

struct WorkersEntry: TimelineEntry {
    var date: Date
    var workers: [WorkerSnapshot]
}

struct WorkersProvider: AppIntentTimelineProvider {
    func placeholder(in context: Context) -> WorkersEntry { WorkersEntry(date: .now, workers: []) }

    func snapshot(for configuration: WorkersWidgetIntent, in context: Context) async -> WorkersEntry {
        WorkersEntry(date: .now, workers: Self.read(configuration, family: context.family))
    }

    /// Uma única entrada: cada entrada futura é arquivada pelo WidgetKit a cada recarga e quase nunca chega a ser mostrada.
    /// A política pede nova leitura na próxima transição de fresco para desatualizado; com o app fechado, é ela que marca
    /// o cartão como desatualizado. O app pede recarga antes disso quando a telemetria muda (`WorkersWidgetReloader`).
    func timeline(for configuration: WorkersWidgetIntent, in context: Context) async -> Timeline<WorkersEntry> {
        let now = Date()
        let workers = Self.read(configuration, family: context.family)
        log.info("timeline: \(workers.count) workers, escolha \(configuration.chosenIDs.joined(separator: ","), privacy: .public), exibidas \(workers.map(\.id).joined(separator: ","), privacy: .public)")
        let next = WorkersTelemetry.transitionDates(workers, after: now).first ?? now.addingTimeInterval(WorkersTelemetry.staleAfter)
        return Timeline(entries: [WorkersEntry(date: now, workers: workers)], policy: .after(next))
    }

    /// As máquinas deste widget: a escolha dele ou, sem escolha, a ordem do app (`WorkersSelection.resolve`).
    static func read(_ configuration: WorkersWidgetIntent, family: WidgetFamily) -> [WorkerSnapshot] {
        WorkersSelection.resolve(WorkersTelemetry.loadAll(), config: WidgetLayoutConfig.load(), choice: configuration.chosenIDs, size: WorkersWidgetSize(family: family))
    }
}

extension WorkersWidgetSize {
    init(family: WidgetFamily) {
        if #available(macOS 27, *), family == .systemExtraLargePortrait { self = .extraLargePortrait; return }
        switch family {
        case .systemMedium: self = .medium
        case .systemExtraLarge: self = .extraLarge
        default: self = .large
        }
    }
}

/// Uma extensão, três widgets: os workers, a fila de trabalho e o uso por usuário.
@main
struct NexoBarWidgets: WidgetBundle {
    var body: some Widget {
        WorkersWidget()
        QueueWidget()
        UserUsageWidget()
    }
}

struct WorkersWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(kind: WorkersTelemetry.widgetKind, intent: WorkersWidgetIntent.self, provider: WorkersProvider()) { entry in
            WorkersWidgetView(entry: entry)
        }
        .configurationDisplayName("Workers")
        .description("CPU, GPU, SSD e RAM do Mac e dos workers. Escolha as máquinas em Editar widget; clique num cartão para o apelido e as contas de IA.")
        .supportedFamilies(Self.families)
    }

    /// O extragrande vertical só existe a partir do macOS 27.
    static var families: [WidgetFamily] {
        var list: [WidgetFamily] = [.systemMedium, .systemLarge, .systemExtraLarge]
        if #available(macOS 27, *) { list.append(.systemExtraLargePortrait) }
        return list
    }
}

struct WorkersWidgetView: View {
    @Environment(\.widgetFamily) private var family
    var entry: WorkersEntry

    private var size: WorkersWidgetSize { WorkersWidgetSize(family: family) }

    var body: some View {
        let workers = Array(entry.workers.prefix(size.capacity))
        // Menos máquinas que o tamanho comporta: a grade reparte a largura e a altura inteiras, sem buraco (`WorkersGridPlan`).
        let plan = WorkersGridPlan.make(count: workers.count, size: size)
        Group {
            if workers.isEmpty {
                VStack(spacing: 4) {
                    Image(systemName: "server.rack").font(.title2).foregroundStyle(.secondary)
                        .accessibilityLabel(Text(verbatim: "Servidores"))
                    Text("Sem telemetria dos workers").font(.caption.weight(.semibold))
                    Text("Aguardando ~/Library/Application Support/workers-telemetria").font(.caption2).foregroundStyle(.secondary).multilineTextAlignment(.center)
                }
            } else {
                Grid(horizontalSpacing: 10, verticalSpacing: 10) {
                    ForEach(Array(plan.rows.enumerated()), id: \.offset) { _, row in
                        GridRow {
                            ForEach(workers[row.start..<(row.start + row.cards)]) { worker in
                                let card = WorkerCard(worker: worker, now: entry.date, compact: row.style.compact, tall: row.style.tall, wide: row.style.wide,
                                                      shutdownInHeader: row.style.shutdownInHeader,
                                                      // Sem nenhuma seção (todas as contas desmarcadas no PC e sem usuários nem volumes): as
                                                      // métricas voltam à largura cheia.
                                                      aiColumn: row.style.aiColumn && !worker.columnSections.isEmpty,
                                                      aiBelow: row.style.aiBelow && !worker.columnSections.isEmpty,
                                                      untitledAccounts: row.style.untitledAccounts)
                                // Cartão da ordem do app abre a posição; cartão de widget com escolha própria, a máquina.
                                let link = worker.position.map { WorkersDeepLink.url(position: $0) } ?? WorkersDeepLink.url(machine: worker.id)
                                Link(destination: link) { card }
                                    .gridCellColumns(row.span)
                            }
                        }
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            }
        }
        .containerBackground(.fill.tertiary, for: .widget)
    }
}

struct WorkerCard: View {
    var worker: WorkerSnapshot
    var now: Date
    var compact: Bool
    /// Cartão de altura inteira (extragrande): sobra espaço para o bloco da fila sem tirar processos.
    var tall = false
    /// Cartão com a largura de dois cartões do grande ou mais: no compacto, as linhas da CPU e da RAM ganham load e swap.
    var wide = false
    /// Extragrande vertical (cartão largo): o desligamento fica no cabeçalho, ao lado do apelido, e sai do rodapé.
    var shutdownInHeader = false
    /// Extragrande vertical: coluna de seções (contas de IA, quem está usando, volumes) à direita das métricas, meio a meio com elas.
    var aiColumn = false
    /// Extragrande horizontal (cartão estreito e alto): as seções abaixo das métricas, no espaço vazio. Ela cede
    /// primeiro: perde contas inteiras, de baixo para cima, antes de tirar processos, fila ou hora.
    var aiBelow = false
    /// Extragrande vertical: a coluna das contas de IA sem o título "Contas de IA" (o VoiceOver ainda o anuncia).
    var untitledAccounts = false

    @Environment(\.colorScheme) private var scheme
    private var stale: Bool { worker.isStale(at: now) }
    private var reading: WorkerReading? { worker.reading }

    private var stateColor: Color {
        if worker.waking && stale { return .orange }
        switch worker.connection?.estado {
        case .desconectado: return .red
        case .conectando: return .yellow
        default: return stale ? .orange : .green
        }
    }

    /// Texto do status ("desconectado", "desatualizado"): laranja e vermelho de texto; a bolinha usa `stateColor`.
    private var stateTextColor: Color {
        if worker.waking && stale { return AlertStyle.text(.orange, scheme) }
        switch worker.connection?.estado {
        case .desconectado: return AlertStyle.text(.red, scheme)
        case .conectando: return .yellow
        default: return stale ? AlertStyle.text(.orange, scheme) : .green
        }
    }

    private var statusText: String? {
        if worker.waking && stale { return "acordando" }
        switch worker.connection?.estado {
        case .desconectado: return "desconectado"
        case .conectando: return "conectando"
        default: return stale ? "desatualizado · \(WorkerFormat.age(from: worker.receivedAt, to: now))" : nil
        }
    }

    /// Nome, bolinha, status e ícone de atividade. Extragrande vertical: o desligamento sobe para o cabeçalho e não trunca. Se não
    /// couber com o apelido inteiro, tenta a forma curta ("até 03:00", "às 16:51"), depois só o horário ("03:00"; o ícone power já diz o
    /// que é) e, por último, o apelido trunca no meio. Nas próximas 24 h o horário não leva dd/MM. Com coluna, a largura é a da
    /// coluna da esquerda.
    @ViewBuilder private var headerBlock: some View {
        let headerOff = shutdownInHeader ? WorkerFormat.shutdown(id: worker.id, fila: reading?.fila, now: now, next24h: true) : nil
        let headerShort = shutdownInHeader ? WorkerFormat.shutdown(id: worker.id, fila: reading?.fila, now: now, short: true, next24h: true) : nil
        let headerBare = headerShort.map { $0.split(separator: " ", maxSplits: 1).dropFirst().joined() }
        if shutdownInHeader {
            ViewThatFits(in: .horizontal) {
                header(off: headerOff, fixedName: true)
                header(off: headerShort, fixedName: true)
                header(off: headerBare, fixedName: true)
                header(off: headerBare, fixedName: false)
            }
        } else {
            // Sem desligamento no cabeçalho, as alternativas são iguais: não há o que medir.
            header(off: nil, fixedName: false)
        }
        if let statusText {
            Text(statusText).font(.system(size: 9, weight: .medium)).foregroundStyle(stateTextColor).lineLimit(1)
        }
    }

    /// Cartão com coluna: à esquerda nome, status e métricas; à direita as seções, do topo do cartão ao fim.
    private var columnsBody: some View {
        AIColumnLayout {
            VStack(alignment: .leading, spacing: 2) {
                headerBlock
                if splitsDisks {
                    metricsAndFooter
                } else {
                    content
                    Spacer(minLength: 0)
                    footer
                }
            }
            column(divider: .leading)
        }
    }

    var body: some View {
        if aiColumn {
            columnsBody
                .padding(7)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .background(RoundedRectangle(cornerRadius: 9, style: .continuous).fill(.background.opacity(0.35)))
                .overlay { if let highlight { RoundedRectangle(cornerRadius: 9, style: .continuous).strokeBorder(highlight, lineWidth: 1) } }
        } else {
            rowsBody
        }
    }

    private var rowsBody: some View {
        VStack(alignment: .leading, spacing: 2) {
            headerBlock
            if aiBelow {
                // Sem Spacer: a seção, de prioridade menor, fica com a sobra da altura depois das métricas e do rodapé.
                content
                column(divider: .top)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                    .layoutPriority(-1)
                footer
            } else if !compact && hasUsageBlocks {
                // Sem coluna nem faixa para as seções: a forma compacta ocupa só a sobra entre as métricas e o rodapé.
                content
                compactSections
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                footerBelowSections
            } else if splitsDisks {
                metricsAndFooter
            } else {
                content
                Spacer(minLength: 0)
                footer
            }
        }
        .padding(7)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(RoundedRectangle(cornerRadius: 9, style: .continuous).fill(.background.opacity(0.35)))
        .overlay { if let highlight { RoundedRectangle(cornerRadius: 9, style: .continuous).strokeBorder(highlight, lineWidth: 1) } }
    }

    @ViewBuilder private var content: some View { content(perVolume: false) }

    @ViewBuilder private func content(perVolume: Bool) -> some View {
        if let reading {
            metrics(reading, perVolume: perVolume).opacity(stale ? 0.45 : 1)
        } else {
            Text(detail ?? "sem leitura").font(.system(size: 9)).foregroundStyle(.secondary).lineLimit(3)
        }
    }

    /// PC com vários volumes, fora do compacto: o disco tem mais de uma forma e a escolha depende da altura do rodapé.
    private var splitsDisks: Bool { !compact && reading.map { PCDisks.rows($0) != nil } == true }

    /// Métricas, folga e rodapé do PC com vários volumes. Ordem de preferência: uma linha por volume com todos os processos do
    /// rodapé; SO e DATA com o rodapé de sempre, que cede processos conforme a altura. A linha por volume nunca tira processo.
    private var metricsAndFooter: some View {
        ViewThatFits(in: .vertical) {
            VStack(alignment: .leading, spacing: 2) {
                content(perVolume: true)
                Spacer(minLength: 0)
                footerLines(processCount: footerProcessBudget)
            }
            VStack(alignment: .leading, spacing: 2) {
                content
                Spacer(minLength: 0)
                footer
            }
        }
    }

    /// Duas linhas por cliente presente na máquina e não desmarcado no clique do cartão. Na primeira, a marca da IA, o plano e a conta, que trunca no fim
    /// ("prefiro@domin…"); na segunda, alinhados depois da marca, os limites como na barra do Mac ("28%·1h14m  100%·1d4h").
    /// Os limites ganham a linha inteira porque, no cartão estreito do horizontal, não caberiam ao lado do e-mail.
    /// Bloco ausente, como num coletor antigo, mostra "—". Conta lida há mais de 30 min esmaece. Sem altura, saem
    /// contas inteiras do fim da lista, nunca meia linha.
    @ViewBuilder private func column(divider: Edge) -> some View {
        let sections = worker.columnSections
        if sections == [.accounts] {
            framed(divider: divider) { accountsBlock(extras: nil) }
        } else if sections.first == .accounts, !WorkerReading.Account.fitVariants(worker.visibleAccounts, extras: true).isEmpty {
            // Contas a mais do mesmo cliente (segunda conta do Claude) e a linha da cota do modelo só aparecem com a altura que sobra
            // das outras seções.
            framed(divider: divider) {
                AccountsFirstLayout {
                    accountsBlock(extras: false)
                    accountsBlock(extras: true)
                    ForEach(sections.dropFirst(), id: \.rawValue) { section in
                        if section == .users { usersBlock } else { volumesBlock }
                    }
                }
            }
        } else {
            framed(divider: divider) {
                VStack(alignment: .leading, spacing: 6) {
                    ForEach(sections, id: \.rawValue) { section in
                        switch section {
                        case .accounts: accountsBlock(extras: nil)
                        case .users: usersBlock
                        case .volumes: volumesBlock
                        }
                    }
                }
            }
        }
    }

    /// Divisor, margem e corte da coluna ou da faixa das seções.
    private func framed<Content: View>(divider: Edge, @ViewBuilder _ content: () -> Content) -> some View {
        content()
            .padding(divider == .leading ? .leading : .top, divider == .leading ? 6 : 4)
            .overlay(alignment: divider == .leading ? .leading : .top) {
                if divider == .leading { Rectangle().fill(.separator).frame(width: 0.5) } else { Rectangle().fill(.separator).frame(height: 0.5) }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .clipped()
    }

    /// `extras` nil: todas as variantes. `false`: só as sem conta a mais. `true`: só as com alguma conta a mais (some se nenhuma couber).
    private func accountsBlock(extras: Bool?) -> some View {
        let list = worker.visibleAccounts
        let variants = WorkerReading.Account.fitVariants(list, extras: extras)
        func section(_ fit: AccountFit) -> some View {
            VStack(alignment: .leading, spacing: 2) {
                if !untitledAccounts {
                    Text("Contas de IA").font(.system(size: 8, weight: .bold)).foregroundStyle(.secondary).lineLimit(1)
                }
                if list.isEmpty {
                    Text(WorkerFormat.missing).font(.system(size: 10)).foregroundStyle(.secondary)
                }
                VStack(alignment: .leading, spacing: CGFloat(fit.spacing)) {
                    ForEach(Array(fit.accounts.enumerated()), id: \.offset) { _, account in accountRow(account, fit: fit) }
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityElement(children: .contain)
            .accessibilityLabel(Text(verbatim: "Contas de IA"))
        }
        return ViewThatFits(in: .vertical) {
            ForEach(Array(variants.enumerated()), id: \.offset) { _, fit in section(fit) }
            Color.clear.frame(height: 0)
        }
    }

    // MARK: Quem está usando e volumes

    private var hasUsageBlocks: Bool { reading?.usuarios != nil || reading?.isFileServer == true }

    /// Tabela compacta, uma linha por pessoa (CPU, memória e disco), com contêineres e sistema no fim (`UsersCardTable`). A
    /// quantidade de pessoas se adapta à altura (as demais viram "mais N"); sem espaço para a tabela, três linhas compactas; sem
    /// espaço nenhum, a seção some.
    private var usersBlock: some View {
        let model = UserTable.make(reading ?? .empty, colors: worker.userColors)
        let window = UserRanking.windowText(reading?.usuarios?.janela_s)
        return ViewThatFits(in: .vertical) {
            // As paradas não gastam uma linha cada: com altura sobrando, uma linha só, "3 parados"; sem ela, saem antes de qualquer pessoa ativa.
            ForEach(cardUserVariants, id: \.id) { variant in
                UsersCardTable(model: model, shown: variant.shown, window: window, showPaused: variant.paused)
            }
            compactUsers
            Color.clear.frame(height: 0)
        }
        .opacity(stale ? 0.45 : 1)
    }

    private var cardUserVariants: [(id: Int, shown: Int, paused: Bool)] {
        let model = UserTable.make(reading ?? .empty, colors: worker.userColors)
        var list: [(shown: Int, paused: Bool)] = model.paused.isEmpty ? [] : [(model.people.count, true)]
        list += UserTable.cardShownCounts(peopleCount: model.people.count).map { ($0, false) }
        return list.enumerated().map { (id: $0.offset, shown: $0.element.shown, paused: $0.element.paused) }
    }

    /// Três linhas, uma por recurso, só com quem mais usa: "CPU ana 12%".
    private var compactUsers: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(UserRanking.Metric.allCases, id: \.rawValue) { metric in
                let top = UserRanking.rank(reading?.usuarios?.itens ?? [], by: metric, limit: 1).first
                HStack(spacing: 4) {
                    Text(metric == .memory ? "RAM" : UserRanking.title(metric)).font(.system(size: 8, weight: .bold)).foregroundStyle(.secondary)
                        .lineLimit(1).fixedSize().frame(width: 26, alignment: .leading)
                    if let top {
                        Text(top.item.nome).lineLimit(1).truncationMode(.middle)
                        Spacer(minLength: 2)
                        Text(UserRanking.text(top.value, metric)).monospacedDigit().lineLimit(1).fixedSize()
                    } else {
                        Text(WorkerFormat.missing).foregroundStyle(.secondary)
                        Spacer(minLength: 0)
                    }
                }
                .font(.system(size: 9)).foregroundStyle(top?.item.isSecondary == true ? AnyShapeStyle(.secondary) : AnyShapeStyle(.primary))
            }
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    private func volumeAlert(_ volume: WorkerReading.Volume) -> AlertLevel? {
        if stale { return nil }
        switch QuotaLevel(volumePercent: volume.usedPercent) {
        case .critical: return .red
        case .warning: return .orange
        case .normal: return nil
        }
    }

    /// Cor viva, para a barra.
    private func volumeColor(_ volume: WorkerReading.Volume) -> Color? { volumeAlert(volume).map(AlertStyle.fill) }

    /// Texto do valor do volume: cor de texto e, no claro, peso `medium` só no alerta.
    private func volumeValue(_ text: String, _ volume: WorkerReading.Volume) -> Text {
        guard let level = volumeAlert(volume) else { return Text(text).foregroundStyle(.secondary) }
        return Text(text).foregroundStyle(AlertStyle.text(level, scheme)).fontWeight(AlertStyle.weight(scheme))
    }

    private func volumeAccessibility(_ volume: WorkerReading.Volume) -> String {
        let level: String
        switch QuotaLevel(volumePercent: volume.usedPercent) {
        case .critical: level = ", quase cheio"
        case .warning: level = ", ocupação alta"
        case .normal: level = ""
        }
        return "\(volume.nome), \(WorkerFormat.percent(volume.usedPercent)) ocupado, \(WorkerFormat.volumeSpace(volume))\(level)"
    }

    /// Uma linha por volume (nome e espaço) e uma barra fina de ocupação. Sem altura, saem volumes do fim da lista.
    private var volumesBlock: some View {
        let list = reading?.volumes ?? []
        func row(_ volume: WorkerReading.Volume) -> some View {
            let color = volumeColor(volume)
            func line(_ value: String) -> some View {
                HStack(spacing: 4) {
                    Text(volume.nome).lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 2)
                    volumeValue(value, volume).monospacedDigit().lineLimit(1).fixedSize()
                }
                .font(.system(size: 9))
            }
            return VStack(alignment: .leading, spacing: 1) {
                ViewThatFits(in: .horizontal) {
                    line(WorkerFormat.volumeSpace(volume))
                    line(WorkerFormat.volumeShort(volume))
                }
                occupancyBar(volume.usedPercent, color: color)
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(Text(verbatim: volumeAccessibility(volume)))
        }
        func section(_ count: Int) -> some View {
            VStack(alignment: .leading, spacing: 3) {
                Text("Volumes").font(.system(size: 8, weight: .bold)).foregroundStyle(.secondary).lineLimit(1)
                ForEach(Array(list.prefix(count).enumerated()), id: \.offset) { _, volume in row(volume) }
            }
            .fixedSize(horizontal: false, vertical: true)
        }
        return ViewThatFits(in: .vertical) {
            ForEach(Array((1...max(1, list.count)).reversed()), id: \.self) { count in section(count) }
            Color.clear.frame(height: 0)
        }
        .opacity(stale ? 0.45 : 1)
    }

    private func occupancyBar(_ percent: Double?, color: Color?) -> some View {
        let fraction = min(1, max(0, (percent ?? 0) / 100))
        return Capsule().fill(.quaternary).frame(height: 3)
            .overlay(alignment: .leading) {
                GeometryReader { proxy in
                    Capsule().fill(color.map { AnyShapeStyle($0) } ?? AnyShapeStyle(.secondary)).frame(width: proxy.size.width * fraction)
                }
            }
    }

    /// Forma compacta, abaixo das métricas, para o cartão sem coluna nem faixa: três linhas de usuários e uma linha por volume.
    /// Só aparece se couber na sobra de altura; nunca tira processos, fila nem hora.
    private var compactSections: some View {
        let volumes = reading?.volumes ?? []
        return ViewThatFits(in: .vertical) {
            ForEach(Array((0...volumes.count).reversed()), id: \.self) { count in
                if count > 0 || reading?.usuarios != nil { compactBody(count) }
            }
            Color.clear.frame(height: 0)
        }
        .opacity(stale ? 0.45 : 1)
    }

    private func compactBody(_ count: Int) -> some View {
        let volumes = reading?.volumes ?? []
        return VStack(alignment: .leading, spacing: 0) {
            if reading?.usuarios != nil { compactUsers }
            ForEach(Array(volumes.prefix(count).enumerated()), id: \.offset) { _, volume in
                HStack(spacing: 4) {
                    Text(volume.nome).lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 2)
                    volumeValue(WorkerFormat.volumeShort(volume), volume).monospacedDigit().lineLimit(1).fixedSize()
                }
                .font(.system(size: 9)).foregroundStyle(.secondary)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text(verbatim: volumeAccessibility(volume)))
            }
        }
        .padding(.top, 3)
        .fixedSize(horizontal: false, vertical: true)
    }

    /// Rodapé do cartão sem coluna: os contêineres só ficam com a altura que sobra depois da forma compacta completa
    /// (usuários e todos os volumes); os volumes nunca cedem lugar a eles.
    private var footerBelowSections: AnyView {
        guard !compact && !containers.isEmpty else { return AnyView(footer) }
        return AnyView(FooterReserveLayout {
            AnyView(footer)
            AnyView(compactBody((reading?.volumes ?? []).count).opacity(0).accessibilityHidden(true))
        }
        .layoutPriority(1))
    }

    private static let markSize: CGFloat = 10

    // MARK: Contas de IA
    // As linhas vêm de `AccountLines` (WorkersTelemetry), a mesma fonte da assinatura de recarga e do VoiceOver. As funções devolvem
    // `AnyView`: a árvore aninhada de tipos opacos estoura a memória do compilador.

    /// Texto com a cor de alerta do nível (laranja a partir de 80%, vermelho a partir de 95%); sem alerta, `normal` ou a cor padrão.
    private func alertText(_ text: String, _ level: QuotaLevel, colored: Bool, normal: Color? = nil) -> Text {
        let alert: AlertLevel? = colored ? (level == .critical ? .red : level == .warning ? .orange : nil) : nil
        if let alert { return Text(text).foregroundStyle(AlertStyle.text(alert, scheme)).fontWeight(AlertStyle.weight(scheme)) }
        if let normal { return Text(text).foregroundStyle(normal) }
        return Text(text)
    }

    /// O limite do modelo ou o bônus, depois do percentual: "fable 18%" ou "fable 18%·2d", em cor secundária (alerta no percentual).
    private func inlineText(_ item: AccountLines.Inline, short: Bool, colored: Bool) -> Text {
        var text = Text("  ") + Text((short ? item.initial : item.label) + " ").foregroundStyle(.secondary)
        text = text + alertText(item.percent, item.level, colored: colored, normal: .secondary)
        if !short, let time = item.time { text = text + Text("·" + time).foregroundStyle(.secondary) }
        return text
    }

    /// Lado esquerdo da linha principal. Forma curta com 5 h: "28%·2h  90%  f 18%".
    private func mainLeft(_ lines: AccountLines, short: Bool, colored: Bool) -> Text {
        guard let main = lines.main else { return Text("") }
        var text = Text("")
        if short, let five = lines.five {
            text = alertText(five.percent, five.level, colored: colored) + Text(five.shortTime.map { "·" + $0 } ?? "").foregroundStyle(.secondary) + Text("  ")
        }
        if let label = main.label { text = text + Text(label + " ").foregroundStyle(.secondary) }
        text = text + alertText(main.percent, main.level, colored: colored)
        if let model = lines.model { text = text + inlineText(model, short: short, colored: colored) }
        if let bonus = lines.bonus { text = text + inlineText(bonus, short: short, colored: colored) }
        return text
    }

    /// Uma linha de limite: o texto à esquerda (nunca cortado) e o tempo na borda direita, em cor secundária. Sem largura, o tempo
    /// perde o detalhe ("14h17m" vira "14h") e, por último, some.
    private func limitRow(_ left: Text, time: String?, shortTime: String?) -> AnyView {
        func row(_ time: String?) -> AnyView {
            AnyView(HStack(spacing: 4) {
                left.lineLimit(1).fixedSize()
                Spacer(minLength: 4)
                if let time { Text(time).foregroundStyle(.secondary).lineLimit(1).fixedSize() }
            })
        }
        guard let time else { return row(nil) }
        return AnyView(ViewThatFits(in: .horizontal) { row(time); row(shortTime ?? time); row(nil) })
    }

    /// As linhas de limite de uma conta: a de 5 h (se houver e se não for a forma curta) e a principal. Sem janela da conta, o erro ou "—".
    private func limitsBlock(_ account: WorkerReading.Account, _ lines: AccountLines, short: Bool, colored: Bool) -> AnyView {
        guard let main = lines.main else {
            // Só a janela do modelo: "—" no lugar da geral (nunca o modelo no lugar do percentual) e o modelo ao lado.
            if let model = lines.model, account.erro == nil {
                let left = Text(WorkerFormat.missing).foregroundStyle(.secondary) + inlineText(model, short: short, colored: colored)
                return AnyView(limitRow(left, time: nil, shortTime: nil).font(.system(size: 9).monospacedDigit())
                    .accessibilityElement(children: .ignore).accessibilityLabel(Text(verbatim: lines.spoken)))
            }
            return AnyView(Text(account.erro ?? WorkerFormat.missing).font(.system(size: 9)).foregroundStyle(.secondary).lineLimit(1))
        }
        var rows: [AnyView] = []
        if !short, let five = lines.five {
            let left = Text((five.label ?? "") + (five.label == nil ? "" : " ")).foregroundStyle(.secondary) + alertText(five.percent, five.level, colored: colored)
            rows.append(limitRow(left, time: five.time, shortTime: five.shortTime))
        }
        rows.append(limitRow(mainLeft(lines, short: short, colored: colored), time: main.time, shortTime: main.shortTime))
        return AnyView(VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(rows.enumerated()), id: \.offset) { _, row in row }
        }
        .font(.system(size: 9).monospacedDigit())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: lines.spoken)))
    }

    /// Marca, plano, e-mail ("Desktop") e, à direita, o número de sessões abertas. O e-mail é quem cede; o número nunca é cortado.
    private func accountHeader(_ account: WorkerReading.Account, _ lines: AccountLines) -> AnyView {
        AnyView(HStack(spacing: 3) {
            AIMark(client: account.cliente, size: Self.markSize)
            if let plan = account.plano {
                Text(plan).font(.system(size: 9, weight: .semibold)).lineLimit(1).fixedSize().layoutPriority(1)
            }
            if let label = account.conta {
                Text(label).font(.system(size: 9)).foregroundStyle(.secondary).lineLimit(1).truncationMode(.tail)
                // Conta do Claude Desktop: o rótulo vem do `id`, nunca do `rotulo` de outro produtor.
                if account.isDesktop {
                    Text("Desktop").font(.system(size: 8)).foregroundStyle(.tertiary).lineLimit(1).fixedSize()
                }
            } else if account.isDesktop {
                Text("Desktop").font(.system(size: 9)).foregroundStyle(.secondary).lineLimit(1)
            } else if account.plano == nil {
                Text(WorkerFormat.missing).font(.system(size: 9)).foregroundStyle(.secondary)
            }
            Spacer(minLength: 4)
            if let count = lines.sessionsText {
                Text(count).font(.system(size: 9).monospacedDigit()).foregroundStyle(.secondary).lineLimit(1).fixedSize().layoutPriority(2)
                    .accessibilityLabel(Text(verbatim: lines.sessionsSpoken ?? count))
            }
        })
    }

    /// Conta com um só identificador (só plano ou só e-mail): uma linha, "marca plano percentual … tempo", e o número de sessões se
    /// couber sem cortar o percentual. Sem largura para ela, volta às duas linhas.
    private func accountRow(_ account: WorkerReading.Account, fit: AccountFit) -> AnyView {
        let dimmed = stale || WorkerFormat.aiStale(account, now: now)
        let lines = WorkerFormat.accountLines(account, now: now)
        let twoLines = AnyView(VStack(alignment: .leading, spacing: 0) {
            accountHeader(account, lines)
            limitsBlock(account, lines, short: fit.shortFiveHour, colored: !dimmed)
                .padding(.leading, Self.markSize + 3)
        }
        .opacity(dimmed ? 0.45 : 1))
        guard fit.compact, account.conta == nil || account.plano == nil, let main = lines.main else { return twoLines }
        func one(sessions: Bool, time: String?) -> AnyView {
            // Cada texto tem o seu `fixedSize`; o HStack não, para o `Spacer` empurrar o tempo (e o número) até a borda direita.
            AnyView(HStack(spacing: 3) {
                AIMark(client: account.cliente, size: Self.markSize)
                if let plan = account.plano { Text(plan).font(.system(size: 9, weight: .semibold)).fixedSize() }
                if let label = account.conta { Text(label).font(.system(size: 9)).foregroundStyle(.secondary).fixedSize() }
                if account.isDesktop { Text("Desktop").font(.system(size: 9)).foregroundStyle(.secondary).fixedSize() }
                mainLeft(lines, short: true, colored: !dimmed).font(.system(size: 9).monospacedDigit()).fixedSize()
                Spacer(minLength: 4)
                // O número vem antes do tempo: o tempo fica na mesma borda direita das contas em duas linhas.
                if sessions, let count = lines.sessionsText {
                    Text(count).font(.system(size: 9).monospacedDigit()).foregroundStyle(.secondary).fixedSize()
                        .padding(.trailing, 3).accessibilityLabel(Text(verbatim: lines.sessionsSpoken ?? count))
                }
                if let time { Text(time).font(.system(size: 9).monospacedDigit()).foregroundStyle(.secondary).fixedSize() }
            }
            .lineLimit(1).opacity(dimmed ? 0.45 : 1))
        }
        return AnyView(ViewThatFits(in: .horizontal) {
            one(sessions: true, time: main.time)
            one(sessions: false, time: main.time)
            one(sessions: false, time: main.shortTime)
            twoLines
        })
    }

    // Roxo e azul: laranja, amarelo e vermelho já são do status. Cartão desatualizado não mostra atividade.
    static let gpuColor = Color.purple
    static let cpuColor = Color.blue
    private var gpuActive: Bool { !stale && WorkerActivity.gpuActive(reading) }
    private var cpuActive: Bool { !stale && WorkerActivity.cpuActive(reading) }
    private var highlight: AnyShapeStyle? {
        switch (gpuActive, cpuActive) {
        case (true, true): AnyShapeStyle(LinearGradient(colors: [Self.gpuColor, Self.cpuColor], startPoint: .topLeading, endPoint: .bottomTrailing))
        case (true, false): AnyShapeStyle(Self.gpuColor)
        case (false, true): AnyShapeStyle(Self.cpuColor)
        default: nil
        }
    }

    private func header(off: String?, fixedName: Bool) -> some View {
        HStack(spacing: 3) {
            Circle().fill(stateColor).frame(width: 6, height: 6)
            Group {
                if fixedName { nameText.fixedSize() } else { nameText }
            }
            Spacer(minLength: 2)
            if let off {
                HStack(spacing: 1) {
                    Image(systemName: "power").font(.system(size: 8)).accessibilityLabel(Text(verbatim: "Desligamento"))
                    Text(off).lineLimit(1).fixedSize()
                }
                .font(.system(size: 9)).foregroundStyle(.secondary)
            }
            if gpuActive { Image(systemName: "cube.fill").font(.system(size: 9)).foregroundStyle(Self.gpuColor).accessibilityLabel(Text(verbatim: "GPU ativa")) }
            if cpuActive { Image(systemName: "cpu.fill").font(.system(size: 9)).foregroundStyle(Self.cpuColor).accessibilityLabel(Text(verbatim: "CPU ativa")) }
        }
    }
    private var nameText: some View {
        Text(worker.displayName).font(.system(size: 11, weight: .semibold)).lineLimit(1).truncationMode(.middle)
    }

    /// Processos, fila, hora da leitura e, à direita da hora, as sessões do Claude (Mac) ou o tempo ligado (workers). No médio, só o
    /// maior processo, que cede o lugar à linha do desligamento. A fila (item e desligamento) só vem de worker; com ela, o grande
    /// perde processos (processos + fila ≤ 3 linhas). O rodapé nunca sai do cartão: sem altura, perde processos de CPU
    /// (`WorkerFormat.footerProcessCounts`); a GPU, a fila, o desligamento e a hora ficam sempre. Onde tudo cabe, nada muda.
    @ViewBuilder private var footer: some View {
        if compact {
            footerLines(processCount: 0)
        } else {
            FooterSlackLayout(slack: Self.footerSlack) {
                footerVariants
            }
            // Sem prioridade, o VStack propõe ao rodapé só parte da sobra e ele perderia processos que cabem.
            .layoutPriority(1)
        }
    }

    /// Quantos processos o rodapé mostra quando há altura para todos.
    private var footerProcessBudget: Int {
        let item = WorkerFormat.queueItem(id: worker.id, fila: reading?.fila, now: now)
        let off = shutdownInHeader ? nil : WorkerFormat.shutdown(id: worker.id, fila: reading?.fila, now: now)
        let queueLines = (item == nil ? 0 : 1) + (off == nil ? 0 : 1)
        // Com algo rodando (item da fila, GPU ou CPU ativa), o grande mostra só o maior processo.
        let running = item != nil || gpuActive || cpuActive
        let budget = tall ? 3 : (running ? min(1, 3 - queueLines) : 3 - queueLines)
        return min((reading?.topProcesses ?? []).count, max(0, min(3, budget)))
    }

    /// O rodapé de 3 processos já entrava até 4 pt na margem inferior do cartão: a escolha da variante tolera essa folga.
    private static let footerSlack: CGFloat = 4

    /// Alternativas do rodapé, da mais cheia para a mais curta. Servidor de arquivos: os contêineres no lugar dos processos,
    /// quantos couberem, com "mais N" se faltar altura.
    private var footerVariants: some View {
        ViewThatFits(in: .vertical) {
            ForEach(footerCounts, id: \.self) { count in
                footerLines(processCount: containers.isEmpty ? count : 0, containerCount: containers.isEmpty ? 0 : count)
            }
        }
    }

    private var footerCounts: [Int] {
        containers.isEmpty ? WorkerFormat.footerProcessCounts(maximum: footerProcessBudget) : ContainerLines.shownCounts(containers.count)
    }

    /// Contêineres do servidor de arquivos, na ordem recebida (vazio em qualquer outra máquina).
    private var containers: [WorkerReading.Container] { reading.map(ContainerLines.containers) ?? [] }

    private func footerLines(processCount: Int, containerCount: Int = 0) -> some View {
        let gpu = reading?.topGPU
        let item = compact ? nil : WorkerFormat.queueItem(id: worker.id, fila: reading?.fila, now: now)
        // No vertical o desligamento fica no cabeçalho, e a linha do rodapé fica livre.
        let off = shutdownInHeader ? nil : WorkerFormat.shutdown(id: worker.id, fila: reading?.fila, now: now)
        let processes = Array((reading?.topProcesses ?? []).prefix(processCount))
        let timeLine = HStack(spacing: 4) {
            Text(WorkerFormat.time(worker.sampledAt)).monospacedDigit()
            Spacer(minLength: 2)
            if let reading {
                Text("ligado \(WorkerFormat.uptime(reading.uptime_s))").monospacedDigit()
            }
        }
        .font(.system(size: 9)).foregroundStyle(.secondary)
        return VStack(alignment: .leading, spacing: 0) {
            if compact {
                if let off { process("power", off, nil) }
                else if let top = (reading?.topProcesses ?? []).first { process("cpu", top.nome ?? WorkerFormat.missing, WorkerFormat.percent(top.cpu)) }
                else if let first = containers.first { containerLine(first) }
            } else {
                ForEach(Array(processes.enumerated()), id: \.offset) { _, p in
                    process("cpu", p.nome ?? WorkerFormat.missing, WorkerFormat.percent(p.cpu))
                }
                ForEach(Array(containers.prefix(containerCount).enumerated()), id: \.offset) { _, c in containerLine(c) }
                if containerCount > 0, containerCount < containers.count {
                    Text("mais \(containers.count - containerCount)").font(.system(size: 9)).foregroundStyle(.secondary).lineLimit(1)
                        .padding(.leading, 11)
                }
                if let gpu { process("cube", gpu.nome ?? WorkerFormat.missing, WorkerFormat.megabytesAsGB(gpu.vram_mb)) }
                if let item { process("tray", item, nil) }
                if let off { process("power", off, nil) }
            }
            timeLine.padding(.top, compact ? 0 : 2)
        }
    }

    private var detail: String? {
        worker.connection?.detalhe?.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty
    }

    /// Só aparece a linha que tem valor; CPU e RAM ficam sempre (`CardLines`). `perVolume`: no PC com vários volumes, uma linha
    /// por volume no lugar de SO e DATA.
    @ViewBuilder private func metrics(_ r: WorkerReading, perVolume: Bool = false) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            row("CPU", CardLines.cpu(r, withLoad: !(compact && !wide)))
            // Igual para NVIDIA e Mac: uso, temperatura e watts; a memória na linha de baixo (no Mac, sobre o limite que o
            // macOS dá à GPU). Sem GPU, ou com a GPU toda nula, as duas linhas não existem.
            if let gpu = CardLines.gpu(r) { row("GPU", gpu) }
            if !compact, let vram = CardLines.vram(r) { row("VRAM", [vram]) }
            if r.isFileServer {
                // Servidor de arquivos (volumes): a linha de disco é só de E/S; o espaço fica na seção Volumes.
                if let io = CardLines.io(r) { row("E/S", io.values, fallback: io.fallback) }
            } else if let disks = PCDisks.rows(r) {
                // PC com vários volumes: SO e DATA (no compacto, só a SO) ou, com altura de sobra, uma linha por volume.
                if compact {
                    diskRow(disks.compact)
                } else if perVolume {
                    ForEach(Array(disks.perVolume.enumerated()), id: \.offset) { _, disk in diskRow(disk) }
                } else {
                    diskRow(disks.system)
                    diskRow(disks.data)
                }
            } else if let ssd = CardLines.ssd(r) {
                row("SSD", ssd.values, fallback: ssd.fallback)
            }
            row("RAM", CardLines.ram(r, withSwap: !(compact && !wide)))
            if let fans = CardLines.fans(r) {
                HStack(spacing: 5) {
                    Image(systemName: "fan").font(.system(size: 8, weight: .semibold)).foregroundStyle(.secondary)
                        .frame(width: 20, alignment: .leading).accessibilityLabel(Text(verbatim: "Ventoinha"))
                    Text(fans).font(.system(size: 10).monospacedDigit()).lineLimit(1)
                }
            }
        }
        // Sem o ajuste vertical, o minimumScaleFactor dos rótulos encolhe o texto.
        .fixedSize(horizontal: false, vertical: true)
    }

    /// Linha de disco de um PC com vários volumes (SO, DATA ou um volume): atividade, temperatura e espaço livre, e as taxas se
    /// sobrar largura. Linha sem nenhum valor não aparece. Só o espaço livre leva cor (laranja a partir de 80% de ocupação,
    /// vermelho a partir de 90%); leitura velha, sem cor.
    @ViewBuilder private func diskRow(_ disk: PCDisks.Row) -> some View {
        if !disk.isEmpty { diskLine(disk) }
    }

    private func diskLine(_ disk: PCDisks.Row) -> some View {
        let alert: AlertLevel? = stale ? nil : (disk.level == .critical ? .red : disk.level == .warning ? .orange : nil)
        func text(_ separator: String, rates: String?, fixed: Bool = true) -> some View {
            var line = Text(disk.values.joined(separator: separator))
            var empty = disk.values.isEmpty
            if let free = disk.free {
                let freeText = alert.map { Text(free).foregroundStyle(AlertStyle.text($0, scheme)).fontWeight(AlertStyle.weight(scheme)) } ?? Text(free).foregroundStyle(.primary)
                line = line + Text(empty ? "" : separator) + freeText
                empty = false
            }
            // O espaço livre vem antes das taxas; elas só entram com largura sobrando.
            if let rates { line = line + Text((empty ? "" : separator) + rates) }
            return line
                .font(.system(size: 10).monospacedDigit()).lineLimit(1).minimumScaleFactor(fixed ? 1 : 0.8)
                .fixedSize(horizontal: fixed, vertical: false)
        }
        return HStack(spacing: 5) {
            Text(disk.label).font(.system(size: 8, weight: .bold)).foregroundStyle(.secondary)
                .lineLimit(1).minimumScaleFactor(0.7).frame(width: 20, alignment: .leading).accessibilityLabel(Text(verbatim: disk.accessibilityLabel))
            ViewThatFits(in: .horizontal) {
                text("  ", rates: disk.rates)
                text(" ", rates: disk.rates)
                text("  ", rates: nil)
                text(" ", rates: nil)
                text(" ", rates: nil, fixed: false)
            }
        }
    }

    /// Sem largura, primeiro aproxima os valores; só então `fallback` tira o que é menos importante.
    private func row(_ label: String, _ values: [String], fallback: [String]? = nil, secondary: Bool = false) -> some View {
        func text(_ items: [String], _ separator: String = "  ") -> some View {
            Text(items.joined(separator: separator)).font(.system(size: 10).monospacedDigit())
                .foregroundStyle(secondary ? .secondary : .primary).lineLimit(1)
        }
        return HStack(spacing: 5) {
            // Coluna da largura de "CPU": "VRAM" encolhe um pouco em vez de alargar a coluna e apertar os valores.
            Text(label).font(.system(size: 8, weight: .bold)).foregroundStyle(.secondary)
                .lineLimit(1).minimumScaleFactor(0.7).frame(width: 20, alignment: .leading)
            ViewThatFits(in: .horizontal) {
                text(values).fixedSize()
                text(values, " ").fixedSize()
                if let fallback {
                    text(fallback).fixedSize()
                    text(fallback, " ").fixedSize()
                }
                text(fallback ?? values, " ").minimumScaleFactor(0.8)
            }
        }
    }

    private static let symbolLabels = ["cpu": "Processo", "cube": "GPU", "tray": "Fila", "power": "Desligamento"]

    /// "espelho_fotos  3%  49 MB": o nome corta no meio, nunca os números; CPU ou memória ausentes saem, sem "—".
    private func containerLine(_ c: WorkerReading.Container) -> some View {
        HStack(spacing: 3) {
            Image(systemName: "shippingbox").font(.system(size: 8))
            Text(c.nome).lineLimit(1).truncationMode(.middle)
            Spacer(minLength: 2)
            if let cpu = ContainerLines.cpuText(c) { Text(cpu).monospacedDigit().lineLimit(1).fixedSize() }
            if let memory = ContainerLines.memoryText(c) { Text(memory).monospacedDigit().lineLimit(1).fixedSize() }
        }
        .font(.system(size: 9)).foregroundStyle(.secondary)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: ContainerLines.accessibilityLabel(c)))
    }

    private func process(_ symbol: String, _ name: String, _ value: String?) -> some View {
        HStack(spacing: 3) {
            Image(systemName: symbol).font(.system(size: 8)).accessibilityLabel(Text(verbatim: Self.symbolLabels[symbol] ?? ""))
            Text(name).lineLimit(1).truncationMode(.middle)
            if let value { Text(value).monospacedDigit().fixedSize() }
        }
        .font(.system(size: 9)).foregroundStyle(.secondary)
    }
}

/// Coluna de seções com prioridade: a primeira vista (contas sem as a mais) pega a altura primeiro, as seções seguintes (usuários,
/// volumes) ficam com o que sobra, e a segunda vista (contas com as a mais) só aparece se couber na altura que as outras
/// deixam. Assim a conta a mais nunca corta usuários nem volumes. Subviews: [contas, contas com a mais, seções...].
struct AccountsFirstLayout: Layout {
    var spacing: CGFloat = 6

    /// Altura de cada subview; a conta com as a mais vence a primeira quando cabe (e a primeira vira 0).
    private func heights(width: CGFloat?, height: CGFloat?, subviews: Subviews) -> [CGFloat] {
        func size(_ i: Int, _ h: CGFloat?) -> CGFloat { subviews[i].sizeThatFits(ProposedViewSize(width: width, height: h.map { max(0, $0) })).height }
        var result = [CGFloat](repeating: 0, count: subviews.count)
        result[0] = size(0, height)
        var rest = height.map { $0 - result[0] - (result[0] > 0 ? spacing : 0) }
        var othersTotal: CGFloat = 0, othersVisible = 0
        for i in 2..<subviews.count {
            result[i] = size(i, rest)
            if result[i] > 0 {
                let gap: CGFloat = (othersVisible > 0 || result[0] > 0) ? spacing : 0
                rest = rest.map { $0 - result[i] - gap }
                othersTotal += result[i] + (othersVisible > 0 ? spacing : 0); othersVisible += 1
            }
        }
        let extended = size(1, height.map { $0 - othersTotal - (othersVisible > 0 ? spacing : 0) })
        if extended > 0 { result[1] = extended; result[0] = 0 }
        return result
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let h = heights(width: proposal.width, height: proposal.height, subviews: subviews)
        let visible = h.filter { $0 > 0 }
        return CGSize(width: proposal.width ?? subviews.map { $0.sizeThatFits(.unspecified).width }.max() ?? 0,
                      height: visible.reduce(0, +) + spacing * CGFloat(max(0, visible.count - 1)))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let h = heights(width: bounds.width, height: bounds.height, subviews: subviews)
        var y = bounds.minY
        for (index, subview) in subviews.enumerated() {
            subview.place(at: CGPoint(x: bounds.minX, y: y), anchor: .topLeading, proposal: ProposedViewSize(width: bounds.width, height: h[index]))
            if h[index] > 0 { y += h[index] + spacing }
        }
    }
}

/// Duas colunas meio a meio: à esquerda as métricas e o rodapé, à direita as contas de IA. As métricas podem cair no texto
/// reduzido; em troca, a coluna de IA trunca menos.
struct AIColumnLayout: Layout {
    var spacing: CGFloat = 6

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let heights = subviews.map { $0.sizeThatFits(.unspecified).height }
        let widths = subviews.map { $0.sizeThatFits(.unspecified).width }
        return CGSize(width: proposal.width ?? widths.reduce(spacing, +), height: proposal.height ?? (heights.max() ?? 0))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard subviews.count == 2 else { return }
        let half = max(0, (bounds.width - spacing) / 2)
        subviews[0].place(at: bounds.origin, proposal: ProposedViewSize(width: half, height: bounds.height))
        subviews[1].place(at: CGPoint(x: bounds.minX + half + spacing, y: bounds.minY), proposal: ProposedViewSize(width: half, height: bounds.height))
    }
}

/// Marca da IA, a mesma da barra do Mac. Cliente sem contorno mostra o nome.
struct AIMark: View {
    var client: String?
    var size: CGFloat

    var body: some View {
        if let client, let loops = ProviderOutlines.loops(for: client) {
            ProviderMarkShape(loops: loops).fill(.primary, style: FillStyle(eoFill: true))
                .frame(width: size, height: size).accessibilityLabel(WorkerFormat.aiClient(client))
        } else {
            Text(WorkerFormat.aiClient(client)).font(.system(size: 9, weight: .semibold)).lineLimit(1).fixedSize()
        }
    }
}

private extension String {
    var nilIfEmpty: String? { isEmpty ? nil : self }
}

/// Propõe `slack` pt a mais de altura ao filho, para a escolha da variante, e devolve a altura real dele. O tamanho e a posição do
/// rodapé ficam como eram, com o excesso de até `slack` pt entrando na margem do cartão.
/// Propõe ao primeiro filho a altura menos a do segundo (só medida, invisível); devolve o tamanho do primeiro.
private struct FooterReserveLayout: Layout {
    private func reserve(_ subviews: Subviews, width: CGFloat?) -> CGFloat {
        subviews.count > 1 ? subviews[1].sizeThatFits(ProposedViewSize(width: width, height: nil)).height : 0
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let first = subviews.first else { return .zero }
        let height = proposal.height.map { $0.isFinite ? max(0, $0 - reserve(subviews, width: proposal.width)) : $0 }
        return first.sizeThatFits(ProposedViewSize(width: proposal.width, height: height))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard let first = subviews.first else { return }
        first.place(at: bounds.origin, anchor: .topLeading, proposal: ProposedViewSize(width: bounds.width, height: bounds.height))
        if subviews.count > 1 {
            subviews[1].place(at: bounds.origin, anchor: .topLeading, proposal: ProposedViewSize(width: bounds.width, height: nil))
        }
    }
}

private struct FooterSlackLayout: Layout {
    var slack: CGFloat

    private func widened(_ proposal: ProposedViewSize) -> ProposedViewSize {
        ProposedViewSize(width: proposal.width, height: proposal.height.map { $0.isFinite ? $0 + slack : $0 })
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        subviews.first?.sizeThatFits(widened(proposal)) ?? .zero
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard let view = subviews.first else { return }
        view.place(at: bounds.origin, anchor: .topLeading, proposal: ProposedViewSize(width: bounds.width, height: bounds.height + slack))
    }
}
