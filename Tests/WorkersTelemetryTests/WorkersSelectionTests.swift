import XCTest
@testable import WorkersTelemetry

/// Escolha de máquinas por widget: resolução da lista, grade sem buraco e endereços do clique.
final class WorkersSelectionTests: XCTestCase {
    private func worker(_ id: String, state: WorkerConnection.State? = nil) -> WorkerSnapshot {
        var reading = WorkerReading(); reading.recebido = 1000; reading.host = id == "mac" ? "MacBook Pro" : id
        let connection = state.map { WorkerConnection(estado: $0, detalhe: nil, desde: nil) }
        return WorkerSnapshot(id: id, reading: reading, connection: connection)
    }
    private let all = ["worker-c", "mac", "worker-a", "worker-b", "worker-d"]
    private var workers: [WorkerSnapshot] { all.map { worker($0) } }

    private func ids(_ list: [WorkerSnapshot]) -> [String] { list.map(\.id) }

    // MARK: resolução da lista

    func testOnlyTheVerticalExtraLargeDropsTheAccountsTitle() {
        for size in [WorkersWidgetSize.medium, .large, .extraLarge, .extraLargePortrait] {
            for count in 1...size.capacity {
                let styles = WorkersGridPlan.make(count: count, size: size).rows.map(\.style.untitledAccounts)
                XCTAssertEqual(styles.allSatisfy { $0 }, size == .extraLargePortrait, "\(size) com \(count)")
            }
        }
    }

    func testWithoutChoiceTheWidgetFollowsTheAppOrderCutAtTheCapacity() {
        let config = WidgetLayoutConfig(ordem: ["worker-c", nil, nil, nil])
        for choice in [nil, [String]()] {
            let large = WorkersSelection.resolve(workers, config: config, choice: choice, size: .large)
            XCTAssertEqual(ids(large), ["worker-c", "mac", "worker-a", "worker-b"])
            XCTAssertEqual(large.map(\.position), [0, 1, 2, 3], "o cartão da ordem do app leva a posição que o clique edita")
            XCTAssertEqual(ids(WorkersSelection.resolve(workers, config: config, choice: choice, size: .medium)), ["worker-c", "mac"])
        }
    }

    func testChoiceShowsOnlyThoseMachinesInTheChosenOrderWithoutAPosition() {
        let result = WorkersSelection.resolve(workers, config: WidgetLayoutConfig(), choice: ["worker-b", "mac"], size: .large)
        XCTAssertEqual(ids(result), ["worker-b", "mac"])
        XCTAssertEqual(result.map(\.position), [nil, nil], "o clique usa o nome da máquina, não a posição")
        for count in 1...4 {
            let choice = Array(all.prefix(count))
            XCTAssertEqual(ids(WorkersSelection.resolve(workers, config: WidgetLayoutConfig(), choice: choice, size: .extraLarge)), choice)
        }
    }

    func testNicknameAndHiddenAccountsAreGlobalPerMachineAndApplyToChosenOnes() {
        var config = WidgetLayoutConfig()
        config.update(worker: "worker-b", nickname: "Render", hiddenAccounts: ["kiro", "codex"])
        let result = WorkersSelection.resolve(workers, config: config, choice: ["worker-b", "mac"], size: .large)
        XCTAssertEqual(result.map(\.displayName), ["Render", "MacBook Pro"])
        XCTAssertEqual(result[0].hiddenAccounts, ["codex", "kiro"])
        XCTAssertEqual(result[1].hiddenAccounts, [])
        let other = WorkersSelection.resolve(workers, config: config, choice: ["worker-b"], size: .medium)
        XCTAssertEqual(other.map(\.displayName), ["Render"], "outro widget com a mesma máquina vê o mesmo apelido")
    }

    func testDuplicatesAreDroppedAndTheCapacityCuts() {
        let choice = ["mac", "mac", "worker-a", "worker-b", "worker-c", "worker-d"]
        XCTAssertEqual(ids(WorkersSelection.resolve(workers, config: WidgetLayoutConfig(), choice: choice, size: .medium)), ["mac", "worker-a"])
        XCTAssertEqual(ids(WorkersSelection.resolve(workers, config: WidgetLayoutConfig(), choice: choice, size: .large)), ["mac", "worker-a", "worker-b", "worker-c"])
        XCTAssertEqual(ids(WorkersSelection.resolve(workers, config: WidgetLayoutConfig(), choice: choice, size: .extraLargePortrait)), ["mac", "worker-a", "worker-b", "worker-c"])
    }

    /// Escolha gravada pelo editor do widget em produção (ids em texto, sem `AppEntity`): a extensão a recebe como veio.
    func testStringIDsFromTheEditorShowExactlyTheChosenMachinesInOrder() {
        let fleet = ["mac", "vps-ci", "worker-latitude", "worker-promaxt2"].map { worker($0) }
        for size in [WorkersWidgetSize.large, .extraLarge, .extraLargePortrait] {
            XCTAssertEqual(ids(WorkersSelection.resolve(fleet, config: WidgetLayoutConfig(), choice: ["mac", "vps-ci"], size: size)), ["mac", "vps-ci"], "\(size)")
        }
        XCTAssertEqual(ids(WorkersSelection.resolve(fleet, config: WidgetLayoutConfig(), choice: ["vps-ci", "mac"], size: .large)), ["vps-ci", "mac"], "a ordem é a da escolha, não a da pasta")
        XCTAssertEqual(ids(WorkersSelection.resolve(fleet, config: WidgetLayoutConfig(), choice: ["mac", "vps-ci"], size: .medium)), ["mac", "vps-ci"], "o médio comporta as duas")
    }

    func testTheMediumCapacityCutsALongerEditorChoiceToTwo() {
        let fleet = ["mac", "vps-ci", "worker-latitude", "worker-promaxt2"].map { worker($0) }
        let choice = ["mac", "vps-ci", "worker-latitude", "worker-promaxt2"]
        XCTAssertEqual(ids(WorkersSelection.resolve(fleet, config: WidgetLayoutConfig(), choice: choice, size: .medium)), ["mac", "vps-ci"], "o editor não limita; o médio mostra as 2 primeiras")
        XCTAssertEqual(ids(WorkersSelection.resolve(fleet, config: WidgetLayoutConfig(), choice: choice, size: .large)), choice)
    }

    func testAMachineThatLeftTheFolderIsOmittedAndDoesNotTakeASlot() {
        let result = WorkersSelection.resolve(workers, config: WidgetLayoutConfig(), choice: ["worker-z", "worker-a", "worker-b", "worker-c"], size: .medium)
        XCTAssertEqual(ids(result), ["worker-a", "worker-b"], "worker-z saiu da pasta: a vaga vai para a próxima escolhida")
    }

    func testAChosenMachineThatIsOfflineStillShowsItsCard() {
        let list = [worker("mac"), worker("worker-off", state: .desconectado)]
        let result = WorkersSelection.resolve(list, config: WidgetLayoutConfig(), choice: ["worker-off", "mac"], size: .medium)
        XCTAssertEqual(ids(result), ["worker-off", "mac"], "desconectado é estado do cartão, não ausência")
        XCTAssertTrue(result[0].isStale(at: Date(timeIntervalSince1970: 1000)))
    }

    func testChoiceWithNoMachineLeftFallsBackToTheAppOrder() {
        let config = WidgetLayoutConfig(ordem: ["worker-a", nil, nil, nil])
        let result = WorkersSelection.resolve(workers, config: config, choice: ["worker-z", "worker-y"], size: .medium)
        XCTAssertEqual(ids(result), ["worker-a", "mac"], "sem nenhuma escolhida na pasta, o widget não fica vazio")
        XCTAssertEqual(result.map(\.position), [0, 1])
        XCTAssertEqual(ids(WorkersSelection.resolve([], config: config, choice: ["worker-z"], size: .medium)), [])
    }

    func testEachWidgetKeepsItsOwnChoiceAndTheAppConfigIsNeverTouched() {
        let config = WidgetLayoutConfig(ordem: ["worker-a", nil, nil, nil])
        let before = config
        let first = WorkersSelection.resolve(workers, config: config, choice: ["worker-b"], size: .large)
        let second = WorkersSelection.resolve(workers, config: config, choice: ["worker-c", "mac"], size: .large)
        let third = WorkersSelection.resolve(workers, config: config, choice: nil, size: .large)
        XCTAssertEqual(ids(first), ["worker-b"])
        XCTAssertEqual(ids(second), ["worker-c", "mac"])
        XCTAssertEqual(ids(third).first, "worker-a", "o widget sem escolha segue a ordem do app")
        XCTAssertEqual(config, before, "escolher num widget não muda os outros nem o posicoes.json")
        XCTAssertEqual(ids(WorkersSelection.resolve(workers, config: config, choice: ["worker-b"], size: .large)), ["worker-b"])
    }

    func testOptionsPutTheMacFirstAndUseNicknames() {
        var config = WidgetLayoutConfig(); config.update(worker: "worker-b", nickname: "Render")
        let options = WorkersSelection.options(workers, config: config)
        XCTAssertEqual(options.map(\.id), ["mac", "worker-a", "worker-b", "worker-c", "worker-d"])
        XCTAssertEqual(options.map(\.name), ["MacBook Pro", "a", "Render", "c", "d"])
    }

    func testUpdateChangesNicknameAndAccountsWithoutTouchingTheOrder() {
        var config = WidgetLayoutConfig(ordem: ["mac", nil, "worker-a", nil])
        config.update(worker: "worker-a", nickname: " GPU ", hiddenAccounts: ["kiro", "grok"])
        XCTAssertEqual(config.ordem, ["mac", nil, "worker-a", nil])
        XCTAssertEqual(config.apelidos["worker-a"], "GPU")
        XCTAssertEqual(config.contasOcultas, ["worker-a": ["kiro"]])
        config.update(worker: "worker-a", nickname: "")
        XCTAssertNil(config.apelidos["worker-a"], "apelido vazio volta ao nome original")
        XCTAssertEqual(config.hiddenAccounts(of: "worker-a"), ["kiro"], "nil não mexe nas contas ocultas")
        XCTAssertEqual(config.ordem, ["mac", nil, "worker-a", nil])
    }

    // MARK: grade

    func testGridCoversEveryMachineWithoutGaps() {
        for size in WorkersWidgetSize.allCases {
            for count in 1...size.capacity {
                let plan = WorkersGridPlan.make(count: count, size: size)
                XCTAssertEqual(plan.count, count, "\(size) com \(count)")
                var next = 0
                for row in plan.rows {
                    XCTAssertEqual(row.start, next)
                    next += row.cards
                    XCTAssertEqual(row.cards * row.span, plan.columns, "\(size) com \(count): a linha reparte a largura inteira")
                }
                XCTAssertEqual(next, count)
            }
        }
    }

    func testGridRowsPerSizeAndCount() {
        func rows(_ count: Int, _ size: WorkersWidgetSize) -> [Int] { WorkersGridPlan.make(count: count, size: size).rows.map(\.cards) }
        XCTAssertEqual([1, 2].map { rows($0, .medium) }, [[1], [2]])
        XCTAssertEqual([1, 2, 3, 4].map { rows($0, .large) }, [[1], [2], [2, 1], [2, 2]])
        XCTAssertEqual([1, 2, 3, 4].map { rows($0, .extraLarge) }, [[1], [2], [3], [4]])
        XCTAssertEqual([1, 2, 3, 4].map { rows($0, .extraLargePortrait) }, [[1], [1, 1], [1, 1, 1], [1, 1, 1, 1]])
        XCTAssertEqual(WorkersGridPlan.make(count: 3, size: .large).rows.map(\.span), [1, 2], "o cartão sozinho da última linha ocupa a largura inteira")
    }

    func testCountAboveTheCapacityIsCutAndNoMachineHasNoRows() {
        XCTAssertEqual(WorkersGridPlan.make(count: 9, size: .medium).count, 2)
        XCTAssertEqual(WorkersGridPlan.make(count: 9, size: .large).count, 4)
        XCTAssertTrue(WorkersGridPlan.make(count: 0, size: .large).rows.isEmpty)
        XCTAssertTrue(WorkersGridPlan.make(count: -1, size: .extraLarge).rows.isEmpty)
        XCTAssertEqual(WorkersWidgetSize.allCases.map(\.capacity), [2, 4, 4, 4])
    }

    func testFullGridsKeepTheStylesTheWidgetAlwaysHad() {
        XCTAssertEqual(WorkersGridPlan.make(count: 2, size: .medium).rows.map(\.style), [WorkersCardStyle(compact: true)])
        XCTAssertEqual(WorkersGridPlan.make(count: 4, size: .large).rows.map(\.style), [WorkersCardStyle(), WorkersCardStyle()])
        XCTAssertEqual(WorkersGridPlan.make(count: 4, size: .extraLarge).rows.map(\.style), [WorkersCardStyle(tall: true, aiBelow: true)])
        let portrait = WorkersCardStyle(wide: true, shutdownInHeader: true, aiColumn: true, untitledAccounts: true)
        XCTAssertEqual(WorkersGridPlan.make(count: 4, size: .extraLargePortrait).rows.map(\.style), Array(repeating: portrait, count: 4))
    }

    func testFewerMachinesGetBiggerCardsWithTheStyleOfTheSameShape() {
        func styles(_ count: Int, _ size: WorkersWidgetSize) -> [WorkersCardStyle] { WorkersGridPlan.make(count: count, size: size).rows.map(\.style) }
        let wideShort = WorkersCardStyle(wide: true, shutdownInHeader: true, aiColumn: true)
        let wideTall = WorkersCardStyle(tall: true, wide: true, shutdownInHeader: true, aiColumn: true)
        let narrowTall = WorkersCardStyle(tall: true, aiBelow: true)
        // Médio com um: cartão largo na altura do médio, que ganha load e swap.
        XCTAssertEqual(styles(1, .medium), [WorkersCardStyle(compact: true, wide: true)])
        // Grande: um cartão grande; dois cartões altos; 2+1 com o último largo; 2+2 como sempre.
        XCTAssertEqual(styles(1, .large), [wideTall])
        XCTAssertEqual(styles(2, .large), [narrowTall])
        XCTAssertEqual(styles(3, .large), [WorkersCardStyle(), wideShort])
        // Extragrande: as colunas dividem a largura; a partir de duas por cartão de largura, o cartão é largo.
        XCTAssertEqual(styles(1, .extraLarge), [wideTall])
        XCTAssertEqual(styles(2, .extraLarge), [wideTall])
        XCTAssertEqual(styles(3, .extraLarge), [narrowTall])
        // Extragrande vertical: com menos cartões, cada um é mais alto; a coluna das contas não tem título.
        func untitled(_ style: WorkersCardStyle) -> WorkersCardStyle { var s = style; s.untitledAccounts = true; return s }
        XCTAssertEqual(styles(3, .extraLargePortrait), Array(repeating: untitled(wideShort), count: 3))
        XCTAssertEqual(styles(2, .extraLargePortrait), Array(repeating: untitled(wideTall), count: 2))
        XCTAssertEqual(styles(1, .extraLargePortrait), [untitled(wideTall)])
    }

    // MARK: endereços do clique

    func testDeepLinksRoundTripAndKeepTheOldPositionLink() {
        XCTAssertEqual(WorkersDeepLink.url(position: 2).absoluteString, "nexobar://workers/posicao/2", "o endereço antigo não muda")
        XCTAssertEqual(WorkersDeepLink.parse(WorkersDeepLink.url(position: 3)), .position(3))
        for id in ["mac", "worker-aurora-note", "worker café", "Meu PC", "a%b"] {
            let url = WorkersDeepLink.url(machine: id)
            XCTAssertEqual(url.scheme, "nexobar")
            XCTAssertEqual(WorkersDeepLink.parse(url), .machine(id), id)
        }
        XCTAssertEqual(WorkersDeepLink.url(machine: "worker-a").absoluteString, "nexobar://workers/maquina/worker-a")
        XCTAssertEqual(WorkersDeepLink.url(machine: "Meu PC").absoluteString, "nexobar://workers/maquina/Meu%20PC")
    }

    func testDeepLinkRejectsWhatIsNotAWorkersTarget() {
        for text in ["nexobar://workers/posicao/4", "nexobar://workers/posicao/-1", "nexobar://workers/posicao/x", "nexobar://workers/posicao",
                     "nexobar://workers/maquina", "nexobar://workers/maquina/", "nexobar://workers/maquina/a/b", "nexobar://workers/outra/1",
                     "nexobar://fila", "https://workers/posicao/1", "outro://workers/maquina/mac"] {
            XCTAssertNil(WorkersDeepLink.parse(URL(string: text)!), text)
        }
    }
}
