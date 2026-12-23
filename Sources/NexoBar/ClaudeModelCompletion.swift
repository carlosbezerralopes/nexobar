import Foundation

/// Última leitura boa do `/usage` que trouxe janela de modelo, por conta. Só em memória.
final class ClaudeModelMemory: @unchecked Sendable {
    static let shared = ClaudeModelMemory()
    struct Entry { var accountUUID: String; var windows: [QuotaWindow]; var at: Date }
    private let lock = NSLock()
    private var entry: Entry?
    func store(_ value: Entry?) { lock.lock(); entry = value; lock.unlock() }
    func load() -> Entry? { lock.lock(); defer { lock.unlock() }; return entry }
}

/// Quando o Claude Code não consegue renovar os dados, a tela do `/usage` traz só a cota geral e o limite do modelo some. Esta etapa
/// completa a leitura com as janelas de modelo do `cachedUsageUtilization` de `~/.claude.json` ou, sem ele, da última leitura boa do
/// app. Só vale para a mesma conta (`accountUuid`), com a renovação do modelo igual à da semanal (2 min), ainda no futuro, e dado de
/// até 6 h. A cota geral, a sessão e o `lido` nunca mudam; nada é inventado.
enum ClaudeModelCompletion {
    static let maximumAge: TimeInterval = 6 * 3600
    static let resetTolerance: TimeInterval = 120

    static func complete(_ reading: IndicatorReading, now: Date, home: URL, memory: ClaudeModelMemory) -> IndicatorReading {
        let own = reading.windows.filter(isModel)
        let file = readFile(home: home, now: now)
        if !own.isEmpty {
            if let uuid = file?.accountUUID { memory.store(.init(accountUUID: uuid, windows: own, at: now)) }
            return reading
        }
        guard let weekly = reading.windows.first(where: { $0.id == "weekly_all" })?.resetsAt, weekly > now else { return reading }
        func usable(_ windows: [QuotaWindow]) -> [QuotaWindow] {
            windows.filter { w in
                guard isModel(w), w.usedPercent != nil, let reset = w.resetsAt else { return false }
                return reset > now && abs(reset.timeIntervalSince(weekly)) <= resetTolerance
            }
        }
        var found: [QuotaWindow] = []
        if let file, let cache = file.cache, cache.accountUUID == file.accountUUID {
            found = usable(cache.windows)
        }
        if found.isEmpty, let uuid = file?.accountUUID, let last = memory.load(), last.accountUUID == uuid,
           last.at <= now.addingTimeInterval(60), now.timeIntervalSince(last.at) <= maximumAge {
            found = usable(last.windows)
        }
        guard !found.isEmpty else { return reading }
        var result = reading
        result.windows += found
        return result
    }

    private static func isModel(_ window: QuotaWindow) -> Bool { !MacTelemetry.modelWindows(.claude, [window]).isEmpty }

    private struct FileData {
        var accountUUID: String
        var cache: (accountUUID: String, windows: [QuotaWindow])?
    }

    /// Só `oauthAccount.accountUuid` e `cachedUsageUtilization` (`fetchedAtMs`, `accountUuid`, `utilization.limits`), lidos pelo mesmo
    /// leitor limitado dos outros arquivos. Ausente, ilegível, grande demais ou sem o campo: `nil`. Nada é registrado.
    private static func readFile(home: URL, now: Date) -> FileData? {
        guard let data = try? AIProviderIntegrations.bounded(home.appendingPathComponent(".claude.json")),
              let root = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              let uuid = nonEmpty((root["oauthAccount"] as? [String: Any])?["accountUuid"]) else { return nil }
        var result = FileData(accountUUID: uuid, cache: nil)
        if let cache = root["cachedUsageUtilization"] as? [String: Any],
           let cacheUUID = nonEmpty(cache["accountUuid"]),
           let fetched = AIUsageParser.number(cache["fetchedAtMs"]).map({ Date(timeIntervalSince1970: $0 / 1000) }),
           fetched <= now.addingTimeInterval(60), now.timeIntervalSince(fetched) <= maximumAge,
           let limits = (cache["utilization"] as? [String: Any])?["limits"],
           let json = try? JSONSerialization.data(withJSONObject: ["limits": limits]),
           let reading = try? AIUsageParser.claude(json, capturedAt: fetched) {
            result.cache = (cacheUUID, reading.windows)
        }
        return result
    }

    private static func nonEmpty(_ value: Any?) -> String? {
        guard let text = (value as? String)?.trimmingCharacters(in: .whitespacesAndNewlines), !text.isEmpty, text.count <= 100 else { return nil }
        return text
    }
}
