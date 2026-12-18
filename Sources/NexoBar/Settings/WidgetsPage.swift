import SwiftUI
import WorkersTelemetry

/// Página Widgets (plano, seção 5). A escolha das máquinas é de cada widget dos workers ("Editar widget", no próprio widget).
/// Esta página guarda o que não é de um widget só: a ordem das posições, para os widgets sem escolha própria, e o apelido e as
/// contas de IA de cada PC, que valem em todos (`posicoes.json`). O clique num cartão abre a posição ou a máquina clicada.
/// O widget da fila não tem opções nesta versão.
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
                Text("Cada widget dos workers tem as próprias máquinas. Clique com o botão direito no widget, escolha Editar widget e selecione as máquinas, na ordem em que devem aparecer. O widget mostra até 4 máquinas (até 2 no tamanho médio); as demais ficam de fora. Com menos máquinas, os cartões ocupam o espaço do widget. Adicione o widget pela edição de widgets do macOS.")
                    .font(.callout).fixedSize(horizontal: false, vertical: true)
                Text("O apelido e as contas de IA são da máquina e valem em todos os widgets.")
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            if loaded, let machine = navigation.widgetMachine {
                WorkerMachineSection(id: machine, shown: shown, config: config, onSave: save)
                    .id("\(loadID)-\(machine)")
            }
            Section("Ordem do app") {
                Text("Vale só para os widgets sem máquinas escolhidas em Editar widget, como os que já estavam na mesa. Cada posição é um cartão desses widgets.")
                    .font(.callout).fixedSize(horizontal: false, vertical: true)
                Picker("Posição", selection: $navigation.widgetPosition) {
                    ForEach(0..<WidgetLayoutConfig.positions, id: \.self) { Text("Posição \($0 + 1)").tag($0) }
                }
                .pickerStyle(.segmented)
            }
            if loaded {
                WorkerPositionSection(position: navigation.widgetPosition, shown: shown, config: config, onSave: save)
                    .id("\(loadID)-\(navigation.widgetPosition)")
            }
            if saveFailed {
                Section { Text("Não foi possível salvar.").foregroundStyle(.red) }
            }
            Section("Widget da fila") {
                Text("O widget da fila mostra a fila de trabalho. Não tem opções nesta versão.")
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
        }
        .formStyle(.grouped)
        .task(id: navigation.widgetOpened) { load() }
        // Escolher outra posição sai da máquina clicada: a página volta a mostrar só a posição.
        .onChange(of: navigation.widgetPosition) { _, _ in navigation.widgetMachine = nil }
    }

    private func save(_ value: WidgetLayoutConfig) {
        do {
            try value.save()
            onSaved()
            load()
        } catch {
            saveFailed = true
        }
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

/// Aviso e botão de acordar de um worker desconectado, só quando o script do `~/.agents` existe.
private struct WakeRow: View {
    let worker: WorkerSnapshot?
    @ObservedObject private var waker: WorkerWaker = .shared

    /// Worker desconectado e acordável.
    private var sleeping: (id: String, name: String)? {
        guard let worker, worker.isStale(at: Date()), WorkerWaker.canWake(worker.id) else { return nil }
        return (worker.id, worker.displayName)
    }

    var body: some View {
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
    }
}

/// Apelido e contas de IA de um PC. As contas só filtram a exibição: a coleta não muda.
private struct MachineFields: View {
    @Binding var nickname: String
    /// Contas de IA desmarcadas do PC.
    @Binding var hidden: Set<String>
    /// Clientes que aparecem hoje na telemetria do PC, só para indicar; todos podem ser marcados.
    let present: Set<String>
    let disabled: Bool

    var body: some View {
        TextField("Apelido", text: $nickname, prompt: Text("Nome original"))
            .disabled(disabled)
        LabeledContent("Contas de IA") {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(WorkerReading.IA.clients, id: \.self) { client in
                    Toggle(isOn: Binding(get: { !hidden.contains(client) },
                                         set: { if $0 { hidden.remove(client) } else { hidden.insert(client) } })) {
                        HStack(spacing: 4) {
                            Text(WorkerFormat.aiClient(client))
                            if present.contains(client) {
                                Text("na telemetria").font(.caption).foregroundStyle(.secondary)
                            }
                        }
                    }
                }
            }
        }
        .disabled(disabled)
    }
}

private func presentClients(_ worker: WorkerSnapshot?) -> Set<String> {
    Set((worker?.reading?.ia?.contas ?? []).compactMap(\.cliente))
}

/// Editor de uma máquina clicada num widget com escolha própria: só o apelido e as contas de IA, que são do PC.
private struct WorkerMachineSection: View {
    let id: String
    let shown: [WorkerSnapshot]
    let config: WidgetLayoutConfig
    let onSave: (WidgetLayoutConfig) -> Void
    @State private var nickname: String
    @State private var hidden: Set<String>

    init(id: String, shown: [WorkerSnapshot], config: WidgetLayoutConfig, onSave: @escaping (WidgetLayoutConfig) -> Void) {
        self.id = id
        self.shown = shown
        self.config = config
        self.onSave = onSave
        _nickname = State(initialValue: config.apelidos[id] ?? "")
        _hidden = State(initialValue: config.hiddenAccounts(of: id))
    }

    private var worker: WorkerSnapshot? { shown.first { $0.id == id } }

    var body: some View {
        Section("Máquina \(worker?.displayName ?? WorkerSnapshot.defaultName(id: id, host: nil))") {
            WakeRow(worker: worker)
            MachineFields(nickname: $nickname, hidden: $hidden, present: presentClients(worker), disabled: false)
            Text("O apelido e as contas valem em todos os widgets. Para trocar as máquinas de um widget, use Editar widget nele. Desmarcar só esconde a conta no widget.")
                .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            HStack {
                Spacer()
                Button("Salvar") {
                    var value = config
                    value.update(worker: id, nickname: nickname, hiddenAccounts: hidden)
                    onSave(value)
                }
                .keyboardShortcut(.defaultAction)
            }
        }
    }
}

/// Editor de uma posição da ordem do app: o PC mostrado, o apelido e as contas de IA. Os rascunhos nascem com os dados da carga atual.
private struct WorkerPositionSection: View {
    let position: Int
    let shown: [WorkerSnapshot]
    let config: WidgetLayoutConfig
    let onSave: (WidgetLayoutConfig) -> Void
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
        let chosen = WorkersLayout.pickerSelection(config: config, position: position, present: Set(shown.map(\.id)))
        let current = shown.first { $0.position == position }?.id
        // No automático, o apelido e as contas são do PC que está no cartão.
        let owner = chosen.isEmpty ? (current ?? "") : chosen
        _selected = State(initialValue: chosen)
        _nickname = State(initialValue: config.apelidos[owner] ?? "")
        _hidden = State(initialValue: config.hiddenAccounts(of: owner))
    }

    private var current: WorkerSnapshot? { shown.first { $0.position == position } }
    private var shownID: String { selected == Self.automatic ? (current?.id ?? "") : selected }
    private var options: [(id: String, name: String)] {
        WorkersLayout.pickerOptions(shown)
    }

    var body: some View {
        Section("Posição \(position + 1)") {
            WakeRow(worker: current)
            Picker("Mostrar", selection: $selected) {
                Text("Automático").tag(Self.automatic)
                ForEach(options, id: \.id) { Text($0.name).tag($0.id) }
            }
            .onChange(of: selected) { _, id in nickname = config.apelidos[id] ?? ""; hidden = config.hiddenAccounts(of: id) }
            MachineFields(nickname: $nickname, hidden: $hidden, present: presentClients(shown.first { $0.id == shownID }),
                          disabled: selected == Self.automatic)
            Text(selected == Self.automatic ? "Mostra o próximo PC que não está em outra posição." : "O apelido e as contas acompanham o PC se ele mudar de posição e valem em todos os widgets. Desmarcar só esconde a conta no widget.")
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
