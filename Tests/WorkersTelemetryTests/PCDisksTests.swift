import XCTest
@testable import WorkersTelemetry

/// Servidor de arquivos x PC com volumes, e as linhas SO e DATA (fixtures sintéticas).
final class PCDisksTests: XCTestCase {
    private func vol(_ n: String, _ total: Double, _ free: Double, _ uso: Double? = nil, sistema: Bool? = nil, disco: String? = nil,
                     ativo: Double? = nil, r: Double? = nil, w: Double? = nil) -> WorkerReading.Volume {
        .init(nome: n, total_gb: total, livre_gb: free, uso: uso, sistema: sistema, disco: disco, ativo: ativo, leitura_bs: r, escrita_bs: w)
    }
    /// O exemplo do serviço: C: (sistema, 82%) no disco 0 e três volumes de dados.
    private var four: [WorkerReading.Volume] {
        [vol("C:", 200, 35.2, 82, sistema: true, disco: "disk:0", ativo: 16, r: 60_286, w: 951_879),
         vol("D:", 1000, 780, 22, disco: "disk:1", ativo: 0, r: 0, w: 0),
         vol("E:", 2000, 1800, 10, disco: "disk:1", ativo: 3, r: 1024, w: 2048),
         vol("F:", 1000, 931, 7, disco: "disk:2", ativo: 1)]
    }
    /// Volumes de um servidor de arquivos: nenhum marcado como do sistema.
    private var nasVolumes: [WorkerReading.Volume] {
        [vol("storage", 1800, 690, 62), vol("midias", 3600, 380, 90), vol("backup", 7200, 1300, 82)]
    }
    private func pc(_ volumes: [WorkerReading.Volume]?, gpu: Bool = true, accounts: Bool = false) -> WorkerReading {
        var r = WorkerReading(); r.volumes = volumes
        if gpu { r.gpu = .init(uso: 15) }
        if accounts { r.ia = .init(contas: [.init(cliente: "claude")]) }
        r.ssd = .init(uso: nil, livre_gb: 809, temp: 44, ativo: 12, leitura_bs: 5000, escrita_bs: 6000)
        r.discos = [.init(id: "disk:0", temp: 41), .init(id: "disk:1", temp: 28), .init(id: "disk:2", temp: 33)]
        return r
    }

    func testFileServerRule() {
        XCTAssertTrue(pc(nasVolumes, gpu: false).isFileServer, "volumes, sem GPU e sem contas")
        XCTAssertNil(pc(nasVolumes, gpu: false).pcVolumes)
        var emptyIA = pc(nasVolumes, gpu: false); emptyIA.ia = .init(contas: [])
        XCTAssertTrue(emptyIA.isFileServer, "bloco ia vazio não conta como contas")
        XCTAssertFalse(pc(nasVolumes, gpu: false, accounts: true).isFileServer, "com contas de IA")
        XCTAssertFalse(pc(four, gpu: false).isFileServer, "algum volume `sistema: true`: nunca é servidor de arquivos, mesmo sem GPU nem contas")
        XCTAssertEqual(pc(four, gpu: false).pcVolumes?.count, 4)
        XCTAssertNotNil(PCDisks.rows(pc(four, gpu: false)), "e mostra SO e DATA")
        var allNull = pc(nasVolumes, gpu: false); allNull.gpu = .init()
        XCTAssertTrue(allNull.isFileServer, "GPU toda nula é sem GPU")
        XCTAssertFalse(allNull.hasGPU)
        var watts = allNull; watts.gpu = .init(watts: 12)
        XCTAssertFalse(watts.isFileServer, "GPU com algum valor é GPU"); XCTAssertTrue(watts.hasGPU)
        XCTAssertFalse(pc(four).isFileServer, "com GPU")
        XCTAssertEqual(pc(four).pcVolumes?.count, 4)
        XCTAssertFalse(pc(nil).isFileServer); XCTAssertNil(pc(nil).pcVolumes)
        XCTAssertNil(PCDisks.rows(pc(nasVolumes, gpu: false)), "o servidor de arquivos não tem as linhas SO e DATA")
    }

    func testSectionsOnlyShowVolumesForTheFileServer() {
        XCTAssertEqual(WorkerSnapshot(id: "nas", reading: pc(nasVolumes, gpu: false), connection: nil).columnSections, [.volumes])
        XCTAssertEqual(WorkerSnapshot(id: "pc", reading: pc(four, accounts: true), connection: nil).columnSections, [.accounts], "o PC não ganha a seção Volumes")
        XCTAssertEqual(WorkerSnapshot(id: "pc", reading: pc(four), connection: nil).columnSections, [.accounts])
    }

    func testSystemAndDataRowsFromTheExample() throws {
        let rows = try XCTUnwrap(PCDisks.rows(pc(four)))
        XCTAssertEqual(rows.system.label, "SO"); XCTAssertEqual(rows.system.accessibilityLabel, "Disco do sistema")
        XCTAssertEqual(rows.system.values, ["16%", "41°"]); XCTAssertEqual(rows.system.free, "35,2 GB livre"); XCTAssertEqual(rows.system.level, .warning)
        XCTAssertEqual(rows.system.rates, "L 59 E 930 KB/s")
        XCTAssertEqual(rows.data.label, "DATA"); XCTAssertEqual(rows.data.accessibilityLabel, "Discos de dados")
        XCTAssertEqual(rows.data.values, ["3%", "33°"], "maior atividade e maior temperatura")
        XCTAssertEqual(rows.data.free, "3,4 TB livre", "soma: 780 + 1800 + 931 GB"); XCTAssertEqual(rows.data.level, .normal)
        XCTAssertEqual(rows.data.rates, "L 1 E 2 KB/s", "soma das taxas dos volumes que têm as duas")
        XCTAssertEqual(rows.compact, rows.system, "sem volume de dados cheio, o compacto é a linha SO")
    }

    func testSystemVolumeIsTheMarkedOneOrTheFirst() throws {
        let marked = [vol("D:", 100, 50, 50), vol("C:", 200, 20, 90, sistema: true), vol("E:", 100, 60, 40)]
        let r1 = try XCTUnwrap(PCDisks.rows(pc(marked)))
        XCTAssertEqual(r1.system.free, "20 GB livre"); XCTAssertEqual(r1.system.level, .critical)
        XCTAssertEqual(r1.data.free, "110 GB livre")
        let unmarked = try XCTUnwrap(PCDisks.rows(pc([vol("D:", 100, 50, 50), vol("C:", 200, 20, 90)])))
        XCTAssertEqual(unmarked.system.free, "50 GB livre", "sem a marca, o primeiro da lista")
    }

    func testFallbacksNeverInventValues() throws {
        let bare = [vol("C:", 200, 35, 82), vol("D:", 1000, 780, 22)]
        var r = pc(bare); r.discos = nil
        let rows = try XCTUnwrap(PCDisks.rows(r))
        XCTAssertEqual(rows.system.values, ["12%", "44°"], "SO sem `ativo` nem disco: usa ssd.ativo e ssd.temp")
        XCTAssertEqual(rows.system.rates, "L 5 E 6 KB/s", "e as taxas do ssd")
        XCTAssertEqual(rows.data.values, [], "DATA sem `ativo` nem temperatura: omite")
        XCTAssertNil(rows.data.rates)
        XCTAssertEqual(rows.data.free, "780 GB livre")
        // Disco de `disco` que não existe em `discos[]`: sem temperatura na DATA, ssd.temp na SO.
        var orphan = pc([vol("C:", 200, 35, 82, disco: "disk:9"), vol("D:", 1000, 780, 22, disco: "disk:9")])
        orphan.discos = [.init(id: "disk:0", temp: 41)]
        let o = try XCTUnwrap(PCDisks.rows(orphan))
        XCTAssertEqual(o.system.values, ["12%", "44°"]); XCTAssertEqual(o.data.values, [])
        // Sem ssd nenhum: a SO também omite.
        var none = pc(bare); none.ssd = nil; none.discos = nil
        XCTAssertEqual(PCDisks.rows(none)?.system.values, [])
        XCTAssertNil(PCDisks.rows(none)?.system.rates)
    }

    func testFullDataVolumeShowsOnlyTheFullestWithItsName() throws {
        var vols = four; vols[3] = vol("F:", 1000, 80, 92, disco: "disk:2", ativo: 1)   // 92% ocupado
        let rows = try XCTUnwrap(PCDisks.rows(pc(vols)))
        XCTAssertEqual(rows.data.free, "F: 80 GB livre"); XCTAssertEqual(rows.data.level, .critical)
        // 80% exatos já contam; o mais cheio entre os de dados vence.
        var two = four; two[1] = vol("D:", 1000, 200, 80, disco: "disk:1"); two[3] = vol("F:", 1000, 120, 88, disco: "disk:2")
        let t = try XCTUnwrap(PCDisks.rows(pc(two)))
        XCTAssertEqual(t.data.free, "F: 120 GB livre"); XCTAssertEqual(t.data.level, .warning)
        // 79,9% não conta.
        var below = four; below[1] = vol("D:", 1000, 201, 79.9)
        XCTAssertEqual(PCDisks.rows(pc(below))?.data.level, .normal)
    }

    func testCompactCardShowsTheFullestOfAllWhenADataVolumeIsFull() throws {
        var vols = four; vols[3] = vol("F:", 1000, 40, 96, disco: "disk:2")
        let rows = try XCTUnwrap(PCDisks.rows(pc(vols)))
        XCTAssertEqual(rows.compact.label, "SO"); XCTAssertEqual(rows.compact.free, "F: 40 GB livre"); XCTAssertEqual(rows.compact.level, .critical)
        XCTAssertEqual(rows.compact.values, rows.system.values, "atividade e temperatura continuam as da SO")
        // Dado a 80%+ mas o sistema é o mais cheio de todos: o compacto mostra o do sistema, com o nome.
        var sysFull = four; sysFull[0] = vol("C:", 200, 10, 95, sistema: true, disco: "disk:0"); sysFull[3] = vol("F:", 1000, 150, 85)
        XCTAssertEqual(PCDisks.rows(pc(sysFull))?.compact.free, "C: 10 GB livre")
    }

    func testSingleVolumeAndMachinesWithoutVolumesHaveNoRows() {
        XCTAssertNil(PCDisks.rows(pc([vol("C:", 200, 35, 82)])), "um volume só: a linha SSD continua")
        XCTAssertNil(PCDisks.rows(pc(nil)))
        XCTAssertEqual(PCDisks.signature(pc(nil), stale: false), "-")
    }

    func testDecodingOptionalFieldsToleratesWrongTypes() throws {
        let json = #"{"v":1,"gpu":{"uso":1},"volumes":[{"nome":"C:","total_gb":200,"livre_gb":35.2,"uso":82,"sistema":true,"disco":"disk:0","ativo":4.1,"leitura_bs":60286,"escrita_bs":951879},{"nome":"D:","sistema":"sim","disco":7,"ativo":"x","leitura_bs":-1}],"discos":[{"id":"disk:0","temp":39.9},{"id":5,"temp":"x"},3]}"#
        let r = try JSONDecoder().decode(WorkerReading.self, from: Data(json.utf8))
        XCTAssertEqual(r.volumes?[0], .init(nome: "C:", total_gb: 200, livre_gb: 35.2, uso: 82, sistema: true, disco: "disk:0", ativo: 4.1, leitura_bs: 60286, escrita_bs: 951879))
        XCTAssertEqual(r.volumes?[1], .init(nome: "D:"), "tipo trocado e negativo viram ausentes")
        XCTAssertEqual(r.discos, [.init(id: "disk:0", temp: 39.9), .init()], "item que não é objeto sai; campos trocados viram ausentes")
        XCTAssertNil(try JSONDecoder().decode(WorkerReading.self, from: Data(#"{"v":1}"#.utf8)).discos)
        XCTAssertEqual(PCDisks.rows(r)?.system.values, ["4%", "40°"])
    }

    func testSignatureCoversTheRowsAndDropsColorWhenStale() {
        let r = pc(four)
        let fresh = PCDisks.signature(r, stale: false), stale = PCDisks.signature(r, stale: true)
        XCTAssertNotEqual(fresh, stale)
        var worse = r; worse.volumes?[0].uso = 91
        XCTAssertNotEqual(fresh, PCDisks.signature(worse, stale: false), "o nível de cor muda")
        var less = r; less.volumes?[2].livre_gb = 100
        XCTAssertNotEqual(fresh, PCDisks.signature(less, stale: false))
        var hot = r; hot.discos?[1].temp = 50
        XCTAssertNotEqual(fresh, PCDisks.signature(hot, stale: false))
        XCTAssertEqual(PCDisks.signature(pc(nasVolumes, gpu: false), stale: false), "-")
        let now = Date(timeIntervalSince1970: 1001)
        func snap(_ rr: WorkerReading) -> WorkerSnapshot { var x = rr; x.recebido = 1000; return WorkerSnapshot(id: "pc", reading: x, connection: nil) }
        XCTAssertNotEqual(WorkersTelemetry.displaySignature([snap(r)], now: now), WorkersTelemetry.displaySignature([snap(less)], now: now))
    }
}

/// Linhas sem dado não aparecem: ventoinha, GPU, valores ausentes no meio da linha, e o disco por volume.
final class CardLinesTests: XCTestCase {
    private func reading(_ json: String) throws -> WorkerReading {
        try JSONDecoder().decode(WorkerReading.self, from: Data(json.utf8))
    }

    func testFanLineNeedsAtLeastOneRotation() throws {
        XCTAssertNil(CardLines.fans(try reading(#"{"v":1}"#)), "ausente")
        XCTAssertNil(CardLines.fans(try reading(#"{"v":1,"ventoinhas_rpm":null}"#)), "nula")
        XCTAssertNil(CardLines.fans(try reading(#"{"v":1,"ventoinhas_rpm":[]}"#)), "vazia")
        XCTAssertEqual(CardLines.fans(try reading(#"{"v":1,"ventoinhas_rpm":[0]}"#)), "0 rpm", "rotação 0 é valor")
        XCTAssertEqual(CardLines.fans(try reading(#"{"v":1,"ventoinhas_rpm":[1200,900]}"#)), "1200 · 900 rpm")
    }

    func testGPULineAbsentAllNullAndPartial() throws {
        XCTAssertNil(CardLines.gpu(try reading(#"{"v":1}"#)))
        XCTAssertNil(CardLines.gpu(try reading(#"{"v":1,"gpu":null}"#)))
        let allNull = try reading(#"{"v":1,"gpu":{"uso":null,"temp":null,"vram_mb":null,"vram_total_mb":null,"watts":null}}"#)
        XCTAssertNil(CardLines.gpu(allNull)); XCTAssertNil(CardLines.vram(allNull)); XCTAssertFalse(allNull.hasGPU)
        XCTAssertNil(CardLines.gpu(try reading(#"{"v":1,"gpu":{}}"#)))
        let partial = try reading(#"{"v":1,"gpu":{"uso":15,"temp":null,"watts":30}}"#)
        XCTAssertEqual(CardLines.gpu(partial), ["15%", "30W"], "a temperatura ausente sai da linha, sem '—'")
        XCTAssertNil(CardLines.vram(partial))
        let full = try reading(#"{"v":1,"gpu":{"uso":15,"temp":52,"vram_mb":1500,"vram_total_mb":8192,"watts":30}}"#)
        XCTAssertEqual(CardLines.gpu(full), ["15%", "52°", "30W"]); XCTAssertEqual(CardLines.vram(full), "1,5/8 GB")
        let onlyMemory = try reading(#"{"v":1,"gpu":{"vram_mb":1500,"vram_total_mb":8192}}"#)
        XCTAssertNil(CardLines.gpu(onlyMemory), "sem uso, temperatura nem watts a linha da GPU some")
        XCTAssertEqual(CardLines.vram(onlyMemory), "1,5/8 GB", "e a da VRAM continua")
        let totalOnly = try reading(#"{"v":1,"gpu":{"uso":15,"vram_total_mb":8192}}"#)
        XCTAssertNil(CardLines.vram(totalOnly), "o total sozinho pareceria uso")
    }

    func testDiskWithoutTemperatureDropsTheDash() throws {
        let mac = try reading(#"{"v":1,"ssd":{"ativo":3,"livre_gb":244,"leitura_bs":2500000,"escrita_bs":900000}}"#)
        let ssd = try XCTUnwrap(CardLines.ssd(mac))
        XCTAssertEqual(ssd.values, ["3%", "244 GB livre", "L 2,4 E 0,9 MB/s"], "sem '—' no lugar da temperatura; as taxas por último")
        XCTAssertEqual(ssd.fallback, ["3%", "244 GB livre"])
        XCTAssertNil(CardLines.ssd(try reading(#"{"v":1}"#)), "linha inteira sem valor some")
        XCTAssertNil(CardLines.ssd(try reading(#"{"v":1,"ssd":{}}"#)))
        XCTAssertNil(CardLines.io(try reading(#"{"v":1,"ssd":{"livre_gb":244}}"#)), "E/S não mostra espaço: sem valor, some")
        XCTAssertEqual(CardLines.io(try reading(#"{"v":1,"ssd":{"ativo":14,"leitura_bs":3500000,"escrita_bs":1200000}}"#))?.values, ["14%", "L 3,3 E 1,1 MB/s"])
    }

    func testCPUAndRAMAlwaysStay() throws {
        let empty = try reading(#"{"v":1}"#)
        XCTAssertEqual(CardLines.cpu(empty, withLoad: true), ["—"]); XCTAssertEqual(CardLines.ram(empty, withSwap: true), ["—"])
        let r = try reading(#"{"v":1,"cpu":{"uso":22,"load1":2.1},"ram":{"usada_gb":20,"total_gb":31,"instalada_gb":32}}"#)
        XCTAssertEqual(CardLines.cpu(r, withLoad: true), ["22%", "load 2,1"], "temperatura ausente sai")
        XCTAssertEqual(CardLines.cpu(r, withLoad: false), ["22%"])
        XCTAssertEqual(CardLines.ram(r, withSwap: true), ["20/32 GB"], "swap ausente sai")
        let totalOnly = try reading(#"{"v":1,"ram":{"total_gb":31,"instalada_gb":32,"swap_gb":0.8}}"#)
        XCTAssertEqual(CardLines.ram(totalOnly, withSwap: true), ["swap 0,8 GB"], "sem o uso, o total sozinho não aparece")
        XCTAssertEqual(CardLines.ram(try reading(#"{"v":1,"ram":{"total_gb":31,"instalada_gb":32}}"#), withSwap: true), ["—"])
        XCTAssertEqual(CardLines.ram(try reading(#"{"v":1,"ram":{"usada_gb":20,"total_gb":31,"instalada_gb":32,"swap_gb":0}}"#), withSwap: true), ["20/32 GB", "swap 0 GB"], "swap 0 é valor")
    }

    func testOneRowPerVolumeInLetterOrderWithOwnColor() throws {
        let json = #"{"v":1,"ssd":{"ativo":12,"temp":44},"discos":[{"id":"disk:0","temp":41},{"id":"disk:1","temp":28}],"volumes":[{"nome":"E:","total_gb":2000,"livre_gb":1800,"uso":10,"disco":"disk:1","ativo":3},{"nome":"C:","total_gb":200,"livre_gb":35.2,"uso":82,"sistema":true,"disco":"disk:0","ativo":16},{"nome":"D:","total_gb":1000,"livre_gb":80,"uso":92,"ativo":0}]}"#
        let rows = try XCTUnwrap(PCDisks.rows(try reading(json)))
        XCTAssertEqual(rows.perVolume.map(\.label), ["C:", "D:", "E:"], "ordem de letra, não a da leitura")
        XCTAssertEqual(rows.perVolume.map(\.level), [.warning, .critical, .normal], "cor pela ocupação de cada um")
        XCTAssertEqual(rows.perVolume[0].values, ["16%", "41°"]); XCTAssertEqual(rows.perVolume[0].free, "35,2 GB livre")
        XCTAssertEqual(rows.perVolume[1].values, ["0%"], "volume de dados sem disco: sem temperatura inventada")
        XCTAssertEqual(rows.perVolume[2].values, ["3%", "28°"])
        XCTAssertEqual(rows.perVolume.map(\.accessibilityLabel), ["Volume C:", "Volume D:", "Volume E:"])
    }

    func testRowWithoutAnyValueIsEmptyAndLeavesTheSignature() throws {
        let json = #"{"v":1,"volumes":[{"nome":"C:","sistema":true},{"nome":"D:"}]}"#
        let r = try reading(json)
        let rows = try XCTUnwrap(PCDisks.rows(r))
        XCTAssertTrue(rows.system.isEmpty); XCTAssertTrue(rows.data.isEmpty); XCTAssertNil(rows.data.free, "sem '— livre'")
        XCTAssertEqual(PCDisks.signature(r, stale: false), "", "linha que não aparece não entra na assinatura")
    }

    func testSignatureFollowsWhatIsShown() throws {
        let a = try reading(#"{"v":1,"ventoinhas_rpm":[1200],"gpu":{"uso":10}}"#)
        var b = a; b.ventoinhas_rpm = []
        XCTAssertNotEqual(CardLines.signature(a), CardLines.signature(b), "a ventoinha some")
        var c = a; c.gpu = .init()
        XCTAssertNotEqual(CardLines.signature(a), CardLines.signature(c), "a GPU some")
        var d = a; d.ssd = .init(uso: nil, livre_gb: 100, temp: nil, ativo: 2, leitura_bs: nil, escrita_bs: nil)
        XCTAssertNotEqual(CardLines.signature(a), CardLines.signature(d))
        let now = Date(timeIntervalSince1970: 1001)
        func snap(_ rr: WorkerReading) -> WorkerSnapshot { var x = rr; x.recebido = 1000; return WorkerSnapshot(id: "w", reading: x, connection: nil) }
        XCTAssertNotEqual(WorkersTelemetry.displaySignature([snap(a)], now: now), WorkersTelemetry.displaySignature([snap(b)], now: now))
    }
}
