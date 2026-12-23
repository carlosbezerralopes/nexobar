import Foundation

/// Tamanhos do widget dos workers, sem depender do WidgetKit: a extensão converte a `WidgetFamily`.
public enum WorkersWidgetSize: String, CaseIterable, Sendable {
    case medium, large, extraLarge, extraLargePortrait

    /// Máximo de máquinas que o widget mostra: 2 no médio, 4 nos demais.
    public var capacity: Int { self == .medium ? 2 : 4 }

    /// Medidas do widget em células; uma célula é um cartão do grande (2×2). O extragrande vertical tem a largura do
    /// grande e o dobro da altura. Só as proporções importam para escolher o estilo do cartão.
    var widthCells: Int { self == .extraLarge ? 4 : 2 }
    var heightCells: Int {
        switch self {
        case .medium: return 1
        case .large, .extraLarge: return 2
        case .extraLargePortrait: return 4
        }
    }
}

/// Como um cartão se desenha, pelo espaço que ele tem. Cada estilo já existia num tamanho do widget; as outras
/// combinações herdam o estilo do cartão que tem a mesma forma, sem inventar dado novo.
public struct WorkersCardStyle: Equatable, Sendable {
    /// Altura do médio: um processo, sem VRAM nem contas.
    public var compact: Bool
    /// Altura de dois cartões do grande ou mais: três processos e a linha da VRAM.
    public var tall: Bool
    /// Largura de dois cartões do grande ou mais: no compacto, a linha ganha load e swap.
    public var wide: Bool
    /// Cartão largo: o desligamento sobe para o cabeçalho (como no extragrande vertical).
    public var shutdownInHeader: Bool
    /// Cartão largo: as contas de IA ficam à direita das métricas, meio a meio.
    public var aiColumn: Bool
    /// Cartão estreito e alto: as contas de IA ficam abaixo das métricas (como no extragrande horizontal).
    public var aiBelow: Bool
    /// Extragrande vertical: a coluna das contas de IA não tem título (a marca de cada conta já a explica); a altura vai para a linha do modelo.
    public var untitledAccounts: Bool

    public init(compact: Bool = false, tall: Bool = false, wide: Bool = false, shutdownInHeader: Bool = false, aiColumn: Bool = false, aiBelow: Bool = false,
                untitledAccounts: Bool = false) {
        self.compact = compact; self.tall = tall; self.wide = wide
        self.shutdownInHeader = shutdownInHeader; self.aiColumn = aiColumn; self.aiBelow = aiBelow; self.untitledAccounts = untitledAccounts
    }
}

/// Grade dos cartões de um widget com `count` máquinas, sem buraco: cada linha reparte a largura inteira entre os
/// seus cartões (`span` colunas cada um). A função é pura; a view só a desenha.
///
/// | Tamanho | 1 | 2 | 3 | 4 |
/// |---|---|---|---|---|
/// | Médio | [1] | [2] | | |
/// | Grande | [1] | [2] | [2, 1] | [2, 2] |
/// | Extragrande | [1] | [2] | [3] | [4] |
/// | Extragrande vertical | [1] | [1, 1] | [1, 1, 1] | [1, 1, 1, 1] |
///
/// Os números são cartões por linha, de cima para baixo. Com 4 (2 no médio), a grade é a de sempre.
public struct WorkersGridPlan: Equatable, Sendable {
    public struct Row: Equatable, Sendable {
        /// Índice do primeiro cartão da linha na lista de máquinas.
        public var start: Int
        public var cards: Int
        /// Colunas da grade que cada cartão da linha ocupa (`columns / cards`).
        public var span: Int
        public var style: WorkersCardStyle
    }

    public var columns: Int
    public var rows: [Row]
    public var count: Int { rows.reduce(0) { $0 + $1.cards } }

    /// Sem máquina, sem linha. Acima da capacidade do tamanho, o excedente fica de fora.
    public static func make(count: Int, size: WorkersWidgetSize) -> WorkersGridPlan {
        let n = min(max(count, 0), size.capacity)
        guard n > 0 else { return WorkersGridPlan(columns: 1, rows: []) }
        let perRow: [Int]
        switch size {
        case .medium, .extraLarge: perRow = [n]
        case .large: perRow = n <= 2 ? [n] : n == 3 ? [2, 1] : [2, 2]
        case .extraLargePortrait: perRow = Array(repeating: 1, count: n)
        }
        let columns = perRow.max() ?? 1
        var start = 0
        let rows = perRow.map { cards -> Row in
            defer { start += cards }
            return Row(start: start, cards: cards, span: columns / cards, style: style(size: size, rows: perRow.count, cardsInRow: cards))
        }
        return WorkersGridPlan(columns: columns, rows: rows)
    }

    /// Estilo pelo tamanho do cartão: largo se tem duas células de largura ou mais, alto se tem duas de altura ou mais.
    static func style(size: WorkersWidgetSize, rows: Int, cardsInRow: Int) -> WorkersCardStyle {
        let compact = size == .medium
        let wide = size.widthCells >= 2 * cardsInRow
        let tall = !compact && size.heightCells >= 2 * rows
        return WorkersCardStyle(compact: compact, tall: tall, wide: wide, shutdownInHeader: wide && !compact, aiColumn: wide && !compact, aiBelow: !wide && tall,
                                untitledAccounts: size == .extraLargePortrait && wide && !compact)
    }
}

/// Máquinas de um widget: a escolha feita nele ("Editar widget") ou, sem escolha, a ordem do app.
public enum WorkersSelection {
    /// - `choice` vazio ou nil: a ordem das posições do app (`WorkersLayout.arrange`), cortada na capacidade. Os cartões
    ///   levam a posição, e o clique abre a escolha dela.
    /// - `choice` com nomes: só essas máquinas, na ordem escolhida, sem repetição. Máquina que saiu da pasta é omitida
    ///   (a escolha não é reescrita, então ela volta quando o PC voltar) e não ocupa vaga; o corte na capacidade vem
    ///   depois. Se nenhuma das escolhidas existe mais, vale a ordem do app, para o widget não ficar vazio com telemetria
    ///   disponível. Os cartões não levam posição: o clique usa o nome da máquina.
    /// - Apelido e contas de IA ocultas são do PC (`posicoes.json`) e valem em qualquer widget.
    public static func resolve(_ workers: [WorkerSnapshot], config: WidgetLayoutConfig, choice: [String]?, size: WorkersWidgetSize) -> [WorkerSnapshot] {
        var seen = Set<String>()
        let ids = (choice ?? []).filter { seen.insert($0).inserted }
        if !ids.isEmpty {
            let byID = Dictionary(workers.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            let picked = ids.compactMap { byID[$0] }.prefix(size.capacity).map { worker -> WorkerSnapshot in
                var worker = worker
                worker.position = nil
                worker.nickname = config.apelidos[worker.id]
                worker.hiddenAccounts = config.hiddenAccounts(of: worker.id)
                return worker
            }
            if !picked.isEmpty { return Array(picked) }
        }
        return Array(WorkersLayout.arrange(workers, config: config).prefix(size.capacity))
    }

    /// Máquinas oferecidas no "Editar widget": o Mac primeiro, depois os workers em ordem alfabética, com o apelido quando houver.
    public static func options(_ workers: [WorkerSnapshot], config: WidgetLayoutConfig) -> [(id: String, name: String)] {
        workers.sorted { WorkersLayout.rank($0) < WorkersLayout.rank($1) }.map { worker in
            var worker = worker
            worker.nickname = config.apelidos[worker.id]
            return (id: worker.id, name: worker.displayName)
        }
    }
}

/// Endereços que o widget manda ao NexoBar quando se clica num cartão.
/// - `nexobar://workers/posicao/<n>`: cartão da ordem do app; abre a posição `n`.
/// - `nexobar://workers/maquina/<nome>`: cartão de um widget com escolha própria; abre apelido e contas dessa máquina.
public enum WorkersDeepLink {
    public enum Target: Equatable, Sendable {
        case position(Int)
        case machine(String)
    }

    public static func url(position: Int) -> URL {
        URL(string: "nexobar://workers/posicao/\(position)")!
    }

    public static func url(machine id: String) -> URL {
        var allowed = CharacterSet.urlPathAllowed
        allowed.remove(charactersIn: "/")
        let encoded = id.addingPercentEncoding(withAllowedCharacters: allowed) ?? ""
        return URL(string: "nexobar://workers/maquina/\(encoded)")!
    }

    /// Nil para endereço de outro esquema ou destino, posição fora das quatro, nome vazio ou caminho com mais partes.
    public static func parse(_ url: URL) -> Target? {
        guard url.scheme == "nexobar", url.host == "workers" else { return nil }
        let parts = url.pathComponents.filter { $0 != "/" }
        guard parts.count == 2 else { return nil }
        switch parts[0] {
        case "posicao":
            guard let position = Int(parts[1]), (0..<WidgetLayoutConfig.positions).contains(position) else { return nil }
            return .position(position)
        case "maquina":
            return parts[1].isEmpty ? nil : .machine(parts[1])
        default:
            return nil
        }
    }
}
