import XCTest
@testable import NexoBar

final class SettingsPagesTests: XCTestCase {
    func testPagesUseThePlanNamesWithoutAServicePage() {
        XCTAssertEqual(SettingsPage.allCases.map(\.title), ["Visão geral", "Widgets", "Indicadores", "Barra de menus", "Formato dos valores", "Contas de IA", "Sobre e diagnóstico"])
        XCTAssertEqual(SettingsPage(argument: "menuBar"), .menuBar)
        XCTAssertEqual(SettingsPage(argument: "Visão geral"), .overview)
        XCTAssertEqual(SettingsPage(argument: "visao geral"), .overview)
        XCTAssertNil(SettingsPage(argument: "servico"))
    }

    @MainActor func testNavigationKeepsTheChosenPage() {
        let navigation = SettingsNavigation()
        XCTAssertEqual(navigation.page, .overview)
        navigation.page = .accounts
        XCTAssertEqual(navigation.page, .accounts)
    }

    @MainActor func testWidgetsPageOpensOnTheClickedPositionOrMachine() {
        let navigation = SettingsNavigation()
        navigation.openWidget(machine: "worker-a")
        XCTAssertEqual(navigation.page, .widgets)
        XCTAssertEqual(navigation.widgetMachine, "worker-a")
        let opened = navigation.widgetOpened
        navigation.openWidget(position: 2)
        XCTAssertNil(navigation.widgetMachine, "a posição clicada sai da máquina")
        XCTAssertEqual(navigation.widgetPosition, 2)
        XCTAssertEqual(navigation.widgetOpened, opened + 1, "cada clique recarrega a página")
    }

    func testNoticesUseOnlyExistingState() {
        var items = IndicatorConfiguration.defaults
        var readings: [IndicatorID: IndicatorReading] = [:]
        for id in IndicatorID.allCases { readings[id] = .unavailable(id, IndicatorReading.awaitingFirstReading) }
        // Primeira leitura pendente não é falha; falta a pasta do Claude, que está ligado por padrão.
        var notices = SettingsStatus.notices(items: items, readings: readings, cliDirectories: CLIWorkingDirectories(), saveError: nil)
        XCTAssertEqual(notices.map(\.level), [.warning])
        XCTAssertTrue(notices[0].text.hasPrefix("Claude: escolha uma pasta"))

        readings[.codex] = .unavailable(.codex, "Sessão do Codex ausente")
        readings[.cpu] = IndicatorReading(id: .cpu, value: "10%", detail: "", sampledAt: Date(), isStale: true)
        notices = SettingsStatus.notices(items: items, readings: readings, cliDirectories: CLIWorkingDirectories(claude: "/tmp/x"), saveError: "Falha ao salvar")
        XCTAssertEqual(notices.first, SettingsNotice(level: .error, text: "Falha ao salvar"))
        XCTAssertTrue(notices.contains(SettingsNotice(level: .warning, text: "Codex: Sessão do Codex ausente")))
        XCTAssertTrue(notices.contains(SettingsNotice(level: .info, text: "CPU: leitura antiga, aguardando atualização.")))

        // Indicador desligado não gera aviso.
        items = items.map { var item = $0; item.enabled = false; return item }
        XCTAssertTrue(SettingsStatus.notices(items: items, readings: readings, cliDirectories: CLIWorkingDirectories(), saveError: nil).isEmpty)
    }

    func testServiceStateIsNeverInvented() {
        XCTAssertEqual(SettingsStatus.service, "serviço de telemetria: ainda não disponível")
        let text = SettingsStatus.diagnostic(version: "0.4.0", system: "macOS", dataDirectory: "/tmp/d", items: [], readings: [:], notices: [])
        XCTAssertTrue(text.contains(SettingsStatus.service))
        XCTAssertTrue(text.contains("Avisos: nenhum"))
    }
}
