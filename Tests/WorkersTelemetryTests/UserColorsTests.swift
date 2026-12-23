import XCTest
@testable import WorkersTelemetry

/// Cor fixa por pessoa e por máquina (`UserColorBook`). Nomes fictícios.
final class UserColorsTests: XCTestCase {
    private func at(_ days: Double) -> Date { Date(timeIntervalSince1970: 1_800_000_000 + days * 86400) }
    private let people6 = ["bia", "caio", "diana", "eli", "fabio", "gil"]

    func testFirstAssignmentIsAlphabeticalAndNewcomerInTheMiddleChangesNobody() {
        var book = UserColorBook()
        XCTAssertTrue(book.register(machine: "m1", people: ["gil", "bia", "eli", "caio", "fabio", "diana"], now: at(0)))
        let before = book.colors(for: "m1")
        XCTAssertEqual(people6.map { before[$0] }, [0, 1, 2, 3, 4, 5], "primeira gravação: ordem alfabética")
        // Duas pessoas entram no meio do alfabeto: as seis mantêm a cor; as novas pegam as livres.
        XCTAssertTrue(book.register(machine: "m1", people: people6 + ["cris", "elisa"], now: at(1)))
        let after = book.colors(for: "m1")
        for name in people6 { XCTAssertEqual(after[name], before[name], name) }
        XCTAssertEqual(after["cris"], 6); XCTAssertNil(after["elisa"], "paleta cheia: a nova fica neutra")
    }

    func testPersonWhoLeavesAndComesBackKeepsTheColor() {
        var book = UserColorBook()
        book.register(machine: "m1", people: ["ana", "bia"], now: at(0))
        book.register(machine: "m1", people: ["bia"], now: at(5))
        book.register(machine: "m1", people: ["bia", "caio"], now: at(6))
        XCTAssertEqual(book.colors(for: "m1")["ana"], 0); XCTAssertEqual(book.colors(for: "m1")["caio"], 2, "a cor de quem saiu continua reservada")
        book.register(machine: "m1", people: ["ana", "bia"], now: at(7))
        XCTAssertEqual(book.colors(for: "m1")["ana"], 0)
    }

    func testFullPaletteGivesNeutralUntilSomeoneIsAwayForMoreThan30Days() {
        var book = UserColorBook()
        let seven = ["a1", "a2", "a3", "a4", "a5", "a6", "a7"]
        book.register(machine: "m1", people: seven, now: at(0))
        // Dia 20: a8 não tem cor livre nem quem tenha sumido há mais de 30 dias.
        book.register(machine: "m1", people: Array(seven.dropFirst()) + ["a8"], now: at(20))
        XCTAssertNil(book.colors(for: "m1")["a8"])
        // Dia 31: só a1 (visto no dia 0) passou de 30 dias; a2...a7 foram renovados no dia 20.
        XCTAssertTrue(book.register(machine: "m1", people: Array(seven.dropFirst()) + ["a8"], now: at(31)))
        XCTAssertEqual(book.colors(for: "m1")["a8"], 0, "ficou com a cor de a1")
        XCTAssertNil(book.colors(for: "m1")["a1"])
        // Quem voltar depois (a1) não tem cor livre: fica neutro.
        book.register(machine: "m1", people: seven + ["a8"], now: at(32))
        XCTAssertNil(book.colors(for: "m1")["a1"])
    }

    func testReclaimTakesTheOldestFirstAndNeverAnActivePerson() {
        var book = UserColorBook()
        book.maquinas["m1"] = Dictionary(uniqueKeysWithValues: (0..<7).map { ("p\($0)", UserColorBook.Entry(cor: $0, visto: at(Double(-100 + $0)).timeIntervalSince1970)) })
        // p3 está na leitura (ativo): não perde a cor mesmo sendo antigo. A mais antiga é p0.
        book.register(machine: "m1", people: ["p3", "novo"], now: at(0))
        XCTAssertEqual(book.colors(for: "m1")["novo"], 0); XCTAssertEqual(book.colors(for: "m1")["p3"], 3)
    }

    func testDateIsRefreshedAtMostOncePerDay() {
        var book = UserColorBook()
        book.register(machine: "m1", people: ["ana"], now: at(0))
        XCTAssertFalse(book.register(machine: "m1", people: ["ana"], now: at(0.5)), "menos de um dia: nada a gravar")
        XCTAssertTrue(book.register(machine: "m1", people: ["ana"], now: at(1.01)))
        XCTAssertEqual(book.maquinas["m1"]?["ana"]?.visto, at(1.01).timeIntervalSince1970)
    }

    func testTwoMachinesWithTheSamePersonNameAreIndependent() {
        var book = UserColorBook()
        book.register(machine: "m1", people: ["ana", "bia"], now: at(0))
        book.register(machine: "m2", people: ["bia", "ana"], now: at(0))
        book.register(machine: "m2", people: ["aaa", "bia", "ana"], now: at(1))
        XCTAssertEqual(book.colors(for: "m1")["bia"], 1); XCTAssertEqual(book.colors(for: "m2")["bia"], 1)
        XCTAssertEqual(book.colors(for: "m2")["aaa"], 2)
        XCTAssertEqual(book.colors(for: "m1")["aaa"], nil)
    }

    func testFileRoundTripMissingAndCorrupted() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("cores-teste-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        XCTAssertEqual(UserColorBook.load(directory: dir), UserColorBook(), "ausente: vazio")
        var book = UserColorBook(); book.register(machine: "m1", people: ["ana", "bia"], now: at(0))
        try book.save(directory: dir)
        XCTAssertEqual(UserColorBook.load(directory: dir), book)
        let file = dir.appendingPathComponent(UserColorBook.fileName)
        try Data("{lixo".utf8).write(to: file)
        XCTAssertEqual(UserColorBook.load(directory: dir), UserColorBook(), "corrompido: vazio, todos neutros")
        try Data(#"{"v":1,"maquinas":{"m1":{"ana":{"cor":99,"visto":1},"bia":{"cor":2,"visto":1}}}}"#.utf8).write(to: file)
        XCTAssertEqual(UserColorBook.load(directory: dir).colors(for: "m1"), ["bia": 2], "índice fora da paleta não vale")
    }

    func testSyncWritesOnlyWhenNeededAndTheFolderScanIgnoresTheFile() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("cores-sync-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        var r = WorkerReading(); r.recebido = 1000
        r.usuarios = .init(janela_s: 60, itens: [.init(nome: "bia", cpu: 1), .init(nome: "ana", cpu: 1), .init(nome: "contêineres", tipo: "conteineres", cpu: 1)])
        let w = WorkerSnapshot(id: "m1", reading: r, connection: nil)
        XCTAssertTrue(UserColorBook.sync(workers: [w], directory: dir, now: at(0)))
        XCTAssertFalse(UserColorBook.sync(workers: [w], directory: dir, now: at(0.2)), "nada novo: não grava")
        XCTAssertEqual(UserColorBook.load(directory: dir).colors(for: "m1"), ["ana": 0, "bia": 1], "sem cor para contêineres")
        XCTAssertTrue(FileManager.default.fileExists(atPath: dir.appendingPathComponent(UserColorBook.fileName).path))
        XCTAssertTrue(WorkersTelemetry.load(directory: dir).isEmpty, "quem varre a pasta atrás de máquinas ignora o arquivo")
        // O snapshot carrega a cor; a assinatura muda quando a cor muda.
        var withColors = w; withColors.userColors = ["ana": 0, "bia": 1]
        var other = w; other.userColors = ["ana": 3, "bia": 1]
        XCTAssertNotEqual(UsersWidget.displaySignature(withColors, now: at(0)), UsersWidget.displaySignature(other, now: at(0)))
        XCTAssertNotEqual(WorkersTelemetry.displaySignature([withColors], now: at(0)), WorkersTelemetry.displaySignature([other], now: at(0)))
    }
}
