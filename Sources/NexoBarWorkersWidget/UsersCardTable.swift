import SwiftUI
import WorkersTelemetry

/// Tabela compacta de "Quem está usando" no cartão do Workers: uma linha por pessoa, com CPU, memória e disco, e contêineres e
/// sistema no fim (mesma lógica do widget Uso por usuário: `UserTable`). O disco some quando falta largura. Cada instância mostra
/// `shown` pessoas, com as demais em "mais N"; o cartão tenta `UserTable.cardShownCounts` da maior para a menor e escolhe a
/// primeira que cabe na altura (`ViewThatFits`).
struct UsersCardTable: View {
    @Environment(\.colorScheme) private var scheme
    var model: UserTable.Model
    var shown: Int
    var window: String?
    /// Com altura, uma linha "N parados" depois das pessoas ativas.
    var showPaused = false

    private static let font: CGFloat = 9
    private static let columns: [(metric: UserRanking.Metric, width: CGFloat)] = [(.cpu, 25), (.memory, 35), (.disk, 44)]

    var body: some View {
        let split = UserTable.collapse(model.people, shown: shown)
        let theme = UsersTheme(dark: scheme == .dark)
        return VStack(alignment: .leading, spacing: 2) {
            title
            // O disco só entra se couber: a largura ideal do nome é mínima, e a do conjunto com o disco decide.
            ViewThatFits(in: .horizontal) {
                table(split, theme, metrics: Self.columns.map(\.metric))
                table(split, theme, metrics: [.cpu, .memory])
            }
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    private var title: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 4) {
                Text("Quem está usando").font(.system(size: 8, weight: .bold)).foregroundStyle(.secondary).lineLimit(1).fixedSize()
                if let window {
                    Spacer(minLength: 2)
                    Text("média de \(window)").font(.system(size: 8)).foregroundStyle(.tertiary).lineLimit(1).fixedSize()
                }
            }
            Text("Quem está usando").font(.system(size: 8, weight: .bold)).foregroundStyle(.secondary).lineLimit(1).truncationMode(.tail)
        }
    }

    private func width(_ metric: UserRanking.Metric) -> CGFloat { Self.columns.first { $0.metric == metric }?.width ?? 30 }

    private func table(_ split: (rows: [UserTable.Row], more: UserTable.More?), _ theme: UsersTheme, metrics: [UserRanking.Metric]) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 4) {
                Text("Pessoa").frame(minWidth: 0, idealWidth: 58, maxWidth: .infinity, alignment: .leading)
                ForEach(metrics, id: \.rawValue) { metric in Text(metric == .memory ? "Mem." : UserRanking.title(metric)).frame(width: width(metric), alignment: .trailing) }
            }
            .font(.system(size: 8, weight: .bold)).foregroundStyle(.secondary).lineLimit(1)
            .accessibilityHidden(true)
            ForEach(Array(split.rows.enumerated()), id: \.offset) { _, row in line(row, theme, metrics) }
            if let more = split.more {
                HStack(spacing: 4) {
                    Text(more.title).foregroundStyle(.secondary).lineLimit(1).frame(minWidth: 0, idealWidth: 58, maxWidth: .infinity, alignment: .leading).padding(.leading, 8)
                    ForEach(metrics, id: \.rawValue) { metric in Text(more.text(metric)).monospacedDigit().lineLimit(1).frame(width: width(metric), alignment: .trailing) }
                }
                .font(.system(size: Self.font))
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text(verbatim: more.accessibilityLabel))
            }
            if showPaused, !model.paused.isEmpty {
                Text(UserTable.pausedText(model.paused.count)).foregroundStyle(.secondary).lineLimit(1).padding(.leading, 8)
                    .font(.system(size: Self.font))
            }
            ForEach(Array(model.machine.enumerated()), id: \.offset) { _, row in line(row, theme, metrics) }
        }
    }

    private func line(_ row: UserTable.Row, _ theme: UsersTheme, _ metrics: [UserRanking.Metric]) -> some View {
        HStack(spacing: 4) {
            HStack(spacing: 3) {
                RoundedRectangle(cornerRadius: 1.5, style: .continuous).fill(row.isMachine ? theme.machine(row.name) : theme.person(row.colorIndex)).frame(width: 5, height: 5)
                Text(row.name).lineLimit(1).truncationMode(.middle)
            }
            .foregroundStyle(row.isMachine ? AnyShapeStyle(.secondary) : AnyShapeStyle(.primary))
            .frame(minWidth: 0, idealWidth: 58, maxWidth: .infinity, alignment: .leading)
            ForEach(metrics, id: \.rawValue) { metric in
                Text(row.text(metric)).monospacedDigit().lineLimit(1).frame(width: width(metric), alignment: .trailing)
                    .foregroundStyle(row.isMachine ? AnyShapeStyle(.secondary) : AnyShapeStyle(.primary))
            }
        }
        .font(.system(size: Self.font))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: row.accessibilityLabel))
    }
}
