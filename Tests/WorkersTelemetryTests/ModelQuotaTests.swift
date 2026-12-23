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
        let account = claude(general + [fable])
        XCTAssertEqual(WorkerFormat.aiWindows(account, now: now), "28%·1h14m  84%·17h28m")
        XCTAssertEqual(WorkerFormat.aiModelQuota(account, now: now), .init(text: "fable 17%·17h28m", level: .normal))
        // Antes do modelo, no array, não muda nada: o modelo não vai ao slot semanal.
        XCTAssertEqual(WorkerFormat.aiWindows(claude([fable] + general), now: now), "28%·1h14m  84%·17h28m")
    }

    func testAccountWithOnlyModelWindowsShowsDashAndKeepsTheModelLine() {
        let only = claude([.init(id: "weekly_fable", uso: 17, reset: reset(62880), escopo: "modelo")])
        XCTAssertEqual(WorkerFormat.aiWindows(only, now: now), "—")
        XCTAssertTrue(only.accountWindows.isEmpty)
        XCTAssertEqual(WorkerFormat.aiModelQuota(only, now: now)?.text, "fable 17%·17h28m")
        // Sem escopo, o id `weekly_<modelo>` basta; `weekly_all` é da conta.
        XCTAssertEqual(WorkerFormat.aiWindows(claude([.init(id: "weekly_sonnet", uso: 9), .init(id: "weekly_all", uso: 40)]), now: now), "40%")
    }

    func testOnlyTheModelWithTheHighestUseIsShownWithAlertColors() {
        let account = claude(general + [.init(id: "weekly_sonnet", uso: 40, escopo: "modelo"), .init(id: "weekly_opus", uso: 96, escopo: "modelo"),
                                         .init(id: "weekly_haiku", uso: 96, escopo: "modelo")])
        let model = WorkerFormat.aiModelQuota(account, now: now)
        XCTAssertEqual(model?.text, "haiku 96%", "empate pelo id; sem reset, sem tempo")
        XCTAssertEqual(model?.level, .critical)
        XCTAssertEqual(WorkerFormat.aiModelQuota(claude([.init(id: "weekly_a", uso: 80, escopo: "modelo")]), now: now)?.level, .warning)
        XCTAssertNil(WorkerFormat.aiModelQuota(claude(general + [.init(id: "weekly_x", uso: nil, escopo: "modelo")]), now: now), "uso ausente não é zero")
        XCTAssertNil(WorkerFormat.aiModelQuota(claude(general), now: now))
    }

    func testOtherClientsKeepTheirWindowsAndCodexFollowsTheSameRule() {
        let kiro = WorkerReading.Account(cliente: "kiro", janelas: [.init(id: "credits", uso: 40), .init(id: "bonus", uso: 5)])
        XCTAssertEqual(WorkerFormat.aiWindows(kiro, now: now), "40%  bônus 5%", "Kiro: créditos sem rótulo, bônus com")
        XCTAssertNil(WorkerFormat.aiModelQuota(kiro, now: now))
        let agy = WorkerReading.Account(cliente: "antigravity", janelas: [.init(id: "session", uso: 47), .init(id: "weekly_gemini", uso: 3)])
        XCTAssertNil(WorkerFormat.aiModelQuota(agy, now: now))
        let codex = WorkerReading.Account(cliente: "codex", janelas: [.init(id: "weekly", uso: 22), .init(id: "weekly_gpt-5.1-codex", uso: 9.5, escopo: "modelo")])
        XCTAssertEqual(WorkerFormat.aiWindows(codex, now: now), "22%")
        XCTAssertEqual(WorkerFormat.aiModelQuota(codex, now: now)?.text, "gpt-5.1-codex 10%")
    }

    func testDecodeKeepsScopeAndDropsInvalidScope() throws {
        let json = #"{"ia":{"v":1,"contas":[{"cliente":"claude","id":"claude","janelas":[{"id":"weekly","uso":5},{"id":"weekly_a","uso":6,"escopo":"modelo"},{"id":"x","uso":7,"escopo":"conta"}]}]}}"#
        let account = try XCTUnwrap(JSONDecoder().decode(WorkerReading.self, from: Data(json.utf8)).ia?.contas.first)
        XCTAssertEqual(account.janelas.map(\.id), ["weekly", "weekly_a"], "escopo inválido descarta a janela")
        XCTAssertEqual(account.modelWindows.first?.escopo, "modelo")
    }

    func testFitVariantsDropTheModelLineBeforeAnythingElse() {
        let list = [claude(general + [.init(id: "weekly_fable", uso: 17, escopo: "modelo")]), WorkerReading.Account(cliente: "codex", janelas: [.init(id: "weekly", uso: 3)], id: "codex")]
        func summary(_ extras: Bool?) -> [String] {
            WorkerReading.Account.fitVariants(list, extras: extras).map { "\($0.compact ? "c" : "d")\($0.models ? "+m" : ""):\($0.accounts.count)" }
        }
        XCTAssertEqual(summary(nil), ["d+m:2", "d:2", "c:2", "c:1", "c:0"], "linha do modelo primeiro; nunca na forma compacta")
        XCTAssertEqual(summary(false), ["d:2", "c:2", "c:1", "c:0"], "a base não leva a linha do modelo")
        XCTAssertEqual(summary(true), ["d+m:2"], "o modelo é o acréscimo que só cabe com a sobra")
        let plain = [claude(general)]
        XCTAssertEqual(WorkerReading.Account.fitVariants(plain, extras: true), [])
        XCTAssertFalse(WorkerReading.Account.fitVariants(plain).contains { $0.models })
        // Com conta a mais: tudo com modelo, tudo sem modelo, e só então a forma compacta.
        let extra = list + [claude(general, id: "claude:desktop")]
        XCTAssertEqual(WorkerReading.Account.fitVariants(extra, extras: true).map { "\($0.compact ? "c" : "d")\($0.models ? "+m" : ""):\($0.accounts.count)" }, ["d+m:3", "d:3", "c:3"])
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
