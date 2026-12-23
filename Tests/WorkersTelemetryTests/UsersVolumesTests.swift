import XCTest
@testable import WorkersTelemetry

/// Blocos `usuarios` e `volumes`: decodificação tolerante, ranking, seções, formatos e assinatura (fixtures sintéticas).
final class UsersVolumesTests: XCTestCase {
    private func reading(_ extra: String) throws -> WorkerReading {
        try JSONDecoder().decode(WorkerReading.self, from: Data(#"{"v":1,"host":"servidor-exemplo","cpu":{"uso":7,"load1":0.5}\#(extra)}"#.utf8))
    }
    private func snapshot(_ extra: String, id: String = "servidor-exemplo", hidden: Set<String> = []) throws -> WorkerSnapshot {
        var r = try reading(extra); r.recebido = 1000
        var w = WorkerSnapshot(id: id, reading: r, connection: nil); w.hiddenAccounts = hidden
        return w
    }
    private let now = Date(timeIntervalSince1970: 1001)
    private let fullUsers = #","usuarios":{"v":1,"janela_s":60,"itens":[{"nome":"ana","tipo":"pessoa","cpu":12.4,"ram_mb":1399,"leitura_bs":0,"escrita_bs":10240},{"nome":"contêineres","tipo":"conteineres","cpu":0.2,"ram_mb":829,"leitura_bs":0,"escrita_bs":2048},{"nome":"sistema","tipo":"sistema","cpu":0.5,"ram_mb":717,"leitura_bs":0,"escrita_bs":4096}]}"#
    private let fullVolumes = #","volumes":[{"nome":"storage","total_gb":1800.5,"livre_gb":690.2,"uso":62}]"#

    // MARK: decodificação

    func testPresentBlocksDecode() throws {
        let r = try reading(fullUsers + fullVolumes)
        let users = try XCTUnwrap(r.usuarios)
        XCTAssertEqual(users.v, 1); XCTAssertEqual(users.janela_s, 60)
        XCTAssertEqual(users.itens.map(\.nome), ["ana", "contêineres", "sistema"])
        XCTAssertEqual(users.itens[0], .init(nome: "ana", tipo: "pessoa", cpu: 12.4, ram_mb: 1399, leitura_bs: 0, escrita_bs: 10240))
        XCTAssertTrue(users.itens[1].isSecondary); XCTAssertTrue(users.itens[2].isSecondary); XCTAssertFalse(users.itens[0].isSecondary)
        XCTAssertEqual(r.volumes, [.init(nome: "storage", total_gb: 1800.5, livre_gb: 690.2, uso: 62)])
    }

    func testAbsentAndNullBlocksStayAbsent() throws {
        XCTAssertNil(try reading("").usuarios); XCTAssertNil(try reading("").volumes)
        let r = try reading(#","usuarios":null,"volumes":null"#)
        XCTAssertNil(r.usuarios); XCTAssertNil(r.volumes)
    }

    func testWrongTypeBecomesAbsentWithoutDroppingTheReading() throws {
        for bad in [#","usuarios":"x","volumes":"y""#, #","usuarios":[1,2],"volumes":{"nome":"a"}"#, #","usuarios":{"itens":"x"},"volumes":7"#, #","usuarios":{"itens":null}"#] {
            let r = try reading(bad)
            XCTAssertNil(r.usuarios, bad); XCTAssertNil(r.volumes, bad)
            XCTAssertEqual(r.cpu?.uso, 7, "o resto da leitura sobrevive: \(bad)")
            XCTAssertEqual(r.host, "servidor-exemplo")
        }
    }

    func testBrokenItemsAreDroppedAndNeighboursKept() throws {
        let r = try reading(#","usuarios":{"janela_s":"x","itens":[{"cpu":1},{"nome":"","cpu":2},{"nome":"ana","cpu":"alto","ram_mb":-5,"leitura_bs":null,"escrita_bs":5},7,{"nome":"bruno","cpu":3}]},"volumes":[{"total_gb":1},{"nome":"a","total_gb":"x","livre_gb":5,"uso":null},"b"]"#)
        let users = try XCTUnwrap(r.usuarios)
        XCTAssertNil(users.janela_s)
        XCTAssertEqual(users.itens.map(\.nome), ["ana", "bruno"])
        XCTAssertNil(users.itens[0].cpu, "tipo trocado vira ausente, não zero")
        XCTAssertNil(users.itens[0].ram_mb, "negativo vira ausente")
        XCTAssertNil(users.itens[0].leitura_bs); XCTAssertEqual(users.itens[0].escrita_bs, 5)
        XCTAssertEqual(r.volumes, [.init(nome: "a", total_gb: nil, livre_gb: 5, uso: nil)])
        // Sem nenhum volume válido, o bloco fica ausente.
        XCTAssertNil(try reading(#","volumes":[{"total_gb":1}]"#).volumes)
        XCTAssertNil(try reading(#","volumes":[]"#).volumes)
        // `usuarios` presente, mas sem item válido, é um servidor ocioso: bloco presente e lista vazia.
        XCTAssertEqual(try reading(#","usuarios":{"itens":[]}"#).usuarios?.itens, [])
    }

    func testExistingFieldsKeepTheirStrictness() throws {
        XCTAssertThrowsError(try reading(#","claude_sessoes":"x""#), "campo antigo de tipo trocado continua rejeitando a leitura, como antes")
    }

    func testReadingStillRoundTrips() throws {
        let r = try reading(fullUsers + fullVolumes)
        XCTAssertEqual(try JSONDecoder().decode(WorkerReading.self, from: JSONEncoder().encode(r)), r)
    }

    // MARK: ranking

    private func u(_ n: String, cpu: Double? = nil, ram: Double? = nil, r: Double? = nil, w: Double? = nil) -> WorkerReading.UserUsage {
        .init(nome: n, tipo: "pessoa", cpu: cpu, ram_mb: ram, leitura_bs: r, escrita_bs: w)
    }

    func testRankingOrdersDescendingWithNameTieBreakAndThresholds() {
        let items = [u("bruno", cpu: 1, ram: 10, r: 600, w: 600), u("ana", cpu: 1, ram: 5, r: 0, w: 2048), u("carla", cpu: 0.05, ram: 1, r: 512, w: 511),
                     u("diego", cpu: 0.049, ram: 0.99, r: 0, w: 1023), u("elisa", cpu: nil, ram: nil, r: nil, w: nil), u("Zé", cpu: 1)]
        XCTAssertEqual(UserRanking.rank(items, by: .cpu).map(\.item.nome), ["ana", "bruno", "Zé", "carla"], "empate pelo nome; 0,05% entra e 0,049% não")
        XCTAssertEqual(UserRanking.rank(items, by: .memory).map(\.item.nome), ["bruno", "ana", "carla"], "1 MiB entra, 0,99 não")
        XCTAssertEqual(UserRanking.rank(items, by: .disk).map(\.item.nome), ["ana", "bruno"], "disco = leitura + escrita; 1023 B/s e 1023 B/s ficam fora, 1024 entra")
        XCTAssertEqual(UserRanking.rank(items, by: .disk).map(\.value), [2048, 1200])
    }

    func testRankingTreatsNullAsMissingNeverZero() {
        let items = [u("ana", cpu: nil, ram: nil, r: 5000, w: nil), u("bruno", cpu: 0, ram: 0, r: nil, w: 5000)]
        XCTAssertTrue(UserRanking.rank(items, by: .cpu).isEmpty)
        XCTAssertTrue(UserRanking.rank(items, by: .memory).isEmpty)
        XCTAssertTrue(UserRanking.rank(items, by: .disk).isEmpty, "uma taxa null tira o item do ranking de disco, como WorkerFormat.rates")
    }

    func testRankingLimitAndOrderIndependence() {
        let items = (1...8).map { u("u\($0)", cpu: Double($0)) }
        XCTAssertEqual(UserRanking.rank(items, by: .cpu).map(\.item.nome), ["u8", "u7", "u6", "u5", "u4"])
        XCTAssertEqual(UserRanking.rank(items, by: .cpu, limit: 2).count, 2)
        XCTAssertEqual(UserRanking.rank(items.reversed(), by: .cpu), UserRanking.rank(items, by: .cpu))
        XCTAssertTrue(UserRanking.rank(items, by: .cpu, limit: 0).isEmpty)
    }

    // MARK: seções

    func testSectionsFollowTheBlocksPresent() throws {
        let ia = #","ia":{"v":1,"contas":[{"cliente":"claude","plano":"Max"}]}"#
        XCTAssertEqual(try snapshot("").columnSections, [.accounts], "como hoje: sem blocos novos, contas de IA (com \"—\" se faltarem)")
        XCTAssertEqual(try snapshot(ia).columnSections, [.accounts])
        XCTAssertEqual(try snapshot(fullUsers).columnSections, [.users], "sem contas e com bloco novo, nada de \"Contas de IA —\"")
        XCTAssertEqual(try snapshot(fullVolumes).columnSections, [.volumes])
        XCTAssertEqual(try snapshot(#","ia":{"v":1,"contas":[]}"# + fullVolumes).columnSections, [.volumes])
        XCTAssertEqual(try snapshot(ia + fullUsers + fullVolumes).columnSections, [.accounts, .users], "com contas de IA a máquina não é servidor de arquivos: sem a seção Volumes")
        XCTAssertEqual(try snapshot(fullUsers + fullVolumes).columnSections, [.users, .volumes])
    }

    func testHidingAllAccountsHidesOnlyTheAccountsSection() throws {
        let ia = #","ia":{"v":1,"contas":[{"cliente":"claude","plano":"Max"}]}"#
        let all = Set(WorkerReading.IA.clients)
        XCTAssertEqual(try snapshot("", hidden: all).columnSections, [])
        XCTAssertEqual(try snapshot(ia + fullUsers, hidden: all).columnSections, [.users])
        XCTAssertEqual(try snapshot(fullVolumes, hidden: all).columnSections, [.volumes])
        XCTAssertEqual(try snapshot("", hidden: ["claude"]).columnSections, [.accounts], "desmarcar só um cliente mantém a seção")
    }

    func testSectionsAreEmptyWithoutReadingAndAccountsStayWhenShown() {
        XCTAssertEqual(WorkerSnapshot(id: "a", reading: nil, connection: nil).columnSections, [.accounts])
    }

    // MARK: formatos

    func testUserFormats() {
        XCTAssertEqual(WorkerFormat.userCPU(0.4), "0,4%"); XCTAssertEqual(WorkerFormat.userCPU(12.4), "12%"); XCTAssertEqual(WorkerFormat.userCPU(9.94), "9,9%")
        XCTAssertEqual(WorkerFormat.userCPU(9.96), "10%"); XCTAssertEqual(WorkerFormat.userCPU(100), "100%"); XCTAssertEqual(WorkerFormat.userCPU(nil), "—")
        XCTAssertEqual(WorkerFormat.userMemory(1399), "1,4 GB"); XCTAssertEqual(WorkerFormat.userMemory(80), "80 MB"); XCTAssertEqual(WorkerFormat.userMemory(99.4), "99 MB")
        XCTAssertEqual(WorkerFormat.userMemory(100), "100 MB"); XCTAssertEqual(WorkerFormat.userMemory(1023.6), "1,0 GB"); XCTAssertEqual(WorkerFormat.userMemory(11_400), "11,1 GB"); XCTAssertEqual(WorkerFormat.userMemory(nil), "—")
        XCTAssertEqual(WorkerFormat.userDisk(12 * 1024), "12 KB/s"); XCTAssertEqual(WorkerFormat.userDisk(1024), "1 KB/s")
        XCTAssertEqual(WorkerFormat.userDisk(3.4 * 1_048_576), "3,4 MB/s"); XCTAssertEqual(WorkerFormat.userDisk(25 * 1_048_576), "25 MB/s"); XCTAssertEqual(WorkerFormat.userDisk(nil), "—")
    }

    func testVolumeFormats() {
        let v = WorkerReading.Volume(nome: "storage", total_gb: 1800.5, livre_gb: 690.2, uso: 62)
        XCTAssertEqual(WorkerFormat.volumeSpace(v), "690 GB livres de 1,8 TB")
        XCTAssertEqual(WorkerFormat.volumeShort(v), "690 GB · 62%")
        let small = WorkerReading.Volume(nome: "x", total_gb: 500, livre_gb: 42.3, uso: 92)
        XCTAssertEqual(WorkerFormat.volumeSpace(small), "42,3 GB livres de 500 GB")
        XCTAssertEqual(WorkerFormat.volumeShort(.init(nome: "y", total_gb: 7200, livre_gb: 1300, uso: 82)), "1,3 TB · 82%")
        XCTAssertEqual(WorkerFormat.volumeShort(.init(nome: "z", total_gb: 100, livre_gb: 25, uso: nil)), "25 GB · 75%", "sem `uso`, calcula do total e do livre")
        XCTAssertEqual(WorkerFormat.volumeShort(.init(nome: "w")), "— · —")
        XCTAssertEqual(UserRanking.windowText(60), "1 min"); XCTAssertEqual(UserRanking.windowText(300), "5 min"); XCTAssertEqual(UserRanking.windowText(30), "30 s")
        XCTAssertNil(UserRanking.windowText(nil)); XCTAssertNil(UserRanking.windowText(0))
    }

    func testVolumeLevels() {
        XCTAssertEqual(QuotaLevel(volumePercent: 79.9), .normal); XCTAssertEqual(QuotaLevel(volumePercent: 80), .warning)
        XCTAssertEqual(QuotaLevel(volumePercent: 89.9), .warning); XCTAssertEqual(QuotaLevel(volumePercent: 90), .critical)
        XCTAssertEqual(QuotaLevel(volumePercent: nil), .normal)
    }

    // MARK: assinatura

    func testSignatureCoversWhatIsShown() throws {
        let base = WorkersTelemetry.displaySignature([try snapshot("")], now: now)
        let withUsers = WorkersTelemetry.displaySignature([try snapshot(fullUsers)], now: now)
        XCTAssertNotEqual(base, withUsers)
        // Valor visível diferente muda a assinatura.
        XCTAssertNotEqual(withUsers, WorkersTelemetry.displaySignature([try snapshot(fullUsers.replacingOccurrences(of: "12.4", with: "13.4"))], now: now))
        XCTAssertNotEqual(withUsers, WorkersTelemetry.displaySignature([try snapshot(fullUsers.replacingOccurrences(of: #""janela_s":60"#, with: #""janela_s":300"#))], now: now))
        XCTAssertNotEqual(withUsers, WorkersTelemetry.displaySignature([try snapshot(fullUsers.replacingOccurrences(of: "1399", with: "2400"))], now: now))
        XCTAssertNotEqual(withUsers, WorkersTelemetry.displaySignature([try snapshot(fullUsers.replacingOccurrences(of: "10240", with: "30720"))], now: now))
        // O que não aparece (arredondamento igual, item abaixo do mínimo) não muda a assinatura.
        XCTAssertEqual(withUsers, WorkersTelemetry.displaySignature([try snapshot(fullUsers.replacingOccurrences(of: "12.4", with: "12.45"))], now: now))
        // A ordem publicada dos itens não conta: quem exibe ordena.
        let shuffled = #","usuarios":{"v":1,"janela_s":60,"itens":[{"nome":"sistema","tipo":"sistema","cpu":0.5,"ram_mb":717,"leitura_bs":0,"escrita_bs":4096},{"nome":"contêineres","tipo":"conteineres","cpu":0.2,"ram_mb":829,"leitura_bs":0,"escrita_bs":2048},{"nome":"ana","tipo":"pessoa","cpu":12.4,"ram_mb":1399,"leitura_bs":0,"escrita_bs":10240}]}"#
        XCTAssertEqual(withUsers, WorkersTelemetry.displaySignature([try snapshot(shuffled)], now: now))
    }

    func testSignatureCoversVolumes() throws {
        let base = WorkersTelemetry.displaySignature([try snapshot(fullVolumes)], now: now)
        XCTAssertNotEqual(base, WorkersTelemetry.displaySignature([try snapshot("")], now: now))
        XCTAssertNotEqual(base, WorkersTelemetry.displaySignature([try snapshot(fullVolumes.replacingOccurrences(of: "690.2", with: "650"))], now: now))
        XCTAssertNotEqual(base, WorkersTelemetry.displaySignature([try snapshot(fullVolumes.replacingOccurrences(of: #""uso":62"#, with: #""uso":91"#))], now: now), "o nível de cor muda")
        XCTAssertNotEqual(base, WorkersTelemetry.displaySignature([try snapshot(fullVolumes.replacingOccurrences(of: "storage", with: "dados"))], now: now))
    }
}
