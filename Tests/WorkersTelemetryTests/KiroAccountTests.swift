import XCTest
@testable import WorkersTelemetry

final class KiroAccountTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    private func account(_ cliente: String, plano: String, windows: String) throws -> WorkerReading.Account {
        let json = #"{"cliente":"\#(cliente)","plano":"\#(plano)","janelas":[\#(windows)]}"#
        return try JSONDecoder().decode(WorkerReading.Account.self, from: Data(json.utf8))
    }
    private let credits = #"{"id":"credits","nome":"Créditos","uso":6,"reset":1800724000}"#
    private let bonus = #"{"id":"bonus","nome":"Bônus","uso":30,"reset":1800300000}"#

    func testPlanNameDropsPrefixAndCase() throws {
        XCTAssertEqual(try account("kiro", plano: "KIRO PRO MAX", windows: credits).plano, "Pro Max")
        XCTAssertEqual(try account("kiro", plano: "Kiro Pro+", windows: credits).plano, "Pro+")
        XCTAssertEqual(try account("kiro", plano: "PRO MAX", windows: credits).plano, "Pro Max")
        XCTAssertEqual(try account("kiro", plano: "Pro", windows: credits).plano, "Pro")
        XCTAssertNil(try account("kiro", plano: "Unknown", windows: credits).plano)
        XCTAssertEqual(WorkerReading.Account.kiroPlanName("Kirobi"), "Kirobi", "só o prefixo seguido de espaço")
    }

    func testOtherClientsKeepTheirPlan() throws {
        XCTAssertEqual(try account("claude", plano: "PRO", windows: "").plano, "PRO")
        XCTAssertEqual(try account("codex", plano: "Pro 100", windows: "").plano, "Pro 100")
        XCTAssertEqual(try account("claude", plano: "Kiro Pro", windows: "").plano, "Kiro Pro")
    }

    func testCreditsHaveNoLabelButBonusKeepsIt() throws {
        let onlyCredits = try account("kiro", plano: "Pro", windows: credits)
        let onlyLines = WorkerFormat.accountLines(onlyCredits, now: now)
        XCTAssertEqual([onlyLines.main?.label, onlyLines.main?.percent, onlyLines.main?.time], [nil, "6%", "8d9h"])
        XCTAssertNil(onlyLines.bonus)
        let both = try account("kiro", plano: "Pro", windows: credits + "," + bonus)
        let bothLines = WorkerFormat.accountLines(both, now: now)
        XCTAssertEqual([bothLines.main?.percent, bothLines.bonus?.label, bothLines.bonus?.percent, bothLines.bonus?.time], ["6%", "bônus", "30%", "3d"])
    }

    func testVoiceOverStillSaysCredits() throws {
        let both = try account("kiro", plano: "Pro", windows: credits + "," + bonus)
        XCTAssertEqual(WorkerFormat.accountLines(both, now: now).spoken, "créditos 6%·8d9h, bônus 30%·3d")
        let claude = try account("claude", plano: "Max", windows: #"{"id":"session","uso":28,"reset":1800004440}"#)
        XCTAssertEqual(WorkerFormat.accountLines(claude, now: now).spoken, "5h 28%·1h14m", "a única janela de 5 h vira a principal")
    }
}
