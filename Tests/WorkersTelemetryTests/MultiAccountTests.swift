import XCTest
@testable import WorkersTelemetry

/// Máscara de e-mail, `chave` e várias contas do mesmo cliente (fixtures sintéticas e os vetores do contrato).
final class MultiAccountTests: XCTestCase {
    private func vectors() throws -> [String: Any] {
        let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        let data = try Data(contentsOf: root.appendingPathComponent("fixtures/telemetria/vetor-chave-mascara.json"))
        return try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
    }
    private func ia(_ accounts: String) throws -> WorkerReading.IA {
        let json = #"{"v":1,"host":"servidor-exemplo","ia":{"v":1,"contas":[\#(accounts)]}}"#
        return try XCTUnwrap(JSONDecoder().decode(WorkerReading.self, from: Data(json.utf8)).ia)
    }
    private let principal = #"{"cliente":"claude","id":"claude","principal":true,"chave":"b3be10ca3d13aee8","conta":"a***@example.com","plano":"Max"}"#
    private let second = #"{"cliente":"claude","id":"claude:3edc293f","principal":false,"chave":"24adca8ee1170f3f","conta":"c***@example.com","plano":"Pro"}"#

    func testMaskAndKeyFollowTheContractVectors() throws {
        let v = try vectors()
        for item in try XCTUnwrap(v["mascara"] as? [[String: Any]]) {
            XCTAssertEqual(AccountIdentity.maskEmail(item["email"] as! String), item["mascara"] as? String, item["email"] as! String)
        }
        for item in try XCTUnwrap(v["chave"] as? [[String: Any]]) {
            let key = AccountIdentity.key(accountUUID: item["accountUuid"] as? String, organizationUUID: item["organizationUuid"] as? String, email: item["email"] as? String)
            XCTAssertEqual(AccountIdentity.keyInput(accountUUID: item["accountUuid"] as? String, organizationUUID: item["organizationUuid"] as? String, email: item["email"] as? String), item["entrada"] as? String)
            XCTAssertEqual(key, item["chave"] as? String)
        }
        XCTAssertNil(AccountIdentity.maskEmail("@x.com"))
    }

    func testFullEmailFromAnOldProducerIsMaskedOnDecode() throws {
        let contas = try ia(#"{"cliente":"claude","conta":"fulano@exemplo.com"},{"cliente":"codex","conta":"c***@example.com"},{"cliente":"kiro","conta":"@sem.com"},{"cliente":"antigravity","conta":"Fulano"}"#).contas
        XCTAssertEqual(contas.map(\.conta), ["f***@exemplo.com", "c***@example.com", nil, "Fulano"], "mascarado, já mascarado fica igual, @ na posição 0 some, sem @ continua")
    }

    func testTwoClaudeAccountsAreKeptWithThePrincipalFirst() throws {
        let contas = try ia("\(second),\(principal),{\"cliente\":\"codex\",\"conta\":null}").contas
        XCTAssertEqual(contas.map(\.cliente), ["claude", "claude", "codex"])
        XCTAssertEqual(contas.map(\.id), ["claude", "claude:3edc293f", nil])
        XCTAssertEqual(contas[0].conta, "a***@example.com"); XCTAssertEqual(contas[1].plano, "Pro")
    }

    func testRepeatedIDOrKeyIsDroppedAndOldCollectorKeepsTheFirstOnly() throws {
        let sameID = second.replacingOccurrences(of: "claude:3edc293f", with: "claude")
        XCTAssertEqual(try ia("\(principal),\(sameID)").contas.count, 1)
        let sameKey = second.replacingOccurrences(of: "24adca8ee1170f3f", with: "b3be10ca3d13aee8")
        XCTAssertEqual(try ia("\(principal),\(sameKey)").contas.map(\.id), ["claude"])
        let old = try ia(#"{"cliente":"claude","conta":"x***@a.com"},{"cliente":"claude","conta":"y***@a.com"}"#).contas
        XCTAssertEqual(old.map(\.conta), ["x***@a.com"], "sem id: só o primeiro do cliente, como antes")
    }

    func testHidingClaudeHidesEveryClaudeAccountAndSignatureCoversThem() throws {
        var r = try JSONDecoder().decode(WorkerReading.self, from: Data(#"{"v":1,"host":"h","ia":{"contas":[\#(principal),\#(second)]}}"#.utf8)); r.recebido = 1000
        var w = WorkerSnapshot(id: "h", reading: r, connection: nil)
        XCTAssertEqual(w.visibleAccounts.count, 2)
        let now = Date(timeIntervalSince1970: 1001)
        let both = WorkersTelemetry.displaySignature([w], now: now)
        w.hiddenAccounts = ["claude"]
        XCTAssertTrue(w.visibleAccounts.isEmpty)
        var one = r; one.ia?.contas.removeLast()
        XCTAssertNotEqual(both, WorkersTelemetry.displaySignature([WorkerSnapshot(id: "h", reading: one, connection: nil)], now: now))
    }

    func testDesktopIsRecognisedByIDNeverByLabel() throws {
        let contas = try ia(#"{"cliente":"claude","id":"claude:desktop","principal":false,"rotulo":"Desktop","conta":"a***@x.com"},{"cliente":"claude","id":"claude","principal":true,"rotulo":"Desktop"}"#).contas
        XCTAssertEqual(contas.map(\.isDesktop), [true, false], "o Desktop vem antes; é reconhecido pelo id")
    }

    private let desktop = #"{"cliente":"claude","id":"claude:desktop","principal":false,"rotulo":"Desktop","chave":"c71a753e2151186f","conta":"d***@example.com","plano":"Pro","janelas":[{"id":"weekly","uso":10}]}"#
    private let codex = #"{"cliente":"codex","id":"codex","principal":true,"plano":"Pro 100"}"#

    func testDesktopComesBeforeTheTerminalAccountAndClientsKeepTheirOrder() throws {
        let contas = try ia([principal, second, codex, desktop].joined(separator: ",")).contas
        XCTAssertEqual(contas.map(\.id), ["claude:desktop", "claude", "claude:3edc293f", "codex"], "Desktop, principal, as outras na ordem de chegada; o Codex depois do Claude")
        let nonClaude = try ia([codex, principal].joined(separator: ",")).contas
        XCTAssertEqual(nonClaude.map(\.cliente), ["claude", "codex"])
    }

    func testWithoutHeightOnlyTheDesktopStaysWhenOneClaudeAccountFits() throws {
        let list = try ia([principal, desktop, codex].joined(separator: ",")).contas
        XCTAssertEqual(WorkerReading.Account.extraIndices(list), [1], "a conta a mais (a primeira a sair) é a do terminal")
        let variants = WorkerReading.Account.dropVariants(list).map { $0.map(\.id!) }
        XCTAssertEqual(variants, [["claude:desktop", "claude", "codex"], ["claude:desktop", "codex"], ["claude:desktop"], []])
    }

    func testSameKeyKeepsTheEntryWithReadingAndTheDesktopLabelOnlyWhenTheyDiffer() throws {
        let same = #""chave":"b3be10ca3d13aee8""#
        let desktopSame = #"{"cliente":"claude","id":"claude:desktop","principal":false,"rotulo":"Desktop",\#(same)}"#
        let withReading = try ia([principal.replacingOccurrences(of: #""plano":"Max""#, with: #""plano":"Max","janelas":[{"id":"weekly","uso":55}]"#), desktopSame].joined(separator: ",")).contas
        XCTAssertEqual(withReading.map(\.id), ["claude"], "o Desktop sem janelas não esconde os números da principal")
        XCTAssertEqual(withReading.first?.janelas.first?.uso, 55)
        let desktopHasReading = #"{"cliente":"claude","id":"claude:desktop","principal":false,\#(same),"janelas":[{"id":"weekly","uso":77}]}"#
        let bare = try ia([principal, desktopHasReading].joined(separator: ",")).contas
        XCTAssertEqual(bare.map(\.id), ["claude:desktop"], "só o Desktop tem leitura: ele fica")
        XCTAssertEqual(bare.first?.janelas.first?.uso, 77)
        let tie = try ia([principal, desktopSame].joined(separator: ",")).contas
        XCTAssertEqual(tie.map(\.id), ["claude"], "empate: a que não é Desktop, sem o rótulo")
        XCTAssertFalse(tie[0].isDesktop)
    }

    func testAccountVariantsDropTheExtraClaudeAccountFirst() {
        func a(_ client: String, _ id: String) -> WorkerReading.Account { .init(cliente: client, id: id) }
        let list = [a("claude", "claude"), a("claude", "claude:desktop"), a("codex", "codex"), a("kiro", "kiro")]
        XCTAssertEqual(WorkerReading.Account.extraIndices(list), [1])
        let variants = WorkerReading.Account.dropVariants(list).map { $0.map(\.id!) }
        XCTAssertEqual(variants, [["claude", "claude:desktop", "codex", "kiro"], ["claude", "codex", "kiro"], ["claude", "codex"], ["claude"], []])
    }

    func testFitVariantsTryCompactFormBeforeDroppingAnyAccount() {
        func a(_ client: String, _ id: String) -> WorkerReading.Account { .init(cliente: client, id: id) }
        let list = [a("claude", "claude"), a("claude", "claude:desktop"), a("codex", "codex")]
        func summary(_ extras: Bool?) -> [String] {
            WorkerReading.Account.fitVariants(list, extras: extras).map { "\($0.compact ? "c" : "d"):\($0.accounts.map(\.id!).joined(separator: "+"))" }
        }
        let all = "claude+claude:desktop+codex"
        XCTAssertEqual(summary(nil), ["d:" + all, "d:" + all, "d:" + all, "c:" + all, "c:claude+codex", "c:claude", "c:"], "duas linhas com 2, 1 e 0 pt entre contas, compacta e só então cortes")
        XCTAssertEqual(summary(true), ["d:" + all, "d:" + all, "d:" + all, "c:" + all], "com a conta a mais: as formas cheias e a compacta")
        XCTAssertEqual(summary(false), ["d:claude+codex", "d:claude+codex", "d:claude+codex", "c:claude+codex", "c:claude", "c:"])
        let plain = WorkerReading.Account.fitVariants([a("claude", "claude"), a("codex", "codex")])
        XCTAssertEqual(plain.map(\.compact), [false, false, false, true, true, true])
        XCTAssertEqual(plain.map { $0.accounts.count }, [2, 2, 2, 2, 1, 0])
        XCTAssertEqual(plain.map(\.spacing), [2, 1, 0, 0, 0, 0])
    }

    func testCodexPlanNamesFollowTheCodexClient() throws {
        for raw in ["prolite", "ProLite", "pro_lite", "pro-lite", "Pro Lite", " PROLITE "] { XCTAssertEqual(WorkerReading.Account.codexPlanName(raw), "Pro 100", raw) }
        for raw in ["pro", "Pro", "PRO"] { XCTAssertEqual(WorkerReading.Account.codexPlanName(raw), "Pro 200", raw) }
        for raw in ["promax", "pro_max", "Pro Max"] { XCTAssertEqual(WorkerReading.Account.codexPlanName(raw), "Pro 500", raw) }
        for raw in ["plus", "team", "free", "Pro 100", "business"] { XCTAssertNil(WorkerReading.Account.codexPlanName(raw), raw) }
        let contas = try ia(#"{"cliente":"codex","plano":"Prolite"},{"cliente":"kiro","plano":"Pro"},{"cliente":"claude","id":"claude","plano":"Pro"}"#).contas
        XCTAssertEqual(contas.map(\.plano), ["Pro", "Pro 100", "Pro"], "o Pro do Kiro e do Claude não muda")
        XCTAssertEqual(try ia(#"{"cliente":"codex","plano":"plus"}"#).contas.first?.plano, "Plus")
    }
}
