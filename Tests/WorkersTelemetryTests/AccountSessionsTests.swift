import XCTest
@testable import WorkersTelemetry

final class AccountSessionsTests: XCTestCase {
    private func account(_ extra: String) throws -> WorkerReading.Account {
        try JSONDecoder().decode(WorkerReading.Account.self, from: Data(#"{"cliente":"claude","id":"claude"\#(extra)}"#.utf8))
    }

    func testSessionsDecodeTolerantly() throws {
        XCTAssertEqual(try account(#","sessoes":15"#).sessoes, 15)
        XCTAssertEqual(try account(#","sessoes":0"#).sessoes, 0)
        XCTAssertNil(try account("").sessoes)
        XCTAssertNil(try account(#","sessoes":"15""#).sessoes, "tipo trocado vira ausente")
        XCTAssertNil(try account(#","sessoes":-3"#).sessoes)
    }

    func testTextAndVoiceOver() {
        XCTAssertEqual(WorkerFormat.sessionsText(15), "15 sessões")
        XCTAssertEqual(WorkerFormat.sessionsText(1), "1 sessão")
        XCTAssertNil(WorkerFormat.sessionsText(0))
        XCTAssertNil(WorkerFormat.sessionsText(nil))
        XCTAssertEqual(WorkerFormat.sessionsSpoken(15), "15 sessões abertas")
        XCTAssertEqual(WorkerFormat.sessionsSpoken(1), "1 sessão aberta")
        XCTAssertNil(WorkerFormat.sessionsSpoken(0))
    }

    func testReloadSignatureFollowsTheSessionsAndTheMacFooterShowsUptime() throws {
        func snapshot(_ sessions: Int?) throws -> WorkerSnapshot {
            let s = sessions.map { #","sessoes":\#($0)"# } ?? ""
            let json = #"{"v":1,"host":"mac-exemplo","uptime_s":273600,"claude_sessoes":20,"ia":{"v":1,"contas":[{"cliente":"claude","id":"claude","principal":true,"plano":"Max","janelas":[{"id":"session","uso":10}]\#(s)}]}}"#
            var r = try JSONDecoder().decode(WorkerReading.self, from: Data(json.utf8)); r.recebido = 1000; r.ts = 1000
            return WorkerSnapshot(id: WorkersTelemetry.macID, reading: r, connection: nil)
        }
        let now = Date(timeIntervalSince1970: 1001)
        let a = WorkersTelemetry.displaySignature([try snapshot(5)], now: now), b = WorkersTelemetry.displaySignature([try snapshot(6)], now: now)
        XCTAssertNotEqual(a, b)
        XCTAssertTrue(a.contains(WorkerFormat.uptime(273600)), "o Mac mostra o tempo ligado, como os outros")
    }
}
