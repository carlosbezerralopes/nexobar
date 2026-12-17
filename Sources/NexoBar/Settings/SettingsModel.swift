import SwiftUI

/// Páginas da configuração (plano, seção 5). "Serviço e telemetria" fica de fora até o serviço existir.
enum SettingsPage: String, CaseIterable, Identifiable {
    case overview, widgets, indicators, menuBar, format, accounts, about
    var id: String { rawValue }
    var title: String {
        switch self {
        case .overview: return "Visão geral"
        case .widgets: return "Widgets"
        case .indicators: return "Indicadores"
        case .menuBar: return "Barra de menus"
        case .format: return "Formato dos valores"
        case .accounts: return "Contas de IA"
        case .about: return "Sobre e diagnóstico"
        }
    }
    var symbol: String {
        switch self {
        case .overview: return "square.grid.2x2"
        case .widgets: return "rectangle.3.group"
        case .indicators: return "list.bullet"
        case .menuBar: return "menubar.rectangle"
        case .format: return "textformat.123"
        case .accounts: return "person.crop.circle"
        case .about: return "info.circle"
        }
    }
    /// Aceita o id ou o título, sem acento nem caixa (`--settings-page`).
    init?(argument: String) {
        let key = argument.folding(options: [.diacriticInsensitive, .caseInsensitive], locale: nil)
        guard let page = Self.allCases.first(where: { $0.rawValue.lowercased() == key.lowercased()
            || $0.title.folding(options: [.diacriticInsensitive, .caseInsensitive], locale: nil) == key }) else { return nil }
        self = page
    }
}

/// Página aberta. Pertence ao delegate: a janela é criada uma vez e `openSettings(page:)` a reaproveita.
@MainActor
final class SettingsNavigation: ObservableObject {
    @Published var page: SettingsPage = .overview
    /// Posição (0 a 3) que a página Widgets mostra.
    @Published var widgetPosition = 0
    /// Máquina clicada num widget com escolha própria; a página Widgets mostra o apelido e as contas dela. Nil: só as posições.
    @Published var widgetMachine: String?
    /// Muda a cada clique num cartão: a página Widgets recarrega os dados mesmo se já estiver aberta.
    @Published private(set) var widgetOpened = 0

    /// Abre a página Widgets na posição clicada; `openSettings(page:)` mostra a janela.
    func openWidget(position: Int) {
        widgetPosition = position
        widgetMachine = nil
        widgetOpened += 1
        page = .widgets
    }

    /// Abre a página Widgets na máquina clicada, num cartão de widget com escolha própria de máquinas.
    func openWidget(machine: String) {
        widgetMachine = machine
        widgetOpened += 1
        page = .widgets
    }
}

struct SettingsNotice: Identifiable, Equatable {
    enum Level { case error, warning, info }
    var level: Level
    var text: String
    var id: String { "\(level)-\(text)" }
}

enum SettingsStatus {
    /// O serviço de telemetria ainda não existe no Mac; nenhum dado é inventado.
    static let service = "serviço de telemetria: ainda não disponível"

    /// Avisos só com dado que o app já tem: erro de gravação, pasta do Claude e leituras indisponíveis ou antigas.
    static func notices(items: [IndicatorConfiguration], readings: [IndicatorID: IndicatorReading],
                        cliDirectories: CLIWorkingDirectories, saveError: String?) -> [SettingsNotice] {
        var result: [SettingsNotice] = []
        if let saveError { result.append(.init(level: .error, text: saveError)) }
        let enabled = items.filter { $0.enabled && !$0.id.isNested }
        if enabled.contains(where: { $0.id == .claude }) && cliDirectories.path(for: .claude) == nil {
            result.append(.init(level: .warning, text: "Claude: escolha uma pasta já confiável na CLI (página Contas de IA)."))
        }
        for item in enabled {
            let name = item.label.isEmpty ? item.id.name : item.label
            guard let reading = readings[item.id] else { continue }
            if reading.value == "—" && reading.detail != IndicatorReading.awaitingFirstReading {
                result.append(.init(level: .warning, text: "\(name): \(reading.detail.isEmpty ? "indisponível" : reading.detail)"))
            } else if reading.isStale {
                result.append(.init(level: .info, text: "\(name): leitura antiga, aguardando atualização."))
            }
        }
        return result
    }

    /// Texto do diagnóstico: estado e detalhes já exibidos no app; sem credenciais nem contas.
    static func diagnostic(version: String, system: String, dataDirectory: String, items: [IndicatorConfiguration],
                           readings: [IndicatorID: IndicatorReading], notices: [SettingsNotice]) -> String {
        var lines = ["NexoBar \(version) · \(system)", "Pasta de dados: \(dataDirectory)", "Serviço: \(service)", "", "Indicadores:"]
        for item in items {
            let reading = readings[item.id]
            lines.append("- \(item.id.name) [\(item.enabled ? "ligado" : "desligado")]: \(reading?.value ?? "—")"
                         + ((reading?.detail.isEmpty ?? true) ? "" : " · \(reading!.detail)") + (reading?.isStale == true ? " · leitura antiga" : ""))
        }
        lines.append("")
        lines.append(notices.isEmpty ? "Avisos: nenhum" : "Avisos:")
        lines.append(contentsOf: notices.map { "- \($0.text)" })
        return lines.joined(separator: "\n")
    }
}

extension Dashboard {
    /// Cada mudança grava na hora (`updateAppearance`): não há botão Aplicar.
    func appearanceBinding<T>(_ keyPath: WritableKeyPath<BarAppearance, T>) -> Binding<T> {
        Binding(get: { self.appearance[keyPath: keyPath] },
                set: { newValue in var value = self.appearance; value[keyPath: keyPath] = newValue; self.updateAppearance(value) })
    }
    func itemBinding<T>(_ id: IndicatorID, _ keyPath: WritableKeyPath<IndicatorConfiguration, T>, default fallback: T) -> Binding<T> {
        Binding(get: { self.items.first(where: { $0.id == id })?[keyPath: keyPath] ?? fallback },
                set: { newValue in
                    guard var edit = self.items.first(where: { $0.id == id }) else { return }
                    edit[keyPath: keyPath] = newValue; self.update(edit)
                })
    }
}
