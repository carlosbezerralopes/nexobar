import XCTest
@testable import WorkersTelemetry

/// Widget "Uso por usuário": seleção, tabela, degradação, escalas e histórico (fixtures sintéticas, nomes fictícios).
final class UsersWidgetTests: XCTestCase {
    // MARK: fixtures

    private func item(_ nome: String, _ tipo: String = "pessoa", cpu: Double? = nil, ram: Double? = nil, r: Double? = nil, w: Double? = nil) -> WorkerReading.UserUsage {
        .init(nome: nome, tipo: tipo, cpu: cpu, ram_mb: ram, leitura_bs: r, escrita_bs: w)
    }
    private func reading(_ items: [WorkerReading.UserUsage], totalGB: Double? = 32) -> WorkerReading {
        var r = WorkerReading()
        r.usuarios = .init(janela_s: 60, itens: items)
        r.ram = totalGB.map { .init(usada_gb: 6.7, total_gb: $0 - 1, instalada_gb: $0, swap_gb: 0) }
        return r
    }
    private func snapshot(_ id: String, users: Bool, connected: Bool = true) -> WorkerSnapshot {
        var r = WorkerReading(); r.recebido = 1000; r.ts = 1000
        if users { r.usuarios = .init(janela_s: 60, itens: []) }
        return WorkerSnapshot(id: id, reading: r, connection: connected ? nil : WorkerConnection(estado: .desconectado, detalhe: nil, desde: nil))
    }

    // MARK: seleção

    func testSelectionPicksChoiceOrFirstPublisher() {
        let workers = [snapshot("worker-b", users: true), snapshot("worker-a", users: false), snapshot("worker-c", users: true)]
        let config = WidgetLayoutConfig(apelidos: ["worker-c": "Servidor"])
        XCTAssertEqual(UsersSelection.publishers(workers).map(\.id), ["worker-b", "worker-c"])
        XCTAssertEqual(UsersSelection.resolve(workers, config: config, choice: nil)?.id, "worker-b", "sem escolha: a primeira que publica")
        let chosen = UsersSelection.resolve(workers, config: config, choice: "worker-c")
        XCTAssertEqual(chosen?.id, "worker-c"); XCTAssertEqual(chosen?.displayName, "Servidor", "o apelido do PC vale")
        XCTAssertEqual(UsersSelection.resolve(workers, config: config, choice: "worker-a")?.id, "worker-b", "escolhida deixou de publicar")
        XCTAssertEqual(UsersSelection.resolve(workers, config: config, choice: "saiu")?.id, "worker-b", "escolhida saiu da pasta")
        XCTAssertNil(UsersSelection.resolve([snapshot("worker-a", users: false)], config: config, choice: nil), "nenhuma publica")
        XCTAssertEqual(UsersSelection.options(workers, config: config).map(\.name), ["b", "Servidor"])
    }

    func testChosenMachineWithoutReadingStaysChosen() {
        let down = WorkerSnapshot(id: "worker-z", reading: nil, connection: WorkerConnection(estado: .desconectado, detalhe: "sem rota", desde: nil))
        let workers = [snapshot("worker-b", users: true), down]
        XCTAssertEqual(UsersSelection.resolve(workers, config: WidgetLayoutConfig(), choice: "worker-z")?.id, "worker-z")
    }

    // MARK: tabela

    func testOneRowPerPersonOrderedBySumOfMachineFractions() {
        // 0,9% + 1,0 GB e 1,0% + 977 MB, numa máquina de 32 GB: 0,009+0,03125 > 0,010+0,0298.
        let model = UserTable.make(reading([
            item("luan", cpu: 1.0, ram: 977, r: 2048, w: 2048), item("brenda", cpu: 0.9, ram: 1024, r: 8192, w: 8192),
            item("contêineres", "conteineres", cpu: 1.7, ram: 1126, r: 8192, w: 8192), item("sistema", "sistema", cpu: 2.5, ram: 735, r: 90000, w: 90000),
        ]))
        XCTAssertEqual(model.people.map(\.name), ["brenda", "luan"])
        XCTAssertEqual(model.machine.map(\.name), ["contêineres", "sistema"], "contêineres antes de sistema, depois das pessoas")
        XCTAssertEqual(model.people[0].text(.cpu), "0,9%"); XCTAssertEqual(model.people[0].text(.memory), "1,0 GB"); XCTAssertEqual(model.people[0].text(.disk), "16 KB/s")
    }

    func testTiesBreakByNameAndMissingTotalFallsBackToSum() {
        let tie = UserTable.make(reading([item("zeca", cpu: 5), item("Ana", cpu: 5), item("bia", cpu: 5)]))
        XCTAssertEqual(tie.people.map(\.name), ["Ana", "bia", "zeca"], "empate pelo nome, sem diferenciar maiúsculas")
        // Sem RAM total: a fração da memória usa a soma da memória dos itens. 300/(300+100)=0,75; 100/400=0,25.
        let noTotal = UserTable.make(reading([item("a", cpu: 0.1, ram: 100), item("b", cpu: 0.1, ram: 300)], totalGB: nil))
        XCTAssertEqual(noTotal.people.map(\.name), ["b", "a"])
    }

    func testColorIndexIsAlphabeticalAmongAllPeopleInTheReading() {
        let model = UserTable.make(reading([
            item("carla", cpu: 50), item("ana", cpu: 1), item("zeca", cpu: 20), item("bia", ram: 500),
            item("silenciosa"), // sem valor: não tem linha, mas conta para o índice
            item("contêineres", "conteineres", cpu: 3),
        ]))
        XCTAssertEqual(model.people.map(\.name), ["carla", "zeca", "bia", "ana"])
        XCTAssertEqual(model.people.map(\.colorIndex), [2, 4, 1, 0], "ana 0, bia 1, carla 2, silenciosa 3, zeca 4")
        XCTAssertNil(model.machine[0].colorIndex)
        XCTAssertEqual(UserPalette.hex(index: 2, dark: false), "#00b894"); XCTAssertEqual(UserPalette.hex(index: 2, dark: true), "#00a888")
        XCTAssertEqual(UserPalette.hex(index: 7, dark: false), UserPalette.neutralLight, "da oitava em diante, cinza")
        XCTAssertEqual(UserPalette.hex(index: nil, dark: true), UserPalette.neutralDark)
        // A cor não muda quando alguém some: a mesma pessoa, a mesma cor.
        let fewer = UserTable.make(reading([item("carla", cpu: 50), item("zeca", cpu: 20)]))
        XCTAssertEqual(fewer.people.map(\.colorIndex), [0, 1], "o índice é entre quem aparece na leitura")
    }

    func testBelowMinimumsIsMissingAndPersonWithoutAnyValueHasNoRow() {
        let model = UserTable.make(reading([item("ana", cpu: 0.04, ram: 0.5, r: 100, w: 100), item("bia", cpu: 0.06, ram: 1, r: 1000, w: 24), item("caio", cpu: nil, ram: nil)]))
        XCTAssertEqual(model.people.map(\.name), ["bia"])
        XCTAssertEqual(model.people[0].text(.cpu), "0,1%"); XCTAssertEqual(model.people[0].text(.memory), "1 MB"); XCTAssertEqual(model.people[0].text(.disk), "1 KB/s")
        let dashed = UserTable.make(reading([item("ana", cpu: 0.04, ram: 80)]))
        XCTAssertEqual(dashed.people[0].text(.cpu), "—"); XCTAssertEqual(dashed.people[0].text(.disk), "—")
        XCTAssertTrue(dashed.people[0].accessibilityLabel.contains("CPU —"))
    }

    func testBarsAreRelativeToTheColumnMaximumIncludingTheMachine() {
        let model = UserTable.make(reading([item("ana", cpu: 1, ram: 500), item("contêineres", "conteineres", cpu: 4, ram: 1000, r: 4096, w: 0)]))
        XCTAssertEqual(model.maxCPU, 4); XCTAssertEqual(model.maxMemory, 1000)
        XCTAssertEqual(model.fraction(model.people[0].cpu, .cpu), 0.25)
        XCTAssertEqual(model.fraction(model.machine[0].memoryMB, .memory), 1)
        XCTAssertNil(model.fraction(model.people[0].disk, .disk), "sem valor, sem barra")
    }

    func testCollapseMergesSmallestPeopleIntoMoreWithSums() {
        let people = ["a", "b", "c", "d", "e"].enumerated().map { UserTable.Row(name: $1, isMachine: false, colorIndex: $0, cpu: $0 == 4 ? nil : 1, memoryMB: 10, disk: nil) }
        let all = UserTable.collapse(people, shown: 5)
        XCTAssertEqual(all.rows.count, 5); XCTAssertNil(all.more)
        let two = UserTable.collapse(people, shown: 3)
        XCTAssertEqual(two.rows.map(\.name), ["a", "b", "c"]); XCTAssertEqual(two.more?.count, 2)
        XCTAssertEqual(two.more?.cpu, 1, "ausente não soma como zero: só 'd' tem CPU"); XCTAssertEqual(two.more?.memoryMB, 20)
        XCTAssertNil(two.more?.disk, "sem nenhum valor, continua ausente"); XCTAssertEqual(two.more?.text(.disk), "—")
        XCTAssertEqual(two.more?.title, "mais 2")
        let one = UserTable.collapse(people, shown: 4)
        XCTAssertEqual(one.rows.count, 5, "sobrar uma pessoa não vira 'mais 1'"); XCTAssertNil(one.more)
        XCTAssertEqual(UserTable.collapse(people, shown: 0).more?.count, 5)
    }

    func testVariantsDegradeInOrderForTheRequiredPeopleCounts() {
        for n in [2, 5, 7, 12, 20] {
            let v = UserTable.variants(peopleCount: n)
            XCTAssertEqual(v[0], .init(spacing: .normal, bars: true, shown: n))
            XCTAssertEqual(v[1], .init(spacing: .tight, bars: true, shown: n), "1º o espaço entre as linhas")
            XCTAssertEqual(v[2], .init(spacing: .tight, bars: false, shown: n), "2º some a barra")
            XCTAssertEqual(v.dropFirst(3).map(\.shown), Array(stride(from: n - 2, through: 0, by: -1)), "3º as pessoas viram 'mais N', sem 'mais 1'")
            XCTAssertTrue(v.dropFirst(3).allSatisfy { !$0.bars && $0.spacing == .tight })
            // Toda variante mostra todo mundo: linhas ou "mais N".
            for variant in v {
                let c = UserTable.collapse((0..<n).map { UserTable.Row(name: "p\($0)", isMachine: false, colorIndex: $0, cpu: 1, memoryMB: 1, disk: 1) }, shown: variant.shown)
                XCTAssertEqual(c.rows.count + (c.more?.count ?? 0), n)
            }
        }
        XCTAssertEqual(UserTable.variants(peopleCount: 0).count, 3); XCTAssertEqual(UserTable.variants(peopleCount: 1).count, 3)
    }

    func testUserValueFormatsMatchTheApprovedTarget() {
        XCTAssertEqual([0.9, 1.0, 0.05, 0.4, 9.94, 9.95, 12.4, 0.0].map { WorkerFormat.userCPU($0) }, ["0,9%", "1,0%", "0,1%", "0,4%", "9,9%", "10%", "12%", "0,0%"])
        XCTAssertEqual([977, 834, 39, 142, 735, 1023.4, 1024, 1126, 4096].map { WorkerFormat.userMemory($0) }, ["977 MB", "834 MB", "39 MB", "142 MB", "735 MB", "1023 MB", "1,0 GB", "1,1 GB", "4,0 GB"])
        XCTAssertEqual(WorkerFormat.userDisk(14 * 1024), "14 KB/s"); XCTAssertEqual(WorkerFormat.userDisk(3.4 * 1_048_576), "3,4 MB/s")
    }

    func testCardShownCountsShrinkWithoutMoreOne() {
        XCTAssertEqual(UserTable.cardShownCounts(peopleCount: 0), [0]); XCTAssertEqual(UserTable.cardShownCounts(peopleCount: 1), [1])
        XCTAssertEqual(UserTable.cardShownCounts(peopleCount: 2), [2]); XCTAssertEqual(UserTable.cardShownCounts(peopleCount: 3), [3, 1])
        XCTAssertEqual(UserTable.cardShownCounts(peopleCount: 7), [7, 5, 4, 3, 2, 1])
    }

    // MARK: quadros, estado e rodapé

    func testStatsAndFooterTexts() throws {
        var r = reading([])
        r.cpu = .init(uso: 8.2, temp: nil, load1: 0.87)
        r.ram = .init(usada_gb: 6.7, total_gb: 31, instalada_gb: 32, swap_gb: 0)
        r.ssd = .init(uso: nil, livre_gb: 244, temp: nil, ativo: nil, leitura_bs: nil, escrita_bs: nil)
        r.uptime_s = 3 * 86400 + 4 * 3600
        let s = UsageStats.make(r)
        XCTAssertEqual([s.cpu, s.load, s.memory, s.memoryTotal, s.disk, s.diskFree], ["8%", "load 0,87", "6,7 GB", "de 32 GB", "—", "244 GB livres"])
        XCTAssertEqual(UsersWidget.uptimeText(r), "ligado 3d 4h")
        r.ssd?.leitura_bs = 10240; r.ssd?.escrita_bs = 4096
        XCTAssertEqual(UsageStats.make(r).disk, "14 KB/s")
        XCTAssertNil(UsersWidget.uptimeText(WorkerReading()))
        XCTAssertEqual(UsageStats.make(WorkerReading()).cpu, "—")
    }

    func testStatusFollowsTheCardRules() {
        let now = Date(timeIntervalSince1970: 1001)
        XCTAssertEqual(UsersStatus.of(snapshot("worker-a", users: true), now: now).tone, .ok)
        XCTAssertEqual(UsersStatus.of(snapshot("worker-a", users: true, connected: false), now: now).text, "desconectado")
        let old = UsersStatus.of(snapshot("worker-a", users: true), now: Date(timeIntervalSince1970: 1400))
        XCTAssertEqual(old.tone, .stale); XCTAssertTrue(old.isStale); XCTAssertTrue(old.text?.hasPrefix("desatualizado") == true)
    }

    // MARK: escalas

    func testScaleCeilingIsTheSmallestStepContainingTheData() {
        XCTAssertEqual(UsageScale.ceiling(for: 3, steps: UsageScale.cpuSteps), 5)
        XCTAssertEqual(UsageScale.ceiling(for: 5, steps: UsageScale.cpuSteps), 5, "exatamente no degrau")
        XCTAssertEqual(UsageScale.ceiling(for: 5.1, steps: UsageScale.cpuSteps), 10)
        XCTAssertEqual(UsageScale.ceiling(for: 54, steps: UsageScale.cpuSteps), 100)
        XCTAssertEqual(UsageScale.ceiling(for: 0, steps: UsageScale.cpuSteps), 5)
        XCTAssertEqual(UsageScale.ceiling(for: 6.8, steps: UsageScale.memorySteps), 8)
        XCTAssertEqual(UsageScale.ceiling(for: 0.2, steps: UsageScale.memorySteps), 1)
        XCTAssertEqual(UsageScale.ceiling(for: 128, steps: UsageScale.memorySteps), 128)
        XCTAssertEqual(UsageScale.ceiling(for: 300, steps: UsageScale.memorySteps), 128, "acima do último degrau, o último")
        XCTAssertNil(UsageScale.ceiling(for: nil, steps: UsageScale.cpuSteps)); XCTAssertNil(UsageScale.ceiling(for: .nan, steps: UsageScale.cpuSteps))
    }

    // MARK: histórico

    private var dir: URL!
    private let utc = TimeZone(identifier: "UTC")!
    private var calendar: Calendar { var c = Calendar(identifier: .gregorian); c.timeZone = utc; return c }

    override func setUpWithError() throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("usuarios-teste-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir.appendingPathComponent("worker-x"), withIntermediateDirectories: true)
    }
    override func tearDownWithError() throws { try? FileManager.default.removeItem(at: dir) }

    /// Dia 2026-12-23 00:00 UTC.
    private let midnight = 1_798_000_000.0 - 1_798_000_000.0.truncatingRemainder(dividingBy: 86400)

    private func write(day: String, _ lines: [String], worker: String = "worker-x", terminator: String = "\n") throws {
        let url = dir.appendingPathComponent(worker).appendingPathComponent("\(day).jsonl")
        try (lines.joined(separator: "\n") + terminator).write(to: url, atomically: true, encoding: .utf8)
    }
    private func line(_ ts: Double, cpu: Double?, ram: Double?, pad: Int = 0) -> String {
        let c = cpu.map { "\($0)" } ?? "null", r = ram.map { "\($0)" } ?? "null"
        return #"{"v":1,"ts":\#(Int(ts)),"cpu":{"uso":\#(c),"temp":50},"ram":{"usada_gb":\#(r)},"pad":"\#(String(repeating: "x", count: pad))"}"#
    }
    private func load(now: Double) -> UsageHistory {
        UsageHistory.load(worker: "worker-x", now: Date(timeIntervalSince1970: now), directory: dir, calendar: calendar)
    }

    func testGroupsByMinuteWithMeanAndKeepsMissingValuesMissing() throws {
        let t = midnight + 10 * 3600
        try write(day: "2026-12-23", [line(t, cpu: 10, ram: 4), line(t + 30, cpu: 20, ram: nil), line(t + 60, cpu: nil, ram: 5), line(t + 90, cpu: nil, ram: nil)])
        let h = load(now: t + 600)
        XCTAssertEqual(h.points, [.init(time: t, cpu: 15, ramGB: 4), .init(time: t + 60, cpu: nil, ramGB: 5)])
        XCTAssertEqual(h.start, Date(timeIntervalSince1970: t + 600 - 3600)); XCTAssertEqual(h.end, Date(timeIntervalSince1970: t + 600))
    }

    func testOnlyTheLastHourIsKeptAndFutureIsIgnored() throws {
        let now = midnight + 12 * 3600
        try write(day: "2026-12-23", [line(now - 4000, cpu: 90, ram: 9), line(now - 3590, cpu: 1, ram: 1), line(now - 10, cpu: 2, ram: 2), line(now + 120, cpu: 99, ram: 9)])
        XCTAssertEqual(load(now: now).points.map(\.time), [now - 3600, now - 60])
    }

    func testReadsOnlyTheTailOfBigFilesGrowingUntilTheWindowStart() throws {
        let now = midnight + 20 * 3600
        // 2 h de leituras a cada 30 s, 2 KB por linha: o arquivo passa de 480 KB e a primeira passada (384 KB) não alcança o início da janela.
        let lines = stride(from: now - 7200, through: now, by: 30).map { line($0, cpu: 7, ram: 3, pad: 2000) }
        try write(day: "2026-12-23", lines)
        let big = (try FileManager.default.attributesOfItem(atPath: dir.appendingPathComponent("worker-x/2026-12-23.jsonl").path)[.size] as? Int) ?? 0
        XCTAssertGreaterThan(big, UsageHistory.firstChunk)
        let h = load(now: now)
        XCTAssertEqual(h.points.first?.time, now - 3600, "começa no início da janela")
        XCTAssertEqual(h.points.count, 61)
        XCTAssertTrue(h.points.allSatisfy { $0.cpu == 7 && $0.ramGB == 3 })
        // Com um bloco pequeno, o primeiro corte cai no meio de uma linha, que é descartada sem derrubar as outras.
        let url = dir.appendingPathComponent("worker-x/2026-12-23.jsonl")
        let tail = UsageHistory.readTail(url, windowStart: now - 600, firstChunk: 5000, maxChunk: 5000)
        XCTAssertEqual(tail.count, 2, "só as linhas inteiras de um bloco de 5 KB (2 KB cada)")
        XCTAssertEqual(tail.last?.ts, now)
    }

    func testCrossingMidnightReadsYesterdayToo() throws {
        let now = midnight + 20 * 60 // 00:20
        try write(day: "2026-12-22", [line(midnight - 1800, cpu: 4, ram: 2), line(midnight - 60, cpu: 6, ram: 2)])
        try write(day: "2026-12-23", [line(midnight + 30, cpu: 8, ram: 3), line(now, cpu: 10, ram: 3)])
        let h = load(now: now)
        XCTAssertEqual(h.points.map(\.cpu), [4, 6, 8, 10])
        // Sem cruzar a meia-noite, o arquivo de ontem não conta.
        try write(day: "2026-12-22", [line(midnight - 60, cpu: 99, ram: 9)])
        XCTAssertFalse(load(now: midnight + 7200).points.contains { $0.cpu == 99 })
    }

    func testInvalidAndHalfLinesAreIgnored() throws {
        let t = midnight + 9 * 3600
        let good = line(t, cpu: 5, ram: 2)
        try write(day: "2026-12-23", ["lixo", "{}", #"{"ts":"x","cpu":{"uso":1}}"#, #"{"ts":\#(Int(t + 60)),"cpu":"alto","ram":{"usada_gb":"y"}}"#, good,
                                      #"{"ts":\#(Int(t + 120)),"cpu":{"uso":-3},"ram":{"usada_gb":1}}"#, String(line(t + 180, cpu: 9, ram: 9).dropLast(15))], terminator: "")
        let h = load(now: t + 600)
        XCTAssertEqual(h.points.map(\.time), [t, t + 120], "linha pela metade no fim e linha sem ts ficam de fora")
        XCTAssertEqual(h.points[0].cpu, 5); XCTAssertNil(h.points[1].cpu, "negativo é ausente, não zero"); XCTAssertEqual(h.points[1].ramGB, 1)
    }

    func testNoFileOrNoReadingIsEmpty() throws {
        XCTAssertTrue(load(now: midnight + 1000).isEmpty)
        try write(day: "2026-12-23", [line(midnight + 100, cpu: 1, ram: 1)])
        XCTAssertTrue(load(now: midnight + 50_000).isEmpty, "só leituras fora da janela")
        XCTAssertTrue(UsageHistory.load(worker: "inexistente", now: Date(), directory: dir, calendar: calendar).isEmpty)
        XCTAssertEqual(UsageHistory(start: Date(), end: Date(), points: []).summary(), "Máquina, última hora: sem histórico.")
    }

    func testGapOfMoreThanTwoMinutesBreaksTheCurve() {
        func p(_ minute: Double, _ cpu: Double?) -> UsageHistory.Point { .init(time: minute * 60, cpu: cpu, ramGB: 2) }
        // Minutos 0, 1, 2 (contínuos), 5 (falta de 3 min: interrompe), 6, e 8 (falta de 2 min: liga).
        let h = UsageHistory(start: Date(timeIntervalSince1970: 0), end: Date(timeIntervalSince1970: 3600), points: [p(0, 1), p(1, 2), p(2, 3), p(5, 4), p(6, 5), p(8, 6)])
        XCTAssertEqual(h.segments(.cpu).map { $0.map(\.value) }, [[1, 2, 3], [4, 5, 6]])
        // Minuto sem valor da série interrompe quando a lacuna passa de 2 min, mesmo havendo ponto da outra série.
        let g = UsageHistory(start: Date(timeIntervalSince1970: 0), end: Date(timeIntervalSince1970: 3600), points: [p(0, 1), p(1, nil), p(2, nil), p(3, nil), p(4, 2)])
        XCTAssertEqual(g.segments(.cpu).map { $0.map(\.value) }, [[1], [2]])
        XCTAssertEqual(g.segments(.memory).count, 1, "a memória não falta")
    }

    func testChartModelPlotAxisPeakAndLegend() throws {
        let start = 3_600_000.0
        let h = UsageHistory(start: Date(timeIntervalSince1970: start), end: Date(timeIntervalSince1970: start + 3600), points: [
            .init(time: start + 600, cpu: 2, ramGB: 6.1), .init(time: start + 1800, cpu: 54.4, ramGB: 6.7), .init(time: start + 3000, cpu: 8, ramGB: 6.4)])
        XCTAssertEqual(h.cpuCeiling, 100); XCTAssertEqual(h.memoryCeiling, 8)
        XCTAssertEqual(h.cpuLegend, "CPU, até 100%"); XCTAssertEqual(h.memoryLegend, "Memória, até 8 GB")
        XCTAssertEqual(h.peakCPU?.time, start + 1800)
        XCTAssertEqual(h.plot(.cpu).count, 3, "pontos a 20 min um do outro: três trechos, sem ligar")
        let plot = h.plot(.cpu).flatMap { $0 }
        XCTAssertEqual(plot.map(\.x), [600 / 3600, 0.5, 3000 / 3600].map { $0 })
        XCTAssertEqual(plot[1].y, 0.544, accuracy: 1e-9); XCTAssertEqual(h.plot(.memory).flatMap { $0 }[1].y, 6.7 / 8, accuracy: 1e-9)
        let text = try XCTUnwrap(h.peakText(timeZone: utc))
        XCTAssertTrue(text.hasPrefix("pico de CPU 54% às "), text)
        XCTAssertEqual(h.axisLabels(timeZone: utc).count, 3); XCTAssertEqual(h.axisLabels(timeZone: utc).last, "agora")
        XCTAssertTrue(h.summary(timeZone: utc).contains("Pico de CPU 54%"))
        // Teto de CPU baixo e memória acima de 128 GB: o teto da memória fica em 128 e a curva é cortada nele.
        let low = UsageHistory(start: Date(timeIntervalSince1970: start), end: Date(timeIntervalSince1970: start + 3600), points: [.init(time: start, cpu: 3.2, ramGB: 300)])
        XCTAssertEqual(low.cpuLegend, "CPU, até 5%"); XCTAssertEqual(low.memoryLegend, "Memória, até 128 GB"); XCTAssertEqual(low.plot(.memory)[0][0].y, 1)
        // Série sem dado: sem legenda nem curva.
        let onlyCPU = UsageHistory(start: Date(timeIntervalSince1970: start), end: Date(timeIntervalSince1970: start + 3600), points: [.init(time: start, cpu: 1, ramGB: nil)])
        XCTAssertNil(onlyCPU.memoryLegend); XCTAssertTrue(onlyCPU.plot(.memory).isEmpty)
    }

    func testSignatureChangesWithWhatTheWidgetShows() throws {
        let now = Date(timeIntervalSince1970: 1001)
        var w = snapshot("worker-a", users: true)
        w.reading?.usuarios = .init(janela_s: 60, itens: [item("ana", cpu: 1.0, ram: 100)])
        let a = UsersWidget.displaySignature(w, now: now)
        w.reading?.usuarios?.itens[0].cpu = 2.0
        XCTAssertNotEqual(a, UsersWidget.displaySignature(w, now: now))
        XCTAssertEqual(UsersWidget.displaySignature(snapshot("worker-b", users: false), now: now), "", "quem não publica não entra")
    }
}
