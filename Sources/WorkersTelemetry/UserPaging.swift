import Foundation

/// Páginas da tabela do widget "Uso por usuário". O WidgetKit não rola: um botão (`Button(intent:)`) troca a página, e o estado
/// fica por máquina e por tamanho de widget, no contêiner da extensão. Lógica pura; a extensão só lê e grava o arquivo.
///
/// - O tamanho da página é fixo por layout (nunca sai do que a altura comporta): o "1–10 de 14", o número de páginas e o
///   limite da página guardada dependem dele antes do desenho.
/// - O clique guarda a página e a ordem que a pessoa estava vendo. Dentro de 5 minutos sem clique a página guardada vale e as
///   pessoas se fatiam pelas posições dessa ordem; depois disso, volta à primeira, com a ordem do momento.
public enum UserPaging {
    /// Sem clique por este tempo, a tabela volta à primeira página.
    public static let idleReset: TimeInterval = 300
    public static let fileName = "paginas-usuarios.json"

    /// Pessoas por página em cada layout (`portrait`, `extraLarge`, `large`, `medium`).
    public static func pageSize(_ size: String) -> Int {
        switch size { case "portrait": return 10; case "extraLarge": return 10; case "large": return 5; case "medium": return 3; default: return 5 }
    }

    /// Tamanho da página do estado guardado sem `per` (anterior à versão 32): o extragrande vertical tinha 10. A versão 32 gravou 12
    /// com `per`; a 33 voltou a 10 para caber os horários.
    static func legacyPageSize(_ size: String) -> Int { size == "portrait" ? 10 : pageSize(size) }

    public static func key(machine: String, size: String) -> String { "\(machine)|\(size)" }

    /// A página guardada: o que o último clique deixou.
    public struct State: Codable, Equatable, Sendable {
        public var page: Int
        /// Nomes na ordem congelada, com posições estáveis.
        public var order: [String]
        /// Epoch do clique.
        public var clicked: Double
        /// Tamanho da página quando o clique foi guardado. Ausente (estado antigo): o tamanho que o layout tinha antes de 12.
        public var per: Int?
        public init(page: Int, order: [String], clicked: Double, per: Int? = nil) { self.page = page; self.order = order; self.clicked = clicked; self.per = per }
    }

    /// O que a view desenha.
    public struct Page: Equatable, Sendable {
        public var index: Int
        public var pages: Int
        /// Pessoas desta página, na ordem congelada.
        public var names: [String]
        /// "Posição" de cada pessoa na ordem que o botão leva adiante (a exibida, sem corte).
        public var order: [String]
        public var total: Int
        /// 1-based, para o texto "1–10 de 14".
        public var first: Int
        public var last: Int
        /// Quando o clique deixa de valer e a tabela volta à primeira página; nil sem clique ativo.
        public var expiresAt: Date?

        public var isPaged: Bool { pages > 1 }
        public var hasPrevious: Bool { index > 0 }
        public var hasNext: Bool { index < pages - 1 }
        public var rangeText: String { "\(first)–\(last) de \(total)" }
        public var previousAccessibilityLabel: String { "Página anterior de pessoas" }
        public var nextAccessibilityLabel: String { "Próxima página de pessoas" }
        public var accessibilityLabel: String { "Pessoas \(first) a \(last) de \(total), página \(index + 1) de \(pages)" }
    }

    /// Qual página vale em `now`. `live` é a lista de nomes da leitura (ativas e depois paradas).
    /// - Sem estado, ou com o clique vencido: primeira página, na ordem da leitura.
    /// - Com clique ativo: as posições são as da ordem congelada; quem saiu da leitura sai da página sem puxar ninguém da seguinte,
    ///   e quem entrou vai depois da última posição.
    public static func resolve(live: [String], state: State?, size: String, now: Date) -> Page {
        let per = max(1, pageSize(size))
        var seen = Set<String>()
        let liveNames = live.filter { seen.insert($0).inserted }
        let alive = Set(liveNames)
        let active = state.flatMap { now.timeIntervalSince1970 - $0.clicked < idleReset && now.timeIntervalSince1970 >= $0.clicked - 5 ? $0 : nil }
        var sequence = liveNames
        if let active {
            var frozen = Set<String>()
            let kept = active.order.filter { frozen.insert($0).inserted }
            sequence = kept + liveNames.filter { !frozen.contains($0) }
        }
        // Páginas pela posição da última pessoa ainda presente: sem página vazia no fim.
        let lastPresent = sequence.lastIndex { alive.contains($0) }
        let pages = lastPresent.map { $0 / per + 1 } ?? 1
        // Estado de outro tamanho de página: segue a primeira pessoa da página guardada, sem pular ninguém (pode repetir quem já foi visto).
        let index = active.map { state -> Int in
            let stored = max(1, state.per ?? legacyPageSize(size))
            let page = stored == per ? state.page : (max(0, state.page) * stored) / per
            return max(0, min(page, pages - 1))
        } ?? 0
        let slice = sequence[min(sequence.count, index * per)..<min(sequence.count, (index + 1) * per)]
        let names = slice.filter { alive.contains($0) }
        let before = sequence[..<min(sequence.count, index * per)].filter { alive.contains($0) }.count
        return Page(index: index, pages: pages, names: names, order: sequence, total: liveNames.count,
                    first: names.isEmpty ? 0 : before + 1, last: before + names.count,
                    expiresAt: active.map { Date(timeIntervalSince1970: $0.clicked + idleReset) })
    }

    /// Estado depois do clique: página de destino absoluta, limitada às páginas da ordem levada pelo botão; renova os 5 minutos.
    public static func clicked(page: Int, order: [String], size: String, now: Date) -> State {
        let per = max(1, pageSize(size))
        let pages = max(1, (order.count + per - 1) / per)
        return State(page: max(0, min(page, pages - 1)), order: order, clicked: now.timeIntervalSince1970, per: per)
    }

    /// As pessoas da tabela na ordem e no recorte da página.
    public static func rows(_ people: [UserTable.Row], page: Page) -> [UserTable.Row] {
        let byName = Dictionary(people.map { ($0.name, $0) }, uniquingKeysWith: { first, _ in first })
        return page.names.compactMap { byName[$0] }
    }

    // MARK: arquivo

    public struct Store: Codable, Equatable, Sendable {
        public var v = 1
        public var entradas: [String: State] = [:]
        public init() {}

        /// Arquivo ausente ou ilegível: sem estado (primeira página).
        public static func load(directory: URL) -> Store {
            guard let data = try? Data(contentsOf: directory.appendingPathComponent(fileName)),
                  let store = try? JSONDecoder().decode(Store.self, from: data) else { return Store() }
            return store
        }

        /// Grava só o que ainda vale (clique de menos de um dia).
        public func save(directory: URL, now: Date) throws {
            var copy = self
            copy.entradas = entradas.filter { now.timeIntervalSince1970 - $0.value.clicked < 86400 }
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
            try JSONEncoder().encode(copy).write(to: directory.appendingPathComponent(fileName), options: .atomic)
        }

        public func state(machine: String, size: String) -> State? { entradas[key(machine: machine, size: size)] }
    }
}
