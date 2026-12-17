import AppIntents
import WorkersTelemetry
import os

private let log = Logger(subsystem: "com.carlosbezerralopes.nexobar.preview.workers", category: "options")

/// Máquinas oferecidas no "Editar widget". O valor guardado é o nome do worker na pasta do coletor (o mesmo de
/// `posicoes.json`). Não é `AppEntity`: o app tem assinatura ad-hoc, sem Team ID, e o `linkd` recusa reidratar a entidade
/// (`is not a registered AppEntity identifier`), o que esvaziava a escolha na extensão. O nome em texto não depende disso.
struct MachineOptions: DynamicOptionsProvider {
    func results() async throws -> ItemCollection<String> {
        let options = WorkersSelection.options(WorkersTelemetry.loadAll(), config: WidgetLayoutConfig.load())
        log.info("opções: \(options.map(\.id).joined(separator: ","), privacy: .public)")
        return ItemCollection(sections: [ItemSection(items: options.map { Item($0.id, title: "\($0.name)") })])
    }
}

/// "Editar widget": as máquinas deste widget, na ordem em que aparecem. A escolha é de cada widget; apelido e contas de IA
/// continuam do PC (`posicoes.json`). Sem escolha, o widget segue a ordem das posições do app.
struct WorkersWidgetIntent: WidgetConfigurationIntent {
    static let title: LocalizedStringResource = "Workers"
    static let description = IntentDescription("Escolha as máquinas deste widget. Sem escolha, vale a ordem definida no NexoBar.")

    /// O editor não limita a quantidade (`size:` por família não combina com `optionsProvider:`): o widget mostra só as
    /// primeiras N máquinas, 2 no médio e 4 nos outros (`WorkersSelection.resolve` corta em `WorkersWidgetSize.capacity`).
    /// O nome é novo (`machineIDs`): a configuração antiga (`machines`, de entidades) chega nula e vale a ordem do app.
    @Parameter(title: "Máquinas", optionsProvider: MachineOptions())
    var machineIDs: [String]?

    /// Nomes escolhidos, na ordem; vazio quando o widget não tem escolha própria.
    var chosenIDs: [String] { machineIDs ?? [] }
}
