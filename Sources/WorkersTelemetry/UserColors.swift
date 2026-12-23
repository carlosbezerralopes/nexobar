import Foundation

/// Cor fixa por pessoa e por máquina. O app atribui a cor na primeira vez em que a pessoa aparece e a guarda em
/// `cores-usuarios.json` (pasta `widget-workers`); a extensão só lê. O índice é o da `UserPalette` (0...6); pessoa sem cor
/// guardada aparece neutra, nunca pela posição alfabética (a cor trocaria quando outra pessoa entrasse na leitura).
public struct UserColorBook: Codable, Equatable, Sendable {
    public static let fileName = "cores-usuarios.json"
    /// Quem não aparece há mais de 30 dias perde a cor para uma pessoa nova, se a paleta estiver cheia.
    public static let reclaimAfter: TimeInterval = 30 * 86400
    /// A data da última aparição só é regravada depois deste intervalo.
    public static let refreshAfter: TimeInterval = 86400

    public struct Entry: Codable, Equatable, Sendable {
        public var cor: Int
        /// Última vez em que a pessoa apareceu, em segundos desde a época.
        public var visto: Double
        public init(cor: Int, visto: Double) { self.cor = cor; self.visto = visto }
    }

    public var v = 1
    /// Máquina → nome da pessoa → cor.
    public var maquinas: [String: [String: Entry]] = [:]
    public init() {}

    /// Nome → índice de cor da máquina.
    public func colors(for machine: String) -> [String: Int] { (maquinas[machine] ?? [:]).mapValues(\.cor) }

    /// Registra as pessoas da leitura. Retorna verdadeiro se algo mudou e o arquivo precisa ser gravado: pessoa nova que ganhou
    /// cor, ou data de aparição com mais de um dia.
    /// - Pessoa nova recebe a primeira cor livre da máquina; várias novas de uma vez, em ordem alfabética (é o que dá a
    ///   atribuição da primeira gravação).
    /// - Sem cor livre, pega a de quem não aparece há mais de 30 dias, a mais antiga primeiro (essa pessoa perde a entrada).
    ///   Sem essa, a pessoa fica sem entrada (neutra) e tenta de novo na próxima leitura.
    /// - Duas máquinas com o mesmo nome de pessoa não se misturam.
    @discardableResult
    public mutating func register(machine: String, people: [String], now: Date) -> Bool {
        let t = now.timeIntervalSince1970
        var entries = maquinas[machine] ?? [:]
        var changed = false
        for name in Set(people).sorted(by: Self.nameLess) {
            if var e = entries[name] {
                if t - e.visto >= Self.refreshAfter { e.visto = t; entries[name] = e; changed = true }
                continue
            }
            let used = Set(entries.values.map(\.cor))
            if let free = (0..<UserPalette.light.count).first(where: { !used.contains($0) }) {
                entries[name] = Entry(cor: free, visto: t); changed = true
            } else if let old = entries.filter({ t - $0.value.visto > Self.reclaimAfter && !people.contains($0.key) })
                .min(by: { $0.value.visto != $1.value.visto ? $0.value.visto < $1.value.visto : $0.key < $1.key }) {
                entries[old.key] = nil
                entries[name] = Entry(cor: old.value.cor, visto: t); changed = true
            }
        }
        if changed { maquinas[machine] = entries }
        return changed
    }

    private static func nameLess(_ a: String, _ b: String) -> Bool {
        let (x, y) = (a.lowercased(), b.lowercased())
        return x != y ? x < y : a < b
    }

    // MARK: arquivo

    /// Arquivo ausente, ilegível ou corrompido: livro vazio (todos neutros).
    public static func load(directory: URL = WorkersTelemetry.appDirectory) -> UserColorBook {
        guard let data = try? Data(contentsOf: directory.appendingPathComponent(fileName)),
              let book = try? JSONDecoder().decode(UserColorBook.self, from: data) else { return UserColorBook() }
        var clean = book
        // Índice fora da paleta (arquivo editado à mão) não vale.
        clean.maquinas = book.maquinas.mapValues { $0.filter { UserPalette.light.indices.contains($0.value.cor) } }
        return clean
    }

    public func save(directory: URL = WorkersTelemetry.appDirectory) throws {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        try JSONEncoder().encode(self).write(to: directory.appendingPathComponent(Self.fileName), options: .atomic)
    }

    /// Chamada do app: registra as pessoas de cada máquina que publica `usuarios` e grava só se algo mudou. Arquivo corrompido
    /// recomeça vazio (as cores são reatribuídas em ordem alfabética).
    @discardableResult
    public static func sync(workers: [WorkerSnapshot], directory: URL = WorkersTelemetry.appDirectory, now: Date = Date()) -> Bool {
        var book = load(directory: directory)
        var changed = false
        for w in workers {
            guard let users = w.reading?.usuarios else { continue }
            let people = users.itens.filter { !$0.isSecondary }.map(\.nome)
            if book.register(machine: w.id, people: people, now: now) { changed = true }
        }
        guard changed else { return false }
        return (try? book.save(directory: directory)) != nil
    }
}
