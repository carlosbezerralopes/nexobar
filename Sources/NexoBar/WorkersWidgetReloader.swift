import AppKit
import Foundation
import SwiftUI
import WidgetKit
import WorkersTelemetry

/// Grava a leitura do Mac para o widget e pede a recarga: na hora quando muda a estrutura (conexão, posições, quem está
/// desatualizado) e, para leitura nova, no máximo a cada `WorkersTelemetry.minReloadInterval`.
@MainActor
final class WorkersWidgetReloader {
    private var timer: Timer?
    private var lastSignatures: WorkersTelemetry.Signatures?
    private var lastReload: Date?
    private var writing = false
    private let mac = MacTelemetry()
    private let queue = DispatchQueue(label: "nexobar.workers-widget", qos: .utility)
    var hardware: () -> MacTelemetry.Hardware = { .init() }

    func start() {
        timer = Timer.scheduledTimer(withTimeInterval: 5, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.tick() }
        }
        tick()
    }

    func reload() {
        lastSignatures = nil
        lastReload = nil
        WidgetCenter.shared.reloadTimelines(ofKind: WorkersTelemetry.widgetKind)
    }

    private func tick() {
        guard !writing else { return }
        writing = true
        let snapshot = hardware()
        let mac = self.mac
        queue.async {
            try? mac.write(hardware: snapshot, now: Date())
            let now = Date()
            let signatures = WorkersTelemetry.signatures(now: now)
            Task { @MainActor in
                self.writing = false
                // Só a leitura nova espera `minReloadInterval`; o resto recarrega na hora. Sem recarga, a assinatura
                // anterior fica, e a mudança pendente é retomada no tique seguinte.
                guard WorkersTelemetry.shouldReload(previous: self.lastSignatures, current: signatures, lastReload: self.lastReload, now: now) else { return }
                self.lastSignatures = signatures
                self.lastReload = now
                WidgetCenter.shared.reloadTimelines(ofKind: WorkersTelemetry.widgetKind)
            }
        }
    }
}

/// Acorda um worker desconectado pelo script do `~/.agents` (Wake-on-LAN e espera do SSH, até 4 min). O NexoBar não
/// sabe acordar ninguém sozinho: sem o script, a opção não aparece. Continua rodando se a janela fechar.
@MainActor
final class WorkerWaker: ObservableObject {
    static let shared = WorkerWaker()
    @Published private(set) var running: Set<String> = []
    @Published private(set) var lastLine: [String: String] = [:]
    var onFinish: (() -> Void)?

    nonisolated static func script(home: URL = URL(fileURLWithPath: NSHomeDirectory())) -> URL {
        home.appendingPathComponent(".agents/scripts/worker/acordar.sh")
    }

    /// Só workers (o Mac não se acorda) e só com o script presente.
    nonisolated static func canWake(_ id: String, script: URL = script()) -> Bool {
        id.hasPrefix("worker-") && FileManager.default.isReadableFile(atPath: script.path)
    }

    func wake(_ id: String) {
        guard Self.canWake(id), !running.contains(id) else { return }
        running.insert(id); lastLine[id] = "Enviando o pedido para acordar…"
        try? WakeMarks.set(id, waking: true)
        onFinish?()
        let process = Process(), pipe = Pipe()
        process.executableURL = URL(fileURLWithPath: "/bin/bash")
        process.arguments = [Self.script().path, id]
        var environment = ProcessInfo.processInfo.environment
        // App aberto pelo Finder não herda o PATH do terminal; o script usa jq, ssh e python3.
        environment["PATH"] = "\(NSHomeDirectory())/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
        process.environment = environment
        process.standardOutput = pipe; process.standardError = pipe
        pipe.fileHandleForReading.readabilityHandler = { [weak self] handle in
            let text = String(decoding: handle.availableData, as: UTF8.self)
            let line = text.split(whereSeparator: \.isNewline).last.map(String.init)?.trimmingCharacters(in: .whitespaces)
            guard let line, !line.isEmpty else { return }
            Task { @MainActor in self?.lastLine[id] = line }
        }
        process.terminationHandler = { [weak self] finished in
            pipe.fileHandleForReading.readabilityHandler = nil
            let ok = finished.terminationStatus == 0
            try? WakeMarks.set(id, waking: false)
            Task { @MainActor in
                self?.running.remove(id)
                if ok, self?.lastLine[id]?.isEmpty != false { self?.lastLine[id] = "Ligado." }
                self?.onFinish?()
            }
        }
        do { try process.run() } catch {
            running.remove(id); lastLine[id] = "Não foi possível rodar o script de acordar."
            try? WakeMarks.set(id, waking: false); onFinish?()
        }
    }
}

/// Janela aberta pelo clique num cartão do widget: qual PC fica na posição, com que apelido e quais contas de IA o cartão
/// mostra; se o PC mostrado ali estiver desconectado, oferece acordá-lo.
struct WorkerPositionView: View {
    let position: Int
    /// Worker mostrado na posição, quando desconectado e acordável.
    let sleeping: (id: String, name: String)?
    @ObservedObject var waker: WorkerWaker = .shared
    let options: [(id: String, name: String)]
    @State var selected: String
    @State var nickname: String
    /// Contas de IA desmarcadas do PC escolhido. Só filtra a exibição: a coleta não muda.
    @State var hidden: Set<String>
    /// PC que o cartão mostra ao abrir a janela; no automático, é dele o indicador de telemetria.
    let shownID: String
    /// Clientes que aparecem hoje na telemetria de cada PC, só para indicar na janela; todos podem ser marcados.
    let presentAccounts: [String: Set<String>]
    let config: WidgetLayoutConfig
    let onSave: (WidgetLayoutConfig) -> Void
    let onCancel: () -> Void
    static let automatic = ""

    var body: some View {
        Form {
            if let sleeping {
                HStack {
                    Image(systemName: "moon.zzz").foregroundStyle(.orange)
                    Text("\(sleeping.name) está desconectado.")
                    Spacer()
                    // Fecha a janela: o andamento aparece no cartão ("acordando", em laranja) e o processo segue sem ela.
                    Button(waker.running.contains(sleeping.id) ? "Acordando…" : "Acordar") { waker.wake(sleeping.id); onCancel() }
                        .disabled(waker.running.contains(sleeping.id))
                }
                if let line = waker.lastLine[sleeping.id] {
                    Text(line).font(.caption).foregroundStyle(.secondary).lineLimit(3)
                }
                Divider()
            }
            Picker("Mostrar", selection: $selected) {
                Text("Automático").tag(Self.automatic)
                ForEach(options, id: \.id) { Text($0.name).tag($0.id) }
            }
            .onChange(of: selected) { _, id in nickname = config.apelidos[id] ?? ""; hidden = config.hiddenAccounts(of: id) }
            TextField("Apelido", text: $nickname, prompt: Text("Nome original"))
                .disabled(selected == Self.automatic)
            // Como o apelido, a escolha é do PC: no automático não há PC a que ela pertença.
            LabeledContent("Contas de IA") {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(WorkerReading.IA.clients, id: \.self) { client in
                        Toggle(isOn: Binding(get: { !hidden.contains(client) },
                                             set: { if $0 { hidden.remove(client) } else { hidden.insert(client) } })) {
                            HStack(spacing: 4) {
                                Text(WorkerFormat.aiClient(client))
                                if presentAccounts[selected == Self.automatic ? shownID : selected]?.contains(client) == true {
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
                Button("Cancelar", action: onCancel).keyboardShortcut(.cancelAction)
                Button("Salvar") {
                    var value = config
                    value.assign(position: position, worker: selected == Self.automatic ? nil : selected, nickname: nickname, hiddenAccounts: hidden)
                    onSave(value)
                }
                .keyboardShortcut(.defaultAction)
            }
        }
        .padding(16)
        .frame(width: 340)
    }
}
