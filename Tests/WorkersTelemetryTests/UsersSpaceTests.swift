import XCTest
@testable import WorkersTelemetry

/// Espaço em disco por pessoa: decodificação, coluna, idade da medição, formato, assinatura e VoiceOver (nomes fictícios).
/// A altura das linhas é medida no gerador de prévias: a view é da extensão, que este alvo não alcança.
final class UsersSpaceTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)
    private let gib = 1_073_741_824

    private func item(_ nome: String, used: Int? = nil, quota: Int? = nil, ts: Int? = nil, cpu: Double? = 1, parked: Bool? = nil,
                      tipo: String = "pessoa", fixed: Bool? = nil) -> WorkerReading.UserUsage {
        .init(nome: nome, tipo: tipo, cpu: cpu, ram_mb: cpu.map { _ in 100 }, parado: parked, fixo: fixed, disco_usado: used, disco_cota: quota, disco_ts: ts)
    }
    private func reading(_ items: [WorkerReading.UserUsage]) -> WorkerReading {
        var r = WorkerReading(); r.usuarios = .init(janela_s: 60, itens: items); return r
    }
    private func table(_ items: [WorkerReading.UserUsage], order: UserTable.Order = .alphabetical) -> UserTable.Model {
        UserTable.make(reading(items), order: order, now: now)
    }

    func testDecodingFollowsTheSharedContractTable() throws {
        let json = """
        {"v":1,"ts":1800000000,"usuarios":{"v":1,"itens":[
          {"nome":"ana","cpu":1,"disco_usado":29508775936,"disco_ts":1799999000},
          {"nome":"bia","cpu":1,"disco_usado":10737418240,"disco_cota":53687091200,"disco_ts":1799999000},
          {"nome":"caio","cpu":1,"disco_cota":53687091200,"disco_ts":1799999000},
          {"nome":"duda","cpu":1,"disco_usado":-1,"disco_cota":0},
          {"nome":"eva","cpu":1,"disco_usado":true,"disco_ts":"x"},
          {"nome":"fabio","cpu":1,"disco_usado":0,"disco_cota":0,"disco_ts":-5},
          {"nome":"gil","disco_usado":1048576,"disco_ts":1799999000},
          {"nome":"sistema","tipo":"sistema","cpu":1,"disco_usado":5,"disco_cota":9,"disco_ts":1799999000}
        ]}}
        """
        let r = try JSONDecoder().decode(WorkerReading.self, from: Data(json.utf8))
        let items = try XCTUnwrap(r.usuarios?.itens)
        XCTAssertEqual(items.count, 8, "valor inválido não derruba o item")
        let disk = Dictionary(uniqueKeysWithValues: items.map { ($0.nome, [$0.disco_usado, $0.disco_cota, $0.disco_ts]) })
        XCTAssertEqual(disk["ana"], [29_508_775_936, nil, 1_799_999_000])
        XCTAssertEqual(disk["bia"], [10_737_418_240, 53_687_091_200, 1_799_999_000])
        XCTAssertEqual(disk["caio"], [nil, nil, nil], "sem usado, os outros somem")
        XCTAssertEqual(disk["duda"], [nil, nil, nil]); XCTAssertEqual(disk["eva"], [nil, nil, nil])
        XCTAssertEqual(disk["fabio"], [0, nil, nil])
        XCTAssertEqual(disk["sistema"], [nil, nil, nil], "o espaço só vale em pessoa")
        let model = UserTable.make(r, order: .alphabetical, now: now)
        XCTAssertFalse(model.allPeople.contains { $0.name == "gil" }, "o disco não decide quem entra na lista")
        XCTAssertFalse(model.hasActivity, "o disco não liga os horários")
        // Ida e volta pelos `CodingKeys`.
        let again = try JSONDecoder().decode(WorkerReading.self, from: JSONEncoder().encode(r))
        XCTAssertEqual(again.usuarios, r.usuarios)
    }

    func testColumnIsFreeOnlyWhenEveryMeasuredPersonHasAQuota() {
        XCTAssertEqual(table([item("ana"), item("bia", parked: true)]).space, .none)
        XCTAssertEqual(table([item("ana", used: gib, quota: 4 * gib), item("bia", used: gib)]).space, .used)
        // Quem não tem medição não conta para o rótulo.
        let free = table([item("ana", used: gib, quota: 4 * gib), item("bia"), item("caio", used: 5 * gib, quota: 4 * gib, parked: true)])
        XCTAssertEqual(free.space, .free)
        XCTAssertEqual(free.people.map { $0.spaceText(.free) }, ["3,0 GB", "—"])
        XCTAssertEqual(free.paused[0].spaceText(.free), "0 MB", "o livre nunca é negativo")
        XCTAssertEqual(free.people[0].quotaFraction, 0.25); XCTAssertEqual(free.paused[0].quotaFraction, 1)
        XCTAssertNil(free.people[1].quotaFraction)
        XCTAssertEqual(table([item("ana", used: gib, fixed: true)]).space, .used)
    }

    func testOldOrFutureMeasurementIsDroppedAndMissingStampStillCounts() {
        let base = Int(now.timeIntervalSince1970)
        func used(_ ts: Int?) -> Double? { table([item("ana", used: gib, quota: 2 * gib, ts: ts)]).people[0].spaceUsed }
        XCTAssertNotNil(used(nil))
        XCTAssertNotNil(used(base - 72 * 3600)); XCTAssertNil(used(base - 72 * 3600 - 1))
        XCTAssertNotNil(used(base + 300)); XCTAssertNil(used(base + 301))
        XCTAssertEqual(table([item("ana", used: gib, ts: base - 80 * 3600)]).space, .none)
    }

    func testSpaceFormatPicksTheUnitAfterRounding() {
        let mb = 1_048_576.0, gb = 1024 * 1024 * 1024.0
        XCTAssertEqual([0, 347 * mb, 1023.4 * mb, 1023.6 * mb, 27.5 * gb, 1023.5 * gb, 1023.99 * gb, 1536 * gb].map { WorkerFormat.userSpace($0) },
                       ["0 MB", "347 MB", "1023 MB", "1,0 GB", "27,5 GB", "1023,5 GB", "1,0 TB", "1,5 TB"])
        XCTAssertEqual(WorkerFormat.userSpace(50 * gb, short: true), "50 GB"); XCTAssertEqual(WorkerFormat.userSpace(nil), "—")
    }

    func testCardOrderIgnoresSpaceAndSpeedKeepsItsMeaning() {
        var a = item("ana", used: 9 * gib); a.leitura_bs = 2048; a.escrita_bs = 0
        let card = table([a], order: .usage), plain = table([item("ana")], order: .usage)
        XCTAssertEqual(card.space, .none)
        XCTAssertEqual(UserTable.signature(card).replacingOccurrences(of: "2 KB/s", with: "—"), UserTable.signature(plain))
        let widget = table([a])
        XCTAssertEqual(widget.people[0].disk, 2048); XCTAssertEqual(widget.maxDisk, 2048); XCTAssertEqual(widget.people[0].text(.disk), "2 KB/s")
    }

    func testMoreSumsTheShownNumber() {
        let people = table([item("ana", used: gib, quota: 4 * gib), item("bia", used: gib, quota: 4 * gib), item("caio", used: 2 * gib, quota: 4 * gib)]).allPeople
        XCTAssertEqual(UserTable.collapse(people, shown: 1, space: .used).more?.spaceText, "3,0 GB")
        let free = UserTable.collapse(people, shown: 1, space: .free).more
        XCTAssertEqual(free?.spaceText, "5,0 GB")
        XCTAssertTrue(free?.accessibilityLabel(space: .free).hasSuffix("disco: 5,0 GB livres") == true)
        XCTAssertNil(UserTable.collapse(people, shown: 1).more?.space)
    }

    func testSignatureChangesWithSpaceOnly() {
        func signature(_ used: Int?, quota: Int? = nil) -> String { UserTable.signature(table([item("ana", used: used, quota: quota)])) }
        XCTAssertNotEqual(signature(nil), signature(gib))
        XCTAssertNotEqual(signature(gib), signature(2 * gib))
        XCTAssertNotEqual(signature(gib), signature(gib, quota: 4 * gib))
        XCTAssertNotEqual(signature(gib, quota: 4 * gib), signature(2 * gib, quota: 5 * gib), "mesmo livre, barra diferente")
        XCTAssertEqual(signature(nil), UserTable.signature(table([item("ana")])))
    }

    func testVoiceOverSaysSpaceThenSpeed() throws {
        var a = item("ana", used: 30 * gib + gib / 2 - gib, quota: 50 * gib); a.leitura_bs = 21 * 1024; a.escrita_bs = 0
        let model = table([a, item("bia", used: gib, quota: 50 * gib, parked: true)])
        let ana = model.people[0].accessibilityLabel(activity: false, reference: now, space: model.space)
        XCTAssertTrue(ana.hasSuffix("disco: 20,5 GB livres de 50 GB, 21 KB/s"), ana)
        XCTAssertTrue(model.people[0].accessibilityLabel(activity: false, reference: now, space: .used).hasSuffix("disco: 29,5 GB em uso, 21 KB/s"))
        let bia = model.paused[0].accessibilityLabel(activity: true, reference: now, space: model.space)
        XCTAssertTrue(bia.hasSuffix("agente até não informado, disco: 49,0 GB livres de 50 GB"), bia)
        XCTAssertEqual(model.people[0].accessibilityLabel(activity: false, reference: now), model.people[0].accessibilityLabel, "sem espaço, a fala de antes")
        XCTAssertTrue(model.people[0].accessibilityLabel.hasSuffix("disco 21 KB/s"))
    }
}
