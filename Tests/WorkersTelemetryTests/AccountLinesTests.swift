import XCTest
@testable import WorkersTelemetry

/// Linhas da conta (v28): principal, 5 h, modelo, bônus e sessões. Fixtures sintéticas.
final class AccountLinesTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)
    private func reset(_ seconds: Double) -> Double { now.timeIntervalSince1970 + seconds }
    private func claude(_ windows: [WorkerReading.QuotaWindow], sessions: Int? = nil) -> WorkerReading.Account {
        .init(cliente: "claude", plano: "Ultra", janelas: windows, id: "claude", principal: true, sessoes: sessions)
    }
    private func weekly(_ use: Double = 90) -> WorkerReading.QuotaWindow { .init(id: "weekly", nome: "Semanal", uso: use, reset: reset(51420)) }
    private func fable(_ use: Double, _ seconds: Double) -> WorkerReading.QuotaWindow { .init(id: "weekly_fable", nome: "Fable", uso: use, reset: reset(seconds), escopo: "modelo") }

    func testMainLineWithModelHasNoModelTimeWhenTheResetIsTheSame() {
        let lines = WorkerFormat.accountLines(claude([weekly(), fable(18, 51420 + 30)]), now: now)
        XCTAssertEqual(lines.main?.percent, "90%")
        XCTAssertEqual(lines.model?.label, "fable")
        XCTAssertEqual(lines.model?.percent, "18%")
        XCTAssertNil(lines.model?.time, "mesma renovação (até 1 min): sem tempo do modelo")
        XCTAssertNil(lines.five)
        XCTAssertNotNil(lines.main?.time)
    }

    func testModelTimeAppearsWhenTheResetDiffers() {
        let lines = WorkerFormat.accountLines(claude([weekly(), fable(18, 2 * 86400 + 3600)]), now: now)
        XCTAssertEqual(lines.model?.time, "2d")
    }

    func testFiveHourLineIsOwnLineAndOnlyFiveHourWindowBecomesMain() {
        let session = WorkerReading.QuotaWindow(id: "session", nome: "Sessão", uso: 28, reset: reset(7800))
        let both = WorkerFormat.accountLines(claude([session, weekly()]), now: now)
        XCTAssertEqual(both.five?.label, "5h")
        XCTAssertEqual(both.five?.percent, "28%")
        XCTAssertEqual(both.main?.percent, "90%")
        XCTAssertTrue(both.hasFive)
        let only = WorkerFormat.accountLines(claude([session]), now: now)
        XCTAssertNil(only.five, "a única janela vira a principal")
        XCTAssertEqual(only.main?.label, "5h")
        XCTAssertEqual(only.main?.percent, "28%")
    }

    func testSessionsAreOnlyTheNumberAndSpokenKeepsTheWord() {
        let lines = WorkerFormat.accountLines(claude([weekly()], sessions: 4), now: now)
        XCTAssertEqual(lines.sessionsText, "4")
        XCTAssertEqual(lines.sessionsSpoken, "4 sessões abertas")
        XCTAssertNil(WorkerFormat.accountLines(claude([weekly()], sessions: 0), now: now).sessionsText)
        XCTAssertNil(WorkerFormat.accountLines(claude([weekly()]), now: now).sessionsText)
    }

    func testKiroBonusSharesTheCreditsLine() {
        let kiro = WorkerReading.Account(cliente: "kiro", janelas: [.init(id: "credits", uso: 6, reset: reset(8 * 86400)), .init(id: "bonus", uso: 30, reset: reset(4 * 86400))])
        let lines = WorkerFormat.accountLines(kiro, now: now)
        XCTAssertEqual(lines.main?.percent, "6%")
        XCTAssertEqual(lines.bonus?.label, "bônus")
        XCTAssertEqual(lines.bonus?.percent, "30%")
        XCTAssertEqual(lines.bonus?.time, "4d")
    }

    func testSignatureChangesWithFiveModelBonusAndSessions() {
        let base = WorkerFormat.accountLines(claude([weekly()]), now: now).signature
        let session = WorkerReading.QuotaWindow(id: "session", nome: "Sessão", uso: 28, reset: reset(7800))
        XCTAssertNotEqual(base, WorkerFormat.accountLines(claude([session, weekly()]), now: now).signature)
        XCTAssertNotEqual(base, WorkerFormat.accountLines(claude([weekly(), fable(5, 100)]), now: now).signature)
        XCTAssertNotEqual(base, WorkerFormat.accountLines(claude([weekly()], sessions: 2), now: now).signature)
    }

    func testModelNeverTakesThePlaceOfTheGeneralLimit() {
        let only = WorkerFormat.accountLines(claude([fable(18, 100)]), now: now)
        XCTAssertNil(only.main, "só a janela do modelo: sem principal (a tela mostra \"—\")")
        XCTAssertEqual(only.model?.percent, "18%")
        XCTAssertTrue(only.spoken.hasPrefix("fable 18%"))
        let missing = WorkerReading.QuotaWindow(id: "weekly_fable", nome: "Fable", uso: nil, reset: reset(100), escopo: "modelo")
        XCTAssertNil(WorkerFormat.accountLines(claude([weekly(), missing]), now: now).model, "uso ausente não é zero")
        let codex = WorkerReading.Account(cliente: "codex", janelas: [.init(id: "weekly", uso: 22), .init(id: "weekly_gpt-5.1-codex", uso: 9.5, escopo: "modelo")])
        let lines = WorkerFormat.accountLines(codex, now: now)
        XCTAssertEqual(lines.main?.percent, "22%")
        XCTAssertEqual(lines.model?.label, "gpt-5.1-codex")
    }
}
