import Foundation
import WorkersTelemetry
import Darwin
import CoreFoundation

// Usage parsing adapted from Codenotch (MIT); see THIRD_PARTY_NOTICES.md.
enum AIReadError: Error {
    case unavailable, malformed, timedOut, excessiveOutput, rateLimited, authentication
    var message: String {
        switch self {
        case .unavailable: return "Fonte local indisponível"
        case .malformed: return "Fonte sem cotas reconhecidas"
        case .timedOut: return "Tempo limite da consulta excedido"
        case .excessiveOutput: return "Consulta excedeu o limite de saída"
        case .rateLimited: return "Provedor limitou consultas; aguardando"
        case .authentication: return "Sessão da CLI indisponível"
        }
    }
}

actor AIProviders {
    typealias Fetch = @Sendable (IndicatorID, Date) throws -> IndicatorReading
    private let fetch: Fetch
    private var failures: [IndicatorID: Int] = [:]
    private var retryAfter: [IndicatorID: Date] = [:]
    private var refreshing: Set<IndicatorID> = []
    private let stateURL: URL?
    private struct PollState: Codable {
        var failures: [String: Int]
        var retryAfter: [String: Date]
    }

    init(fetch: Fetch? = nil, stateDirectory: URL? = nil) {
        self.fetch = fetch ?? { id, now in try AISources.fetch(id, now) }
        let directory = stateDirectory ?? (fetch == nil ? FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first?.appendingPathComponent("NexoBar") : nil)
        stateURL = directory?.appendingPathComponent("ai-poll-state.json")
        if let stateURL, let bytes = try? AIProviderIntegrations.bounded(stateURL), let saved = try? JSONDecoder().decode(PollState.self, from: bytes) {
            for (key, count) in saved.failures { if let id = IndicatorID(rawValue: key) { failures[id] = count } }
            for (key, until) in saved.retryAfter { if let id = IndicatorID(rawValue: key) { retryAfter[id] = until } }
        }
    }
    func refresh() async -> [IndicatorReading] { await refresh(ids: IndicatorID.ai) }
    func refresh(ids: [IndicatorID]) async -> [IndicatorReading] { await refresh(ids: ids, at: Date()) }
    func refresh(at now: Date) async -> [IndicatorReading] { await refresh(ids: IndicatorID.ai, at: now) }
    func refresh(ids: [IndicatorID], at now: Date) async -> [IndicatorReading] {
        await withTaskGroup(of: (Int, IndicatorReading).self) { group in
            for (index, id) in ids.enumerated() { group.addTask { (index, await self.refresh(id: id, at: now)) } }
            var result: [(Int, IndicatorReading)] = []
            for await item in group { result.append(item) }
            return result.sorted { $0.0 < $1.0 }.map(\.1)
        }
    }
    func refresh(id: IndicatorID) async -> IndicatorReading { await refresh(id: id, at: Date()) }
    func refresh(id: IndicatorID, at now: Date) async -> IndicatorReading {
        guard id.isAI else { return .unavailable(id, "Indicador não é um provedor") }
        guard !refreshing.contains(id) else { return .unavailable(id, "Consulta em andamento") }
        // Claude has a five-minute polling cadence and explicit manual retries.
        // Do not let an old receipt-era pause mask a corrected folder/session.
        if id != .claude, let until = retryAfter[id], until > now {
            return failed(id, message: "Consultas em pausa até \(until.formatted(date: .omitted, time: .shortened))")
        }
        refreshing.insert(id)
        defer { refreshing.remove(id) }
        do {
            let operation = fetch
            let reading = try await Task.detached(priority: .utility) { try operation(id, now) }.value
            failures[id] = 0; retryAfter[id] = nil
            save()
            return reading
        } catch {
            if let known = error as? CLIWorkingDirectoryError { return failed(id, message: known.localizedDescription) }
            if let known = error as? ClaudePTYError { return failed(id, message: known.message) }
            let resolved: AIReadError
            switch error {
            case let known as AIReadError: resolved = known
            case UsageProviderError.needsAuth, UsageProviderError.credentialExpired: resolved = .authentication
            case UsageProviderError.rateLimited: resolved = .rateLimited
            default: resolved = .unavailable
            }
            if id == .claude {
                failures[id] = nil; retryAfter[id] = nil
                save()
                return failed(id, message: resolved.message)
            }
            let count = min((failures[id] ?? 0) + 1, 10)
            failures[id] = count
            let delay: TimeInterval = id == .kiro && count >= 3 ? 1800 :
                resolved == .rateLimited ? 900 : min(1800, 60 * pow(2, Double(count - 1)))
            retryAfter[id] = now.addingTimeInterval(delay)
            save()
            return failed(id, message: resolved.message)
        }
    }
    private func failed(_ id: IndicatorID, message: String) -> IndicatorReading {
        .unavailable(id, message)
    }

    private func save() {
        guard let stateURL else { return }
        let state = PollState(failures: Dictionary(uniqueKeysWithValues: failures.map { ($0.key.rawValue, $0.value) }),
                              retryAfter: Dictionary(uniqueKeysWithValues: retryAfter.map { ($0.key.rawValue, $0.value) }))
        guard let bytes = try? JSONEncoder().encode(state) else { return }
        try? FileManager.default.createDirectory(at: stateURL.deletingLastPathComponent(), withIntermediateDirectories: true)
        try? bytes.write(to: stateURL, options: .atomic)
        try? FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: stateURL.path)
    }
}

enum AISources {
    static func fetch(_ id: IndicatorID, _ now: Date) throws -> IndicatorReading {
        var result = try AIProviderIntegrations.read(id, now: now)
        result.activity = AIActivity.read(id, now: now)
        return result
    }
}

enum AIUsageParser {
    static func number(_ value: Any?) -> Double? {
        guard let n = value as? NSNumber, CFGetTypeID(n) != CFBooleanGetTypeID() else { return nil }
        let result = n.doubleValue
        return result.isFinite && result >= 0 ? result : nil
    }
    static func date(_ value: Any?) -> Date? {
        if let seconds = number(value), (1_000_000_000...4_102_444_800).contains(seconds) {
            return Date(timeIntervalSince1970: seconds)
        }
        guard let text = value as? String else { return nil }
        let iso = ISO8601DateFormatter()
        if let value = iso.date(from: text) { return value }
        iso.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return iso.date(from: text)
    }
    static func reading(_ id: IndicatorID, windows: [QuotaWindow], headline: Double?, now: Date, source: String) throws -> IndicatorReading {
        guard !windows.isEmpty else { throw AIReadError.malformed }
        return IndicatorReading(id: id, value: headline.map(IndicatorReading.percent) ?? "—", detail: source,
                                sampledAt: now, windows: windows)
    }
    static func codex(_ text: String, now: Date) throws -> IndicatorReading {
        let lines = text.split(separator: "\n")
        for line in lines {
            guard let obj = try? JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any],
                  (obj["id"] as? Int) == 2 else { continue }
            if let error = obj["error"] as? [String: Any] {
                let code = error["code"] as? Int
                let message = (error["message"] as? String ?? "").lowercased()
                if code == 429 || message.contains("rate limit") || message.contains("too many") { throw AIReadError.rateLimited }
                if message.contains("auth") || message.contains("login") || code == 401 { throw AIReadError.authentication }
                throw AIReadError.malformed
            }
            guard let result = obj["result"] as? [String: Any] else { throw AIReadError.malformed }
            var windows: [QuotaWindow] = []
            // Use the account's main limits, never concatenate model-specific Spark quotas.
            let map = result["rateLimitsByLimitId"] as? [String: Any]
            let limits = (map?["codex"] as? [String: Any]) ?? (result["rateLimits"] as? [String: Any])
            guard limits != nil else { throw AIReadError.malformed }
            if let limitID = limits?["limitId"] as? String, limitID != "codex" { throw AIReadError.malformed }
            for (key, name) in [("primary", "Principal"), ("secondary", "Secundária")] {
                guard let entry = limits?[key] as? [String: Any], let used = number(entry["usedPercent"]) else { continue }
                let duration = number(entry["windowDurationMins"])
                windows.append(QuotaWindow(name: duration == 10080 ? "Semanal" : name, usedPercent: used, resetsAt: date(entry["resetsAt"]),
                                           detail: duration.map { "Janela de \(String(format: "%.0f", $0)) minutos" } ?? "", id: key, durationMinutes: duration))
            }
            for bucket in (map?.keys.sorted() ?? []) where bucket != "codex" {
                guard let entry = map?[bucket] as? [String: Any] else { continue }
                for key in ["primary", "secondary"] {
                    guard let row = entry[key] as? [String: Any], let used = number(row["usedPercent"]) else { continue }
                    windows.append(QuotaWindow(name: "\(bucket) · \(key == "primary" ? "Principal" : "Secundária")", usedPercent: used,
                                               resetsAt: date(row["resetsAt"]), id: "\(bucket).\(key)", durationMinutes: number(row["windowDurationMins"])))
                }
            }
            var parsed = try reading(.codex, windows: windows, headline: number((limits?["primary"] as? [String: Any])?["usedPercent"]), now: now, source: "Codex CLI · limite utilizado da conta")
            // `planType` vem na mesma resposta de limites, quando a versão do app-server o publica.
            parsed.plan = (limits?["planType"] as? String).flatMap(codexPlan)
            return parsed
        }
        throw AIReadError.malformed
    }
    static func codexPlan(_ raw: String) -> String? {
        let value = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !value.isEmpty, value.count <= 30, value.lowercased() != "unknown" else { return nil }
        // Os nomes do próprio Codex: prolite = Pro 100, pro = Pro 200, promax = Pro 500.
        if let name = WorkerReading.Account.codexPlanName(value) { return name }
        return value.prefix(1).uppercased() + value.dropFirst()
    }
    /// Nome do modelo de um `weekly_scoped` do cache: `scope.model.display_name`, senão `scope_key`; vazio ou longo demais é sem modelo.
    static func scopedModel(_ entry: [String: Any]) -> String? {
        let scope = entry["scope"] as? [String: Any]
        let name = ((scope?["model"] as? [String: Any])?["display_name"] as? String) ?? (entry["scope_key"] as? String)
        guard let trimmed = name?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty, trimmed.count <= 60,
              !trimmed.contains(where: \.isNewline) else { return nil }
        return trimmed
    }
    static func claude(_ data: Data, capturedAt: Date, now: Date) throws -> IndicatorReading {
        guard let obj = try JSONSerialization.jsonObject(with: data) as? [String: Any] else { throw AIReadError.malformed }
        func canonical(_ kind: String) -> String {
            switch kind { case "five_hour", "session": return "session"; case "seven_day", "weekly_all", "weekly": return "weekly_all"; case "seven_day_opus", "weekly_opus": return "weekly_opus"; default: return kind }
        }
        func label(_ kind: String) -> String {
            switch canonical(kind) { case "session": return "Sessão"; case "weekly_all": return "Semanal"; case "weekly_opus": return "Opus"; case "seven_day_sonnet", "weekly_sonnet": return "Sonnet"; case "weekly_scoped": return "Semanal por modelo"; default: return kind.replacingOccurrences(of: "_", with: " ").capitalized }
        }
        func duration(_ kind: String) -> Double? {
            switch canonical(kind) { case "session": return 300; case "weekly_all", "weekly_opus", "weekly_scoped", "seven_day_sonnet", "weekly_sonnet": return 10080; default: return nil }
        }
        var windows: [QuotaWindow] = []
        var seen = Set<String>()
        for entry in obj["limits"] as? [[String: Any]] ?? [] {
            guard let kind = entry["kind"] as? String, !kind.isEmpty, kind.count <= 100, let used = number(entry["percent"]) else { continue }
            // Limite semanal de um modelo: o cache o traz como `weekly_scoped` com o modelo em `scope.model.display_name` (ou
            // `scope_key`). Vira a mesma janela que o `/usage` gera (`weekly_model_<modelo>`, "Semanal · <Modelo>"); modelos
            // diferentes entram todos. Sem modelo, fica como `weekly_scoped` (um só), que o widget não mostra.
            if kind == "weekly_scoped", let model = scopedModel(entry), let slug = MacTelemetry.modelSlug(model) {
                let id = "weekly_model_" + slug
                guard seen.insert(id).inserted else { continue }
                windows.append(QuotaWindow(name: "Semanal · " + model, usedPercent: used, resetsAt: date(entry["resets_at"]), id: id, durationMinutes: 10080))
                continue
            }
            guard seen.insert(canonical(kind)).inserted else { continue }
            windows.append(QuotaWindow(name: label(kind), usedPercent: used, resetsAt: date(entry["resets_at"]), id: kind, durationMinutes: duration(kind)))
        }
        let legacy = ["five_hour", "seven_day", "seven_day_sonnet", "seven_day_opus"] + obj.keys.filter { $0.hasPrefix("seven_day_") && !["seven_day_sonnet", "seven_day_opus"].contains($0) }.sorted()
        for key in legacy {
            guard let window = obj[key] as? [String: Any], let used = number(window["utilization"]), seen.insert(canonical(key)).inserted else { continue }
            windows.append(QuotaWindow(name: label(key), usedPercent: used, resetsAt: date(window["resets_at"]), id: key, durationMinutes: duration(key)))
        }
        windows.sort { ($0.id.map(canonical) == "session" ? 0 : 1) < ($1.id.map(canonical) == "session" ? 0 : 1) }
        let headline = windows.first { $0.id.map(canonical) == "session" }?.usedPercent
        var reading = try reading(.claude, windows: windows, headline: headline, now: capturedAt, source: "Cache passivo Claude Desktop · atualização depende do cliente Claude")
        let age = now.timeIntervalSince(capturedAt)
        reading.isStale = age < 0 || age >= ClaudeUsageCache.maximumAge
        if reading.isStale { reading.detail += " · leitura antiga" }
        return reading
    }
    static func kiro(_ raw: String, now: Date) throws -> IndicatorReading {
        let text = raw.replacingOccurrences(of: "\u{001B}\\[[0-9;:?]*[ -/]*[@-~]|\u{001B}\\][^\u{0007}\u{001B}]*(?:\u{0007}|\u{001B}\\\\)", with: "", options: .regularExpression)
        let lower = text.lowercased(with: Locale(identifier: "en_US_POSIX"))
        if ["not logged in", "login required", "oauth error", "kiro-cli login", "failed to initialize auth"].contains(where: lower.contains) { throw AIReadError.authentication }
        if lower.contains("rate limit") || lower.contains("too many requests") { throw AIReadError.rateLimited }
        let percent = captures(text, pattern: #"[█░▒▓▰▱━─]+\s*(\d+(?:\.\d+)?)%"#).first.flatMap(Double.init)
        let pair = captures(text, pattern: #"\((\d+(?:\.\d+)?)\s+of\s+(\d+(?:\.\d+)?)\s+covered"#).compactMap(Double.init)
        let used = percent ?? (pair.count == 2 && pair[1] > 0 ? pair[0] / pair[1] * 100 : nil)
        guard let used, used.isFinite, used >= 0 else { throw AIReadError.malformed }
        let stamp = captures(text, pattern: #"(?i)resets on (\d{4}-\d{2}-\d{2}|\d{1,2}/\d{1,2})"#).first
        var reset: Date?
        if let stamp {
            var calendar = Calendar(identifier: .gregorian)
            calendar.timeZone = TimeZone(secondsFromGMT: 0)!
            let parts = stamp.split(separator: stamp.contains("-") ? "-" : "/").compactMap { Int($0) }
            let year = calendar.component(.year, from: now)
            if parts.count == 3 { reset = civilDate(year: parts[0], month: parts[1], day: parts[2], calendar: calendar) }
            if parts.count == 2 {
                reset = civilDate(year: year, month: parts[0], day: parts[1], calendar: calendar)
                if let date = reset, date < calendar.startOfDay(for: now) { reset = civilDate(year: year + 1, month: parts[0], day: parts[1], calendar: calendar) }
            }
        }
        var windows = [QuotaWindow(name: "Créditos", usedPercent: used, resetsAt: reset,
                                   detail: pair.count == 2 ? "\(pair[0]) de \(pair[1]) créditos utilizados" : "Percentual informado pela CLI",
                                   id: "credits", durationMinutes: AIProviderIntegrations.monthlyMinutes(reset), used: pair.count == 2 && pair[1] > 0 ? pair[0] : nil, limit: pair.count == 2 && pair[1] > 0 ? pair[1] : nil, unit: "créditos")]
        let bonus = captures(text, pattern: #"Bonus credits:\s*(\d+(?:\.\d+)?)/(\d+(?:\.\d+)?)"#).compactMap(Double.init)
        if bonus.count == 2, bonus[1] > 0 {
            let days = captures(text, pattern: #"expires in (\d+) days?"#).first.flatMap(Int.init)
            windows.append(QuotaWindow(name: "Bônus", usedPercent: bonus[0] / bonus[1] * 100,
                                       resetsAt: days.flatMap { calendarDate($0, now: now) }, detail: "\(bonus[0]) de \(bonus[1]) créditos utilizados", id: "bonus", used: bonus[0], limit: bonus[1], unit: "créditos"))
        }
        return try reading(.kiro, windows: windows, headline: used, now: now, source: "Kiro CLI /usage · créditos utilizados")
    }
    /// Parses the `_kiro/account/getUsage` response (id 2) from `kiro-cli acp --agent-engine v3`.
    static func kiroACP(_ text: String, now: Date) throws -> IndicatorReading {
        for line in text.split(separator: "\n") {
            guard let obj = try? JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any],
                  obj["method"] == nil, (obj["id"] as? Int) == 2 else { continue }
            func classify(_ message: String) -> AIReadError? {
                let lower = message.lowercased(with: Locale(identifier: "en_US_POSIX"))
                if ["rate limit", "throttl", "too many"].contains(where: lower.contains) { return .rateLimited }
                if ["not logged", "login", "auth"].contains(where: lower.contains) { return .authentication }
                return nil
            }
            if let error = obj["error"] as? [String: Any] {
                // An older CLI without the method (-32601) stays malformed, so the v2 fallback runs.
                throw classify(error["message"] as? String ?? "") ?? .malformed
            }
            guard let result = obj["result"] as? [String: Any] else { throw AIReadError.malformed }
            guard (result["success"] as? Bool) == true else {
                throw classify(result["message"] as? String ?? "") ?? .unavailable
            }
            // "Your plan is managed by admin" answers success without data: no quota, never zero.
            guard let data = result["data"] as? [String: Any] else { throw AIReadError.unavailable }
            let breakdowns = data["usageBreakdowns"] as? [[String: Any]] ?? []
            guard let credit = breakdowns.first(where: { ($0["resourceType"] as? String) == "CREDIT" }) ?? (breakdowns.count == 1 ? breakdowns[0] : nil),
                  let used = number(credit["used"]) else { throw AIReadError.malformed }
            // The CLI truncates `percentage`; recompute it, and only for a real limit.
            let limit = (credit["hasLimit"] as? Bool) == true ? number(credit["limit"]).flatMap { $0 > 0 ? $0 : nil } : nil
            let percent = limit.map { used / $0 * 100 }
            var reset: Date?
            if let stamp = data["billingCycleReset"] as? String, stamp.range(of: #"^\d{4}-\d{2}-\d{2}$"#, options: .regularExpression) != nil {
                var calendar = Calendar(identifier: .gregorian)
                calendar.timeZone = TimeZone(secondsFromGMT: 0)!
                let parts = stamp.split(separator: "-").compactMap { Int($0) }
                reset = civilDate(year: parts[0], month: parts[1], day: parts[2], calendar: calendar)
            }
            let plan = (data["planName"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)
            let planLabel = plan.flatMap { $0.isEmpty || $0 == "Unknown" ? nil : String($0.prefix(40)) }
            var windows = [QuotaWindow(name: "Créditos", usedPercent: percent, resetsAt: reset,
                                       detail: limit.map { "\(used) de \($0) créditos utilizados" } ?? "\(used) créditos utilizados, sem limite informado",
                                       id: "credits", durationMinutes: AIProviderIntegrations.monthlyMinutes(reset),
                                       used: used, limit: limit, unit: "créditos")]
            for bonus in data["bonusCredits"] as? [[String: Any]] ?? [] {
                guard let spent = number(bonus["used"]), let total = number(bonus["total"]), total > 0 else { continue }
                let days = number(bonus["daysUntilExpiry"]).map { Int($0) }
                windows.append(QuotaWindow(name: "Bônus", usedPercent: spent / total * 100,
                                           resetsAt: days.flatMap { calendarDate($0, now: now) }, detail: "\(spent) de \(total) créditos utilizados",
                                           id: "bonus", used: spent, limit: total, unit: "créditos"))
                break
            }
            let source = "Kiro CLI v3" + (planLabel.map { " · \($0)" } ?? "") + " · créditos utilizados"
            var parsed = try reading(.kiro, windows: windows, headline: percent, now: now, source: source)
            parsed.plan = planLabel
            return parsed
        }
        throw AIReadError.malformed
    }
    private static func calendarDate(_ days: Int, now: Date) -> Date? { Calendar(identifier: .gregorian).date(byAdding: .day, value: days, to: now) }
    private static func civilDate(year: Int, month: Int, day: Int, calendar: Calendar) -> Date? {
        guard let result = calendar.date(from: DateComponents(year: year, month: month, day: day)),
              calendar.component(.month, from: result) == month, calendar.component(.day, from: result) == day else { return nil }
        return result
    }
    static func captures(_ text: String, pattern: String) -> [String] {
        guard let regex = try? NSRegularExpression(pattern: pattern),
              let match = regex.firstMatch(in: text, range: NSRange(text.startIndex..., in: text)) else { return [] }
        return (1..<match.numberOfRanges).compactMap { Range(match.range(at: $0), in: text).map { String(text[$0]) } }
    }
}

// Spawn into an owned process group atomically, so timeouts also reap CLI children.
// Stdout/stderr are drained nonblocking and bounded; no CLI output is logged or persisted.
enum UsageCommand {
    static let maximumOutput = 512 * 1024
    private static let processLock = NSLock()
    private static var groups: Set<pid_t> = []
    private static var shuttingDown = false
    static var runningProcessCount: Int { processLock.lock(); defer { processLock.unlock() }; return groups.count }
    static func terminateOwnedProcesses(finalShutdown: Bool = true) {
        processLock.lock(); defer { processLock.unlock() }
        if finalShutdown { shuttingDown = true }
        for pid in groups { kill(-pid, SIGKILL) }
    }
    static func register(_ pid: pid_t) -> Bool {
        processLock.lock(); defer { processLock.unlock() }
        guard !shuttingDown else { return false }
        groups.insert(pid); return true
    }
    static func unregister(_ pid: pid_t) {
        processLock.lock(); defer { processLock.unlock() }
        groups.remove(pid)
    }
    static func locate(_ name: String) -> URL? {
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        let dirs = [home + "/.local/bin", "/opt/homebrew/bin", "/usr/local/bin", "/Applications/Codex.app/Contents/Resources"] +
            (ProcessInfo.processInfo.environment["PATH"] ?? "").split(separator: ":").map(String.init)
        for directory in dirs where directory.hasPrefix("/") {
            let url = URL(fileURLWithPath: directory).appendingPathComponent(name)
            var isDirectory: ObjCBool = false
            if FileManager.default.fileExists(atPath: url.path, isDirectory: &isDirectory), !isDirectory.boolValue,
               FileManager.default.isExecutableFile(atPath: url.path) { return url }
        }
        return nil
    }
    static func run(_ command: AISessionPolicy.Command, binary: URL, workingDirectory: URL? = nil) throws -> String {
        try run(binary: binary, arguments: command.arguments, input: command.input, rpc: command.rpc,
                rpcFollowUp: command.rpcFollowUp, timeout: command.timeout, workingDirectory: workingDirectory)
    }
    static func run(binary: URL, arguments: [String], input: String = "", rpc: Bool = false, rpcFollowUp: String = "",
                    timeout: TimeInterval = 20, workingDirectory: URL? = nil) throws -> String {
        let scratch = FileManager.default.temporaryDirectory.appendingPathComponent("NexoBar/usage", isDirectory: true)
        try FileManager.default.createDirectory(at: scratch, withIntermediateDirectories: true)
        var out: [Int32] = [0, 0], err: [Int32] = [0, 0], stdin: [Int32] = [0, 0]
        guard pipe(&out) == 0 else { throw AIReadError.unavailable }
        guard pipe(&err) == 0 else { close(out[0]); close(out[1]); throw AIReadError.unavailable }
        guard pipe(&stdin) == 0 else { out.forEach { close($0) }; err.forEach { close($0) }; throw AIReadError.unavailable }
        defer { (out + err + stdin).forEach { close($0) } }
        var actions: posix_spawn_file_actions_t?
        var attr: posix_spawnattr_t?
        posix_spawn_file_actions_init(&actions); posix_spawnattr_init(&attr)
        defer { posix_spawn_file_actions_destroy(&actions); posix_spawnattr_destroy(&attr) }
        for (source, destination) in [(stdin[0], STDIN_FILENO), (out[1], STDOUT_FILENO), (err[1], STDERR_FILENO)] {
            posix_spawn_file_actions_adddup2(&actions, source, destination)
        }
        for fd in out + err + stdin { posix_spawn_file_actions_addclose(&actions, fd) }
        posix_spawn_file_actions_addchdir_np(&actions, (workingDirectory ?? scratch).path)
        posix_spawnattr_setflags(&attr, Int16(POSIX_SPAWN_SETPGROUP))
        posix_spawnattr_setpgroup(&attr, 0)
        var env = ProcessInfo.processInfo.environment
        env = AISessionPolicy.nonInteractiveEnvironment(env)
        let argv = ([binary.path] + arguments).map { strdup($0) } + [nil]
        let envp = env.map { strdup("\($0.key)=\($0.value)") } + [nil]
        defer { argv.forEach { free($0) }; envp.forEach { free($0) } }
        var pid: pid_t = 0
        let result = argv.withUnsafeBufferPointer { a in envp.withUnsafeBufferPointer { e in
            posix_spawn(&pid, binary.path, &actions, &attr, a.baseAddress!, e.baseAddress!)
        } }
        guard result == 0 else { throw AIReadError.unavailable }
        close(out[1]); out[1] = -1; close(err[1]); err[1] = -1; close(stdin[0]); stdin[0] = -1
        for fd in [out[0], err[0]] { _ = fcntl(fd, F_SETFL, fcntl(fd, F_GETFL) | O_NONBLOCK) }
        var reaped = false
        defer {
            kill(-pid, SIGKILL)
            if !reaped { kill(pid, SIGKILL); var status: Int32 = 0; while waitpid(pid, &status, 0) == -1 && errno == EINTR {} }
            unregister(pid)
        }
        guard register(pid) else { throw AIReadError.unavailable }
        func send(_ text: String) throws {
            let data = Array(text.utf8)
            // macOS prevents SIGPIPE from terminating the GUI if the CLI closes stdin.
            _ = fcntl(stdin[1], F_SETNOSIGPIPE, 1)
            let count = data.withUnsafeBytes { Darwin.write(stdin[1], $0.baseAddress, $0.count) }
            guard count == data.count else { throw AIReadError.unavailable }
        }
        if !input.isEmpty { try send(input) }
        if !rpc { close(stdin[1]); stdin[1] = -1 }
        let started = ProcessInfo.processInfo.systemUptime
        var stdout = Data(), stderr = Data(), sentRequest = false, status: Int32 = 0
        var buffer = [UInt8](repeating: 0, count: 16384)
        while ProcessInfo.processInfo.systemUptime - started < timeout {
            for (fd, stream) in [(out[0], 0), (err[0], 1)] {
                while true {
                    let count = Darwin.read(fd, &buffer, buffer.count)
                    if count <= 0 { break }
                    guard stdout.count + stderr.count + count <= maximumOutput else { throw AIReadError.excessiveOutput }
                    if stream == 0 { stdout.append(contentsOf: buffer.prefix(count)) } else { stderr.append(contentsOf: buffer.prefix(count)) }
                }
            }
            if rpc {
                let lines = String(decoding: stdout, as: UTF8.self).split(separator: "\n")
                for line in lines {
                    // Bidirectional peers may send their own requests; only responses carry no method.
                    guard let object = try? JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any],
                          object["method"] == nil, object["result"] != nil || object["error"] != nil else { continue }
                    if (object["id"] as? Int) == 1, !sentRequest {
                        guard object["error"] == nil else { throw AIReadError.malformed }
                        try send(rpcFollowUp)
                        sentRequest = true
                    }
                    if (object["id"] as? Int) == 2 { return String(decoding: stdout, as: UTF8.self) }
                }
            }
            let exit = waitpid(pid, &status, WNOHANG)
            if exit == pid {
                // The next drain sees any final bytes written immediately before exit.
                reaped = true
                for (fd, stream) in [(out[0], 0), (err[0], 1)] {
                    while true {
                        let count = Darwin.read(fd, &buffer, buffer.count)
                        if count <= 0 { break }
                        guard stdout.count + stderr.count + count <= maximumOutput else { throw AIReadError.excessiveOutput }
                        if stream == 0 { stdout.append(contentsOf: buffer.prefix(count)) } else { stderr.append(contentsOf: buffer.prefix(count)) }
                    }
                }
                let combined = String(decoding: stdout, as: UTF8.self) + "\n" + String(decoding: stderr, as: UTF8.self)
                if status != 0 {
                    let lower = combined.lowercased()
                    if lower.contains("rate limit") || lower.contains("too many requests") { throw AIReadError.rateLimited }
                    if lower.contains("auth") || lower.contains("login") { throw AIReadError.authentication }
                    throw AIReadError.unavailable
                }
                return combined
            }
            if exit < 0 && errno != EINTR { throw AIReadError.unavailable }
            usleep(20_000)
        }
        throw AIReadError.timedOut
    }
}

enum ClaudeUsageCache {
    static let maximumAge: TimeInterval = 1800
}
