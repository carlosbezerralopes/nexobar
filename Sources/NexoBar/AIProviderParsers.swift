// Adapted from Codenotch MIT, revision 1a33306a; see THIRD_PARTY_NOTICES.md.
import Foundation

enum GitHubCopilotUsage {
    private static let order = ["premium_interactions", "chat", "completions"]

    static func plan(from data: Data) -> String? {
        guard let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            return nil
        }
        return ((root["copilot_plan"] as? String) ?? (root["plan"] as? String))?.nonEmptyPlan
    }

    static func windows(from data: Data) throws -> [LimitWindow] {
        guard let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let quotas = root["quota_snapshots"] as? [String: Any]
        else { throw UsageProviderError.badResponse(status: 0) }

        let keys = order + quotas.keys.filter { !order.contains($0) }.sorted()
        let windows = keys.compactMap { key -> LimitWindow? in
            guard let quota = quotas[key] as? [String: Any] else { return nil }
            return window(id: key, quota: quota, root: root)
        }
        guard !windows.isEmpty else {
            throw UsageProviderError.nothingMetered(L10n.t("GitHub Copilot reported no metered quotas"))
        }
        return windows
    }

    private static func window(id: String, quota: [String: Any], root: [String: Any]) -> LimitWindow? {
        if (quota["unlimited"] as? Bool) == true { return nil }

        let entitlement = number(quota["entitlement"])
        let remaining = number(quota["remaining"])
        let used = number(quota["used"])
        let reset = date(quota["reset_date"] ?? quota["reset_at"] ?? quota["resets_at"])
            ?? date(root["quota_reset_date"])

        if entitlement == 0 { return nil }
        if let entitlement, entitlement > 0 {
            guard let consumed = used ?? remaining.map({ max(0, entitlement - $0) }) else { return nil }
            return LimitWindow(id: id, label: label(for: id),
                               usedFraction: max(0, consumed / entitlement), resetsAt: reset,
                               duration: monthlyDuration(endingAt: reset))
        }
        if let remaining, remaining >= 0, used == nil {
            return remaining == 0 && entitlement == 0 ? nil
                : LimitWindow(id: id, label: label(for: id),
                              remaining: Int(remaining.rounded()), resetsAt: reset)
        }
        if let used, used >= 0 {
            return LimitWindow(id: id, label: label(for: id),
                               used: Int(used.rounded()), resetsAt: reset)
        }
        return nil
    }

    /// Copilot allowances reset at midnight UTC on the first of each month.
    private static func monthlyDuration(endingAt reset: Date?) -> TimeInterval? {
        guard let reset else { return nil }
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(secondsFromGMT: 0)!
        let parts = calendar.dateComponents([.day, .hour, .minute, .second], from: reset)
        guard parts.day == 1, parts.hour == 0, parts.minute == 0, parts.second == 0,
              let previousMonth = calendar.date(byAdding: .second, value: -1, to: reset)
        else { return nil }
        return calendar.dateInterval(of: .month, for: previousMonth)?.duration
    }

    private static func number(_ value: Any?) -> Double? {
        AIUsageParser.number(value)
    }

    private static func date(_ value: Any?) -> Date? {
        if let seconds = number(value) {
            return Date(timeIntervalSince1970: seconds > 10_000_000_000 ? seconds / 1000 : seconds)
        }
        guard let text = value as? String else { return nil }
        let fractional = ISO8601DateFormatter()
        fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        let plain = ISO8601DateFormatter()
        plain.formatOptions = [.withInternetDateTime]
        return fractional.date(from: text) ?? plain.date(from: text)
    }

    private static func label(for id: String) -> String {
        switch id {
        case "premium_interactions": return "Premium requests"
        case "chat":                return "Chat requests"
        case "completions":         return "Completions"
        default:
            return id.replacingOccurrences(of: "_", with: " ").capitalized
        }
    }
}


