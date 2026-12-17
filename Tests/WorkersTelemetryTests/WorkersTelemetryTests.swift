import XCTest
@testable import WorkersTelemetry

final class WorkersTelemetryTests: XCTestCase {
    private var directory: URL!

    override func setUpWithError() throws {
        directory = FileManager.default.temporaryDirectory.appendingPathComponent("NexoBar/workers-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    }
    override func tearDownWithError() throws { try? FileManager.default.removeItem(at: directory) }

    private func write(_ name: String, _ json: String) throws {
        try Data(json.utf8).write(to: directory.appendingPathComponent(name))
    }

    private let gpuWorker = #"{"v":1,"host":"worker-gpu","ts":1000,"hora":"x","cpu":{"uso":12.4,"temp":49,"load1":0.16},"ram":{"usada_gb":2.3,"total_gb":31,"instalada_gb":32,"swap_gb":0.8},"ssd":{"uso":21,"livre_gb":691,"temp":35},"gpu":{"uso":0,"temp":46,"vram_mb":1500,"vram_total_mb":6144,"watts":5.23,"processos":[{"pid":9,"vram_mb":200,"nome":"python"},{"pid":8,"vram_mb":1200,"nome":"comfy"}]},"ventoinhas_rpm":[0,2100],"perfil":"balanced","top_cpu":[{"pid":1,"cpu":0.0,"ram_mb":15,"nome":"systemd","cmd":""},{"pid":7,"cpu":35.5,"ram_mb":900,"nome":"ffmpeg","cmd":"ffmpeg -i"}],"ltx":null,"claude_sessoes":2,"uptime_s":273600,"recebido":1004}"#
    private let cpuWorker = #"{"v":1,"host":"worker-cpu","ts":1000,"cpu":{"uso":3,"temp":null,"load1":0.5},"ram":{"usada_gb":4,"total_gb":16,"swap_gb":0},"ssd":{"uso":50,"livre_gb":100,"temp":null},"gpu":null,"ventoinhas_rpm":[],"top_cpu":[],"recebido":1002}"#

    func testLoadsReadingsAndConnectionStatesWithoutInventingZeros() throws {
        try write("worker-gpu.json", gpuWorker)
        try write("worker-gpu.estado.json", #"{"estado":"conectado","detalhe":"","desde":900}"#)
        try write("worker-cpu.json", cpuWorker)
        try write("worker-off.estado.json", #"{"estado":"desconectado","detalhe":"ssh: host down","desde":990}"#)
        try write("notas.txt", "ignorar")
        let workers = WorkersTelemetry.load(directory: directory)
        XCTAssertEqual(workers.map(\.id), ["worker-cpu", "worker-gpu", "worker-off"])
        let gpu = workers[1]
        XCTAssertEqual(gpu.displayName, "gpu")
        XCTAssertEqual(gpu.reading?.topCPU?.nome, "ffmpeg")
        XCTAssertEqual(gpu.reading?.topGPU?.nome, "comfy")
        XCTAssertEqual(gpu.reading?.topProcesses.map(\.nome), ["ffmpeg"], "0% depois de arredondar não aparece")
        var reading = gpu.reading!
        reading.top_cpu = [.init(pid: 1, cpu: 0.4, ram_mb: nil, nome: "a", cmd: nil), .init(pid: 2, cpu: 0.5, ram_mb: nil, nome: "b", cmd: nil),
                           .init(pid: 3, cpu: 3, ram_mb: nil, nome: "c", cmd: nil), .init(pid: 4, cpu: 2, ram_mb: nil, nome: "d", cmd: nil),
                           .init(pid: 5, cpu: 1, ram_mb: nil, nome: "e", cmd: nil)]
        XCTAssertEqual(reading.topProcesses.map(\.nome), ["c", "d", "e"])
        XCTAssertEqual(gpu.reading?.ram?.displayTotal, 32, "total exibido é a RAM instalada")
        XCTAssertEqual(workers[0].reading?.ram?.displayTotal, 16, "sem instalada, usa o total do kernel")
        XCTAssertEqual(gpu.reading?.claude_sessoes, 2)
        XCTAssertEqual(gpu.reading?.uptime_s, 273600)
        XCTAssertNil(workers[0].reading?.uptime_s, "coletor antigo: sem uptime")
        XCTAssertNil(workers[0].reading?.claude_sessoes, "ausente não vira zero")
        XCTAssertEqual(gpu.connection?.estado, .conectado)
        let cpu = workers[0]
        XCTAssertNil(cpu.reading?.gpu)
        XCTAssertNil(cpu.reading?.cpu?.temp)
        XCTAssertNil(cpu.reading?.topCPU)
        XCTAssertNil(cpu.reading?.ssd?.ativo, "espaço ocupado não substitui o tempo ativo")
        XCTAssertEqual(cpu.reading?.ssd?.uso, 50)
        XCTAssertNil(cpu.connection)
        XCTAssertNil(workers[2].reading)
        XCTAssertEqual(workers[2].connection?.detalhe, "ssh: host down")
    }

    func testCorruptFileKeepsTheWorkerVisibleWithoutReading() throws {
        try write("worker-x.json", "{trunc")
        let workers = WorkersTelemetry.load(directory: directory)
        XCTAssertEqual(workers.map(\.id), ["worker-x"])
        XCTAssertNil(workers[0].reading)
        XCTAssertTrue(workers[0].isStale(at: Date(timeIntervalSince1970: 0)))
    }

    func testMissingDirectoryIsEmpty() {
        XCTAssertTrue(WorkersTelemetry.load(directory: directory.appendingPathComponent("nada")).isEmpty)
    }

    func testStaleAfterThresholdSecondsFromReceptionOrWhenDisconnected() throws {
        let reading = try JSONDecoder().decode(WorkerReading.self, from: Data(gpuWorker.utf8))
        var worker = WorkerSnapshot(id: "worker-gpu", reading: reading, connection: .init(estado: .conectado, detalhe: nil, desde: 0))
        let limit = 1004 + WorkersTelemetry.staleAfter
        XCTAssertFalse(worker.isStale(at: Date(timeIntervalSince1970: limit)))
        XCTAssertTrue(worker.isStale(at: Date(timeIntervalSince1970: limit + 1)))
        worker.connection?.estado = .desconectado
        XCTAssertTrue(worker.isStale(at: Date(timeIntervalSince1970: 1005)))
        worker.connection?.estado = .conectando
        XCTAssertTrue(worker.isStale(at: Date(timeIntervalSince1970: 1005)))
    }

    func testTimelineMarksEachFreshWorkerWhenItExpires() throws {
        let reading = try JSONDecoder().decode(WorkerReading.self, from: Data(gpuWorker.utf8))
        var other = reading; other.recebido = 1020
        let workers = [WorkerSnapshot(id: "a", reading: reading, connection: nil),
                       WorkerSnapshot(id: "b", reading: other, connection: nil),
                       WorkerSnapshot(id: "c", reading: nil, connection: .init(estado: .desconectado, detalhe: nil, desde: 0))]
        let now = Date(timeIntervalSince1970: 1010)
        XCTAssertEqual(WorkersTelemetry.transitionDates(workers, after: now).map(\.timeIntervalSince1970), [1004 + WorkersTelemetry.staleAfter + 1, 1020 + WorkersTelemetry.staleAfter + 1])
    }

    func testReloadThrottlesReadingChangesButNotStructuralOnes() {
        typealias S = WorkersTelemetry.Signatures
        let a = S(structural: "s1", reading: "r1")
        let t0 = Date(timeIntervalSince1970: 1000)
        func go(_ cur: S, _ dt: TimeInterval, prev: S? = a, last: Date? = t0) -> Bool {
            WorkersTelemetry.shouldReload(previous: prev, current: cur, lastReload: last, now: t0.addingTimeInterval(dt))
        }
        XCTAssertTrue(go(a, 0, prev: nil, last: nil))
        XCTAssertFalse(go(a, 100))
        XCTAssertFalse(go(S(structural: "s1", reading: "r2"), 5))
        XCTAssertFalse(go(S(structural: "s1", reading: "r2"), 14.9))
        XCTAssertTrue(go(S(structural: "s1", reading: "r2"), 15))
        XCTAssertTrue(go(S(structural: "s2", reading: "r1"), 1))
        XCTAssertLessThan(WorkersTelemetry.minReloadInterval, WorkersTelemetry.staleAfter)
    }

    func testSignaturesSplitStructuralFromReadingFiles() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("NexoBar/sig-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let empty = dir.appendingPathComponent("vazio")
        defer { try? FileManager.default.removeItem(at: dir) }
        let now = Date()
        func write(_ name: String, _ text: String, age: TimeInterval) throws {
            let url = dir.appendingPathComponent(name)
            try text.write(to: url, atomically: true, encoding: .utf8)
            try FileManager.default.setAttributes([.modificationDate: now.addingTimeInterval(-age)], ofItemAtPath: url.path)
        }
        try write("worker-a.json", "{}", age: 10)
        let first = WorkersTelemetry.signatures(workers: dir, app: empty, now: now)
        try write("worker-a.json", "{}", age: 2)
        let reread = WorkersTelemetry.signatures(workers: dir, app: empty, now: now)
        XCTAssertEqual(first.structural, reread.structural)
        XCTAssertEqual(first.reading, reread.reading)
        try write("worker-a.estado.json", "{}", age: 1)
        XCTAssertNotEqual(reread.structural, WorkersTelemetry.signatures(workers: dir, app: empty, now: now).structural)
        try write("worker-b.json", "{}", age: 1)
        XCTAssertTrue(WorkersTelemetry.signatures(workers: dir, app: empty, now: now).structural.contains("worker-b.json"))
        // Fresco -> desatualizado sem nenhum arquivo novo: a assinatura estrutural muda só pelo relógio.
        let fresh = try JSONDecoder().decode(WorkerReading.self, from: Data(gpuWorker.utf8))
        let url = dir.appendingPathComponent("worker-c.json")
        var reading = fresh; reading.recebido = now.timeIntervalSince1970
        try JSONEncoder().encode(reading).write(to: url)
        let before = WorkersTelemetry.signatures(workers: dir, app: empty, now: now)
        let after = WorkersTelemetry.signatures(workers: dir, app: empty, now: now.addingTimeInterval(WorkersTelemetry.staleAfter + 5))
        XCTAssertFalse(before.structural.hasSuffix("stale:worker-c"))
        XCTAssertTrue(after.structural.hasSuffix("worker-c"))
        XCTAssertNotEqual(before.structural, after.structural)
    }

    func testFormatsInPortugueseAndShowsMissingAsDash() {
        XCTAssertEqual(WorkerFormat.percent(12.6), "13%")
        XCTAssertEqual(WorkerFormat.percent(nil), "—")
        XCTAssertEqual(WorkerFormat.percent(.nan), "—")
        XCTAssertEqual(WorkerFormat.temperature(48.6), "49°")
        XCTAssertEqual(WorkerFormat.gigabytes(2.34), "2,3")
        XCTAssertEqual(WorkerFormat.gigabytes(691.4), "691")
        XCTAssertEqual(WorkerFormat.megabytesAsGB(15), "15 MB")
        XCTAssertEqual(WorkerFormat.megabytesAsGB(6144), "6 GB")
        XCTAssertEqual(WorkerFormat.megabytesAsGB(1536), "1,5 GB")
        XCTAssertEqual(WorkerFormat.watts(5.23), "5,2W")
        XCTAssertEqual(WorkerFormat.load(0.16), "0,16")
        XCTAssertEqual(WorkerFormat.rates(read: 1.2 * 1_048_576, write: 400 * 1024), "L 1,2 E 0,4 MB/s")
        XCTAssertEqual(WorkerFormat.rates(read: 2048, write: 0), "L 2 E 0 KB/s")
        XCTAssertNil(WorkerFormat.rates(read: nil, write: 10))
        XCTAssertEqual(WorkerFormat.fans([0, 2100]), "0 · 2100 rpm")
        XCTAssertEqual(WorkerFormat.fans([]), "—")
        XCTAssertEqual(WorkerFormat.count(0), "0")
        XCTAssertEqual(WorkerFormat.vram(used: 15, total: 6144), "0/6 GB")
        XCTAssertEqual(WorkerFormat.vram(used: 1229, total: 6144), "1,2/6 GB")
        XCTAssertEqual(WorkerFormat.vram(used: nil, total: 6144), "—")
        XCTAssertEqual(WorkerFormat.count(nil), "—")
        XCTAssertEqual(WorkerFormat.uptime(273600), "3d 4h")
        XCTAssertEqual(WorkerFormat.uptime(18720), "5h 12min")
        XCTAssertEqual(WorkerFormat.uptime(2559), "42 min")
        XCTAssertEqual(WorkerFormat.uptime(nil), "—")
        XCTAssertEqual(WorkerFormat.uptime(-1), "—")
        XCTAssertEqual(WorkerFormat.fans(nil), "—")
        let utc = TimeZone(identifier: "UTC")!
        XCTAssertEqual(WorkerFormat.time(Date(timeIntervalSince1970: 3661), timeZone: utc), "01:01:01")
        XCTAssertEqual(WorkerFormat.time(nil), "—")
        let base = Date(timeIntervalSince1970: 0)
        XCTAssertEqual(WorkerFormat.age(from: base, to: Date(timeIntervalSince1970: 75)), "há 75 s")
        XCTAssertEqual(WorkerFormat.age(from: base, to: Date(timeIntervalSince1970: 600)), "há 10 min")
        XCTAssertEqual(WorkerFormat.age(from: nil, to: base), "sem leitura")
    }

    func testHistoryPathIsPreparedPerWorkerAndDay() {
        var calendar = Calendar(identifier: .gregorian); calendar.timeZone = TimeZone(identifier: "UTC")!
        let url = WorkersTelemetry.historyURL(worker: "worker-gpu", day: Date(timeIntervalSince1970: 1_794_167_016), directory: directory, calendar: calendar)
        XCTAssertEqual(url.lastPathComponent, "2026-11-08.jsonl")
        XCTAssertEqual(url.deletingLastPathComponent().lastPathComponent, "worker-gpu")
    }

    func testDisplayedSignatureIgnoresFileDatesAndInvisibleFieldsButNotVisibleValues() throws {
        try write("worker-gpu.json", gpuWorker)
        let empty = directory.appendingPathComponent("vazio")
        let now = Date(timeIntervalSince1970: 1010)
        let first = WorkersTelemetry.signatures(workers: directory, app: empty, now: now)
        // Mesma leitura regravada, com outra data de gravação: nada visível mudou.
        try FileManager.default.setAttributes([.modificationDate: Date(timeIntervalSince1970: 5)], ofItemAtPath: directory.appendingPathComponent("worker-gpu.json").path)
        XCTAssertEqual(first, WorkersTelemetry.signatures(workers: directory, app: empty, now: now))
        // Campos que o cartão não mostra (pid, cmd, perfil, uso de disco ocupado, recebido com o cartão fresco).
        try write("worker-gpu.json", gpuWorker.replacingOccurrences(of: "\"perfil\":\"balanced\"", with: "\"perfil\":\"performance\"")
            .replacingOccurrences(of: "\"cmd\":\"ffmpeg -i\"", with: "\"cmd\":\"ffmpeg -y\"").replacingOccurrences(of: "\"uso\":21", with: "\"uso\":22")
            .replacingOccurrences(of: "\"recebido\":1004", with: "\"recebido\":1006"))
        XCTAssertEqual(first, WorkersTelemetry.signatures(workers: directory, app: empty, now: now))
        // CPU 12,4% -> 13,4% arredonda de 12% para 13%.
        try write("worker-gpu.json", gpuWorker.replacingOccurrences(of: "\"uso\":12.4", with: "\"uso\":13.4"))
        let changed = WorkersTelemetry.signatures(workers: directory, app: empty, now: now)
        XCTAssertNotEqual(first.reading, changed.reading)
        XCTAssertEqual(first.structural, changed.structural)
        // Mesma percentagem exibida (12,4 -> 12,2): sem mudança.
        try write("worker-gpu.json", gpuWorker.replacingOccurrences(of: "\"uso\":12.4", with: "\"uso\":12.2"))
        XCTAssertEqual(first, WorkersTelemetry.signatures(workers: directory, app: empty, now: now))
        // Hora da amostra exibida: leitura nova com `ts` diferente muda.
        try write("worker-gpu.json", gpuWorker.replacingOccurrences(of: "\"ts\":1000", with: "\"ts\":1005"))
        XCTAssertNotEqual(first.reading, WorkersTelemetry.signatures(workers: directory, app: empty, now: now).reading)
    }

    func testDisplayedSignatureChangesWhenCPUGoesFrom41To42() throws {
        func reading(_ cpu: Int) throws -> [WorkerSnapshot] {
            [WorkerSnapshot(id: "worker-cpu", reading: try JSONDecoder().decode(WorkerReading.self, from: Data(cpuWorker.replacingOccurrences(of: "\"uso\":3", with: "\"uso\":\(cpu)").utf8)), connection: nil)]
        }
        let now = Date(timeIntervalSince1970: 1010)
        XCTAssertEqual(WorkersTelemetry.displaySignature(try reading(41), now: now), WorkersTelemetry.displaySignature(try reading(41), now: now))
        XCTAssertNotEqual(WorkersTelemetry.displaySignature(try reading(41), now: now), WorkersTelemetry.displaySignature(try reading(42), now: now))
    }
}

final class WorkersLayoutTests: XCTestCase {
    private func worker(_ id: String, fresh: Bool = true) -> WorkerSnapshot {
        var reading = WorkerReading(); reading.recebido = fresh ? 1000 : 0; reading.host = id == "mac" ? "MacBook Pro" : id
        return WorkerSnapshot(id: id, reading: reading, connection: nil)
    }
    private let all = ["worker-c", "mac", "worker-a", "worker-b"]

    func testAutomaticOrderPutsTheMacFirstThenWorkersAlphabetically() {
        let result = WorkersLayout.arrange(all.map { worker($0) }, config: WidgetLayoutConfig())
        XCTAssertEqual(result.map(\.id), ["mac", "worker-a", "worker-b", "worker-c"])
        XCTAssertEqual(result.map(\.position), [0, 1, 2, 3])
        XCTAssertEqual(result.map(\.displayName), ["MacBook Pro", "a", "b", "c"])
    }

    func testChosenPositionsAndNicknamesFollowThePC() {
        var config = WidgetLayoutConfig()
        config.assign(position: 0, worker: "worker-c", nickname: " GPU ")
        config.assign(position: 2, worker: "mac", nickname: "")
        let result = WorkersLayout.arrange(all.map { worker($0) }, config: config)
        XCTAssertEqual(result.map(\.id), ["worker-c", "worker-a", "mac", "worker-b"])
        XCTAssertEqual(result.map(\.displayName), ["GPU", "a", "MacBook Pro", "b"])
        config.assign(position: 3, worker: "worker-c", nickname: "GPU")
        XCTAssertEqual(config.ordem, [nil, nil, "mac", "worker-c"], "escolher um PC já posicionado troca as posições")
        XCTAssertEqual(WorkersLayout.arrange(all.map { worker($0) }, config: config).last?.displayName, "GPU")
    }

    func testChosenPCWithoutFilesInFolderIsIgnoredAndItsPositionGoesAutomatic() {
        var config = WidgetLayoutConfig(); config.assign(position: 1, worker: "worker-z", nickname: "Desk")
        let result = WorkersLayout.arrange([worker("mac"), worker("worker-a")], config: config)
        XCTAssertEqual(result.map(\.id), ["mac", "worker-a"], "worker-z saiu da pasta: não vira cartão sem leitura")
        XCTAssertEqual(result.map(\.position), [0, 1])
        XCTAssertEqual(config.ordem[1], "worker-z", "só a exibição ignora: o arquivo de posições não é reescrito")
        XCTAssertEqual(config.apelidos["worker-z"], "Desk")
        let back = WorkersLayout.arrange([worker("mac"), worker("worker-a"), worker("worker-z")], config: config)
        XCTAssertEqual(back.map(\.id), ["mac", "worker-z", "worker-a"], "o PC que volta reocupa a posição e o apelido")
    }

    func testOrphanIDDoesNotReserveItsPCOrBlockAutomaticFill() {
        let config = WidgetLayoutConfig(ordem: ["mac", "worker-aurora-note", "worker-b", nil])
        let result = WorkersLayout.arrange(["mac", "worker-a", "worker-b"].map { worker($0) }, config: config)
        XCTAssertEqual(result.map(\.id), ["mac", "worker-a", "worker-b"])
        XCTAssertEqual(result.map(\.position), [0, 1, 2])
    }

    func testPickerListsOnlyPresentIDsAndOrphanSelectionBecomesAutomatic() {
        let shown = WorkersLayout.arrange([worker("mac"), worker("worker-a")], config: WidgetLayoutConfig(ordem: [nil, "worker-aurora-note", nil, nil]))
        let options = WorkersLayout.pickerOptions(shown)
        XCTAssertEqual(options.map(\.id), ["mac", "worker-a"])
        let present = Set(options.map(\.id))
        let config = WidgetLayoutConfig(ordem: ["worker-a", "worker-aurora-note", nil, nil])
        XCTAssertEqual(WorkersLayout.pickerSelection(config: config, position: 0, present: present), "worker-a")
        XCTAssertEqual(WorkersLayout.pickerSelection(config: config, position: 1, present: present), "", "id órfão no seletor vira Automático")
        XCTAssertEqual(WorkersLayout.pickerSelection(config: config, position: 2, present: present), "")
        XCTAssertEqual(WorkersLayout.pickerSelection(config: config, position: 9, present: present), "")
    }

    func testOnlyFilesInTheFolderDecidePresenceThroughLoadAndSignatures() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("NexoBar/orfaos-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }
        let workers = root.appendingPathComponent("workers"), app = root.appendingPathComponent("app")
        try FileManager.default.createDirectory(at: workers, withIntermediateDirectories: true)
        try Data(#"{"v":1,"host":"a","ts":1000,"recebido":1000}"#.utf8).write(to: workers.appendingPathComponent("worker-a.json"))
        try Data(#"{"estado":"desconectado","detalhe":"ssh","desde":1}"#.utf8).write(to: workers.appendingPathComponent("worker-off.estado.json"))
        try WidgetLayoutConfig(ordem: ["worker-aurora-note", "worker-off", nil, nil]).save(directory: app)
        let shown = WorkersLayout.arrange(WorkersTelemetry.loadAll(workers: workers, app: app, now: Date(timeIntervalSince1970: 1000)), config: WidgetLayoutConfig.load(directory: app))
        XCTAssertEqual(shown.map(\.id), ["worker-a", "worker-off"], "só estado.json já conta como presente; o órfão some")
        XCTAssertFalse(WorkersTelemetry.signatures(workers: workers, app: app, now: Date(timeIntervalSince1970: 1000)).reading.contains("worker-aurora-note"))
    }

    func testConfigRoundTripsAndLoadAllAddsTheMacFromTheAppFolder() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("NexoBar/layout-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }
        let workers = root.appendingPathComponent("workers"), app = root.appendingPathComponent("app")
        var config = WidgetLayoutConfig(); config.assign(position: 1, worker: "mac", nickname: "Mac")
        try config.save(directory: app)
        XCTAssertEqual(WidgetLayoutConfig.load(directory: app), config)
        XCTAssertEqual(WidgetLayoutConfig.load(directory: workers), WidgetLayoutConfig(), "sem arquivo, tudo automático")
        try FileManager.default.createDirectory(at: workers, withIntermediateDirectories: true)
        try Data(#"{"v":1,"recebido":1}"#.utf8).write(to: workers.appendingPathComponent("worker-a.json"))
        try Data(#"{"v":1,"host":"Mac","recebido":1}"#.utf8).write(to: app.appendingPathComponent("mac.json"))
        XCTAssertEqual(WorkersTelemetry.loadAll(workers: workers, app: app).map(\.id), ["worker-a", "mac"], "posicoes.json não vira cartão")
    }

    func testOldConfigWithoutHiddenAccountsShowsAllAndKeepsChoices() throws {
        let old = Data(#"{"apelidos":{"worker-a":"GPU"},"ordem":["worker-a",null,null,null]}"#.utf8)
        let config = try JSONDecoder().decode(WidgetLayoutConfig.self, from: old)
        XCTAssertEqual(config.ordem, ["worker-a", nil, nil, nil])
        XCTAssertEqual(config.apelidos, ["worker-a": "GPU"])
        XCTAssertEqual(config.contasOcultas, [:])
        XCTAssertEqual(config.hiddenAccounts(of: "worker-a"), [])
        let wrong = Data(#"{"apelidos":{"worker-a":"GPU"},"ordem":["worker-a"],"contasOcultas":"kiro"}"#.utf8)
        let tolerant = try JSONDecoder().decode(WidgetLayoutConfig.self, from: wrong)
        XCTAssertEqual(tolerant.ordem, ["worker-a", nil, nil, nil], "campo novo com tipo trocado não derruba posições nem apelidos")
        XCTAssertEqual(tolerant.apelidos, ["worker-a": "GPU"])
        XCTAssertEqual(tolerant.contasOcultas, [:])
    }

    func testHiddenAccountsRoundTripAndDropUnknownClients() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("NexoBar/layout-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }
        var config = WidgetLayoutConfig()
        config.assign(position: 0, worker: "worker-a", nickname: nil, hiddenAccounts: ["kiro", "claude", "grok"])
        XCTAssertEqual(config.contasOcultas, ["worker-a": ["claude", "kiro"]], "só clientes conhecidos, na ordem fixa")
        try config.save(directory: root)
        XCTAssertEqual(WidgetLayoutConfig.load(directory: root), config)
        let decoded = try JSONDecoder().decode(WidgetLayoutConfig.self, from: Data(#"{"contasOcultas":{"mac":["Codex","codex","x"],"worker-b":["x"]}}"#.utf8))
        XCTAssertEqual(decoded.contasOcultas, ["mac": ["codex"]], "lista sem cliente conhecido vira ausência")
        config.assign(position: 0, worker: "worker-a", nickname: nil)
        XCTAssertEqual(config.hiddenAccounts(of: "worker-a"), ["claude", "kiro"], "nil não mexe nas ocultas")
        config.assign(position: 0, worker: "worker-a", nickname: nil, hiddenAccounts: [])
        XCTAssertNil(config.contasOcultas["worker-a"], "nenhuma oculta remove a chave")
    }

    func testArrangeFiltersAccountsPerPCAndTheFilterFollowsThePC() {
        func withAccounts(_ id: String) -> WorkerSnapshot {
            var w = worker(id)
            w.reading?.ia = WorkerReading.IA(contas: WorkerReading.IA.clients.map { WorkerReading.Account(cliente: $0) })
            return w
        }
        var config = WidgetLayoutConfig()
        config.assign(position: 0, worker: "worker-b", nickname: nil, hiddenAccounts: ["codex", "antigravity"])
        var result = WorkersLayout.arrange(all.map(withAccounts), config: config)
        XCTAssertEqual(result[0].visibleAccounts.compactMap(\.cliente), ["claude", "kiro"])
        XCTAssertEqual(result[0].reading?.ia?.contas.count, 4, "o filtro não altera a leitura")
        XCTAssertTrue(result[0].showsAccounts)
        XCTAssertEqual(result[1].visibleAccounts.count, 4, "outro PC mostra todas")
        config.assign(position: 3, worker: "worker-b", nickname: nil)
        result = WorkersLayout.arrange(all.map(withAccounts), config: config)
        XCTAssertEqual(result.first { $0.id == "worker-b" }?.position, 3)
        XCTAssertEqual(result.first { $0.id == "worker-b" }?.visibleAccounts.compactMap(\.cliente), ["claude", "kiro"], "as ocultas acompanham o PC")
        config.assign(position: 3, worker: "worker-b", nickname: nil, hiddenAccounts: Set(WorkerReading.IA.clients))
        let none = WorkersLayout.arrange(all.map(withAccounts), config: config).first { $0.id == "worker-b" }
        XCTAssertEqual(none?.showsAccounts, false, "todas desmarcadas: a seção some")
        XCTAssertEqual(none?.visibleAccounts.count, 0)
    }

    func testVisibleAccountsWithoutIABlockKeepsTheSection() {
        var w = worker("worker-a"); w.hiddenAccounts = ["claude"]
        XCTAssertTrue(w.showsAccounts, "com algum cliente marcado, a seção fica e mostra \"—\"")
        XCTAssertEqual(w.visibleAccounts.count, 0)
    }
}

final class WakeMarksTests: XCTestCase {
    func testMarkShowsWakingUntilClearedOrExpiredAndIsNotACard() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("NexoBar/wake-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }
        let workers = root.appendingPathComponent("workers"), app = root.appendingPathComponent("app")
        try FileManager.default.createDirectory(at: workers, withIntermediateDirectories: true)
        try Data(#"{"v":1,"recebido":1}"#.utf8).write(to: workers.appendingPathComponent("worker-a.json"))
        let start = Date(timeIntervalSince1970: 10_000)
        try WakeMarks.set("worker-a", waking: true, directory: app, now: start)
        XCTAssertEqual(WorkersTelemetry.loadAll(workers: workers, app: app, now: start.addingTimeInterval(60)).map(\.waking), [true])
        XCTAssertEqual(WorkersTelemetry.loadAll(workers: workers, app: app, now: start.addingTimeInterval(301)).map(\.waking), [false], "marca vencida")
        try WakeMarks.set("worker-a", waking: false, directory: app, now: start)
        XCTAssertTrue(WakeMarks.load(directory: app, now: start).isEmpty)
        XCTAssertEqual(WorkersTelemetry.loadAll(workers: workers, app: app, now: start).map(\.id), ["worker-a"], "acordando.json não vira cartão")
    }
}

final class QueueTelemetryTests: XCTestCase {
    private let panelJSON = #"""
    {"formato":"fila-painel@1","mestre":"worker-aurora-note","gerado":10000,"vivo_s":120,"orfao_min":15,
     "maquinas":[{"nome":"worker-aurora-desk","batimento":9990,"viva":true,"gpu_livre":0.0,"cpu_livre":850.0,"ram_livre_gb":8.0,"sistema":"linux","vram_gb":11.9},
                 {"nome":"mac-carlos","batimento":null,"viva":false,"gpu_livre":null,"cpu_livre":null,"ram_livre_gb":null,"sistema":null,"vram_gb":null}],
     "itens":[{"estado":"andamento","id":"sdxl","maquina":"worker-aurora-desk","t":9970,"buscado":false},
              {"estado":"andamento","id":"orfao","maquina":"worker-velho","t":9000,"buscado":false},
              {"estado":"livre","id":"b","maquina":null,"t":9500,"buscado":false},
              {"estado":"chegando","id":"a","maquina":null,"t":9400,"buscado":false},
              {"estado":"falha","id":"f1","maquina":null,"t":8000,"buscado":false},
              {"estado":"falha","id":"f2","maquina":null,"t":9000,"buscado":false},
              {"estado":"feito","id":"d1","maquina":null,"t":5000,"buscado":true},
              {"estado":"feito","id":"d2","maquina":null,"t":6000,"buscado":false}]}
    """#

    func testPanelGroupsRunningWaitingFailuresAndCountsDone() throws {
        let panel = try JSONDecoder().decode(QueuePanel.self, from: Data(panelJSON.utf8))
        XCTAssertEqual(panel.running(on: "worker-aurora-desk").map(\.id), ["sdxl"])
        XCTAssertEqual(panel.runningElsewhere.map(\.id), ["orfao"], "máquina fora da lista não some")
        XCTAssertEqual(panel.waiting.map(\.id), ["a", "b"], "ordem de entrada")
        XCTAssertEqual(panel.failures.map(\.id), ["f2", "f1"], "mais recente primeiro")
        XCTAssertEqual(panel.doneCount, 2); XCTAssertEqual(panel.doneToFetch, 1)
        let now = Date(timeIntervalSince1970: 10_000)
        XCTAssertTrue(panel.isAlive(panel.maquinas![0], at: now))
        XCTAssertFalse(panel.isAlive(panel.maquinas![0], at: now.addingTimeInterval(200)), "batimento velho vira desligado na hora de mostrar")
        XCTAssertFalse(panel.isAlive(panel.maquinas![1], at: now), "sem batimento não é viva")
        XCTAssertNil(QueueFormat.freeFraction(panel.maquinas![1].gpu_livre), "ausente não é zero")
        XCTAssertEqual(QueueFormat.freeFraction(850), 0.85)
        XCTAssertEqual(QueueFormat.age(since: 9970, to: now), "agora")
        XCTAssertEqual(QueueFormat.age(since: 9000, to: now), "há 16 min")
        var busy = panel
        busy.itens = (0..<5).map { .init(estado: "andamento", id: "d\($0)", maquina: "worker-aurora-desk", t: 9_990) }
            + (0..<2).map { .init(estado: "andamento", id: "m\($0)", maquina: "mac-carlos", t: 9_990) }
        XCTAssertEqual(busy.runningLimit(budget: 4, maximum: 2), 1, "2 por máquina daria 3+2 linhas; 1 dá 2+2")
        XCTAssertEqual(busy.runningLines(limit: 1), 4)
        XCTAssertEqual(busy.runningLimit(budget: 8, maximum: 4), 4, "4+1 do desk e 2 do mac")
        XCTAssertEqual(panel.runningLimit(budget: 4, maximum: 2), 2)
    }

    func testFailedReadKeepsThePreviousPanelAndTheReason() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("NexoBar/fila-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: dir) }
        let first = QueueSnapshot().updated(output: Data(panelJSON.utf8), error: nil, now: Date(timeIntervalSince1970: 10_010))
        XCTAssertNil(first.erro); XCTAssertEqual(first.painel?.mestre, "worker-aurora-note")
        XCTAssertFalse(first.isStale(at: Date(timeIntervalSince1970: 10_100)))
        XCTAssertTrue(first.isStale(at: Date(timeIntervalSince1970: 10_200)), "painel com mais de 3 min")
        try first.save(directory: dir)
        let failed = try XCTUnwrap(QueueSnapshot.load(directory: dir)).updated(output: nil, error: "mestre worker-aurora-note não responde\n", now: Date(timeIntervalSince1970: 10_070))
        XCTAssertEqual(failed.erro, "mestre worker-aurora-note não responde")
        XCTAssertEqual(failed.painel, first.painel, "falha conserva o painel anterior")
        XCTAssertTrue(failed.isStale(at: Date(timeIntervalSince1970: 10_070)))
        XCTAssertNotEqual(failed.signature, first.signature)
        let junk = first.updated(output: Data("[]".utf8), error: nil, now: Date())
        XCTAssertEqual(junk.erro, "painel da fila ilegível")
    }

    func testSignatureIgnoresReadTimeButNotQueueChanges() throws {
        let panel = try JSONDecoder().decode(QueuePanel.self, from: Data(panelJSON.utf8))
        let a = QueueSnapshot(painel: panel, lido: 1), b = QueueSnapshot(painel: panel, lido: 2)
        XCTAssertEqual(a.signature, b.signature)
        var moved = panel; moved.itens?[2].estado = "andamento"; moved.itens?[2].maquina = "mac-carlos"
        XCTAssertNotEqual(QueueSnapshot(painel: moved, lido: 1).signature, a.signature)
    }

    // MARK: bloco fila

    private func reading(fila: String?, extra: String = "") throws -> WorkerReading {
        let f = fila.map { #","fila":\#($0)"# } ?? ""
        return try JSONDecoder().decode(WorkerReading.self, from: Data(#"{"v":1,"host":"worker-x","cpu":{"uso":7,"temp":40}\#(f)\#(extra)}"#.utf8))
    }

    func testReadingWithoutOrWithNullQueueBlockKeepsEverythingElse() throws {
        XCTAssertNil(try reading(fila: nil).fila)
        let r = try reading(fila: "null")
        XCTAssertNil(r.fila)
        XCTAssertEqual(r.cpu?.uso, 7)
    }

    func testFullQueueBlockDecodes() throws {
        let r = try reading(fila: #"{"item_atual":"abc123","itens_rodando":["abc123"],"ultimo_item":{"id":"abc123","estado":"rodando","inicio_ts":1794596000,"fim_ts":null,"fim":null},"ocupado":true,"ultimo_ocupado_ts":1794596568,"ocioso_min":30,"manter_ate":null,"desliga_em":1794598368}"#)
        let f = try XCTUnwrap(r.fila)
        XCTAssertEqual(f.item_atual, "abc123")
        XCTAssertEqual(f.itens_rodando, ["abc123"])
        XCTAssertEqual(f.ultimo_item?.estado, "rodando")
        XCTAssertEqual(f.ultimo_item?.inicio_ts, 1794596000)
        XCTAssertNil(f.ultimo_item?.fim_ts)
        XCTAssertEqual(f.ocupado, true)
        XCTAssertEqual(f.ocioso_min, 30)
        XCTAssertNil(f.manter_ate)
        XCTAssertEqual(f.desliga_em, 1794598368)
    }

    func testWrongTypesInsideQueueBlockNeverDropTheReading() throws {
        let r = try reading(fila: #"{"item_atual":"a","desliga_em":"x","ocupado":"sim","itens_rodando":"a","ultimo_item":{"id":7,"estado":"ok","fim_ts":"y","inicio_ts":5}}"#)
        XCTAssertEqual(r.cpu?.uso, 7, "o resto da leitura sobrevive")
        let f = try XCTUnwrap(r.fila)
        XCTAssertEqual(f.item_atual, "a")
        XCTAssertNil(f.desliga_em)
        XCTAssertNil(f.ocupado)
        XCTAssertNil(f.itens_rodando)
        XCTAssertNil(f.ultimo_item?.id)
        XCTAssertEqual(f.ultimo_item?.estado, "ok")
        XCTAssertNil(f.ultimo_item?.fim_ts)
        XCTAssertEqual(f.ultimo_item?.inicio_ts, 5)
        // contêiner que não é objeto
        for bad in [#""x""#, "5", "[1]", #"{"ultimo_item":"x"}"#] {
            let r = try reading(fila: bad)
            XCTAssertEqual(r.cpu?.uso, 7, bad)
            XCTAssertEqual(r.fila?.item_atual, nil, bad)
            XCTAssertNil(r.fila?.ultimo_item?.id, bad)
        }
    }

    private static let zone = TimeZone(identifier: "America/Sao_Paulo")!
    /// 2026-11-13 16:00:00 -03:00
    private static let now = Date(timeIntervalSince1970: 1794596400)
    private func at(_ hour: Int, _ minute: Int, dayOffset: Int = 0) -> Double {
        var c = Calendar(identifier: .gregorian); c.timeZone = Self.zone
        return c.date(from: DateComponents(year: 2026, month: 11, day: 13 + dayOffset, hour: hour, minute: minute))!.timeIntervalSince1970
    }
    private func item(_ f: WorkerReading.Fila?, id: String = "worker-x") -> String? { WorkerFormat.queueItem(id: id, fila: f, now: Self.now) }
    private func off(_ f: WorkerReading.Fila?, id: String = "worker-x") -> String? { WorkerFormat.shutdown(id: id, fila: f, now: Self.now, timeZone: Self.zone) }

    func testQueueItemLine() {
        let end = Self.now.timeIntervalSince1970 - 12 * 60
        XCTAssertEqual(item(.init(item_atual: "abc", ultimo_item: .init(id: "abc", estado: "rodando", inicio_ts: 1))), "rodando abc",
                       "com item rodando, o último é o mesmo e não aparece")
        XCTAssertEqual(item(.init(ultimo_item: .init(id: "abc", estado: "entregue", fim_ts: end))), "abc · há 12 min")
        XCTAssertEqual(item(.init(ultimo_item: .init(id: "abc", estado: "erro", fim_ts: nil))), "abc · erro")
        XCTAssertEqual(item(.init(ultimo_item: .init(id: "abc"))), "abc")
        XCTAssertNil(item(.init(ultimo_item: .init(estado: "erro"))))
        XCTAssertNil(item(.init()))
        XCTAssertNil(item(nil))
        XCTAssertNil(item(.init(item_atual: "abc"), id: WorkersTelemetry.macID), "o Mac não tem bloco")
    }

    func testShutdownLine() {
        let now = Self.now.timeIntervalSince1970
        XCTAssertEqual(off(.init(manter_ate: at(18, 7), desliga_em: at(16, 30))), "mantido até 18:07")
        XCTAssertEqual(off(.init(manter_ate: now - 60, desliga_em: at(16, 7))), "desliga às 16:07", "manter vencido cai no desliga")
        XCTAssertEqual(off(.init(desliga_em: at(16, 7))), "desliga às 16:07")
        XCTAssertNil(off(.init(ocioso_min: nil)), "sem ocioso_min, nada")
        XCTAssertNil(off(nil))
        XCTAssertNil(off(.init(desliga_em: at(16, 7)), id: WorkersTelemetry.macID))
        XCTAssertEqual(off(.init(manter_ate: at(3, 0, dayOffset: 1))), "mantido até 14/11 03:00")
        XCTAssertEqual(off(.init(desliga_em: at(3, 5, dayOffset: 1))), "desliga em 14/11 03:05")
    }

    func testActivityThresholdsAreIndependentAndMissingDataIsNotActivity() throws {
        func r(gpu: Double?, cpu: Double?) throws -> WorkerReading {
            let g = gpu.map { #","gpu":{"uso":\#($0)}"# } ?? ""
            let c = cpu.map { #""uso":\#($0)"# } ?? ""
            return try JSONDecoder().decode(WorkerReading.self, from: Data(#"{"cpu":{\#(c)}\#(g)}"#.utf8))
        }
        XCTAssertEqual(WorkerActivity.gpuThreshold, 10); XCTAssertEqual(WorkerActivity.cpuThreshold, 50)
        XCTAssertFalse(WorkerActivity.gpuActive(try r(gpu: 10, cpu: nil)), "GPU: estritamente acima de 10")
        XCTAssertTrue(WorkerActivity.gpuActive(try r(gpu: 10.5, cpu: nil)))
        XCTAssertFalse(WorkerActivity.cpuActive(try r(gpu: nil, cpu: 49.9)))
        XCTAssertTrue(WorkerActivity.cpuActive(try r(gpu: nil, cpu: 50)), "CPU: a partir de 50")
        let both = try r(gpu: 80, cpu: 90)
        XCTAssertTrue(WorkerActivity.gpuActive(both) && WorkerActivity.cpuActive(both))
        let gpuOnly = try r(gpu: 80, cpu: 5)
        XCTAssertTrue(WorkerActivity.gpuActive(gpuOnly)); XCTAssertFalse(WorkerActivity.cpuActive(gpuOnly))
        let none = try r(gpu: nil, cpu: nil)
        XCTAssertFalse(WorkerActivity.gpuActive(none) || WorkerActivity.cpuActive(none), "ausente não é atividade")
        XCTAssertFalse(WorkerActivity.gpuActive(nil) || WorkerActivity.cpuActive(nil))
        // o Mac usa a mesma estrutura
        let mac = try JSONDecoder().decode(WorkerReading.self, from: Data(#"{"host":"MacBook Pro","cpu":{"uso":72},"gpu":{"uso":30}}"#.utf8))
        XCTAssertTrue(WorkerActivity.gpuActive(mac) && WorkerActivity.cpuActive(mac))
    }

    func testHeaderShutdownDropsTheDateWithinTheNext24Hours() {
        func h(_ f: WorkerReading.Fila, short: Bool = false) -> String? {
            WorkerFormat.shutdown(id: "worker-x", fila: f, now: Self.now, timeZone: Self.zone, short: short, next24h: true)
        }
        // amanhã 03:00 está a 11 h: só HH:mm
        XCTAssertEqual(h(.init(manter_ate: at(3, 0, dayOffset: 1))), "mantido até 03:00")
        XCTAssertEqual(h(.init(manter_ate: at(3, 0, dayOffset: 1)), short: true), "até 03:00")
        XCTAssertEqual(h(.init(desliga_em: at(16, 7))), "desliga às 16:07")
        XCTAssertEqual(h(.init(desliga_em: at(3, 5, dayOffset: 1)), short: true), "às 03:05")
        // 16:00 de hoje + 24 h = 16:00 de amanhã: no limite ainda vale; depois, dd/MM
        XCTAssertEqual(h(.init(manter_ate: at(16, 0, dayOffset: 1)), short: true), "até 16:00")
        XCTAssertEqual(h(.init(manter_ate: at(16, 1, dayOffset: 1)), short: true), "até 14/11 16:01")
        XCTAssertEqual(h(.init(desliga_em: at(9, 0, dayOffset: 2)), short: true), "em 15/11 09:00")
        // sem next24h (rodapé), o dia seguinte mantém dd/MM
        XCTAssertEqual(off(.init(manter_ate: at(3, 0, dayOffset: 1))), "mantido até 14/11 03:00")
    }
}

/// Leitura exportada pelo NexoBar Windows (`TelemetryExport`): o mesmo JSON que o teste do core confere byte a byte.
final class WindowsExportedReadingTests: XCTestCase {
    private func fixture() throws -> Data {
        let url = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("fixtures/telemetria/atual-rev2-windows-exportado.json")
        return try Data(contentsOf: url)
    }

    func testDecodesTheWindowsExportWithoutInventingMissingFields() throws {
        let reading = try JSONDecoder().decode(WorkerReading.self, from: try fixture())
        XCTAssertEqual(reading.v, 1)
        XCTAssertEqual(reading.host, "host-exemplo-win")
        XCTAssertEqual(reading.ts, 1797274800)
        XCTAssertEqual(reading.cpu?.uso, 12.3)
        XCTAssertEqual(reading.cpu?.temp, 54)
        XCTAssertNil(reading.cpu?.load1, "Windows não tem load1: ausente, não zero")
        XCTAssertEqual(reading.ram?.usada_gb, 21.4)
        XCTAssertEqual(reading.ram?.displayTotal, 64)
        XCTAssertNil(reading.ram?.swap_gb)
        XCTAssertEqual(reading.ssd?.ativo, 3)
        XCTAssertEqual(reading.ssd?.leitura_bs, 120000)
        XCTAssertEqual(reading.ssd?.livre_gb, 140)
        XCTAssertEqual(reading.ssd?.temp, 41)
        XCTAssertEqual(reading.gpu?.uso, 7)
        XCTAssertEqual(reading.gpu?.vram_total_mb, 24576)
        XCTAssertNil(reading.gpu?.watts)
        XCTAssertEqual(reading.uptime_s, 86400)
        XCTAssertNil(reading.ia, "a exportação não leva cotas de IA")
        XCTAssertNil(reading.top_cpu)
        XCTAssertNil(reading.claude_sessoes)
    }

    func testAnExportedFileInTheWorkerFolderShowsAsAFreshCard() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent("NexoBar/win-export-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: directory) }
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        var object = try JSONSerialization.jsonObject(with: try fixture()) as! [String: Any]
        object["recebido"] = 1797274801
        try JSONSerialization.data(withJSONObject: object).write(to: directory.appendingPathComponent("worker-promaxt2.json"))
        let card = try XCTUnwrap(WorkersTelemetry.load(directory: directory).first)
        XCTAssertEqual(card.id, "worker-promaxt2")
        XCTAssertEqual(card.displayName, "promaxt2")
        XCTAssertFalse(card.isStale(at: Date(timeIntervalSince1970: 1797274810)))
        XCTAssertTrue(card.isStale(at: Date(timeIntervalSince1970: 1797274801 + WorkersTelemetry.staleAfter + 1)))
    }
}
