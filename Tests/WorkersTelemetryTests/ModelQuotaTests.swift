import XCTest
@testable import WorkersTelemetry

/// Cota geral primeiro; a do modelo na linha de baixo, só com altura. Fixtures sintéticas.
final class ModelQuotaTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)
    private func reset(_ seconds: Double) -> Double { now.timeIntervalSince1970 + seconds }
    private func claude(_ windows: [WorkerReading.QuotaWindow], id: String = "claude") -> WorkerReading.Account {
        .init(cliente: "claude", plano: "Max", janelas: windows, id: id, principal: true)
    }
    private var general: [WorkerReading.QuotaWindow] {
        [.init(id: "session", nome: "Sessão", uso: 28, reset: reset(4440)), .init(id: "weekly", nome: "Semanal", uso: 84, reset: reset(62880))]
    }

    func testModelWindowNeverTakesThePlaceOfTheGeneralQuota() {
        let fable = WorkerReading.QuotaWindow(id: "weekly_fable", nome: "Semanal · Fable", uso: 17, reset: reset(62880), escopo: "modelo")
        for account in [claude(general + [fable]), claude([fable] + general)] {
            let lines = WorkerFormat.accountLines(account, now: now)
            XCTAssertEqual([lines.five?.percent, lines.five?.time, lines.main?.percent, lines.main?.time], ["28%", "1h14m", "84%", "17h28m"], "a ordem no array não muda nada")
            XCTAssertEqual([lines.model?.label, lines.model?.percent], ["fable", "17%"])
            XCTAssertNil(lines.model?.time, "mesma renovação da semanal: sem tempo do modelo")
        }
    }

    func testAccountWithOnlyModelWindowsHasNoMainLimit() {
        let only = claude([.init(id: "weekly_fable", uso: 17, reset: reset(62880), escopo: "modelo")])
        let lines = WorkerFormat.accountLines(only, now: now)
        XCTAssertNil(lines.main, "a tela mostra — e o modelo ao lado")
        XCTAssertTrue(only.accountWindows.isEmpty)
        XCTAssertEqual([lines.model?.label, lines.model?.percent, lines.model?.time], ["fable", "17%", "17h"])
        // Sem escopo, o id `weekly_<modelo>` basta; `weekly_all` é da conta.
        let sonnet = WorkerFormat.accountLines(claude([.init(id: "weekly_sonnet", uso: 9), .init(id: "weekly_all", uso: 40)]), now: now)
        XCTAssertEqual([sonnet.main?.percent, sonnet.model?.label], ["40%", "sonnet"])
    }

    func testOnlyTheModelWithTheHighestUseIsShownWithAlertColors() {
        let account = claude(general + [.init(id: "weekly_sonnet", uso: 40, escopo: "modelo"), .init(id: "weekly_opus", uso: 96, escopo: "modelo"),
                                         .init(id: "weekly_haiku", uso: 96, escopo: "modelo")])
        let model = WorkerFormat.accountLines(account, now: now).model
        XCTAssertEqual([model?.label, model?.percent], ["haiku", "96%"], "empate pelo id")
        XCTAssertNil(model?.time, "sem reset, sem tempo")
        XCTAssertEqual(model?.level, .critical)
        XCTAssertEqual(WorkerFormat.accountLines(claude([.init(id: "weekly_a", uso: 80, escopo: "modelo")]), now: now).model?.level, .warning)
        XCTAssertNil(WorkerFormat.accountLines(claude(general + [.init(id: "weekly_x", uso: nil, escopo: "modelo")]), now: now).model, "uso ausente não é zero")
        XCTAssertNil(WorkerFormat.accountLines(claude(general), now: now).model)
    }

    func testOtherClientsKeepTheirWindowsAndCodexFollowsTheSameRule() {
        let kiro = WorkerFormat.accountLines(WorkerReading.Account(cliente: "kiro", janelas: [.init(id: "credits", uso: 40), .init(id: "bonus", uso: 5)]), now: now)
        XCTAssertEqual([kiro.main?.percent, kiro.bonus?.label, kiro.bonus?.percent], ["40%", "bônus", "5%"], "Kiro: créditos sem rótulo, bônus com")
        XCTAssertNil(kiro.model)
        let agy = WorkerReading.Account(cliente: "antigravity", janelas: [.init(id: "session", uso: 47), .init(id: "weekly_gemini", uso: 3)])
        XCTAssertNil(WorkerFormat.accountLines(agy, now: now).model, "weekly_gemini do Antigravity não é modelo")
        let codex = WorkerFormat.accountLines(WorkerReading.Account(cliente: "codex", janelas: [.init(id: "weekly", uso: 22), .init(id: "weekly_gpt-5.1-codex", uso: 9.5, escopo: "modelo")]), now: now)
        XCTAssertEqual([codex.main?.percent, codex.model?.label, codex.model?.percent], ["22%", "gpt-5.1-codex", "10%"])
    }

    func testDecodeKeepsScopeAndDropsInvalidScope() throws {
        let json = #"{"ia":{"v":1,"contas":[{"cliente":"claude","id":"claude","janelas":[{"id":"weekly","uso":5},{"id":"weekly_a","uso":6,"escopo":"modelo"},{"id":"x","uso":7,"escopo":"conta"}]}]}}"#
        let account = try XCTUnwrap(JSONDecoder().decode(WorkerReading.self, from: Data(json.utf8)).ia?.contas.first)
        XCTAssertEqual(account.janelas.map(\.id), ["weekly", "weekly_a"], "escopo inválido descarta a janela")
        XCTAssertEqual(account.modelWindows.first?.escopo, "modelo")
    }

    private func shape(_ fits: [AccountFit]) -> [String] {
        fits.map { fit in
            fit.compact ? "c\(fit.shortFiveHour ? "5" : ""):\(fit.accounts.count)" : "d\(Int(fit.spacing))\(fit.shortFiveHour ? "s" : ""):\(fit.accounts.count)"
        }
    }

    func testFitVariantsOrderIsCompleteThenSpacingThenShortFiveThenCompact() {
        let weeklyOnly: [WorkerReading.QuotaWindow] = [.init(id: "weekly", nome: "Semanal", uso: 84, reset: reset(62880))]
        let plain = [claude(weeklyOnly + [.init(id: "weekly_fable", uso: 17, escopo: "modelo")]), WorkerReading.Account(cliente: "codex", janelas: [.init(id: "weekly", uso: 3)], id: "codex")]
        XCTAssertEqual(shape(WorkerReading.Account.fitVariants(plain)), ["d2:2", "d1:2", "d0:2", "c:2", "c:1", "c:0"], "sem 5 h: a, b e depois o que já existia")
        let withFive = [claude(general + [.init(id: "weekly_fable", uso: 17, escopo: "modelo")]), plain[1]]
        XCTAssertEqual(shape(WorkerReading.Account.fitVariants(withFive)), ["d2:2", "d1:2", "d0:2", "d0s:2", "c5:2", "c5:1", "c:0"], "com 5 h: a, b, c (forma curta) e só então d")
        XCTAssertEqual(WorkerReading.Account.fitVariants(plain, extras: true), [], "sem conta a mais não há acréscimo")
        let extra = withFive + [claude(weeklyOnly, id: "claude:desktop")]
        XCTAssertEqual(shape(WorkerReading.Account.fitVariants(extra, extras: true)), ["d2:3", "d1:3", "d0:3", "d0s:3", "c5:3"])
    }

    func testFitVariantsNeverGrowInLinesOrSpacing() {
        let list = [claude(general), claude(general, id: "claude:desktop"), WorkerReading.Account(cliente: "codex", janelas: [.init(id: "weekly", uso: 3)], id: "codex")]
        for extras in [nil, false, true] as [Bool?] {
            let fits = WorkerReading.Account.fitVariants(list, extras: extras)
            for (a, b) in zip(fits, fits.dropFirst()) where a.dropped == b.dropped {
                XCTAssertGreaterThanOrEqual(a.lineCount, b.lineCount)
                XCTAssertGreaterThanOrEqual(a.spacing, b.spacing)
            }
        }
        XCTAssertEqual(WorkerReading.Account.fitVariants(list).first?.lineCount, 8, "duas contas com 5 h (3 linhas) e a do codex (2), mais a linha do 5 h do codex só se houver")
    }

    func testPreferredPeerPrefersTheGeneralQuotaThenTheNewest() {
        func peer(_ lido: Double, _ windows: [WorkerReading.QuotaWindow]) -> WorkerReading.Account { .init(cliente: "claude", lido: lido, janelas: windows) }
        let modelOnly = peer(30, [.init(id: "weekly_f", uso: 1, escopo: "modelo")])
        let oldGeneral = peer(10, [.init(id: "weekly", uso: 1)])
        let newGeneral = peer(20, [.init(id: "session", uso: 1)])
        XCTAssertEqual(WorkerReading.Account.preferredPeer([modelOnly, oldGeneral, newGeneral])?.lido, 20)
        XCTAssertEqual(WorkerReading.Account.preferredPeer([modelOnly, peer(5, [])])?.lido, 30)
        XCTAssertNil(WorkerReading.Account.preferredPeer([]))
    }

    func testSignatureChangesWhenOnlyTheModelChanges() throws {
        func snapshot(_ model: Double) throws -> WorkerSnapshot {
            let json = #"{"ia":{"v":1,"contas":[{"cliente":"claude","id":"claude","janelas":[{"id":"weekly","uso":5},{"id":"weekly_f","uso":\#(model),"escopo":"modelo"}]}]}}"#
            return WorkerSnapshot(id: "w", reading: try JSONDecoder().decode(WorkerReading.self, from: Data(json.utf8)), connection: nil)
        }
        XCTAssertNotEqual(WorkersTelemetry.displaySignature([try snapshot(10)], now: now), WorkersTelemetry.displaySignature([try snapshot(11)], now: now))
    }
}
