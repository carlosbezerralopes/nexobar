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
        reloadWidgets()
    }

    /// Os widgets que leem a pasta dos workers recarregam juntos: o dos cartões e o do uso por usuário.
    private func reloadWidgets() {
        WidgetCenter.shared.reloadTimelines(ofKind: WorkersTelemetry.widgetKind)
        WidgetCenter.shared.reloadTimelines(ofKind: UsersWidget.widgetKind)
    }

    private func tick() {
        guard !writing else { return }
        writing = true
        let snapshot = hardware()
        let mac = self.mac
        queue.async {
            try? mac.write(hardware: snapshot, now: Date())
            let now = Date()
            // Cor fixa por pessoa: o app atribui e grava (só quando há pessoa nova ou a data tem mais de um dia); a extensão só lê.
            UserColorBook.sync(workers: WorkersTelemetry.loadAll(now: now), now: now)
            let signatures = WorkersTelemetry.signatures(now: now)
            Task { @MainActor in
                self.writing = false
                // Só a leitura nova espera `minReloadInterval`; o resto recarrega na hora. Sem recarga, a assinatura
                // anterior fica, e a mudança pendente é retomada no tique seguinte.
                guard WorkersTelemetry.shouldReload(previous: self.lastSignatures, current: signatures, lastReload: self.lastReload, now: now) else { return }
                self.lastSignatures = signatures
                self.lastReload = now
                self.reloadWidgets()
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
