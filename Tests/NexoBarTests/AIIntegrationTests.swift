import XCTest
import SQLite3
@testable import NexoBar

final class AIIntegrationTests: XCTestCase {
    let now = Date(timeIntervalSince1970: 1_792_584_000)
    func testProviderCatalogMatchesWindowsBaseline() {
        XCTAssertEqual(Set(IndicatorID.ai.map(\.rawValue)), Set(["claude","codex","kiro","cursor","grok","copilot","opencode","antigravity","glm"]))
    }
    func testCopilotEntitlementIsNotUnreportedZero() throws {
        XCTAssertThrowsError(try GitHubCopilotUsage.windows(from: Data(#"{"quota_snapshots":{"premium_interactions":{"entitlement":100}}}"#.utf8)))
        let windows = try GitHubCopilotUsage.windows(from: Data(#"{"quota_snapshots":{"premium_interactions":{"entitlement":100,"remaining":63},"completions":{"unlimited":true}}}"#.utf8))
        XCTAssertEqual(windows.count,1)
        XCTAssertEqual(windows[0].usedFraction,0.37)
    }
    func testKiroCreditsPreserveOfficialPercentAndUTC() throws {
        let result = try AIUsageParser.kiro("Monthly credits ███ 61% (60.5 of 100 covered in plan) resets on 2026-11-01", now: now)
        XCTAssertEqual(result.windows[0].usedPercent,61)
        XCTAssertEqual(result.windows[0].used,60.5)
        XCTAssertEqual(result.windows[0].limit,100)
        XCTAssertEqual(result.windows[0].resetsAt, ISO8601DateFormatter().date(from:"2026-11-01T00:00:00Z"))
        XCTAssertEqual(result.windows[0].durationMinutes,44640)
    }
    func testAntigravityRemainingBecomesUsedOnlyOnce() throws {
        let text = "Quota:\n Gemini Models Five Hour Limit Remaining 80% 2026-11-01T00:00:00Z\n Claude and GPT models Weekly Limit Remaining 0% 2026-11-02T00:00:00Z"
        let reading = try AIProviderIntegrations.antigravityCLI(text, now:now)
        XCTAssertEqual(reading.windows.map(\.usedPercent),[20,100])
        XCTAssertThrowsError(try AIProviderIntegrations.antigravityCLI("Quota:\n Gemini Models Five Hour Limit Remaining 101% 2026-11-01T00:00:00Z",now:now))
    }
    func testAntigravityHeaderlessUsageKeepsEachReportedReset() throws {
        AntigravityAccount.shared.reset(); defer { AntigravityAccount.shared.reset() }
        let text = "Gemini Models\tWeekly Limit Remaining\t60%\t2026-12-20T17:00:00Z\n"
            + "Gemini Models\tFive Hour Limit Remaining\t80%\t2026-12-15T16:13:10Z\n"
            + "Claude and GPT models\tWeekly Limit Remaining\t90%\n"
        let reading = try AIProviderIntegrations.read(
            .antigravity, now: now,
            locate: { URL(fileURLWithPath: "/fixture/" + $0) },
            run: { command, binary in
                XCTAssertEqual(binary.lastPathComponent, "agy")
                XCTAssertTrue([["--print", "/usage"], ["login", "--status"]].contains(command.arguments), "só /usage e a conta, nunca outro comando")
                return command.arguments == ["--print", "/usage"] ? text : "Signed in as ana@example.com (Google OAuth)."
            },
            claudeQuery: { _ in throw AIReadError.unavailable }
        )
        XCTAssertEqual(reading.account, "a***@example.com")
        let iso = ISO8601DateFormatter()
        XCTAssertEqual(reading.windows.map(\.usedPercent), [40, 20, 10])
        XCTAssertEqual(reading.windows.map(\.resetsAt), [
            iso.date(from: "2026-12-20T17:00:00Z"), iso.date(from: "2026-12-15T16:13:10Z"), nil
        ])
        XCTAssertThrowsError(try AIProviderIntegrations.antigravityCLI("Please log in\n" + text, now: now))
    }
    func testCodexSupplementalBucketDoesNotChangeHeadline() throws {
        let text = #"{"id":2,"result":{"rateLimitsByLimitId":{"codex":{"primary":{"usedPercent":11}},"spark":{"primary":{"usedPercent":88}}}}}"#
        let reading = try AIUsageParser.codex(text, now:now)
        XCTAssertEqual(reading.value,"11%")
        XCTAssertEqual(reading.windows.map(\.usedPercent),[11,88])
    }
    func testSQLiteReadsLiveWALAndEncodesQuestionMark() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("NexoBar/ai-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at:root,withIntermediateDirectories:true)
        defer { try? FileManager.default.removeItem(at:root) }
        let url = root.appendingPathComponent("state?#.sqlite")
        var writer: OpaquePointer?
        XCTAssertEqual(sqlite3_open(url.path,&writer),SQLITE_OK)
        defer { sqlite3_close(writer) }
        XCTAssertEqual(sqlite3_exec(writer,"PRAGMA journal_mode=WAL; CREATE TABLE fixture(value TEXT); INSERT INTO fixture VALUES('newest');",nil,nil,nil),SQLITE_OK)
        guard let reader = SQLiteStore.open(url) else { return XCTFail("Read-only WAL unavailable") }
        defer { sqlite3_close(reader) }
        XCTAssertEqual(sqlite3_db_readonly(reader,nil),1)
        XCTAssertEqual(SQLiteStore.rows(in:reader,sql:"SELECT value FROM fixture"),["newest"])
        XCTAssertNotEqual(sqlite3_exec(reader,"INSERT INTO fixture VALUES('forbidden')",nil,nil,nil),SQLITE_OK)
    }
    func testRefreshDifferentProvidersCompletesIndependently() async {
        let gate = DispatchSemaphore(value:0)
        let provider = AIProviders(fetch:{ id,date in
            if id == .kiro { _ = gate.wait(timeout:.now()+2) }
            return IndicatorReading(id:id,value:"12%",detail:"fixture",sampledAt:date)
        })
        let slow = Task { await provider.refresh(id:.kiro) }
        try? await Task.sleep(nanoseconds:30_000_000)
        let start = ProcessInfo.processInfo.systemUptime
        let fast = await provider.refresh(id:.codex)
        XCTAssertEqual(fast.id,.codex)
        XCTAssertLessThan(ProcessInfo.processInfo.systemUptime-start,0.5)
        gate.signal(); _ = await slow.value
    }
    func testBackoffSurvivesRestartWithoutCredentials() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("NexoBar/poll-test-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at:root) }
        let provider = AIProviders(fetch:{ _,_ in throw AIReadError.rateLimited },stateDirectory:root)
        _ = await provider.refresh(id:.kiro,at:now)
        let restarted = AIProviders(fetch:{ _,_ in XCTFail("Backoff must prevent this read"); throw AIReadError.unavailable },stateDirectory:root)
        let reading = await restarted.refresh(id:.kiro,at:now.addingTimeInterval(100))
        XCTAssertTrue(reading.detail.contains("pausa"))
        let bytes = try Data(contentsOf:root.appendingPathComponent("ai-poll-state.json"))
        XCTAssertFalse(String(decoding:bytes,as:UTF8.self).contains("accessToken"))
    }
    func testResetWatcherEachWindowOnceAndNoStartupAlert() {
        let watcher = AIQuotaResetWatcher()
        func reading(_ at: Date, _ used: Double, _ reset: Date, stale: Bool = false) -> IndicatorReading {
            IndicatorReading(id:.codex,value:"fixture",detail:"fixture",sampledAt:at,isStale:stale,windows:[
                QuotaWindow(name:"Principal",usedPercent:used,resetsAt:reset,id:"primary"),
                QuotaWindow(name:"Semanal",usedPercent:used,resetsAt:reset,id:"secondary"),
                QuotaWindow(name:"Spark",usedPercent:used,resetsAt:reset,id:"spark.primary")])
        }
        let before = reading(now.addingTimeInterval(-2),60,now.addingTimeInterval(-1))
        let after = reading(now,0,now.addingTimeInterval(3600))
        XCTAssertTrue(watcher.observe(before,now:now).isEmpty)
        XCTAssertEqual(watcher.observe(after,now:now).map(\.windowID),["primary","secondary"])
        XCTAssertTrue(watcher.observe(after,now:now).isEmpty)
        XCTAssertTrue(watcher.observe(reading(now.addingTimeInterval(1),50,now.addingTimeInterval(3600)),now:now.addingTimeInterval(1)).isEmpty)
        let restarted = AIQuotaResetWatcher()
        XCTAssertTrue(restarted.observe(reading(now.addingTimeInterval(-2),80,now.addingTimeInterval(-1),stale:true),now:now).isEmpty)
        XCTAssertTrue(restarted.observe(after,now:now).isEmpty)
    }
    func testResetWatcherNoCorrectionBeforeDeadlineOrTinyUse() {
        let watcher = AIQuotaResetWatcher()
        let before = IndicatorReading(id:.kiro,value:"60%",detail:"fixture",sampledAt:now,windows:[QuotaWindow(name:"Créditos",usedPercent:60,resetsAt:now.addingTimeInterval(300),id:"credits")])
        var after = before; after.sampledAt = now.addingTimeInterval(1); after.windows[0].usedPercent = 0
        XCTAssertTrue(watcher.observe(before,now:now).isEmpty)
        XCTAssertTrue(watcher.observe(after,now:now.addingTimeInterval(1)).isEmpty)
    }

    func testPollStorageOmitsActivityDetailsAndRestrictsPermissions() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("NexoBar/privacy-test-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at:root) }
        let provider = AIProviders(fetch:{ id,date in
            var reading = IndicatorReading(id:id,value:"12%",detail:"fixture",sampledAt:date)
            reading.activity = AIActivitySummary(state:"working",summary:"fixture",detail:"private-project-fixture")
            return reading
        },stateDirectory:root)
        _ = await provider.refresh(id:.claude,at:now)
        let url = root.appendingPathComponent("ai-poll-state.json")
        XCTAssertFalse(String(decoding:try Data(contentsOf:url),as:UTF8.self).contains("private-project-fixture"))
        XCTAssertEqual((try FileManager.default.attributesOfItem(atPath:url.path)[.posixPermissions] as? NSNumber)?.intValue,0o600)
    }

    func testClaudeCacheLimitsKeepOnlyKnownAliasesAndIgnoreTheLegacyKeys() throws {
        let data = Data(#"{"limits":[{"kind":"session","percent":0},{"kind":"weekly_scoped","percent":27},{"kind":"unknown_weekly_offer","percent":27}],"five_hour":{"utilization":98},"seven_day":{"utilization":27},"seven_day_cowork":{"utilization":77}}"#.utf8)
        let reading = try AIUsageParser.claude(data, capturedAt: now)
        XCTAssertEqual(reading.windows.map(\.id), ["session", "weekly_scoped", "unknown_weekly_offer"], "só o limits[]; five_hour e seven_day_* não entram")
        XCTAssertNil(reading.windows.first { $0.id == "unknown_weekly_offer" }?.durationMinutes)
        XCTAssertEqual(reading.windows.first { $0.id == "weekly_scoped" }?.durationMinutes, 10080)
    }

    private func scoped(_ percent: Int, display: String?, key: String?) -> String {
        let model = display.map { #""model":{"id":null,"display_name":"\#($0)"}"# } ?? #""model":null"#
        let k = key.map { #","scope_key":"\#($0)""# } ?? ""
        return #"{"kind":"weekly_scoped","group":"weekly","percent":\#(percent),"percent_precise":\#(percent).4,"resets_at":"2026-12-30T12:00:00Z","scope":{\#(model),"surface":null}\#(k)}"#
    }
    private func cacheReading(_ limits: [String]) throws -> IndicatorReading {
        let data = Data(#"{"limits":[{"kind":"session","percent":10},{"kind":"weekly_all","percent":40},\#(limits.joined(separator: ","))]}"#.utf8)
        return try AIUsageParser.claude(data, capturedAt: now)
    }

    func testCachedScopedLimitBecomesTheModelWindowTheUsageProducesToo() throws {
        let one = MacTelemetry.modelWindows(.claude, try cacheReading([scoped(18, display: "Fable", key: "fable")]).windows)
        XCTAssertEqual(one.map(\.id), ["weekly_fable"])
        XCTAssertEqual(one.map(\.name), ["Fable"])
        XCTAssertEqual(one.map(\.used), [18])
        // A mesma saída pelo `/usage`: id `weekly_model_fable`, nome "Semanal · Fable".
        let usage = MacTelemetry.modelWindows(.claude, [QuotaWindow(name: "Semanal · Fable", usedPercent: 18, resetsAt: one[0].reset, id: "weekly_model_fable")])
        XCTAssertEqual(one.map(\.id), usage.map(\.id))
        XCTAssertEqual(one.map(\.name), usage.map(\.name))
        XCTAssertEqual(one.map(\.used), usage.map(\.used))
        XCTAssertEqual(one.map(\.reset), usage.map(\.reset))
        let fromKey = MacTelemetry.modelWindows(.claude, try cacheReading([scoped(18, display: nil, key: "fable")]).windows)
        XCTAssertEqual(fromKey.map(\.id), ["weekly_fable"], "sem display_name, o scope_key")
    }

    func testSeveralCachedModelsAllEnterAndTheSameModelOnce() throws {
        let reading = try cacheReading([scoped(18, display: "Fable", key: "fable"), scoped(31, display: "Opus", key: "opus"), scoped(19, display: "Fable", key: "fable")])
        XCTAssertEqual(MacTelemetry.modelWindows(.claude, reading.windows).map(\.id), ["weekly_fable", "weekly_opus"])
        XCTAssertEqual(MacTelemetry.modelWindows(.claude, reading.windows).map(\.used), [18, 31])
    }

    func testCachedScopedLimitWithoutModelStaysOutAndTheBarIsUnchanged() throws {
        let without = try cacheReading([scoped(27, display: nil, key: nil)])
        XCTAssertTrue(MacTelemetry.modelWindows(.claude, without.windows).isEmpty)
        XCTAssertEqual(without.windows.filter { $0.id == "weekly_scoped" }.count, 1)
        let withModel = try cacheReading([scoped(18, display: "Fable", key: "fable")])
        let a = QuotaBarPresentation(windows: without.windows), b = QuotaBarPresentation(windows: withModel.windows)
        XCTAssertEqual(a.primary?.id, b.primary?.id)
        XCTAssertEqual(a.secondary?.id, b.secondary?.id)
        XCTAssertEqual(b.primary?.id, "session")
        XCTAssertEqual(b.secondary?.id, "weekly_all", "a barra não mostra janela por modelo")
    }
}
