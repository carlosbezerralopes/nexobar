import AppIntents
import Foundation
import WidgetKit
import WorkersTelemetry

/// Onde a página de cada máquina e tamanho fica: o contêiner da própria extensão (o intent e o provider rodam nela).
enum UsersPageStore {
    static var directory: URL {
        (FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first ?? FileManager.default.temporaryDirectory)
            .appendingPathComponent("UsuariosPaginas", isDirectory: true)
    }
    static func load() -> UserPaging.Store { UserPaging.Store.load(directory: directory) }
}

/// Botão de página do widget "Uso por usuário". Roda na extensão e não abre o app. Leva a página de destino (absoluta) e a ordem
/// que a pessoa está vendo: o que se guarda é exatamente essa ordem, e as páginas se fatiam por ela por 5 minutos.
struct UsersPageIntent: AppIntent {
    static let title: LocalizedStringResource = "Página de pessoas"
    static let isDiscoverable = false

    @Parameter(title: "Máquina") var machineID: String
    @Parameter(title: "Tamanho") var size: String
    @Parameter(title: "Página") var page: Int
    @Parameter(title: "Ordem") var order: [String]

    init() { machineID = ""; size = ""; page = 0; order = [] }
    init(machineID: String, size: String, page: Int, order: [String]) { self.machineID = machineID; self.size = size; self.page = page; self.order = order }

    func perform() async throws -> some IntentResult {
        guard !machineID.isEmpty, !size.isEmpty, !order.isEmpty else { return .result() }
        let now = Date()
        var store = UsersPageStore.load()
        store.entradas[UserPaging.key(machine: machineID, size: size)] = UserPaging.clicked(page: page, order: order, size: size, now: now)
        try? store.save(directory: UsersPageStore.directory, now: now)
        WidgetCenter.shared.reloadTimelines(ofKind: UsersWidget.widgetKind)
        return .result()
    }
}
