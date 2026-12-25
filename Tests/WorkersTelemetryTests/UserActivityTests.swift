import XCTest
@testable import WorkersTelemetry

/// Última atividade por pessoa: leitura dos campos novos, ordem do widget "Uso por usuário", formato dos horários e páginas
/// (fixtures sintéticas, nomes fictícios).
final class UserActivityTests: XCTestCase {
    private var calendar: Calendar = {
        var c = Calendar(identifier: .gregorian); c.timeZone = TimeZone(identifier: "America/Fortaleza")!; return c
    }()
    private func date(_ y: Int, _ mo: Int, _ d: Int, _ h: Int, _ mi: Int) -> Date {
        calendar.date(from: DateComponents(year: y, month: mo, day: d, hour: h, minute: mi))!
    }
    private func epoch(_ y: Int, _ mo: Int, _ d: Int, _ h: Int, _ mi: Int) -> Int { Int(date(y, mo, d, h, mi).timeIntervalSince1970) }
    private lazy var now = date(2026, 12, 23, 21, 5)

    private func reading(_ items: String) throws -> WorkerReading {
        try JSONDecoder().decode(WorkerReading.self, from: Data(#"{"v":1,"ram":{"total_gb":32,"instalada_gb":32},"usuarios":{"v":1,"janela_s":60,"itens":[\#(items)]}}"#.utf8))
    }

    // MARK: leitura

    func testDecodesTheFourNewFields() throws {
        let r = try reading(#"{"nome":"ana","cpu":1,"prompt_ts":1766500000,"agente_ts":1766500500.7,"agente_rodando":true,"fixo":true}"#)
        let u = try XCTUnwrap(r.usuarios?.itens.first)
        XCTAssertEqual(u.prompt_ts, 1766500000); XCTAssertEqual(u.agente_ts, 1766500500.7)
        XCTAssertEqual(u.agente_rodando, true); XCTAssertEqual(u.fixo, true); XCTAssertTrue(u.hasActivityFields)
    }

    func testInvalidTimestampsAndNonBooleanFlagsBecomeAbsent() throws {
        let r = try reading(#"{"nome":"a","prompt_ts":"1766500000","agente_ts":-5,"agente_rodando":"true","fixo":1},{"nome":"b","prompt_ts":0,"agente_ts":null,"agente_rodando":false,"fixo":false},{"nome":"c","prompt_ts":[1],"agente_ts":{"x":1},"agente_rodando":null}"#)
        for u in r.usuarios!.itens {
            XCTAssertNil(u.prompt_ts, u.nome); XCTAssertNil(u.agente_ts, u.nome); XCTAssertNil(u.agente_rodando, u.nome); XCTAssertNil(u.fixo, u.nome)
            XCTAssertFalse(u.hasActivityFields, u.nome)
        }
        XCTAssertEqual(r.usuarios?.itens.count, 3, "campo de tipo trocado nunca derruba o item")
    }

    func testTimestampMoreThanFiveMinutesAheadBecomesAbsentWhenTheTableIsBuilt() throws {
        let t = Int(now.timeIntervalSince1970)
        let r = try reading(#"{"nome":"ana","cpu":1,"prompt_ts":\#(t + 299),"agente_ts":\#(t + 301)}"#)
        let row = UserTable.make(r, order: .alphabetical, now: now).people[0]
        XCTAssertEqual(row.prompt, Date(timeIntervalSince1970: Double(t + 299)), "até 5 min à frente vale (relógio um pouco adiantado)")
        XCTAssertNil(row.agent, "mais de 5 min à frente: ausente")
        XCTAssertEqual(row.activityLine(reference: now, calendar: calendar), "prompt 21:09 · agente —")
    }

    // MARK: ordem

    private let people = #"{"nome":"Zeca","cpu":9,"ram_mb":900},{"nome":"álvaro","cpu":0.1,"ram_mb":10},{"nome":"bruno","cpu":5,"ram_mb":500},{"nome":"Édson","parado":true,"cpu":0},{"nome":"carla","cpu":2,"ram_mb":300},{"nome":"abel","parado":true,"cpu":0},{"nome":"conteineres","tipo":"conteineres","cpu":1,"ram_mb":100}"#

    func testWithoutFixoActivesAreAlphabeticalIgnoringCaseAndAccentsAndThenTheParked() throws {
        let model = UserTable.make(try reading(people), order: .alphabetical, now: now)
        XCTAssertNil(model.pinned)
        XCTAssertEqual(model.people.map(\.name), ["álvaro", "bruno", "carla", "Zeca"], "não depende do uso, e o acento não joga o álvaro para o fim")
        XCTAssertEqual(model.paused.map(\.name), ["abel", "Édson"])
        XCTAssertEqual(model.allPeople.map(\.name), ["álvaro", "bruno", "carla", "Zeca", "abel", "Édson"])
        XCTAssertEqual(model.machine.map(\.name), ["conteineres"])
    }

    func testUsageOrderStaysTheCardOrderAndIgnoresFixo() throws {
        let r = try reading(people.replacingOccurrences(of: #""nome":"carla""#, with: #""nome":"carla","fixo":true"#))
        let model = UserTable.make(r)
        XCTAssertEqual(model.people.map(\.name), ["Zeca", "bruno", "carla", "álvaro"], "maior uso primeiro, como o cartão do Workers")
        XCTAssertNil(model.pinned)
        XCTAssertEqual(model.paused.map(\.name), ["abel", "Édson"])
    }

    func testPinnedActivePersonComesFirstAndLeavesTheAlphabeticalGroup() throws {
        let r = try reading(people.replacingOccurrences(of: #""nome":"Zeca""#, with: #""nome":"Zeca","fixo":true"#))
        let model = UserTable.make(r, order: .alphabetical, now: now)
        XCTAssertEqual(model.pinned?.name, "Zeca"); XCTAssertEqual(model.pinned?.isPinned, true); XCTAssertEqual(model.pinned?.isParked, false)
        XCTAssertEqual(model.people.map(\.name), ["álvaro", "bruno", "carla"])
        XCTAssertEqual(model.allPeople.map(\.name), ["Zeca", "álvaro", "bruno", "carla", "abel", "Édson"])
        XCTAssertEqual(model.maxCPU, 9, "a fixa ativa entra na escala das barras")
    }

    func testPinnedParkedPersonStaysFirstEvenParked() throws {
        let r = try reading(people.replacingOccurrences(of: #""nome":"Édson""#, with: #""nome":"Édson","fixo":true"#))
        let model = UserTable.make(r, order: .alphabetical, now: now)
        XCTAssertEqual(model.pinned?.name, "Édson"); XCTAssertEqual(model.pinned?.isParked, true)
        XCTAssertEqual(model.allPeople.map(\.name), ["Édson", "álvaro", "bruno", "carla", "Zeca", "abel"])
        XCTAssertEqual(model.paused.map(\.name), ["abel"])
        XCTAssertEqual(model.maxCPU, 9)
    }

    func testPinnedPersonBelowTheMinimumsStillAppearsWithDashes() throws {
        let r = try reading(#"{"nome":"ana","cpu":3,"ram_mb":900},{"nome":"zita","fixo":true,"cpu":0.01,"ram_mb":0.2}"#)
        let model = UserTable.make(r, order: .alphabetical, now: now)
        XCTAssertEqual(model.allPeople.map(\.name), ["zita", "ana"])
        XCTAssertEqual(model.pinned?.text(.cpu), "—"); XCTAssertEqual(model.pinned?.isParked, false)
    }

    func testWithMoreThanOneFixoTheFirstWinsAndSecondaryItemsNeverDo() throws {
        let r = try reading(#"{"nome":"conteineres","tipo":"conteineres","fixo":true,"cpu":1,"ram_mb":100},{"nome":"zeca","cpu":1,"ram_mb":100,"fixo":true},{"nome":"ana","cpu":1,"ram_mb":100,"fixo":true}"#)
        let model = UserTable.make(r, order: .alphabetical, now: now)
        XCTAssertEqual(model.pinned?.name, "zeca"); XCTAssertEqual(model.people.map(\.name), ["ana"])
        XCTAssertEqual(model.machine.map(\.name), ["conteineres"])
    }

    func testPagingFollowsTheNewOrderWithThePinnedPersonOnTheFirstPage() throws {
        var items = (1...13).map { #"{"nome":"p\#(String(format: "%02d", $0))","cpu":\#(14 - $0),"ram_mb":100}"# }
        items[12] = #"{"nome":"p13","cpu":1,"ram_mb":100,"fixo":true}"#
        let model = UserTable.make(try reading(items.joined(separator: ",")), order: .alphabetical, now: now)
        let page = UserPaging.resolve(live: model.allPeople.map(\.name), state: nil, size: "portrait", now: now)
        XCTAssertEqual(page.names.first, "p13", "a fixa abre a primeira página")
        XCTAssertEqual(page.names, ["p13"] + (1...9).map { "p\(String(format: "%02d", $0))" })
        XCTAssertEqual(UserPaging.rows(model.allPeople, page: page).map(\.name), page.names)
        let second = UserPaging.resolve(live: model.allPeople.map(\.name), state: UserPaging.clicked(page: 1, order: page.order, size: "portrait", now: now), size: "portrait", now: now)
        XCTAssertEqual(second.names, ["p10", "p11", "p12"])
    }

    // MARK: leitura sem os campos novos

    func testReadingWithoutTheNewFieldsKeepsTheOldTable() throws {
        let model = UserTable.make(try reading(people), order: .alphabetical, now: now)
        XCTAssertFalse(model.hasActivity, "sem campo novo: 'parado' como antes, sem segunda linha")
        let withFields = UserTable.make(try reading(people.replacingOccurrences(of: #""nome":"carla""#, with: #""nome":"carla","prompt_ts":\#(epoch(2026, 12, 23, 20, 0))"#)), order: .alphabetical, now: now)
        XCTAssertTrue(withFields.hasActivity)
        let onlyFixo = UserTable.make(try reading(#"{"nome":"ana","cpu":1,"fixo":true}"#), order: .alphabetical, now: now)
        XCTAssertFalse(onlyFixo.hasActivity, "`fixo` sozinho não liga os horários")
        XCTAssertTrue(UserTable.make(try reading(#"{"nome":"ana","cpu":1,"agente_rodando":true}"#), now: now).hasActivity)
    }

    func testSignatureFollowsTheTimesOnlyWhenTheReadingHasThem() throws {
        func sig(_ p: String) throws -> String { UserTable.signature(UserTable.make(try reading(#"{"nome":"ana","cpu":1,"ram_mb":100\#(p)}"#), order: .alphabetical, now: now)) }
        XCTAssertNotEqual(try sig(#","prompt_ts":\#(epoch(2026, 12, 23, 20, 0))"#), try sig(#","prompt_ts":\#(epoch(2026, 12, 23, 20, 5))"#))
        XCTAssertNotEqual(try sig(#","prompt_ts":\#(epoch(2026, 12, 23, 20, 0))"#), try sig(#","prompt_ts":\#(epoch(2026, 12, 23, 20, 0)),"agente_rodando":true"#))
        XCTAssertEqual(try sig(#","fixo":false"#), try sig(""))
        XCTAssertNotEqual(try sig(#","fixo":true"#), try sig(""), "a fixa muda a tabela")
    }

    // MARK: horários

    func testClockShowsTodayYesterdayAndOlderDatesFromTheReferenceDay() {
        XCTAssertEqual(UserActivity.clock(date(2026, 12, 23, 20, 17), reference: now, calendar: calendar), "20:17")
        XCTAssertEqual(UserActivity.clock(date(2026, 12, 23, 0, 5), reference: now, calendar: calendar), "00:05")
        XCTAssertEqual(UserActivity.clock(date(2026, 12, 22, 20, 17), reference: now, calendar: calendar), "ontem 20:17")
        XCTAssertEqual(UserActivity.clock(date(2026, 12, 22, 0, 0), reference: now, calendar: calendar), "ontem 00:00")
        XCTAssertEqual(UserActivity.clock(date(2026, 12, 17, 17, 45), reference: now, calendar: calendar), "17/12 17:45")
        XCTAssertEqual(UserActivity.clock(nil, reference: now, calendar: calendar), "—")
    }

    func testClockAcrossMidnightUsesTheEntryDateNotTheReadingInstant() {
        let prompt = date(2026, 12, 23, 23, 50)
        XCTAssertEqual(UserActivity.clock(prompt, reference: date(2026, 12, 23, 23, 59), calendar: calendar), "23:50")
        XCTAssertEqual(UserActivity.clock(prompt, reference: date(2026, 12, 24, 0, 0), calendar: calendar), "ontem 23:50", "a entrada da virada do dia muda 'hoje' para 'ontem'")
        XCTAssertEqual(UserActivity.clock(prompt, reference: date(2026, 12, 25, 0, 0), calendar: calendar), "23/12 23:50")
    }

    func testClockAcrossTheNewYear() {
        XCTAssertEqual(UserActivity.clock(date(2026, 12, 31, 23, 50), reference: date(2027, 1, 1, 0, 10), calendar: calendar), "ontem 23:50")
        XCTAssertEqual(UserActivity.clock(date(2026, 12, 31, 23, 50), reference: date(2027, 1, 2, 9, 0), calendar: calendar), "31/12 23:50")
        XCTAssertEqual(UserActivity.clock(date(2026, 12, 30, 8, 5), reference: date(2027, 1, 1, 0, 10), calendar: calendar), "30/12 08:05")
    }

    func testNextDayStartIsTheNextLocalMidnight() {
        XCTAssertEqual(UserActivity.nextDayStart(after: now, calendar: calendar), date(2026, 12, 24, 0, 0))
        XCTAssertEqual(UserActivity.nextDayStart(after: date(2026, 12, 24, 0, 0), calendar: calendar), date(2026, 12, 25, 0, 0), "à meia-noite exata, a seguinte")
        XCTAssertEqual(UserActivity.nextDayStart(after: date(2026, 12, 31, 23, 59), calendar: calendar), date(2027, 1, 1, 0, 0))
    }

    func testRowLinesForActiveParkedAndRunning() throws {
        let t = { (h: Int, m: Int) in self.epoch(2026, 12, 23, h, m) }
        let r = try reading(#"{"nome":"ana","cpu":1,"prompt_ts":\#(t(20, 17)),"agente_ts":\#(t(20, 21))},{"nome":"bia","cpu":1,"prompt_ts":\#(t(20, 17)),"agente_ts":\#(t(20, 18)),"agente_rodando":true},{"nome":"caio","parado":true,"prompt_ts":\#(epoch(2026, 12, 22, 18, 40))},{"nome":"dora","parado":true},{"nome":"edu","cpu":1,"agente_ts":\#(t(9, 1))}"#)
        let rows = Dictionary(uniqueKeysWithValues: UserTable.make(r, order: .alphabetical, now: now).allPeople.map { ($0.name, $0) })
        XCTAssertEqual(rows["ana"]?.activityLine(reference: now, calendar: calendar), "prompt 20:17 · agente 20:21")
        XCTAssertEqual(rows["ana"]?.activityLine(reference: now, calendar: calendar, compact: true), "p 20:17 · a 20:21")
        XCTAssertEqual(rows["bia"]?.activityLine(reference: now, calendar: calendar), "prompt 20:17 · agente rodando", "rodando vale mais que o último horário")
        XCTAssertEqual(rows["edu"]?.activityLine(reference: now, calendar: calendar), "prompt — · agente 09:01")
        XCTAssertEqual(UserActivity.clock(rows["caio"]?.prompt, reference: now, calendar: calendar), "ontem 18:40")
        XCTAssertEqual(rows["caio"]?.agentText(reference: now, calendar: calendar), "—")
        XCTAssertEqual(rows["dora"]?.agentText(reference: now, calendar: calendar), "—"); XCTAssertNil(rows["dora"]?.prompt, "parada sem nenhum dos dois: '—' nas duas colunas")
        XCTAssertEqual(rows["bia"]?.agentText(reference: now, calendar: calendar), "rodando")
    }

    func testAccessibilitySpeaksTheTimesAndTheRunningAgent() throws {
        let t = { (h: Int, m: Int) in self.epoch(2026, 12, 23, h, m) }
        let r = try reading(#"{"nome":"ana","cpu":1,"ram_mb":100,"prompt_ts":\#(t(20, 17)),"agente_ts":\#(epoch(2026, 12, 22, 23, 5))},{"nome":"bia","cpu":1,"ram_mb":100,"prompt_ts":\#(t(20, 17)),"agente_rodando":true},{"nome":"caio","parado":true,"prompt_ts":\#(epoch(2026, 12, 17, 17, 45))}"#)
        let rows = Dictionary(uniqueKeysWithValues: UserTable.make(r, order: .alphabetical, now: now).allPeople.map { ($0.name, $0) })
        XCTAssertEqual(rows["ana"]?.accessibilityLabel(activity: true, reference: now, calendar: calendar),
                       "ana, CPU 1,0%, memória 100 MB, disco —, último prompt às 20 e 17 de hoje, agente até às 23 e 5 de ontem")
        XCTAssertEqual(rows["bia"]?.accessibilityLabel(activity: true, reference: now, calendar: calendar),
                       "bia, CPU 1,0%, memória 100 MB, disco —, último prompt às 20 e 17 de hoje, agente rodando")
        XCTAssertEqual(rows["caio"]?.accessibilityLabel(activity: true, reference: now, calendar: calendar),
                       "caio, ambiente parado, último prompt em 17 de dezembro às 17 e 45, agente até não informado")
        XCTAssertEqual(rows["ana"]?.accessibilityLabel(activity: false, reference: now, calendar: calendar), rows["ana"]?.accessibilityLabel, "sem os campos novos, a fala de antes")
    }

    func testSpokenTimeOnTheHourHasNoZeroMinutes() {
        XCTAssertEqual(UserActivity.spoken(date(2026, 12, 23, 20, 0), reference: now, calendar: calendar), "às 20 horas de hoje")
        XCTAssertEqual(UserActivity.spoken(date(2026, 12, 22, 1, 0), reference: now, calendar: calendar), "à 1 hora de ontem")
        XCTAssertEqual(UserActivity.spoken(date(2026, 12, 17, 17, 5), reference: now, calendar: calendar), "em 17 de dezembro às 17 e 5")
        XCTAssertEqual(UserActivity.spoken(nil, reference: now, calendar: calendar), "não informado")
    }

    func testVariantsPutTheTimesBeforeBarsAndPeopleAndKeepTheOldOnesAfter() {
        XCTAssertTrue(UserTable.variants(peopleCount: 4).allSatisfy { $0.times == .none }, "sem horários: como antes (3 de altura e os 'mais N')")
        let v = UserTable.variants(peopleCount: 4, times: 4)
        XCTAssertEqual(v.prefix(4).map(\.times), [.full, .full, .parked, .parked])
        XCTAssertEqual(v.prefix(4).map(\.spacing), [.normal, .tight, .normal, .tight])
        XCTAssertTrue(v.prefix(4).allSatisfy { $0.bars && $0.shown == 4 }, "barra e todas as pessoas antes de qualquer corte")
        XCTAssertEqual(Array(v.dropFirst(4)), UserTable.variants(peopleCount: 4))
        XCTAssertEqual(UserTable.variants(peopleCount: 4, times: 2).prefix(2).map(\.times), [.full, .full])
    }
}
