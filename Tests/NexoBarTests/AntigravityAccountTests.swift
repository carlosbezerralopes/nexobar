import XCTest
@testable import NexoBar

/// Conta do Antigravity pelo `agy login --status`, com comandos sintéticos.
final class AntigravityAccountTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_792_584_000)
    private let usage = "Quota:\n Gemini Models Five Hour Limit Remaining 53% 2026-11-01T00:00:00Z"
    private let status = "Signed in as fulano@example.com (Google OAuth).\n"

    override func setUp() { AntigravityAccount.shared.reset() }
    override func tearDown() { AntigravityAccount.shared.reset() }

    private func read(at date: Date? = nil, status: @escaping () throws -> String, ran: ((AISessionPolicy.Command) -> Void)? = nil) throws -> IndicatorReading {
        try AIProviderIntegrations.read(.antigravity, now: date ?? now, locate: { URL(fileURLWithPath: "/bin/\($0)") },
                                        run: { command, _ in ran?(command); return command.arguments == ["login", "--status"] ? try status() : self.usage },
                                        claudeQuery: { _ in throw AIReadError.unavailable })
    }

    func testParseKeepsOnlyTheMaskedEmail() {
        XCTAssertEqual(AIProviderIntegrations.antigravityAccount("Signed in as fulano@example.com (Google OAuth)."), "f***@example.com")
        XCTAssertEqual(AIProviderIntegrations.antigravityAccount("\nSigned in as ana.lima@example.org.\n"), "a***@example.org")
        for text in ["", "Not signed in", "Signed in as someone (Google OAuth)", "Signed in as @example.com", "novo formato: fulano@example.com"] {
            XCTAssertNil(AIProviderIntegrations.antigravityAccount(text), text)
        }
    }

    func testReadingCarriesTheMaskedAccountAndRunsOnlyUsageThenStatus() throws {
        var commands: [[String]] = []
        let reading = try read(status: { self.status }, ran: { commands.append($0.arguments) })
        XCTAssertEqual(reading.account, "f***@example.com")
        XCTAssertEqual(reading.windows.first?.usedPercent, 47)
        XCTAssertEqual(commands, [["--print", "/usage"], ["login", "--status"]])
        XCTAssertFalse(String(describing: reading).contains("fulano"))
    }

    func testAccountIsKeptForAnHourAndFailuresNeverBreakTheQuota() throws {
        var statusRuns = 0
        _ = try read(status: { statusRuns += 1; return self.status })
        _ = try read(at: now.addingTimeInterval(3599), status: { statusRuns += 1; return self.status })
        XCTAssertEqual(statusRuns, 1)
        let later = try read(at: now.addingTimeInterval(3600), status: { statusRuns += 1; return self.status })
        XCTAssertEqual(statusRuns, 2); XCTAssertEqual(later.account, "f***@example.com")

        AntigravityAccount.shared.reset()
        for failure in [{ throw AIReadError.timedOut }, { throw AIReadError.authentication }, { "formato novo sem conta" }] as [() throws -> String] {
            AntigravityAccount.shared.reset()
            let reading = try read(status: failure)
            XCTAssertNil(reading.account); XCTAssertEqual(reading.windows.first?.usedPercent, 47, "a cota continua")
        }
    }

    func testMissingAccountIsRetriedSoonerThanAFoundOne() throws {
        var runs = 0
        _ = try read(status: { runs += 1; throw AIReadError.timedOut })
        _ = try read(at: now.addingTimeInterval(299), status: { runs += 1; return self.status })
        XCTAssertEqual(runs, 1)
        let retry = try read(at: now.addingTimeInterval(300), status: { runs += 1; return self.status })
        XCTAssertEqual(runs, 2); XCTAssertEqual(retry.account, "f***@example.com")
    }

    func testUsageAuthenticationFailureClearsTheStoredAccount() throws {
        _ = try read(status: { self.status })
        XCTAssertThrowsError(try AIProviderIntegrations.read(.antigravity, now: now, locate: { URL(fileURLWithPath: "/bin/\($0)") },
                                                              run: { _, _ in "Please log in" }, claudeQuery: { _ in throw AIReadError.unavailable })) {
            XCTAssertEqual($0 as? AIReadError, .authentication)
        }
        var runs = 0
        _ = try read(at: now.addingTimeInterval(60), status: { runs += 1; return "Signed in as outra@example.com (Google OAuth)." })
        XCTAssertEqual(runs, 1, "o login pode ter mudado: lê de novo")
    }

    func testCodexPlanUsesTheClientNames() {
        XCTAssertEqual(AIUsageParser.codexPlan("prolite"), "Pro 100"); XCTAssertEqual(AIUsageParser.codexPlan("pro"), "Pro 200")
        XCTAssertEqual(AIUsageParser.codexPlan("promax"), "Pro 500"); XCTAssertEqual(AIUsageParser.codexPlan("plus"), "Plus")
        XCTAssertNil(AIUsageParser.codexPlan("unknown"))
    }

    func testMacFileCarriesTheMaskedAntigravityAccount() throws {
        var reading = IndicatorReading(id: .antigravity, value: "x", detail: "fonte", sampledAt: now, windows: [QuotaWindow(name: "Gemini Five Hour Limit", usedPercent: 47, id: "Gemini Five Hour Limit", durationMinutes: 300)])
        reading.account = "f***@example.com"
        let home = FileManager.default.temporaryDirectory.appendingPathComponent("NexoBar/agy-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: home) }
        let block = MacTelemetry(home: home, peerAccounts: { [] }).ia([reading])
        let conta = try XCTUnwrap((block["contas"] as? [[String: Any]])?.first)
        XCTAssertEqual(conta["conta"] as? String, "f***@example.com")
    }
}
