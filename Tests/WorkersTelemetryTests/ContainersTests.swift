import XCTest
@testable import WorkersTelemetry

/// Contêineres no rodapé do cartão do servidor de arquivos (nomes fictícios).
final class ContainersTests: XCTestCase {
    func testContainersDecodeTolerantly() throws {
        func decode(_ json: String) throws -> WorkerReading { try JSONDecoder().decode(WorkerReading.self, from: Data(json.utf8)) }
        XCTAssertNil(try decode(#"{"v":1}"#).conteineres); XCTAssertNil(try decode(#"{"v":1,"conteineres":null}"#).conteineres)
        XCTAssertNil(try decode(#"{"v":1,"conteineres":[]}"#).conteineres); XCTAssertNil(try decode(#"{"v":1,"conteineres":"x"}"#).conteineres)
        let r = try decode(#"{"v":1,"cpu":{"uso":5},"conteineres":[{"nome":"espelho_fotos","cpu":3.1,"ram_mb":49},{"cpu":1},{"nome":"  "},7,{"nome":"backup","cpu":"x","ram_mb":-4}]}"#)
        XCTAssertEqual(r.conteineres, [.init(nome: "espelho_fotos", cpu: 3.1, ram_mb: 49), .init(nome: "backup")], "item inválido sai; campo trocado vira ausente")
        XCTAssertEqual(r.cpu?.uso, 5, "a leitura não falha por causa do bloco")
        XCTAssertNoThrow(try JSONEncoder().encode(r))
    }

    func testContainerTextAndVisibility() throws {
        let c = WorkerReading.Container.self
        XCTAssertEqual(ContainerLines.cpuText(c.init(nome: "a", cpu: 3.1)), "3%")
        XCTAssertEqual(ContainerLines.cpuText(c.init(nome: "a", cpu: 0.4)), "<1%")
        XCTAssertEqual(ContainerLines.cpuText(c.init(nome: "a", cpu: 0)), "0%")
        XCTAssertNil(ContainerLines.cpuText(c.init(nome: "a")), "CPU nula sai, sem '—'")
        XCTAssertEqual(ContainerLines.memoryText(c.init(nome: "a", ram_mb: 49)), "49 MB"); XCTAssertNil(ContainerLines.memoryText(c.init(nome: "a")))
        XCTAssertEqual(ContainerLines.accessibilityLabel(c.init(nome: "espelho_fotos", cpu: 3.1, ram_mb: 49)), "Contêiner espelho_fotos, CPU 3%, memória 49 MB")
        let nas = #""volumes":[{"nome":"storage","total_gb":1000,"livre_gb":500,"uso":50}],"conteineres":[{"nome":"espelho_fotos","cpu":3.1,"ram_mb":49}]"#
        let server = try JSONDecoder().decode(WorkerReading.self, from: Data(#"{"v":1,\#(nas)}"#.utf8))
        XCTAssertEqual(ContainerLines.containers(server).count, 1)
        var pc = server; pc.gpu = .init(uso: 10)
        XCTAssertTrue(ContainerLines.containers(pc).isEmpty, "outra máquina que publique o campo continua com os processos")
        XCTAssertNotEqual(ContainerLines.signature(server), ContainerLines.signature(try JSONDecoder().decode(WorkerReading.self, from: Data(#"{"v":1,\#(nas.replacingOccurrences(of: "3.1", with: "9"))}"#.utf8))))
    }

    func testContainerShownCountsNeverLeaveMoreOne() {
        XCTAssertEqual(ContainerLines.shownCounts(0), [0]); XCTAssertEqual(ContainerLines.shownCounts(1), [1, 0])
        XCTAssertEqual(ContainerLines.shownCounts(2), [2, 0]); XCTAssertEqual(ContainerLines.shownCounts(5), [5, 3, 2, 1, 0])
        XCTAssertEqual(ContainerLines.shownCounts(9), [9, 7, 6, 5, 4, 3, 2, 1, 0])
    }
}
