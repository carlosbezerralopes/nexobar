import XCTest
@testable import NexoBar
import WorkersTelemetry

/// O `/usage` sem janela de modelo é completado pelo cache de `~/.claude.json` ou pela última leitura boa. Tudo sintético.
final class ClaudeModelCompletionTests: XCTestCase {
    private var home: URL!
    private var memory: ClaudeModelMemory!
    private let now = ISO8601DateFormatter().date(from: "2026-10-23T15:00:00Z")!
    private let reset = "2026-10-28T16:00:00Z"   // "Oct 28 at 1pm (America/Fortaleza)"

    override func setUpWithError() throws {
        home = FileManager.default.temporaryDirectory.appendingPathComponent("NexoBar/completion-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        memory = ClaudeModelMemory()
    }
    override func tearDownWithError() throws { try? FileManager.default.removeItem(at: home) }

    private func screen(model: Int? = nil, extra: String = "") -> String {
        var text = "Current session\n40% 40% used\nResets 12:50pm (America/Fortaleza)\nCurrent week (all models)\n42% 42% used\nResets Oct 28 at 1pm (America/Fortaleza)\n"
        if let model { text += "Current week (Fable)\n\(model)% \(model)% used\nResets Oct 28 at 1pm (America/Fortaleza)\n" }
        return text + extra + "What's contributing to your limits usage?\nTokens 5000\n"
    }
    private func scoped(_ percent: Int, _ name: String, reset: String? = nil) -> String {
        #"{"kind":"weekly_scoped","group":"weekly","percent":\#(percent),"resets_at":"\#(reset ?? self.reset)","scope":{"model":{"id":null,"display_name":"\#(name)"},"surface":null},"scope_key":"\#(name.lowercased())"}"#
    }
    private func writeFile(uuid: String? = "conta-a", cacheUUID: String? = "conta-a", age: TimeInterval = 300, limits: [String]? = nil) throws {
        var root: [String: Any] = ["numStartups": 3]
        if let uuid { root["oauthAccount"] = ["accountUuid": uuid, "emailAddress": "ana@example.com", "organizationType": "claude_max"] }
        if let cacheUUID {
            let items = limits ?? [scoped(18, "Fable")]
            let json = #"{"limits":[{"kind":"weekly_all","percent":42,"resets_at":"\#(reset)"},\#(items.joined(separator: ","))],"seven_day_cowork":{"utilization":77}}"#
            root["cachedUsageUtilization"] = ["fetchedAtMs": (now.timeIntervalSince1970 - age) * 1000, "accountUuid": cacheUUID,
                                              "utilization": try JSONSerialization.jsonObject(with: Data(json.utf8))]
        }
        try JSONSerialization.data(withJSONObject: root).write(to: home.appendingPathComponent(".claude.json"))
    }
    /// O ponto de entrada de produção, com a tela do `/usage` sintética.
    private func read(_ text: String, at date: Date? = nil) throws -> IndicatorReading {
        let when = date ?? now
        return try AIProviderIntegrations.read(.claude, now: when, home: home, memory: memory, locate: { _ in nil }, run: { _, _ in "" },
                                                claudeQuery: { _ in try ClaudeUsageParser.parse(text, now: when) })
    }
    private func ids(_ r: IndicatorReading) -> [String?] { r.windows.map(\.id) }

    func testUsageWithOnlyTheGeneralQuotaGetsTheFableFromTheCache() throws {
        try writeFile()
        let reading = try read(screen())
        XCTAssertEqual(ids(reading), ["session", "weekly_all", "weekly_model_fable"])
        let weekly = try XCTUnwrap(reading.windows.first { $0.id == "weekly_all" }), fable = try XCTUnwrap(reading.windows.first { $0.id == "weekly_model_fable" })
        XCTAssertEqual(weekly.usedPercent, 42, "a cota geral continua a do /usage")
        XCTAssertEqual(fable.usedPercent, 18)
        XCTAssertEqual(fable.resetsAt, weekly.resetsAt)
        XCTAssertEqual(reading.sampledAt, now, "o lido continua o do /usage")
    }

    func testCacheResetInTheRealFileFormatIsAccepted() throws {
        try writeFile(limits: [scoped(18, "Fable", reset: "2026-10-28T16:00:00+00:00")])
        XCTAssertEqual(ids(try read(screen())).count, 3, "o cache real traz o fuso como +00:00")
    }

    func testResultReachesTheMacJSONAsWeeklyFable() throws {
        try writeFile()
        let reading = try read(screen())
        let block = MacTelemetry(home: home, peerAccounts: { [] }).ia([reading])
        let data = try JSONSerialization.data(withJSONObject: ["ia": block])
        let account = try XCTUnwrap(JSONDecoder().decode(WorkerReading.self, from: data).ia?.contas.first)
        XCTAssertEqual(account.modelWindows.map(\.id), ["weekly_fable"])
        XCTAssertEqual(account.modelWindows.first?.nome, "Fable")
        XCTAssertEqual(account.modelWindows.first?.uso, 18)
        XCTAssertEqual(account.accountWindows.map(\.id), ["session", "weekly"])
        XCTAssertFalse(String(decoding: data, as: UTF8.self).contains("conta-a"), "o accountUuid não sai no JSON")
    }

    func testDifferentAccountResetStaleAgeAndPastResetLeaveTheReadingAsIs() throws {
        let plain = try read(screen(), at: now)
        XCTAssertEqual(ids(plain), ["session", "weekly_all"])
        try writeFile(cacheUUID: "conta-b"); XCTAssertEqual(ids(try read(screen())), ["session", "weekly_all"], "conta diferente")
        try writeFile(limits: [scoped(18, "Fable", reset: "2026-10-28T16:03:00Z")]); XCTAssertEqual(ids(try read(screen())), ["session", "weekly_all"], "renovação diferente (3 min)")
        try writeFile(limits: [scoped(18, "Fable", reset: "2026-10-28T16:01:30Z")]); XCTAssertEqual(ids(try read(screen())).count, 3, "dentro da tolerância de 2 min")
        try writeFile(age: 6 * 3600 + 60); XCTAssertEqual(ids(try read(screen())), ["session", "weekly_all"], "cache com mais de 6 h")
        try writeFile(age: 5 * 3600); XCTAssertEqual(ids(try read(screen())).count, 3, "5 h ainda vale")
        try writeFile(uuid: nil); XCTAssertEqual(ids(try read(screen())), ["session", "weekly_all"], "sem a conta logada")
        try writeFile(limits: [scoped(18, "Fable", reset: "2026-10-23T14:00:00Z")]); XCTAssertEqual(ids(try read(screen())), ["session", "weekly_all"])
    }

    func testResetAlreadyPassedNeverCompletes() {
        let past = now.addingTimeInterval(-10)
        let reading = IndicatorReading(id: .claude, value: "40%", detail: "x", sampledAt: now,
                                       windows: [QuotaWindow(name: "Semanal", usedPercent: 42, resetsAt: past, id: "weekly_all")])
        try? writeFile(limits: [scoped(18, "Fable", reset: "2026-10-23T14:59:50Z")])
        XCTAssertEqual(ClaudeModelCompletion.complete(reading, now: now, home: home, memory: memory), reading)
    }

    func testMissingUnreadableAndTooLargeFilesLeaveTheReadingAsIs() throws {
        XCTAssertEqual(ids(try read(screen())), ["session", "weekly_all"], "arquivo ausente")
        let url = home.appendingPathComponent(".claude.json")
        try Data("{ não é json".utf8).write(to: url); XCTAssertEqual(ids(try read(screen())), ["session", "weekly_all"], "ilegível")
        try writeFile()
        var big = try Data(contentsOf: url); big.append(Data(repeating: 32, count: 3 * 1024 * 1024)); try big.write(to: url)
        XCTAssertEqual(ids(try read(screen())), ["session", "weekly_all"], "grande demais")
    }

    func testUsageThatAlreadyHasFableWinsAndTwoModelsAreCompleted() throws {
        try writeFile()
        let withFable = try read(screen(model: 0))
        XCTAssertEqual(ids(withFable), ["session", "weekly_all", "weekly_model_fable"])
        XCTAssertEqual(withFable.windows.first { $0.id == "weekly_model_fable" }?.usedPercent, 0, "vence o /usage, não o cache (18)")
        memory = ClaudeModelMemory()
        try writeFile(limits: [scoped(18, "Fable"), scoped(33, "Opus")])
        let two = try read(screen())
        XCTAssertEqual(two.windows.filter { $0.id?.hasPrefix("weekly_model_") == true }.compactMap(\.usedPercent).sorted(), [18, 33])
        XCTAssertEqual(Set(ids(two).compactMap { $0 }), ["session", "weekly_all", "weekly_model_fable", "weekly_model_opus"])
    }

    func testWithoutCacheTheLastGoodReadingWithTheModelCompletes() throws {
        try writeFile(cacheUUID: nil)
        _ = try read(screen(model: 18))
        let later = now.addingTimeInterval(300)
        XCTAssertEqual(ids(try read(screen(), at: later)), ["session", "weekly_all", "weekly_model_fable"])
        XCTAssertEqual(try read(screen(), at: later).windows.first { $0.id == "weekly_model_fable" }?.usedPercent, 18)
        XCTAssertEqual(ids(try read(screen(), at: now.addingTimeInterval(6 * 3600 + 120))), ["session", "weekly_all"], "dado com mais de 6 h")
    }

    func testPreviousReadingOfAnotherAccountOrWithAnotherResetIsNotUsed() throws {
        try writeFile(cacheUUID: nil)
        _ = try read(screen(model: 18))
        try writeFile(uuid: "conta-b", cacheUUID: nil)
        XCTAssertEqual(ids(try read(screen(), at: now.addingTimeInterval(60))), ["session", "weekly_all"], "outra conta")
        try writeFile(cacheUUID: nil)
        let moved = screen().replacingOccurrences(of: "Oct 28 at 1pm", with: "Oct 29 at 1pm")
        XCTAssertEqual(ids(try read(moved, at: now.addingTimeInterval(60))), ["session", "weekly_all"], "outra renovação")
    }

    func testReadingIsStampedWithTheLoggedAccountAndRejectedIfItChangesDuringTheQuery() throws {
        try writeFile()
        let reading = try read(screen())
        XCTAssertEqual(reading.accountKey, ClaudeAccount.currentKey(home: home))
        XCTAssertNotNil(reading.accountKey)
        XCTAssertFalse(reading.accountKey?.contains("conta-a") ?? true, "a chave não é o UUID")
        XCTAssertThrowsError(try AIProviderIntegrations.read(.claude, now: now, home: home, memory: memory, locate: { _ in nil }, run: { _, _ in "" }, claudeQuery: { [self] _ in
            try writeFile(uuid: "conta-b", cacheUUID: nil)
            return try ClaudeUsageParser.parse(screen(), now: now)
        })) { XCTAssertEqual($0 as? AIReadError, .unavailable) }
    }
}
