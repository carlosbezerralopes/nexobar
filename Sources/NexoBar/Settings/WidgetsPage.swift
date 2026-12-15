import SwiftUI
import WorkersTelemetry

/// Página Widgets (plano, seção 5): posição de cada cartão do widget dos workers (`posicoes.json`). O clique num cartão
/// abre esta página na posição clicada. O widget da fila não tem opções nesta versão.
struct WidgetsPage: View {
    @ObservedObject var navigation: SettingsNavigation
    /// Recarrega o widget dos workers depois de gravar uma posição.
    let onSaved: () -> Void
    @State private var shown: [WorkerSnapshot] = []
    @State private var config = WidgetLayoutConfig()
    /// Muda a cada carga: o editor nasce de novo com os dados carregados, e não com os da carga anterior.
    @State private var loadID = 0
    @State private var loaded = false
    @State private var saveFailed = false

    var body: some View {
        Form {
            Section("Widget dos workers") {
                Text("Cada posição é um cartão do widget dos workers (CPU, GPU, SSD, RAM, temperaturas e processos). Adicione o widget pela edição de widgets do macOS.")
                    .font(.callout).fixedSize(horizontal: false, vertical: true)
                Picker("Posição", selection: $navigation.widgetPosition) {
                    ForEach(0..<WidgetLayoutConfig.positions, id: \.self) { Text("Posição \($0 + 1)").tag($0) }
                }
                .pickerStyle(.segmented)
            }
            if loaded {
                WorkerPositionSection(position: navigation.widgetPosition, shown: shown, config: config) { value in
                    do {
                        try value.save()
                        onSaved()
                        load()
                    } catch {
                        saveFailed = true
                    }
                }
                .id("\(loadID)-\(navigation.widgetPosition)")
            }
            if saveFailed {
                Section { Text("Não foi possível salvar a posição.").foregroundStyle(.red) }
            }
            Section("Widget da fila") {
                Text("O widget da fila mostra a fila de trabalho. Não tem opções nesta versão.")
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
        }
        .formStyle(.grouped)
        .task(id: navigation.widgetOpened) { load() }
    }

    private func load() {
        let saved = WidgetLayoutConfig.load()
        shown = WorkersLayout.arrange(WorkersTelemetry.loadAll(), config: saved)
        config = saved
        loaded = true
        loadID += 1
        saveFailed = false
    }
}

/// Editor de uma posição: o PC mostrado, o apelido e as contas de IA. Os rascunhos nascem com os dados da carga atual.
private struct WorkerPositionSection: View {
    let position: Int
    let shown: [WorkerSnapshot]
    let config: WidgetLayoutConfig
    let onSave: (WidgetLayoutConfig) -> Void
    @ObservedObject private var waker: WorkerWaker = .shared
    @State private var selected: String
    @State private var nickname: String
    /// Contas de IA desmarcadas do PC escolhido. Só filtra a exibição: a coleta não muda.
    @State private var hidden: Set<String>
    static let automatic = ""

    init(position: Int, shown: [WorkerSnapshot], config: WidgetLayoutConfig, onSave: @escaping (WidgetLayoutConfig) -> Void) {
        self.position = position
        self.shown = shown
        self.config = config
        self.onSave = onSave
        let chosen = config.ordem.indices.contains(position) ? config.ordem[position] ?? Self.automatic : Self.automatic
        let current = shown.first { $0.position == position }?.id
        // No automático, o apelido e as contas são do PC que está no cartão.
        let owner = chosen.isEmpty ? (current ?? "") : chosen
        _selected = State(initialValue: chosen)
        _nickname = State(initialValue: config.apelidos[owner] ?? "")
        _hidden = State(initialValue: config.hiddenAccounts(of: owner))
    }

    private var current: WorkerSnapshot? { shown.first { $0.position == position } }
    private var shownID: String { selected == Self.automatic ? (current?.id ?? "") : selected }
    /// Worker mostrado na posição, quando desconectado e acordável.
    private var sleeping: (id: String, name: String)? {
        guard let worker = current, worker.isStale(at: Date()), WorkerWaker.canWake(worker.id) else { return nil }
        return (worker.id, worker.displayName)
    }
    private var options: [(id: String, name: String)] {
        shown.sorted { $0.id < $1.id }.map { (id: $0.id, name: WorkerSnapshot.defaultName(id: $0.id, host: $0.reading?.host)) }
    }
    /// Clientes que aparecem hoje na telemetria de cada PC, só para indicar; todos podem ser marcados.
    private var present: [String: Set<String>] {
        Dictionary(shown.map { ($0.id, Set(($0.reading?.ia?.contas ?? []).compactMap(\.cliente))) }, uniquingKeysWith: { a, _ in a })
    }

    var body: some View {
        Section("Posição \(position + 1)") {
            if let sleeping {
                HStack {
                    Image(systemName: "moon.zzz").foregroundStyle(.orange)
                    Text("\(sleeping.name) está desconectado.")
                    Spacer()
                    Button(waker.running.contains(sleeping.id) ? "Acordando…" : "Acordar") { waker.wake(sleeping.id) }
                        .disabled(waker.running.contains(sleeping.id))
                }
                if let line = waker.lastLine[sleeping.id] {
                    Text(line).font(.caption).foregroundStyle(.secondary).lineLimit(3)
                }
            }
            Picker("Mostrar", selection: $selected) {
                Text("Automático").tag(Self.automatic)
                ForEach(options, id: \.id) { Text($0.name).tag($0.id) }
            }
            .onChange(of: selected) { _, id in nickname = config.apelidos[id] ?? ""; hidden = config.hiddenAccounts(of: id) }
            TextField("Apelido", text: $nickname, prompt: Text("Nome original"))
                .disabled(selected == Self.automatic)
            LabeledContent("Contas de IA") {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(WorkerReading.IA.clients, id: \.self) { client in
                        Toggle(isOn: Binding(get: { !hidden.contains(client) },
                                             set: { if $0 { hidden.remove(client) } else { hidden.insert(client) } })) {
                            HStack(spacing: 4) {
                                Text(WorkerFormat.aiClient(client))
                                if present[shownID]?.contains(client) == true {
                                    Text("na telemetria").font(.caption).foregroundStyle(.secondary)
                                }
                            }
                        }
                    }
                }
            }
            .disabled(selected == Self.automatic)
            Text(selected == Self.automatic ? "Mostra o próximo PC que não está em outra posição." : "O apelido e as contas acompanham o PC se ele mudar de posição. Desmarcar só esconde a conta no widget.")
                .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            HStack {
                Spacer()
                Button("Salvar") {
                    var value = config
                    value.assign(position: position, worker: selected == Self.automatic ? nil : selected, nickname: nickname, hiddenAccounts: hidden)
                    onSave(value)
                }
                .keyboardShortcut(.defaultAction)
            }
        }
    }
}
