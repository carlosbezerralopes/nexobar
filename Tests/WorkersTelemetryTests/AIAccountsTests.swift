import XCTest
@testable import WorkersTelemetry

/// Bloco `ia` (esquema v1) com fixtures sintéticas.
final class AIAccountsTests: XCTestCase {
    private func reading(ia: String?) throws -> WorkerReading {
        let block = ia.map { #","ia":\#($0)"# } ?? ""
        return try JSONDecoder().decode(WorkerReading.self, from: Data(#"{"v":1,"host":"worker-x","cpu":{"uso":7}\#(block)}"#.utf8))
    }

    private let full = #"""
    {"v":1,"contas":[
      {"cliente":"kiro","conta":null,"plano":"Pro","lido":1796166000,"erro":null,"janelas":[{"id":"credits","nome":"Créditos","uso":40,"reset":1798761600}]},
      {"cliente":"claude","conta":"fulano@exemplo.com","plano":"Max","lido":1796166700,"erro":null,
       "janelas":[{"id":"session","nome":"Sessão","uso":37,"reset":1796170000},{"id":"weekly","nome":"Semanal","uso":12,"reset":1796500000}]},
      {"cliente":"codex","conta":"beltrano@exemplo.com","plano":null,"lido":null,"erro":"Sessão da CLI indisponível","janelas":[]}
    ]}
    """#

    func testFullBlockDecodesInTheFixedClientOrder() throws {
        let ia = try XCTUnwrap(try reading(ia: full).ia)
        XCTAssertEqual(ia.v, 1)
        XCTAssertEqual(ia.contas.map(\.cliente), ["claude", "codex", "kiro"])
        let claude = ia.contas[0]
        XCTAssertEqual(claude.conta, "fulano@exemplo.com")
        XCTAssertEqual(claude.plano, "Max")
        XCTAssertEqual(claude.lido, 1796166700)
        XCTAssertNil(claude.erro)
        XCTAssertEqual(claude.janelas, [.init(id: "session", nome: "Sessão", uso: 37, reset: 1796170000), .init(id: "weekly", nome: "Semanal", uso: 12, reset: 1796500000)])
        XCTAssertEqual(ia.contas[1].erro, "Sessão da CLI indisponível")
        XCTAssertNil(ia.contas[1].lido)
        XCTAssertTrue(ia.contas[1].janelas.isEmpty)
        XCTAssertNil(ia.contas[2].conta)
        XCTAssertEqual(ia.contas[2].plano, "Pro")
    }

    func testPartialBlockKeepsMissingFieldsAbsent() throws {
        let ia = try XCTUnwrap(try reading(ia: #"{"contas":[{"cliente":"antigravity","janelas":[{"id":"weekly","uso":5}]}]}"#).ia)
        let account = try XCTUnwrap(ia.contas.first)
        XCTAssertNil(ia.v)
        XCTAssertNil(account.conta); XCTAssertNil(account.plano); XCTAssertNil(account.lido); XCTAssertNil(account.erro)
        XCTAssertEqual(account.janelas, [.init(id: "weekly", uso: 5)])
        XCTAssertNil(account.janelas[0].reset, "sem reset, nada de duração inventada")
    }

    func testAbsentOrNullBlockIsNilAndNeverZero() throws {
        XCTAssertNil(try reading(ia: nil).ia)
        let r = try reading(ia: "null")
        XCTAssertNil(r.ia)
        XCTAssertEqual(r.cpu?.uso, 7)
    }

    func testWrongTypesAtEveryLevelNeverDropTheReading() throws {
        for bad in [#""x""#, "5", "[1]", #"{"contas":{"cliente":"claude"}}"#, #"{"contas":"claude"}"#] {
            let r = try reading(ia: bad)
            XCTAssertEqual(r.cpu?.uso, 7, bad)
            XCTAssertEqual(r.ia?.contas ?? [], [], bad)
        }
        let ia = try XCTUnwrap(try reading(ia: #"""
        {"v":"1","contas":[5,null,"claude",
          {"cliente":"claude","conta":7,"plano":["Max"],"lido":"ontem","erro":3,
           "janelas":{"id":"session"}},
          {"cliente":"codex","conta":"c@exemplo.com","janelas":[{"id":"session","uso":"37","reset":"amanhã"},7,{"uso":5},{"nome":"Semanal","uso":-3,"reset":0}]}]}
        """#).ia)
        XCTAssertNil(ia.v)
        XCTAssertEqual(ia.contas.map(\.cliente), ["claude", "codex"])
        let claude = ia.contas[0]
        XCTAssertNil(claude.conta); XCTAssertNil(claude.plano); XCTAssertNil(claude.lido); XCTAssertNil(claude.erro)
        XCTAssertTrue(claude.janelas.isEmpty)
        let codex = ia.contas[1]
        XCTAssertEqual(codex.conta, "c@exemplo.com")
        // Janela sem id nem nome sai; uso e reset inválidos viram ausentes.
        XCTAssertEqual(codex.janelas, [.init(id: "session"), .init(nome: "Semanal")])
    }

    func testUnknownClientsAndDuplicatesAreDropped() throws {
        let ia = try XCTUnwrap(try reading(ia: #"{"v":1,"contas":[{"cliente":"cursor"},{"cliente":"Codex","conta":"a@exemplo.com"},{"cliente":"codex","conta":"b@exemplo.com"},{"conta":"x@exemplo.com"}]}"#).ia)
        XCTAssertEqual(ia.contas.map(\.cliente), ["codex"])
        XCTAssertEqual(ia.contas[0].conta, "a@exemplo.com")
    }

    func testWindowsLineRemainingTimeAndStaleness() throws {
        let now = Date(timeIntervalSince1970: 1796166700)
        let claude = try XCTUnwrap(try reading(ia: full).ia?.contas.first)
        // 3300 s → 55m; 333300 s → 3d.
        XCTAssertEqual(WorkerFormat.aiWindows(claude, now: now), "5h 37%·55m  sem 12%·3d")
        XCTAssertEqual(WorkerFormat.aiWindows(.init(cliente: "kiro", janelas: [.init(id: "credits", nome: "Créditos", uso: nil)]), now: now), "créd —")
        XCTAssertEqual(WorkerFormat.aiWindows(.init(cliente: "codex"), now: now), "—")
        XCTAssertEqual(WorkerFormat.remaining(reset: now.timeIntervalSince1970 + 7300, now: now), "2h")
        XCTAssertEqual(WorkerFormat.remaining(reset: now.timeIntervalSince1970 + 30, now: now), "<1m")
        XCTAssertEqual(WorkerFormat.remaining(reset: now.timeIntervalSince1970 - 5, now: now), "0m")
        XCTAssertNil(WorkerFormat.remaining(reset: nil, now: now))
        XCTAssertEqual(WorkerFormat.windowLabel(.init(nome: "Semanal")), "sem")
        XCTAssertFalse(WorkerFormat.aiStale(claude, now: now.addingTimeInterval(1800)))
        XCTAssertTrue(WorkerFormat.aiStale(claude, now: now.addingTimeInterval(1801)))
        XCTAssertTrue(WorkerFormat.aiStale(.init(cliente: "codex"), now: now), "nunca lido esmaece")
    }
}
