import AppIntents
import WorkersTelemetry

/// Máquina oferecida no "Editar widget". O `id` é o nome do worker na pasta do coletor (o mesmo de `posicoes.json`).
struct WorkerEntity: AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Máquina"
    static let defaultQuery = WorkerQuery()
    var id: String
    var name: String
    var displayRepresentation: DisplayRepresentation { DisplayRepresentation(title: "\(name)") }
}

struct WorkerQuery: EntityQuery {
    /// Devolve uma entidade para cada nome guardado, mesmo se a máquina saiu da pasta: a escolha do widget não se perde, e
    /// a máquina volta ao cartão quando o PC voltar (regras em `WorkersSelection.resolve`).
    func entities(for identifiers: [String]) async throws -> [WorkerEntity] {
        let options = Self.options()
        return identifiers.map { id in
            WorkerEntity(id: id, name: options.first { $0.id == id }?.name ?? WorkerSnapshot.defaultName(id: id, host: nil))
        }
    }

    func suggestedEntities() async throws -> [WorkerEntity] {
        Self.options().map { WorkerEntity(id: $0.id, name: $0.name) }
    }

    private static func options() -> [(id: String, name: String)] {
        WorkersSelection.options(WorkersTelemetry.loadAll(), config: WidgetLayoutConfig.load())
    }
}

/// "Editar widget": as máquinas deste widget, na ordem em que aparecem. A escolha é de cada widget; apelido e contas de IA
/// continuam do PC (`posicoes.json`). Sem escolha, o widget segue a ordem das posições do app.
struct WorkersWidgetIntent: WidgetConfigurationIntent {
    static let title: LocalizedStringResource = "Workers"
    static let description = IntentDescription("Escolha as máquinas deste widget. Sem escolha, vale a ordem definida no NexoBar.")

    /// De 1 até a capacidade do tamanho (2 no médio, 4 nos outros). O extragrande vertical (macOS 27) não entra no literal, que
    /// não aceita `#available`; o corte na capacidade é feito também em `WorkersSelection.resolve`.
    @Parameter(title: "Máquinas", size: [.systemMedium: IntentCollectionSize(min: 1, max: 2),
                                         .systemLarge: IntentCollectionSize(min: 1, max: 4),
                                         .systemExtraLarge: IntentCollectionSize(min: 1, max: 4)])
    var machines: [WorkerEntity]?

    /// Nomes escolhidos, na ordem; vazio quando o widget não tem escolha própria.
    var chosenIDs: [String] { (machines ?? []).map(\.id) }
}
