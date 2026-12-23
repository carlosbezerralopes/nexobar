import Darwin
import Foundation
import IOKit
import SystemConfiguration
import WorkersTelemetry

/// Leitura do próprio Mac no formato do coletor dos workers (`mac.json`), para o widget mostrar o Mac como mais um cartão.
/// CPU, memória, GPU e temperaturas vêm do coletor do NexoBar; o resto é lido aqui, sem root (watts da GPU pelo
/// IOReport, ver `GPUEnergy`). Usada só pela fila serial do WorkersWidgetReloader.
final class MacTelemetry: @unchecked Sendable {
    struct Hardware {
        var cpu: Double?; var cpuTemperature: Double?; var gpu: Double?; var gpuTemperature: Double?; var memoryUsedBytes: Double?
        /// Leituras de IA que o Dashboard já tem (clientes ligados na barra); o MacTelemetry nunca consulta provedor.
        var ai: [IndicatorReading] = []
    }
    struct DiskCounters: Equatable { var bytesRead: Double; var bytesWritten: Double; var busyNanoseconds: Double }

    private var previousDisk: (counters: DiskCounters, uptime: TimeInterval)?
    private let smc = ReadOnlySMC()
    private let energy = GPUEnergy()
    private lazy var gpuLimitMB = GPUEnergy.memory().limitMB
    private lazy var smcOpen = smc.open()
    /// Última leitura com janelas de cada cliente: uma falha passageira mantém as janelas, com o `lido` antigo e o `erro`.
    private var lastGood: [IndicatorID: IndicatorReading] = [:]
    private let claudeAccount: ClaudeAccount
    private let desktopAccount: ClaudeDesktopAccount
    /// Contas do Claude lidas pelos workers (pasta do coletor); a conta do Desktop casa com uma delas pela `chave`.
    private let peerAccounts: () -> [WorkerReading.Account]

    init(home: URL = FileManager.default.homeDirectoryForCurrentUser, peerAccounts: @escaping () -> [WorkerReading.Account] = MacTelemetry.workerAccounts) {
        claudeAccount = ClaudeAccount(home: home); desktopAccount = ClaudeDesktopAccount(home: home); self.peerAccounts = peerAccounts
    }

    static func workerAccounts() -> [WorkerReading.Account] {
        WorkersTelemetry.load(directory: WorkersTelemetry.defaultDirectory).filter { $0.id != WorkersTelemetry.macID }.flatMap { $0.reading?.ia?.contas ?? [] }
    }

    func json(hardware: Hardware, now: Date) -> [String: Any] {
        let uptime = ProcessInfo.processInfo.systemUptime
        var ssd: [String: Any] = [:]
        if let counters = Self.diskCounters() {
            if let previous = previousDisk, let rates = Self.diskActivity(from: previous.counters, to: counters, seconds: uptime - previous.uptime) {
                ssd["ativo"] = rates.active; ssd["leitura_bs"] = rates.read; ssd["escrita_bs"] = rates.write
            }
            previousDisk = (counters, uptime)
        }
        if let free = try? URL(fileURLWithPath: "/").resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey]).volumeAvailableCapacityForImportantUsage {
            ssd["livre_gb"] = (Double(free) / 1_073_741_824).rounded()
        }
        let installed = Double(ProcessInfo.processInfo.physicalMemory) / 1_073_741_824
        var ram: [String: Any] = ["total_gb": installed.rounded(), "instalada_gb": installed.rounded()]
        if let used = hardware.memoryUsedBytes { ram["usada_gb"] = (used / 1_073_741_824 * 10).rounded() / 10 }
        if let swap = Self.swapUsedBytes() { ram["swap_gb"] = (swap / 1_073_741_824 * 10).rounded() / 10 }
        var cpu: [String: Any] = [:]
        cpu["uso"] = hardware.cpu.map { $0.rounded() }
        cpu["temp"] = hardware.cpuTemperature.map { $0.rounded() }
        var load = [Double](repeating: 0, count: 3)
        if getloadavg(&load, 3) == 3 { cpu["load1"] = (load[0] * 100).rounded() / 100 }
        var gpu: [String: Any] = [:]
        gpu["uso"] = hardware.gpu.map { $0.rounded() }
        gpu["temp"] = hardware.gpuTemperature.map { $0.rounded() }
        gpu["watts"] = energy.watts().map { ($0 * 100).rounded() / 100 }
        gpu["vram_mb"] = GPUEnergy.memory().usedMB.map { $0.rounded() }
        gpu["vram_total_mb"] = gpuLimitMB.map { $0.rounded() }
        let processes = Self.processes()
        var result: [String: Any] = [
            "v": 1, "host": Self.computerName(), "ts": Int(now.timeIntervalSince1970), "recebido": Int(now.timeIntervalSince1970),
            "hora": ISO8601DateFormatter().string(from: now), "cpu": cpu, "ram": ram, "ssd": ssd, "gpu": gpu,
            "ventoinhas_rpm": fans(), "top_cpu": processes.top,
        ]
        result["claude_sessoes"] = processes.claude?.total
        result["uptime_s"] = Self.bootTime().flatMap { Self.uptimeSeconds(boot: $0, now: now) }
        result["ia"] = ia(hardware.ai, sessions: processes.claude, others: processes.others)
        return result
    }

    func write(hardware: Hardware, now: Date, directory: URL = WorkersTelemetry.appDirectory) throws {
        let data = try JSONSerialization.data(withJSONObject: json(hardware: hardware, now: now), options: [.sortedKeys])
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        try data.write(to: directory.appendingPathComponent("\(WorkersTelemetry.macID).json"), options: .atomic)
    }

    static let aiClients: [IndicatorID] = [.claude, .codex, .kiro, .antigravity]

    /// Bloco `ia` (esquema v1) a partir das leituras da barra. Rótulos só de fontes não secretas: conta do Claude pelo
    /// `~/.claude.json` (`oauthAccount`); plano do Kiro e do Codex pela própria consulta. Codex, Kiro e Antigravity ficam
    /// sem conta: obtê-la exigiria consulta nova ou arquivo de token.
    func ia(_ readings: [IndicatorReading], sessions: ClaudeSessions? = nil, others: OtherAISessions = OtherAISessions()) -> [String: Any] {
        var contas: [[String: Any]] = []
        for id in Self.aiClients {
            guard let current = readings.first(where: { $0.id == id }) else { lastGood[id] = nil; continue }
            let failed = current.sampledAt == nil || current.windows.isEmpty
            if !failed { lastGood[id] = current }
            var shown = failed ? lastGood[id] : current
            // Conta trocada no terminal depois da leitura: os números são da conta antiga e não saem com o e-mail novo. A linha fica sem
            // janelas ("—") até a próxima leitura; a leitura e o `lastGood` antigos são descartados.
            var accountChanged = false
            if id == .claude, let known = shown?.accountKey, let nowKey = claudeAccount.read()?.key, known != nowKey {
                lastGood[id] = nil; shown = nil; accountChanged = true
            }
            var conta: [String: Any] = ["cliente": id.rawValue]
            var label: String?, plan = accountChanged ? nil : (shown?.plan ?? current.plan)
            var codeKey: String?
            if id == .claude, let account = claudeAccount.read() { label = account.label; plan = plan ?? account.plan; codeKey = account.key }
            if id == .antigravity { label = shown?.account ?? current.account }
            if id == .claude { conta["id"] = "claude"; conta["principal"] = true; conta["chave"] = codeKey ?? NSNull() }
            conta["conta"] = label ?? NSNull()
            if id == .kiro { plan = plan.flatMap(WorkerReading.Account.kiroPlanName) }
            conta["plano"] = plan ?? NSNull()
            conta["lido"] = shown?.sampledAt.map { Int($0.timeIntervalSince1970) } ?? NSNull()
            let error = failed && current.detail != IndicatorReading.awaitingFirstReading ? current.detail : nil
            conta["erro"] = error.map { String($0.prefix(120)) } ?? NSNull()
            conta["janelas"] = Self.windows(id, shown?.windows ?? []).map { w -> [String: Any] in
                ["id": w.id, "nome": w.name, "uso": w.used.map { ($0 * 10).rounded() / 10 } ?? NSNull(),
                 "reset": w.reset.map { Int($0.timeIntervalSince1970) } ?? NSNull()]
            } + Self.modelWindows(id, shown?.windows ?? []).map { w -> [String: Any] in
                ["id": w.id, "nome": w.name, "uso": w.used.map { ($0 * 10).rounded() / 10 } ?? NSNull(),
                 "reset": w.reset.map { Int($0.timeIntervalSince1970) } ?? NSNull(), "escopo": "modelo"]
            }
            contas.append(conta)
            // A conta do Desktop não depende da leitura do /usage: com a do Claude Code falha, a linha do Desktop continua.
            if id == .claude, let desktop = desktopAccount.read(), desktop != codeKey { contas.append(desktopConta(key: desktop)) }
        }
        if let sessions {
            let ids = contas.filter { $0["cliente"] as? String == "claude" }.compactMap { $0["id"] as? String }
            let counts = Self.sessionsByAccount(claudeIDs: ids, sessions: sessions)
            for index in contas.indices {
                if let id = contas[index]["id"] as? String, contas[index]["cliente"] as? String == "claude", let n = counts[id] { contas[index]["sessoes"] = n }
            }
        }
        // Codex, Kiro e Antigravity: a contagem vai para a primeira (a principal) conta do cliente. Ausente quando a leitura falhou.
        for (client, count) in [("codex", others.codex), ("kiro", others.kiro), ("antigravity", others.antigravity)] {
            if let count, let index = contas.firstIndex(where: { $0["cliente"] as? String == client }) { contas[index]["sessoes"] = count }
        }
        return ["v": 1, "contas": contas]
    }

    /// Sessões do Claude por conta: a principal (CLI) recebe as do CLI e a do Desktop (`claude:desktop`) as do Desktop. Com uma
    /// conta só do Claude (o Desktop usa o mesmo login do CLI, ou não pôde ser lido), ela recebe a soma. Outra conta do Claude não recebe.
    static func sessionsByAccount(claudeIDs: [String], sessions: ClaudeSessions) -> [String: Int] {
        if claudeIDs.count == 1 { return [claudeIDs[0]: sessions.total] }
        var result: [String: Int] = [:]
        if claudeIDs.contains("claude") { result["claude"] = sessions.cli }
        if claudeIDs.contains(WorkerReading.Account.desktopID) { result[WorkerReading.Account.desktopID] = sessions.desktop }
        return result
    }

    /// Segunda conta do Claude (app Desktop). O arquivo do app só dá a identidade; e-mail mascarado, plano, janelas e `lido`
    /// vêm da conta de mesma `chave` lida pelos workers (a mais recente). Sem par, esses campos ficam vazios.
    private func desktopConta(key: String) -> [String: Any] {
        let peer = WorkerReading.Account.preferredPeer(peerAccounts().filter { $0.cliente == "claude" && $0.chave == key })
        var conta: [String: Any] = ["cliente": "claude", "id": WorkerReading.Account.desktopID, "principal": false, "chave": key, "rotulo": "Desktop"]
        conta["conta"] = peer?.conta ?? NSNull()
        conta["plano"] = peer?.plano ?? NSNull()
        conta["lido"] = peer?.lido.map { Int($0) } ?? NSNull()
        conta["erro"] = NSNull()
        conta["janelas"] = (peer?.janelas ?? []).map { w -> [String: Any] in
            var window: [String: Any] = ["id": w.id ?? NSNull(), "nome": w.nome ?? NSNull(), "uso": w.uso ?? NSNull(), "reset": w.reset.map { Int($0) } ?? NSNull()]
            if let scope = w.escopo { window["escopo"] = scope }
            return window
        }
        return conta
    }

    /// `<modelo>` do id de uma janela por modelo: minúsculas, dígitos, `.`, `_` e `-`, até 48 caracteres (contrato G01a).
    static func modelSlug(_ raw: String) -> String? {
        let slug = raw.lowercased().replacingOccurrences(of: #"[^a-z0-9._-]+"#, with: "_", options: .regularExpression)
            .trimmingCharacters(in: CharacterSet(charactersIn: "_"))
        return slug.isEmpty ? nil : String(slug.prefix(48))
    }

    /// Janelas por modelo (`weekly_<modelo>`, `escopo: modelo`), que `windows` deixa de fora. Claude: `seven_day_<x>`,
    /// `weekly_<x>` e `weekly_model_<x>` (o `/usage`; quando ele vem só com a cota geral, `ClaudeModelCompletion` acrescenta as do cache de `~/.claude.json`, que `AIUsageParser.claude` converte para o mesmo id, ou da última leitura boa); `weekly_scoped` sem modelo não nomeia o modelo e fica de fora. Codex: o balde
    /// de limite por modelo (`<balde>.primary/secondary`), com a janela secundária (semanal) ou, sem ela, a principal; balde de
    /// revisão não é modelo. Kiro e Antigravity não publicam.
    static func modelWindows(_ id: IndicatorID, _ windows: [QuotaWindow]) -> [(id: String, name: String, used: Double?, reset: Date?)] {
        var seen = Set<String>()
        func entry(_ model: String, _ w: QuotaWindow) -> (id: String, name: String, used: Double?, reset: Date?)? {
            guard w.usedPercent != nil, let slug = modelSlug(model), seen.insert(slug).inserted else { return nil }
            // O nome é o do modelo como o `/usage` e os coletores dos workers o publicam ("Fable"); sem o prefixo "Semanal · ", o slug.
            let shown = w.name.hasPrefix("Semanal · ") ? String(w.name.dropFirst("Semanal · ".count)).trimmingCharacters(in: .whitespaces) : ""
            return ("weekly_" + slug, shown.isEmpty ? slug : shown, w.usedPercent, w.resetsAt)
        }
        switch id {
        case .claude:
            return windows.compactMap { w in
                guard let raw = w.id?.lowercased() else { return nil }
                for prefix in ["weekly_model_", "seven_day_", "weekly_"] where raw.hasPrefix(prefix) {
                    let model = String(raw.dropFirst(prefix.count))
                    return ["all", "scoped", ""].contains(model) ? nil : entry(model, w)
                }
                return nil
            }
        case .codex:
            let buckets = Dictionary(grouping: windows.filter { ($0.id ?? "").contains(".") }) { String(($0.id ?? "").split(separator: ".").first ?? "") }
            return buckets.keys.sorted().compactMap { bucket in
                guard !bucket.lowercased().contains("review"), let rows = buckets[bucket] else { return nil }
                let pick = rows.first { $0.id?.hasSuffix(".secondary") == true } ?? rows.first { $0.id?.hasSuffix(".primary") == true }
                return pick.flatMap { entry(bucket, $0) }
            }
        default:
            return []
        }
    }

    /// Janelas da conta com ids canônicos (`session`, `weekly`, `credits`, `bonus`), para o widget rotular sem conhecer o provedor.
    /// Claude e Codex: as mesmas da barra (`QuotaBarPresentation`, sem janelas por modelo); Kiro: créditos e bônus;
    /// Antigravity: a primeira janela de cada duração (300 min = `session`, 10080 = `weekly`; outra duração mantém o id).
    static func windows(_ id: IndicatorID, _ windows: [QuotaWindow]) -> [(id: String, name: String, used: Double?, reset: Date?)] {
        switch id {
        case .claude:
            // A sessão do Claude é de 5 h por definição.
            let bar = QuotaBarPresentation(windows: windows)
            return [bar.primary.map { ("session", "Sessão", $0.usedPercent, $0.resetsAt) },
                    bar.secondary.map { ("weekly", "Semanal", $0.usedPercent, $0.resetsAt) }].compactMap { $0 }
        case .codex:
            // O id vem da duração informada; sem ela, a janela fica "primary"/"secondary", sem duração inventada.
            let bar = QuotaBarPresentation(windows: windows)
            return [(bar.primary, "primary", "Principal"), (bar.secondary, "secondary", "Secundária")].compactMap { w, id, name in
                guard let w else { return nil }
                switch w.durationMinutes {
                case 300: return ("session", "Sessão", w.usedPercent, w.resetsAt)
                case 10080: return ("weekly", "Semanal", w.usedPercent, w.resetsAt)
                default: return (id, name, w.usedPercent, w.resetsAt)
                }
            }
        case .kiro:
            return windows.filter { ["credits", "bonus"].contains($0.id ?? "") }.map { ($0.id ?? "", $0.name, $0.usedPercent, $0.resetsAt) }
        default:
            var seen = Set<String>()
            return windows.compactMap { w in
                let canonical = w.durationMinutes == 300 ? "session" : w.durationMinutes == 10080 ? "weekly" : (w.id ?? w.name)
                guard seen.insert(canonical).inserted else { return nil }
                return (canonical, w.name, w.usedPercent, w.resetsAt)
            }
        }
    }

    /// % do tempo com E/S e taxas, como o "Tempo ativo" do Monitor de Recursos; nil se o intervalo ou os contadores não servem.
    static func diskActivity(from a: DiskCounters, to b: DiskCounters, seconds: Double) -> (active: Double, read: Double, write: Double)? {
        guard seconds > 0, b.bytesRead >= a.bytesRead, b.bytesWritten >= a.bytesWritten, b.busyNanoseconds >= a.busyNanoseconds else { return nil }
        let active = min(100, (b.busyNanoseconds - a.busyNanoseconds) / (seconds * 1e9) * 100)
        return (active.rounded(), ((b.bytesRead - a.bytesRead) / seconds).rounded(), ((b.bytesWritten - a.bytesWritten) / seconds).rounded())
    }

    /// Contadores do disco interno (IOBlockStorageDriver cujo dispositivo é interno); sem essa marca, soma todos.
    static func diskCounters() -> DiskCounters? {
        var iterator: io_iterator_t = 0
        guard IOServiceGetMatchingServices(kIOMainPortDefault, IOServiceMatching("IOBlockStorageDriver"), &iterator) == KERN_SUCCESS else { return nil }
        defer { IOObjectRelease(iterator) }
        var internalDisk: DiskCounters?, all = DiskCounters(bytesRead: 0, bytesWritten: 0, busyNanoseconds: 0), found = false
        while case let service = IOIteratorNext(iterator), service != 0 {
            defer { IOObjectRelease(service) }
            guard let stats = IORegistryEntryCreateCFProperty(service, "Statistics" as CFString, kCFAllocatorDefault, 0)?.takeRetainedValue() as? [String: Any] else { continue }
            func value(_ key: String) -> Double { (stats[key] as? NSNumber)?.doubleValue ?? 0 }
            let counters = DiskCounters(bytesRead: value("Bytes (Read)"), bytesWritten: value("Bytes (Write)"),
                                        busyNanoseconds: value("Total Time (Read)") + value("Total Time (Write)"))
            found = true
            all.bytesRead += counters.bytesRead; all.bytesWritten += counters.bytesWritten; all.busyNanoseconds += counters.busyNanoseconds
            var parent: io_registry_entry_t = 0
            if internalDisk == nil, IORegistryEntryGetParentEntry(service, kIOServicePlane, &parent) == KERN_SUCCESS {
                defer { IOObjectRelease(parent) }
                let characteristics = IORegistryEntryCreateCFProperty(parent, "Protocol Characteristics" as CFString, kCFAllocatorDefault, 0)?.takeRetainedValue() as? [String: Any]
                if characteristics?["Physical Interconnect Location"] as? String == "Internal" { internalDisk = counters }
            }
        }
        return internalDisk ?? (found ? all : nil)
    }

    static func swapUsedBytes() -> Double? {
        var usage = xsw_usage(); var size = MemoryLayout<xsw_usage>.size
        guard sysctlbyname("vm.swapusage", &usage, &size, nil, 0) == 0 else { return nil }
        return Double(usage.xsu_used)
    }

    /// Ventoinhas pelo AppleSMC (F0Ac…), só leitura; Mac sem ventoinha devolve lista vazia.
    private func fans() -> [Double] {
        guard smcOpen else { return [] }
        return (0..<4).compactMap { smc.value("F\($0)Ac") }.filter { $0.isFinite && $0 >= 0 && $0 < 20000 }.map { $0.rounded() }
    }

    private static func computerName() -> String {
        (SCDynamicStoreCopyComputerName(nil, nil) as String?) ?? ProcessInfo.processInfo.hostName
    }

    /// Três processos com mais CPU (% do `ps`, em que 100% é um núcleo) e as sessões abertas dos clientes de IA, como no coletor dos workers.
    /// As sessões vêm do caminho do executável (`comm`, com o caminho inteiro e os espaços) e do subcomando; só processos do usuário atual.
    static func processes() -> (top: [[String: Any]], claude: ClaudeSessions?, others: OtherAISessions) {
        let top = run(["-Aceo", "pid=,pcpu=,rss=,comm="]).map(parseTop) ?? []
        guard let paths = run(["-Ao", "pid=,comm="]), let args = run(["-Ao", "pid=,args="]), let owners = run(["-Ao", "pid=,ppid=,uid="]) else {
            return (top, nil, OtherAISessions())
        }
        let list = joinProcesses(paths: paths, args: args, owners: owners)
        let others = AISessionClassifier.count(list, ownPID: getpid(), userID: getuid(), openFiles: AISessionClassifier.openFilePaths(of:))
        return (top, countClaude(list), others)
    }

    /// Une as saídas `pid= comm=` e `pid= args=` do `ps` pelo pid. Com `owners` (`pid= ppid= uid=`), preenche pai e dono e descarta o
    /// processo sem dono conhecido ou de outro usuário.
    static func joinProcesses(paths: String, args: String, owners: String? = nil) -> [ClaudeProcess] {
        func parse(_ output: String) -> [Int: String] {
            var map: [Int: String] = [:]
            for line in output.split(separator: "\n") {
                let trimmed = line.drop(while: { $0 == " " })
                guard let space = trimmed.firstIndex(of: " "), let pid = Int(trimmed[..<space]) else { continue }
                map[pid] = String(trimmed[trimmed.index(after: space)...].drop(while: { $0 == " " }))
            }
            return map
        }
        let argsByPid = parse(args)
        var ownersByPid: [Int: (ppid: Int32, uid: UInt32)] = [:]
        for (pid, rest) in parse(owners ?? "") {
            let fields = rest.split(separator: " ")
            if fields.count == 2, let ppid = Int32(fields[0]), let uid = UInt32(fields[1]) { ownersByPid[pid] = (ppid, uid) }
        }
        return parse(paths).compactMap { pid, path in
            guard let args = argsByPid[pid] else { return nil }
            var process = ClaudeProcess(path: path, args: args, pid: Int32(truncatingIfNeeded: pid))
            if owners != nil {
                guard let owner = ownersByPid[pid], owner.uid == getuid() else { return nil }
                process.ppid = owner.ppid; process.uid = owner.uid
            }
            return process
        }
    }

    /// Segundos desde o boot; nil se o relógio estiver antes do boot.
    static func uptimeSeconds(boot: Date, now: Date) -> Int? {
        let seconds = now.timeIntervalSince(boot)
        return seconds.isFinite && seconds >= 0 ? Int(seconds) : nil
    }

    /// `kern.boottime`; nil se a leitura falhar.
    static func bootTime() -> Date? {
        var value = timeval(); var size = MemoryLayout<timeval>.size
        guard sysctlbyname("kern.boottime", &value, &size, nil, 0) == 0, value.tv_sec > 0 else { return nil }
        return Date(timeIntervalSince1970: TimeInterval(value.tv_sec) + TimeInterval(value.tv_usec) / 1_000_000)
    }

    static func parseTop(_ output: String) -> [[String: Any]] {
        output.split(separator: "\n").compactMap { line -> (Int, Double, Double, String)? in
            let parts = line.split(separator: " ", maxSplits: 3, omittingEmptySubsequences: true)
            guard parts.count == 4, let pid = Int(parts[0]), let cpu = Double(parts[1].replacingOccurrences(of: ",", with: ".")), let rss = Double(parts[2]) else { return nil }
            return (pid, cpu, rss, String(parts[3]))
        }
        .sorted { $0.1 > $1.1 }.prefix(3)
        .map { ["pid": $0.0, "cpu": $0.1, "ram_mb": ($0.2 / 1024).rounded(), "nome": $0.3] }
    }

    /// Sessões do Claude pelo executável: CLI (`claude` fora de um `.app`, ou `/claude/versions/`) e Desktop (`claude.app` dentro de
    /// `Application Support/Claude/`). O invólucro `disclaimer` e o app principal não são sessão; o texto dos argumentos, um prompt
    /// inclusive, nunca conta. O processo `remote-control` (primeiro argumento) não conta, mas as sessões que ele abre sim.
    static func countClaude(_ processes: [ClaudeProcess]) -> ClaudeSessions {
        var sessions = ClaudeSessions(cli: 0, desktop: 0)
        for process in processes {
            let path = process.path
            let isDesktop = path.contains("/Application Support/Claude/") && path.hasSuffix("/claude.app/Contents/MacOS/claude")
            let isCLI = !path.contains(".app/") && (path.hasSuffix("/claude") || path == "claude" || path.contains("/claude/versions/"))
            guard isDesktop || isCLI, process.firstArgument != "remote-control" else { continue }
            if isDesktop { sessions.desktop += 1 } else { sessions.cli += 1 }
        }
        return sessions
    }

    private static func run(_ arguments: [String]) -> String? {
        let process = Process(); let pipe = Pipe()
        process.executableURL = URL(fileURLWithPath: "/bin/ps"); process.arguments = arguments
        process.standardOutput = pipe; process.standardError = FileHandle.nullDevice
        do { try process.run() } catch { return nil }
        let data = pipe.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        return process.terminationStatus == 0 ? String(data: data, encoding: .utf8) : nil
    }
}

/// Identidade de uma versão do arquivo: data de modificação (ns), tamanho e inode. Vem de `stat`, a cada chamada. A `URL.resourceValues`
/// guarda o valor lido na própria `URL` e só o descarta no giro do run loop; numa fila de fundo, sem run loop, a primeira data valeria
/// para sempre e a conta trocada no arquivo nunca seria relida.
struct FileStamp: Equatable {
    var seconds: Int, nanoseconds: Int, size: Int64, inode: UInt64
    init?(path: String) {
        var info = stat()
        guard stat(path, &info) == 0 else { return nil }
        seconds = info.st_mtimespec.tv_sec; nanoseconds = info.st_mtimespec.tv_nsec; size = info.st_size; inode = info.st_ino
    }
}

/// Conta do Claude pelo `~/.claude.json` (`oauthAccount.emailAddress`, senão `displayName`) e plano pelo `organizationType`.
/// O arquivo não guarda token; a leitura é limitada a 2 MB e só se repete quando a data de modificação muda.
final class ClaudeAccount: @unchecked Sendable {
    /// `label` é o e-mail mascarado (nunca inteiro) ou o `displayName`; `key` é a `chave` da conta (`AccountIdentity`).
    struct Value: Equatable { var label: String?; var plan: String?; var key: String? }
    private let url: URL
    private var cached: (stamp: FileStamp, value: Value?)?
    private let lock = NSLock()

    init(home: URL) { url = home.appendingPathComponent(".claude.json") }

    func read() -> Value? {
        lock.lock(); defer { lock.unlock() }
        guard let stamp = FileStamp(path: url.path) else { cached = nil; return nil }
        if let cached, cached.stamp == stamp { return cached.value }
        let value = (try? AIProviderIntegrations.bounded(url)).flatMap(Self.parse)
        cached = (stamp, value)
        return value
    }

    static func parse(_ data: Data) -> Value? {
        guard let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let account = object["oauthAccount"] as? [String: Any] else { return nil }
        func text(_ key: String) -> String? {
            (account[key] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines).nonEmptyLabel
        }
        let plans = ["claude_max": "Max", "claude_pro": "Pro", "claude_team": "Team", "claude_enterprise": "Enterprise"]
        let label = [text("emailAddress"), text("displayName")].compactMap { $0 }
            .compactMap { $0.contains("@") ? AccountIdentity.maskEmail($0) : $0 }.first
        let hasIdentity = text("accountUuid") != nil || text("emailAddress") != nil
        let key = hasIdentity ? AccountIdentity.key(accountUUID: text("accountUuid"), organizationUUID: text("organizationUuid"), email: text("emailAddress")) : nil
        let value = Value(label: label.map { String($0.prefix(80)) }, plan: text("organizationType").flatMap { plans[$0] }, key: key)
        return value.label == nil && value.plan == nil ? nil : value
    }

    /// Só a `chave` da conta logada (sem o UUID), para marcar a leitura do `/usage`. `nil` sem arquivo, ilegível ou sem identidade.
    static func currentKey(home: URL) -> String? {
        (try? AIProviderIntegrations.bounded(home.appendingPathComponent(".claude.json"))).flatMap(parse)?.key
    }
}

/// Identidade do login do app Claude Desktop (`~/Library/Application Support/Claude/config.json`): só `lastKnownAccountUuid` e
/// `lastActiveOrgUuid`. Nenhum outro dado do arquivo, nem outro arquivo do app, é lido ou guardado. Leitura limitada a 2 MB e
/// repetida só quando a data de modificação muda. Devolve a `chave` da conta.
final class ClaudeDesktopAccount: @unchecked Sendable {
    private let url: URL
    private var cached: (stamp: FileStamp, key: String?)?
    private let lock = NSLock()

    init(home: URL) { url = home.appendingPathComponent("Library/Application Support/Claude/config.json") }

    func read() -> String? {
        lock.lock(); defer { lock.unlock() }
        guard let stamp = FileStamp(path: url.path) else { cached = nil; return nil }
        if let cached, cached.stamp == stamp { return cached.key }
        let key = (try? AIProviderIntegrations.bounded(url)).flatMap(Self.parse)
        cached = (stamp, key)
        return key
    }

    static func parse(_ data: Data) -> String? {
        guard let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return nil }
        func text(_ key: String) -> String? {
            (object[key] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines).nonEmptyLabel
        }
        guard let account = text("lastKnownAccountUuid") else { return nil }
        return AccountIdentity.key(accountUUID: account, organizationUUID: text("lastActiveOrgUuid"))
    }
}

private extension String {
    var nonEmptyLabel: String? { isEmpty ? nil : self }
}

struct ClaudeSessions: Equatable {
    var cli: Int
    var desktop: Int
    var total: Int { cli + desktop }
}
