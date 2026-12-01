import XCTest
@testable import WorkersTelemetry

final class QueueRetentionTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_000_000)
    private func item(_ estado: String, _ id: String, hours: Double, buscado: Bool = false) -> QueuePanel.Item {
        QueuePanel.Item(estado: estado, id: id, maquina: estado == "andamento" ? "m1" : nil, t: now.timeIntervalSince1970 - hours * 3600, buscado: buscado)
    }

    func testTerminalItemsOlderThan48hLeaveListsAndCounters() {
        let panel = QueuePanel(maquinas: [.init(nome: "m1")], itens: [
            item("falha", "f47", hours: 47), item("falha", "f49", hours: 49),
            item("feito", "d47", hours: 47, buscado: true), item("feito", "d49a", hours: 49), item("feito", "d49b", hours: 100, buscado: true),
            item("feito", "d1", hours: 1),
            item("andamento", "run", hours: 300), item("livre", "wait", hours: 300), item("chegando", "arr", hours: 300),
        ]).visible(at: now)
        XCTAssertEqual(panel.failures.map(\.id), ["f47"])
        XCTAssertEqual(panel.items("falha").count, 1)
        XCTAssertEqual(panel.doneCount, 2)
        XCTAssertEqual(panel.doneToFetch, 1, "d49a (não buscado) saiu; só d1 falta buscar")
        XCTAssertEqual(panel.running(on: "m1").map(\.id), ["run"], "rodando antigo fica")
        XCTAssertEqual(panel.waiting.map(\.id), ["arr", "wait"], "fila antiga fica")
    }

    func testAgeUsesGivenNowNotGenerated() {
        let raw = QueuePanel(gerado: now.timeIntervalSince1970, itens: [item("falha", "f", hours: 47)])
        XCTAssertEqual(raw.visible(at: now).failures.count, 1)
        XCTAssertEqual(raw.visible(at: now.addingTimeInterval(2 * 3600)).failures.count, 0, "a entrada da timeline 2 h depois já corta")
    }

    func testBoundaryAndMissingTimestampStay() {
        let edge = QueuePanel(itens: [item("falha", "edge", hours: 48), QueuePanel.Item(estado: "feito", id: "sem-t")])
        XCTAssertEqual(edge.visible(at: now).itens?.map(\.id), ["edge", "sem-t"])
    }
}
