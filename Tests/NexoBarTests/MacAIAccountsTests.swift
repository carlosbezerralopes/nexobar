import XCTest
@testable import NexoBar
import ProviderGlyphs
import WorkersTelemetry

/// Bloco `ia` do mac.json a partir das leituras da barra, com fixtures sintéticas.
final class MacAIAccountsTests: XCTestCase {
    private var home: URL!
    private let now = Date(timeIntervalSince1970: 1796166700)

    override func setUpWithError() throws {
        home = FileManager.default.temporaryDirectory.appendingPathComponent("NexoBar/mac-ia-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
    }
    override func tearDownWithError() throws { try? FileManager.default.removeItem(at: home) }

    private func claudeConfig(_ json: String) throws { try Data(json.utf8).write(to: home.appendingPathComponent(".claude.json")) }
    private func decode(_ block: [String: Any]) throws -> WorkerReading.IA {
        let data = try JSONSerialization.data(withJSONObject: ["ia": block])
        return try XCTUnwrap(try JSONDecoder().decode(WorkerReading.self, from: data).ia)
    }
    private func reading(_ id: IndicatorID, _ windows: [QuotaWindow], at date: Date? = nil) -> IndicatorReading {
        IndicatorReading(id: id, value: "x", detail: "fonte", sampledAt: date ?? now, windows: windows)
    }

    func testBarReadingsBecomeAccountsWithCanonicalWindows() throws {
        try claudeConfig(#"{"oauthAccount":{"emailAddress":"fulano@exemplo.com","displayName":"Fulano","organizationType":"claude_max","organizationUuid":"00000000-0000-0000-0000-000000000000"}}"#)
        var kiro = reading(.kiro, [QuotaWindow(name: "Créditos", usedPercent: 40, resetsAt: Date(timeIntervalSince1970: 1798761600), id: "credits"),
                                   QuotaWindow(name: "Bônus", usedPercent: 10, id: "bonus")])
        kiro.plan = "Pro"
        var codex = reading(.codex, [QuotaWindow(name: "Semanal", usedPercent: 17, resetsAt: Date(timeIntervalSince1970: 1796500000), id: "primary", durationMinutes: 10080)])
        codex.plan = "Plus"
        let readings = [
            kiro, codex,
            reading(.claude, [QuotaWindow(name: "Sessão", usedPercent: 37.04, resetsAt: Date(timeIntervalSince1970: 1796170000), id: "session"),
                              QuotaWindow(name: "Semanal", usedPercent: 12, resetsAt: Date(timeIntervalSince1970: 1796500000), id: "weekly_all"),
                              QuotaWindow(name: "Semanal · Opus", usedPercent: 90, id: "weekly_model_opus")]),
            reading(.antigravity, [QuotaWindow(name: "Gemini Five Hour Limit", usedPercent: 5, resetsAt: nil, id: "Gemini Five Hour Limit", durationMinutes: 300)]),
        ]
        let ia = try decode(MacTelemetry(home: home).ia(readings))
        XCTAssertEqual(ia.v, 1)
        XCTAssertEqual(ia.contas.map(\.cliente), ["claude", "codex", "kiro", "antigravity"])
        let claude = ia.contas[0]
        XCTAssertEqual(claude.conta, "fulano@exemplo.com")
        XCTAssertEqual(claude.plano, "Max")
        XCTAssertEqual(claude.lido, 1796166700)
        XCTAssertEqual(claude.janelas, [.init(id: "session", nome: "Sessão", uso: 37, reset: 1796170000), .init(id: "weekly", nome: "Semanal", uso: 12, reset: 1796500000)],
                       "as mesmas janelas da barra, sem as de modelo")
        XCTAssertNil(ia.contas[1].conta, "Codex sem consulta nova: sem conta")
        XCTAssertEqual(ia.contas[1].plano, "Plus")
        XCTAssertEqual(ia.contas[1].janelas, [.init(id: "weekly", nome: "Semanal", uso: 17, reset: 1796500000)], "Codex só semanal")
        XCTAssertEqual(ia.contas[2].janelas.map(\.id), ["credits", "bonus"])
        XCTAssertEqual(ia.contas[2].plano, "Pro")
        XCTAssertEqual(ia.contas[3].janelas, [.init(id: "session", nome: "Gemini Five Hour Limit", uso: 5)])
        XCTAssertNil(ia.contas[3].janelas[0].reset)
    }

    func testFailureKeepsTheLastWindowsWithTheOldReadTimeAndTheReason() throws {
        let mac = MacTelemetry(home: home)
        let good = reading(.codex, [QuotaWindow(name: "Principal", usedPercent: 20, id: "primary", durationMinutes: 300)], at: now.addingTimeInterval(-600))
        _ = mac.ia([good])
        let ia = try decode(mac.ia([.unavailable(.codex, "Sessão da CLI indisponível")]))
        let codex = try XCTUnwrap(ia.contas.first)
        XCTAssertEqual(codex.lido, now.addingTimeInterval(-600).timeIntervalSince1970)
        XCTAssertEqual(codex.erro, "Sessão da CLI indisponível")
        XCTAssertEqual(codex.janelas, [.init(id: "session", nome: "Sessão", uso: 20)])
    }

    func testWaitingIsNotAnErrorAndDisabledClientsAreAbsent() throws {
        let ia = try decode(MacTelemetry(home: home).ia([.unavailable(.kiro, IndicatorReading.awaitingFirstReading)]))
        XCTAssertEqual(ia.contas.map(\.cliente), ["kiro"])
        XCTAssertNil(ia.contas[0].erro)
        XCTAssertNil(ia.contas[0].lido)
        XCTAssertTrue(ia.contas[0].janelas.isEmpty)
        XCTAssertTrue(try decode(MacTelemetry(home: home).ia([])).contas.isEmpty)
    }

    func testExplicitNullsFollowTheSchema() throws {
        let block = MacTelemetry(home: home).ia([.unavailable(.antigravity, IndicatorReading.awaitingFirstReading)])
        let account = try XCTUnwrap((block["contas"] as? [[String: Any]])?.first)
        for key in ["conta", "plano", "lido", "erro"] { XCTAssertTrue(account[key] is NSNull, key) }
    }

    func testClaudeAccountFallsBackToDisplayNameAndSkipsUnknownPlans() throws {
        try claudeConfig(#"{"oauthAccount":{"displayName":"Fulano","organizationType":"claude_novo"}}"#)
        XCTAssertEqual(ClaudeAccount(home: home).read(), .init(label: "Fulano", plan: nil))
        try claudeConfig(#"{"oauthAccount":{"emailAddress":"  ","organizationType":"claude_team"}}"#)
        // Mesmo mtime pode ficar em cache; uma leitura nova pelo parse confirma o mapeamento.
        XCTAssertEqual(ClaudeAccount.parse(Data(#"{"oauthAccount":{"emailAddress":"  ","organizationType":"claude_team"}}"#.utf8)), .init(label: nil, plan: "Team"))
        XCTAssertNil(ClaudeAccount.parse(Data(#"{"outro":1}"#.utf8)))
        XCTAssertNil(ClaudeAccount(home: home.appendingPathComponent("vazio")).read())
    }

    func testWrittenMacFileCarriesNoPathOrSecretFields() throws {
        try claudeConfig(#"{"oauthAccount":{"emailAddress":"fulano@exemplo.com","accountUuid":"11111111-1111-1111-1111-111111111111","organizationUuid":"22222222-2222-2222-2222-222222222222"}}"#)
        let directory = home.appendingPathComponent("saida")
        try MacTelemetry(home: home).write(hardware: .init(ai: [reading(.claude, [QuotaWindow(name: "Sessão", usedPercent: 1, id: "session")])]), now: now, directory: directory)
        let text = try String(contentsOf: directory.appendingPathComponent("mac.json"), encoding: .utf8)
        XCTAssertTrue(text.contains("fulano@exemplo.com"))
        for leak in ["1111", "2222", home.path, "token", ".claude.json"] { XCTAssertFalse(text.contains(leak), leak) }
        let snapshot = try XCTUnwrap(WorkersTelemetry.load(directory: directory).first)
        XCTAssertEqual(snapshot.reading?.ia?.contas.first?.conta, "fulano@exemplo.com")
    }

    func testCodexWindowWithoutDurationIsNotLabelledFiveHours() throws {
        let codex = reading(.codex, [QuotaWindow(name: "Principal", usedPercent: 9, id: "primary"),
                                     QuotaWindow(name: "Secundária", usedPercent: 4, id: "secondary", durationMinutes: 10080)])
        let ia = try decode(MacTelemetry(home: home).ia([codex]))
        XCTAssertEqual(ia.contas.first?.janelas, [.init(id: "primary", nome: "Principal", uso: 9), .init(id: "weekly", nome: "Semanal", uso: 4)])
        // Sem rótulo, a principal continua antes da semanal.
        XCTAssertEqual(WorkerFormat.aiWindows(try XCTUnwrap(ia.contas.first), now: now), "9%  4%")
    }

    func testCodexPlanComesFromTheSameRateLimitsResponse() throws {
        let r = try AIUsageParser.codex(#"{"id":2,"result":{"rateLimits":{"planType":"plus","primary":{"usedPercent":23,"windowDurationMins":300}}}}"#, now: now)
        XCTAssertEqual(r.plan, "Plus")
        XCTAssertNil(try AIUsageParser.codex(#"{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":23}}}}"#, now: now).plan)
    }

    func testEveryAIClientHasTheBarMarkInTheSharedModule() {
        for id in IndicatorID.ai { XCTAssertNotNil(ProviderOutlines.loops(for: id.rawValue), id.rawValue) }
        for client in WorkerReading.IA.clients { XCTAssertNotNil(ProviderOutlines.loops(for: client), client) }
        XCTAssertNil(ProviderOutlines.loops(for: "cpu"))
    }
}
