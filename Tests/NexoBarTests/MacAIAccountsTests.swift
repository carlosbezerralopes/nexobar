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
        XCTAssertEqual(claude.conta, "f***@exemplo.com", "o e-mail sai mascarado")
        XCTAssertEqual(claude.plano, "Max")
        XCTAssertEqual(claude.lido, 1796166700)
        XCTAssertEqual(claude.accountWindows, [.init(id: "session", nome: "Sessão", uso: 37, reset: 1796170000), .init(id: "weekly", nome: "Semanal", uso: 12, reset: 1796500000)],
                       "as janelas da conta são as mesmas da barra")
        XCTAssertEqual(claude.modelWindows, [.init(id: "weekly_opus", nome: "Opus", uso: 90, escopo: "modelo")], "a janela por modelo vai à parte (nome como o `/usage` o publica), com escopo")
        XCTAssertNil(ia.contas[1].conta, "Codex sem consulta nova: sem conta")
        XCTAssertEqual(ia.contas[1].plano, "Plus")
        XCTAssertEqual(ia.contas[1].janelas, [.init(id: "weekly", nome: "Semanal", uso: 17, reset: 1796500000)], "Codex só semanal")
        XCTAssertEqual(ia.contas[2].janelas.map(\.id), ["credits", "bonus"])
        XCTAssertEqual(ia.contas[2].plano, "Pro")
        XCTAssertEqual(ia.contas[3].janelas, [.init(id: "session", nome: "Gemini Five Hour Limit", uso: 5)])
        XCTAssertNil(ia.contas[3].janelas[0].reset)
    }

    func testClaudeAccountGetsItsSessionsAndKiroPlanIsNormalized() throws {
        try claudeConfig(#"{"oauthAccount":{"emailAddress":"fulano@exemplo.com","displayName":"Fulano","organizationType":"claude_max","organizationUuid":"00000000-0000-0000-0000-000000000000"}}"#)
        var kiro = reading(.kiro, [QuotaWindow(name: "Créditos", usedPercent: 6, id: "credits")])
        kiro.plan = "KIRO PRO MAX"
        let claude = reading(.claude, [QuotaWindow(name: "Sessão", usedPercent: 10, id: "session")])
        let one = try decode(MacTelemetry(home: home).ia([claude, kiro], sessions: ClaudeSessions(cli: 5, desktop: 15)))
        XCTAssertEqual(one.contas.map(\.cliente), ["claude", "kiro"])
        XCTAssertEqual(one.contas[0].sessoes, 20, "uma conta só do Claude recebe a soma")
        XCTAssertNil(one.contas[1].sessoes, "só as contas do Claude levam sessões")
        XCTAssertEqual(one.contas[1].plano, "Pro Max")
        let none = try decode(MacTelemetry(home: home).ia([claude], sessions: nil))
        XCTAssertNil(none.contas[0].sessoes, "sem contagem, o campo fica ausente (não zero)")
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
        XCTAssertEqual(ClaudeAccount(home: home).read(), .init(label: "Fulano", plan: nil, key: nil))
        try claudeConfig(#"{"oauthAccount":{"emailAddress":"  ","organizationType":"claude_team"}}"#)
        // Mesmo mtime pode ficar em cache; uma leitura nova pelo parse confirma o mapeamento.
        XCTAssertEqual(ClaudeAccount.parse(Data(#"{"oauthAccount":{"emailAddress":"  ","organizationType":"claude_team"}}"#.utf8)), .init(label: nil, plan: "Team", key: nil))
        XCTAssertNil(ClaudeAccount.parse(Data(#"{"outro":1}"#.utf8)))
        XCTAssertNil(ClaudeAccount(home: home.appendingPathComponent("vazio")).read())
    }

    func testWrittenMacFileCarriesNoPathOrSecretFields() throws {
        try claudeConfig(#"{"oauthAccount":{"emailAddress":"fulano@exemplo.com","accountUuid":"11111111-1111-1111-1111-111111111111","organizationUuid":"22222222-2222-2222-2222-222222222222"}}"#)
        let directory = home.appendingPathComponent("saida")
        try MacTelemetry(home: home).write(hardware: .init(ai: [reading(.claude, [QuotaWindow(name: "Sessão", usedPercent: 1, id: "session")])]), now: now, directory: directory)
        let text = try String(contentsOf: directory.appendingPathComponent("mac.json"), encoding: .utf8)
        XCTAssertTrue(text.contains("f***@exemplo.com"))
        for leak in ["1111", "2222", "fulano", home.path, "token", ".claude.json"] { XCTAssertFalse(text.contains(leak), leak) }
        let snapshot = try XCTUnwrap(WorkersTelemetry.load(directory: directory).first)
        XCTAssertEqual(snapshot.reading?.ia?.contas.first?.conta, "f***@exemplo.com")
    }

    func testCodexWindowWithoutDurationIsNotLabelledFiveHours() throws {
        let codex = reading(.codex, [QuotaWindow(name: "Principal", usedPercent: 9, id: "primary"),
                                     QuotaWindow(name: "Secundária", usedPercent: 4, id: "secondary", durationMinutes: 10080)])
        let ia = try decode(MacTelemetry(home: home).ia([codex]))
        XCTAssertEqual(ia.contas.first?.janelas, [.init(id: "primary", nome: "Principal", uso: 9), .init(id: "weekly", nome: "Semanal", uso: 4)])
        // Sem rótulo, a principal continua antes da semanal.
        let lines = WorkerFormat.accountLines(try XCTUnwrap(ia.contas.first), now: now)
        XCTAssertEqual([lines.five?.percent, lines.main?.percent], ["9%", "4%"])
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

    // MARK: Contas do Claude: Claude Code e Desktop

    private let codeUUID = "11111111-2222-4333-8444-555555555555", orgUUID = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee"
    private func desktopConfig(_ json: String) throws {
        let dir = home.appendingPathComponent("Library/Application Support/Claude", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try Data(json.utf8).write(to: dir.appendingPathComponent("config.json"))
    }
    private func codeConfig() throws {
        try claudeConfig(#"{"oauthAccount":{"emailAddress":"fulano@exemplo.com","accountUuid":"\#(codeUUID)","organizationUuid":"\#(orgUUID)","organizationType":"claude_max"}}"#)
    }
    private func claudeReading() -> IndicatorReading { reading(.claude, [QuotaWindow(name: "Sessão", usedPercent: 10, id: "session")]) }
    private let desktopKey = AccountIdentity.key(accountUUID: "99999999-2222-4333-8444-555555555555", organizationUUID: "bbbbbbbb-bbbb-4ccc-8ddd-eeeeeeeeeeee")
    private func desktopJSON() -> String { #"{"lastKnownAccountUuid":"99999999-2222-4333-8444-555555555555","lastActiveOrgUuid":"bbbbbbbb-bbbb-4ccc-8ddd-eeeeeeeeeeee","outro":"segredo-nao-ler"}"# }
    private func peer(_ lido: Double, plan: String, email: String) -> WorkerReading.Account {
        .init(cliente: "claude", conta: email, plano: plan, lido: lido, janelas: [.init(id: "session", nome: "Sessão", uso: 30, reset: 1796170000)], id: "claude", principal: true, chave: desktopKey)
    }

    func testClaudeCodeAccountCarriesIdPrincipalAndKey() throws {
        try codeConfig()
        let ia = try decode(MacTelemetry(home: home, peerAccounts: { [] }).ia([claudeReading()]))
        let code = try XCTUnwrap(ia.contas.first)
        XCTAssertEqual(code.id, "claude"); XCTAssertEqual(code.principal, true)
        XCTAssertEqual(code.chave, AccountIdentity.key(accountUUID: codeUUID, organizationUUID: orgUUID))
        XCTAssertEqual(ia.contas.count, 1, "sem Claude Desktop, nada muda")
    }

    func testDesktopAccountBorrowsEmailPlanAndWindowsFromTheMatchingWorkerAccount() throws {
        try codeConfig(); try desktopConfig(desktopJSON())
        let peers = [peer(1796166000, plan: "Pro", email: "o***@example.com"), peer(1796166600, plan: "Team", email: "n***@example.com")]
        let ia = try decode(MacTelemetry(home: home, peerAccounts: { peers }).ia([claudeReading()]))
        XCTAssertEqual(ia.contas.map(\.id), ["claude:desktop", "claude"], "quem lê (WorkerReading) põe o Desktop antes do terminal")
        let desktop = ia.contas[0]
        XCTAssertEqual(desktop.principal, false); XCTAssertEqual(desktop.chave, desktopKey); XCTAssertEqual(desktop.rotulo, "Desktop")
        XCTAssertEqual(desktop.conta, "n***@example.com", "o par de lido mais recente"); XCTAssertEqual(desktop.plano, "Team")
        XCTAssertEqual(desktop.lido, 1796166600)
        XCTAssertEqual(desktop.janelas, [.init(id: "session", nome: "Sessão", uso: 30, reset: 1796170000)])
        XCTAssertNil(desktop.erro)
    }

    func testMacJSONKeepsTheTerminalAccountFirstWhileTheReaderPutsTheDesktopFirst() throws {
        try codeConfig(); try desktopConfig(desktopJSON())
        let block = MacTelemetry(home: home, peerAccounts: { [] }).ia([claudeReading()])
        XCTAssertEqual((block["contas"] as? [[String: Any]])?.compactMap { $0["id"] as? String }, ["claude", "claude:desktop"], "o arquivo não muda de ordem")
        XCTAssertEqual(try decode(block).contas.map(\.id), ["claude:desktop", "claude"])
    }

    // MARK: Conta trocada no terminal

    private func claudeReading(key: String?, used: Double = 40) -> IndicatorReading {
        var r = reading(.claude, [QuotaWindow(name: "Sessão", usedPercent: used, id: "session")]); r.accountKey = key; return r
    }
    private func otherAccountConfig(_ uuid: String = "99999999-2222-4333-8444-555555555555") throws {
        try claudeConfig(#"{"oauthAccount":{"emailAddress":"nova@exemplo.com","accountUuid":"\#(uuid)","organizationUuid":"\#(orgUUID)","organizationType":"claude_pro"}}"#)
    }

    func testAccountChangedAfterTheReadingNeverShowsOldNumbersWithTheNewEmail() throws {
        try codeConfig()
        let oldKey = try XCTUnwrap(ClaudeAccount.currentKey(home: home))
        let mac = MacTelemetry(home: home, peerAccounts: { [] })
        var good = try decode(mac.ia([claudeReading(key: oldKey)])).contas[0]
        XCTAssertEqual(good.janelas.count, 1); XCTAssertEqual(good.conta, "f***@exemplo.com")
        try otherAccountConfig()
        try FileManager.default.setAttributes([.modificationDate: Date().addingTimeInterval(60)], ofItemAtPath: home.appendingPathComponent(".claude.json").path)
        good = try decode(mac.ia([claudeReading(key: oldKey)])).contas[0]
        XCTAssertEqual(good.conta, "n***@exemplo.com")
        XCTAssertEqual(good.plano, "Pro", "o plano é o da conta nova, não o da leitura antiga")
        XCTAssertTrue(good.janelas.isEmpty, "sem números até a próxima leitura")
        XCTAssertNil(good.lido); XCTAssertNil(good.erro)
        XCTAssertEqual(good.chave, ClaudeAccount.currentKey(home: home))
        // A leitura seguinte, já da conta nova, volta com os números.
        let newKey = try XCTUnwrap(ClaudeAccount.currentKey(home: home))
        XCTAssertEqual(try decode(mac.ia([claudeReading(key: newKey, used: 2)])).contas[0].janelas.first?.uso, 2)
    }

    func testFailureRightAfterTheAccountChangeDoesNotResurrectTheOldNumbers() throws {
        try codeConfig()
        let oldKey = try XCTUnwrap(ClaudeAccount.currentKey(home: home))
        let mac = MacTelemetry(home: home, peerAccounts: { [] })
        _ = mac.ia([claudeReading(key: oldKey)])
        try otherAccountConfig()
        try FileManager.default.setAttributes([.modificationDate: Date().addingTimeInterval(60)], ofItemAtPath: home.appendingPathComponent(".claude.json").path)
        let failed = try decode(mac.ia([.unavailable(.claude, "Sessão indisponível")])).contas[0]
        XCTAssertTrue(failed.janelas.isEmpty, "o lastGood da conta antiga é descartado")
        XCTAssertEqual(failed.conta, "n***@exemplo.com"); XCTAssertEqual(failed.erro, "Sessão indisponível")
    }

    func testReadingWithoutAKeyOrOfTheSameAccountIsKept() throws {
        try codeConfig()
        let key = try XCTUnwrap(ClaudeAccount.currentKey(home: home))
        let mac = MacTelemetry(home: home, peerAccounts: { [] })
        XCTAssertEqual(try decode(mac.ia([claudeReading(key: key)])).contas[0].janelas.count, 1)
        XCTAssertEqual(try decode(mac.ia([claudeReading(key: nil)])).contas[0].janelas.count, 1, "sem chave guardada, nada a comparar")
    }

    func testTerminalChangedToTheDesktopAccountBecomesASingleLineWithTheSessionSum() throws {
        try codeConfig(); try desktopConfig(desktopJSON())
        let mac = MacTelemetry(home: home, peerAccounts: { [] })
        XCTAssertEqual(try decode(mac.ia([claudeReading()])).contas.count, 2)
        try claudeConfig(#"{"oauthAccount":{"emailAddress":"nova@exemplo.com","accountUuid":"99999999-2222-4333-8444-555555555555","organizationUuid":"bbbbbbbb-bbbb-4ccc-8ddd-eeeeeeeeeeee"}}"#)
        try FileManager.default.setAttributes([.modificationDate: Date().addingTimeInterval(60)], ofItemAtPath: home.appendingPathComponent(".claude.json").path)
        let block = mac.ia([claudeReading()], sessions: ClaudeSessions(cli: 3, desktop: 5))
        let contas = try XCTUnwrap(block["contas"] as? [[String: Any]])
        XCTAssertEqual(contas.count, 1); XCTAssertEqual(contas[0]["sessoes"] as? Int, 8)
        XCTAssertEqual(contas[0]["chave"] as? String, desktopKey)
    }

    func testDesktopWithoutPeerHasEmptyFieldsAndSurvivesAClaudeCodeFailure() throws {
        try codeConfig(); try desktopConfig(desktopJSON())
        let ia = try decode(MacTelemetry(home: home, peerAccounts: { [] }).ia([.unavailable(.claude, "Sessão indisponível")]))
        XCTAssertEqual(ia.contas.map(\.id), ["claude:desktop", "claude"])
        let desktop = ia.contas[0]
        XCTAssertNil(desktop.conta); XCTAssertNil(desktop.plano); XCTAssertNil(desktop.lido); XCTAssertNil(desktop.erro); XCTAssertTrue(desktop.janelas.isEmpty)
        XCTAssertEqual(ia.contas[1].erro, "Sessão indisponível")
    }

    func testDesktopEqualToClaudeCodeIsASingleLine() throws {
        try codeConfig()
        try desktopConfig(#"{"lastKnownAccountUuid":"\#(codeUUID)","lastActiveOrgUuid":"\#(orgUUID)"}"#)
        XCTAssertEqual(try decode(MacTelemetry(home: home, peerAccounts: { [] }).ia([claudeReading()])).contas.map(\.id), ["claude"])
    }

    func testMissingOrInvalidDesktopConfigChangesNothing() throws {
        try codeConfig()
        XCTAssertEqual(try decode(MacTelemetry(home: home, peerAccounts: { [] }).ia([claudeReading()])).contas.count, 1)
        for bad in ["não é json", "[1,2]", #"{"lastActiveOrgUuid":"x"}"#, #"{"lastKnownAccountUuid":""}"#, #"{"lastKnownAccountUuid":5}"#] {
            try desktopConfig(bad)
            XCTAssertNil(ClaudeDesktopAccount.parse(Data(bad.utf8)), bad)
            XCTAssertEqual(try decode(MacTelemetry(home: home, peerAccounts: { [] }).ia([claudeReading()])).contas.count, 1, bad)
        }
    }

    func testDesktopFileWritesOnlyTheKeyNeverTheUUIDsOrOtherData() throws {
        try codeConfig(); try desktopConfig(desktopJSON())
        let directory = home.appendingPathComponent("saida")
        try MacTelemetry(home: home, peerAccounts: { [] }).write(hardware: .init(ai: [claudeReading()]), now: now, directory: directory)
        let text = try String(contentsOf: directory.appendingPathComponent("mac.json"), encoding: .utf8)
        for leak in ["99999999-2222", "bbbbbbbb-bbbb", "segredo", "11111111-2222", "fulano@"] { XCTAssertFalse(text.contains(leak), leak) }
        XCTAssertTrue(text.contains(desktopKey))
    }

    func testModelWindowsAreMappedToContractIdsPerClient() {
        func w(_ id: String, _ used: Double?) -> QuotaWindow { QuotaWindow(name: id, usedPercent: used, id: id) }
        let claude = MacTelemetry.modelWindows(.claude, [w("session", 1), w("weekly_all", 2), w("seven_day_opus", 3), w("weekly_sonnet", 4), w("weekly_model_Fable 2!", 5),
                                                         w("weekly_scoped", 6), w("seven_day", 7), w("weekly_opus", 8), w("weekly_x", nil)])
        XCTAssertEqual(claude.map(\.id), ["weekly_opus", "weekly_sonnet", "weekly_fable_2"], "sem duplicata, sem weekly_scoped (não nomeia o modelo) e sem uso ausente")
        XCTAssertEqual(claude.map(\.used), [3, 4, 5])
        let codex = MacTelemetry.modelWindows(.codex, [w("primary", 1), w("secondary", 2), w("spark.primary", 10), w("spark.secondary", 20), w("deep.primary", 30), w("code_review.secondary", 40)])
        XCTAssertEqual(codex.map(\.id), ["weekly_deep", "weekly_spark"], "balde de revisão fora; secundária antes da principal")
        XCTAssertEqual(codex.map(\.used), [30, 20])
        for id in [IndicatorID.kiro, .antigravity] { XCTAssertTrue(MacTelemetry.modelWindows(id, [w("weekly_opus", 1), w("a.secondary", 1)]).isEmpty) }
        XCTAssertEqual(MacTelemetry.modelSlug(String(repeating: "A", count: 60))?.count, 48)
    }

    func testDesktopPrefersThePeerWithTheGeneralQuotaThenTheNewest() throws {
        try codeConfig(); try desktopConfig(desktopJSON())
        let modelOnly = WorkerReading.Account(cliente: "claude", conta: "n***@example.com", plano: "Team", lido: 1796166900,
                                              janelas: [.init(id: "weekly_fable", nome: "fable", uso: 17, reset: 1796170000, escopo: "modelo")], id: "claude", principal: true, chave: desktopKey)
        let general = WorkerReading.Account(cliente: "claude", conta: "o***@example.com", plano: "Pro", lido: 1796166000,
                                            janelas: [.init(id: "weekly", nome: "Semanal", uso: 84, reset: 1796170000),
                                                      .init(id: "weekly_fable", nome: "fable", uso: 17, reset: 1796170000, escopo: "modelo")], id: "claude", principal: true, chave: desktopKey)
        let ia = try decode(MacTelemetry(home: home, peerAccounts: { [modelOnly, general] }).ia([claudeReading()]))
        let desktop = ia.contas[0]
        XCTAssertEqual(desktop.plano, "Pro", "a leitura com a cota geral vence a mais recente")
        XCTAssertEqual(desktop.janelas.map(\.id), ["weekly", "weekly_fable"])
        XCTAssertEqual(desktop.modelWindows.first?.escopo, "modelo", "o escopo passa adiante")
        let onlyModel = try decode(MacTelemetry(home: home, peerAccounts: { [modelOnly] }).ia([claudeReading()]))
        XCTAssertEqual(onlyModel.contas[0].plano, "Team", "sem nenhuma com a geral, a mais recente")
    }
}
