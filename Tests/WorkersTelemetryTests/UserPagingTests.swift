import XCTest
@testable import WorkersTelemetry

/// Páginas do widget "Uso por usuário" e pessoas paradas (nomes fictícios). Os testes de paginação gerais usam o extragrande horizontal (10 por
/// página); o tamanho do extragrande vertical (12) tem os seus testes abaixo.
final class UserPagingTests: XCTestCase {
    private let t0 = Date(timeIntervalSince1970: 1_800_000_000)
    private func names(_ n: Int) -> [String] { (0..<n).map { "p\(String(format: "%02d", $0 + 1))" } }

    func testSinglePageHasNoPager() {
        let page = UserPaging.resolve(live: names(7), state: nil, size: "extraLarge", now: t0)
        XCTAssertFalse(page.isPaged); XCTAssertEqual(page.names, names(7)); XCTAssertEqual(page.pages, 1)
        XCTAssertEqual(UserPaging.resolve(live: names(10), state: nil, size: "extraLarge", now: t0).pages, 1, "10 cabem em uma página")
    }

    func testFirstPageAndRangeText() {
        let page = UserPaging.resolve(live: names(14), state: nil, size: "extraLarge", now: t0)
        XCTAssertTrue(page.isPaged); XCTAssertEqual(page.pages, 2)
        XCTAssertEqual(page.names, Array(names(14).prefix(10))); XCTAssertEqual(page.rangeText, "1–10 de 14")
        XCTAssertFalse(page.hasPrevious); XCTAssertTrue(page.hasNext); XCTAssertNil(page.expiresAt)
    }

    func testClickedPageHoldsFiveMinutesAndThenReturnsToTheFirst() {
        let state = UserPaging.clicked(page: 1, order: names(14), size: "extraLarge", now: t0)
        let second = UserPaging.resolve(live: names(14), state: state, size: "extraLarge", now: t0.addingTimeInterval(120))
        XCTAssertEqual(second.index, 1); XCTAssertEqual(second.names, Array(names(14).suffix(4))); XCTAssertEqual(second.rangeText, "11–14 de 14")
        XCTAssertTrue(second.hasPrevious); XCTAssertFalse(second.hasNext)
        XCTAssertEqual(second.expiresAt, t0.addingTimeInterval(300), "cada clique renova os 5 minutos")
        let at299 = UserPaging.resolve(live: names(14), state: state, size: "extraLarge", now: t0.addingTimeInterval(299))
        XCTAssertEqual(at299.index, 1)
        let expired = UserPaging.resolve(live: names(14), state: state, size: "extraLarge", now: t0.addingTimeInterval(300))
        XCTAssertEqual(expired.index, 0); XCTAssertNil(expired.expiresAt)
    }

    func testPageStaysInsideTheCurrentNumberOfPages() {
        let state = UserPaging.State(page: 5, order: names(14), clicked: t0.timeIntervalSince1970)
        XCTAssertEqual(UserPaging.resolve(live: names(14), state: state, size: "extraLarge", now: t0).index, 1)
        let shrunk = UserPaging.resolve(live: names(8), state: state, size: "extraLarge", now: t0)
        XCTAssertEqual(shrunk.index, 0); XCTAssertEqual(shrunk.pages, 1); XCTAssertEqual(shrunk.names.count, 8)
        XCTAssertEqual(UserPaging.clicked(page: 9, order: names(14), size: "extraLarge", now: t0).page, 1)
        XCTAssertEqual(UserPaging.clicked(page: -3, order: names(14), size: "extraLarge", now: t0).page, 0)
    }

    func testFrozenOrderKeepsEveryoneOnExactlyOnePage() {
        let frozen = names(14)
        let state = UserPaging.State(page: 1, order: frozen, clicked: t0.timeIntervalSince1970)
        // Uma pessoa da página 1 sai da leitura e a ordem do uso mudou: a página 2 continua com as mesmas quatro pessoas.
        var live = Array(frozen.reversed()); live.removeAll { $0 == "p03" }
        let second = UserPaging.resolve(live: live, state: state, size: "extraLarge", now: t0)
        XCTAssertEqual(second.names, ["p11", "p12", "p13", "p14"], "ninguém sobe da página 2 para a 1")
        let first = UserPaging.resolve(live: live, state: UserPaging.State(page: 0, order: frozen, clicked: t0.timeIntervalSince1970), size: "extraLarge", now: t0)
        XCTAssertEqual(first.names, frozen.prefix(10).filter { $0 != "p03" }, "e a 1 só perde quem saiu")
        XCTAssertEqual(Set(first.names).intersection(second.names), [], "ninguém aparece duas vezes")
        XCTAssertEqual(first.rangeText, "1–9 de 13"); XCTAssertEqual(second.rangeText, "10–13 de 13")
    }

    func testNewcomerGoesAfterTheLastFrozenPosition() {
        let state = UserPaging.State(page: 0, order: names(14), clicked: t0.timeIntervalSince1970)
        let live = names(14) + ["zeca"]
        let first = UserPaging.resolve(live: live, state: state, size: "extraLarge", now: t0)
        XCTAssertEqual(first.names, Array(names(14).prefix(10)), "a pessoa nova não empurra ninguém")
        let second = UserPaging.resolve(live: live, state: UserPaging.State(page: 1, order: names(14), clicked: t0.timeIntervalSince1970), size: "extraLarge", now: t0)
        XCTAssertEqual(second.names, ["p11", "p12", "p13", "p14", "zeca"])
        // A página vazia do fim não existe: se todos da última página saem, ela some.
        let gone = UserPaging.resolve(live: Array(names(14).prefix(10)), state: UserPaging.State(page: 1, order: names(14), clicked: t0.timeIntervalSince1970), size: "extraLarge", now: t0)
        XCTAssertEqual(gone.pages, 1); XCTAssertEqual(gone.index, 0)
    }

    func testRowsFollowThePageOrder() {
        let rows = names(5).map { UserTable.Row(name: $0, isMachine: false, colorIndex: nil, cpu: 1, memoryMB: nil, disk: nil) }
        let page = UserPaging.Page(index: 0, pages: 1, names: ["p03", "p01", "fora"], order: [], total: 3, first: 1, last: 2, expiresAt: nil)
        XCTAssertEqual(UserPaging.rows(rows, page: page).map(\.name), ["p03", "p01"])
    }

    func testStoreRoundTripPerMachineAndSize() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("NexoBar-paging-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: dir) }
        XCTAssertNil(UserPaging.Store.load(directory: dir).state(machine: "a", size: "extraLarge"))
        var store = UserPaging.Store()
        store.entradas[UserPaging.key(machine: "a", size: "extraLarge")] = UserPaging.clicked(page: 1, order: names(14), size: "extraLarge", now: t0)
        store.entradas[UserPaging.key(machine: "a", size: "large")] = UserPaging.State(page: 2, order: names(14), clicked: t0.timeIntervalSince1970 - 90_000)
        try store.save(directory: dir, now: t0)
        let loaded = UserPaging.Store.load(directory: dir)
        XCTAssertEqual(loaded.state(machine: "a", size: "extraLarge")?.page, 1)
        XCTAssertNil(loaded.state(machine: "a", size: "large"), "clique de mais de um dia sai do arquivo")
        XCTAssertNil(loaded.state(machine: "b", size: "extraLarge"))
        try Data("não é json".utf8).write(to: dir.appendingPathComponent(UserPaging.fileName))
        XCTAssertNil(UserPaging.Store.load(directory: dir).state(machine: "a", size: "extraLarge"), "arquivo corrompido: primeira página")
    }

    func testEveryLayoutHasAPositivePageSize() {
        for size in ["portrait", "extraLarge", "large", "medium"] { XCTAssertGreaterThan(UserPaging.pageSize(size), 0) }
    }

    func testPageSizePerLayout() {
        XCTAssertEqual(UserPaging.pageSize("portrait"), 10, "extragrande vertical: 10 com horários e barra fina no pior caso")
        XCTAssertEqual(UserPaging.pageSize("extraLarge"), 10)
        XCTAssertEqual(UserPaging.pageSize("large"), 5)
        XCTAssertEqual(UserPaging.pageSize("medium"), 3)
    }

    func testPortraitTenPeopleHaveNoPagerAndElevenHaveOne() {
        let ten = UserPaging.resolve(live: names(10), state: nil, size: "portrait", now: t0)
        XCTAssertFalse(ten.isPaged); XCTAssertEqual(ten.names.count, 10); XCTAssertEqual(ten.pages, 1)
        let eleven = UserPaging.resolve(live: names(11), state: nil, size: "portrait", now: t0)
        XCTAssertTrue(eleven.isPaged); XCTAssertEqual(eleven.pages, 2)
        XCTAssertEqual(eleven.names, Array(names(11).prefix(10))); XCTAssertEqual(eleven.rangeText, "1–10 de 11")
    }

    func testPortraitFifteenPeopleSecondPageHasFive() {
        let first = UserPaging.resolve(live: names(15), state: nil, size: "portrait", now: t0)
        XCTAssertEqual(first.rangeText, "1–10 de 15")
        let state = UserPaging.clicked(page: 1, order: first.order, size: "portrait", now: t0)
        XCTAssertEqual(state.per, 10)
        let second = UserPaging.resolve(live: names(15), state: state, size: "portrait", now: t0.addingTimeInterval(10))
        XCTAssertEqual(second.names, ["p11", "p12", "p13", "p14", "p15"]); XCTAssertEqual(second.rangeText, "11–15 de 15")
        XCTAssertTrue(second.hasPrevious); XCTAssertFalse(second.hasNext)
    }

    func testStateSavedWithTheTwelvePageSizeNeverLeavesAnEmptyPageOrSkipsAnyone() throws {
        // Versão 32: páginas de 12. Página 2 de 25 pessoas (13 a 24) guardada com `per` 12.
        let saved = UserPaging.State(page: 1, order: names(25), clicked: t0.timeIntervalSince1970, per: 12)
        let page = UserPaging.resolve(live: names(25), state: saved, size: "portrait", now: t0.addingTimeInterval(30))
        XCTAssertTrue(page.names.contains("p13"), "a primeira pessoa que a tela mostrava continua na página")
        XCTAssertEqual(page.names, Array(names(25)[10..<20]), "a página de 10 que contém a 13ª: 11 a 20")
        // Última página de 12 (25ª pessoa): vira a página de 10 que a tem.
        let last = UserPaging.State(page: 2, order: names(25), clicked: t0.timeIntervalSince1970, per: 12)
        XCTAssertEqual(UserPaging.resolve(live: names(25), state: last, size: "portrait", now: t0).names, Array(names(25)[20..<25]))
        // Todas as pessoas aparecem em alguma página, sem buraco.
        var seen = Set<String>()
        for index in 0..<page.pages {
            let state = UserPaging.clicked(page: index, order: names(25), size: "portrait", now: t0)
            seen.formUnion(UserPaging.resolve(live: names(25), state: state, size: "portrait", now: t0).names)
        }
        XCTAssertEqual(seen, Set(names(25)))
        // Poucas pessoas agora: a página guardada nunca passa do fim.
        XCTAssertEqual(UserPaging.resolve(live: names(9), state: last, size: "portrait", now: t0).names.count, 9)
        // Estado sem `per` (arquivo antigo, 10 por página) vale como antes.
        let old = UserPaging.State(page: 1, order: names(25), clicked: t0.timeIntervalSince1970)
        XCTAssertEqual(UserPaging.resolve(live: names(25), state: old, size: "portrait", now: t0).names, Array(names(25)[10..<20]))
        XCTAssertEqual(UserPaging.resolve(live: names(14), state: UserPaging.State(page: 1, order: names(14), clicked: t0.timeIntervalSince1970), size: "large", now: t0).names, ["p06", "p07", "p08", "p09", "p10"])
    }

    // MARK: pessoas paradas

    private func reading(_ items: String) throws -> WorkerReading {
        try JSONDecoder().decode(WorkerReading.self, from: Data(#"{"v":1,"ram":{"total_gb":32,"instalada_gb":32},"usuarios":{"v":1,"janela_s":60,"itens":[\#(items)]}}"#.utf8))
    }

    func testOnlyBooleanTrueMeansParked() throws {
        let r = try reading(#"{"nome":"a","parado":true,"cpu":0},{"nome":"b","parado":"true","cpu":1},{"nome":"c","parado":1,"cpu":1},{"nome":"d","cpu":1},{"nome":"e","parado":false,"cpu":1},{"nome":"f","parado":null,"cpu":1},{"nome":"sistema","tipo":"sistema","parado":true,"cpu":1}"#)
        XCTAssertEqual(r.usuarios?.itens.map(\.isParked), [true, false, false, false, false, false, false], "só `true` booleano; sistema nunca fica parado")
    }

    func testParkedPeopleComeAfterTheActiveOnesAlphabeticallyAndKeepTheirColor() throws {
        let r = try reading(#"{"nome":"zeca","parado":true,"cpu":0,"ram_mb":0},{"nome":"ana","cpu":3,"ram_mb":900},{"nome":"bia","parado":true,"cpu":0},{"nome":"caio","cpu":0.5,"ram_mb":200},{"nome":"sistema","tipo":"sistema","cpu":1,"ram_mb":100}"#)
        let model = UserTable.make(r, colors: ["bia": 2, "zeca": 4, "ana": 0])
        XCTAssertEqual(model.people.map(\.name), ["ana", "caio"])
        XCTAssertEqual(model.paused.map(\.name), ["bia", "zeca"], "ordem alfabética, sem sumir pelo filtro de valores")
        XCTAssertEqual(model.allPeople.map(\.name), ["ana", "caio", "bia", "zeca"])
        XCTAssertEqual(model.paused.map(\.colorIndex), [2, 4], "a cor fixa continua")
        XCTAssertTrue(model.paused.allSatisfy { $0.isParked && $0.cpu == nil && $0.memoryMB == nil && $0.disk == nil })
        XCTAssertEqual(model.paused[0].accessibilityLabel, "bia, ambiente parado")
        XCTAssertEqual(model.machine.map(\.name), ["sistema"])
        XCTAssertEqual(UserTable.pausedText(3), "3 parados"); XCTAssertEqual(UserTable.pausedText(1), "1 parado")
    }

    func testPausedPeopleLeaveTheBarScaleAndEnterTheSignature() throws {
        let active = try reading(#"{"nome":"ana","cpu":3,"ram_mb":900}"#)
        let withParked = try reading(#"{"nome":"ana","cpu":3,"ram_mb":900},{"nome":"bia","parado":true,"cpu":0,"ram_mb":0}"#)
        XCTAssertEqual(UserTable.make(active).maxCPU, UserTable.make(withParked).maxCPU)
        XCTAssertNotEqual(UserTable.signature(UserTable.make(active)), UserTable.signature(UserTable.make(withParked)))
        let flipped = try reading(#"{"nome":"ana","cpu":3,"ram_mb":900},{"nome":"bia","cpu":0.4,"ram_mb":10}"#)
        XCTAssertNotEqual(UserTable.signature(UserTable.make(withParked)), UserTable.signature(UserTable.make(flipped)), "parado vira ativo muda o que aparece")
    }
}
