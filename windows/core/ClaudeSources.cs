using System.Security.Cryptography;
using System.Text;
using System.Text.Json;

namespace NexoBar.Core;

// One extra Claude account: a CLAUDE_CONFIG_DIR the person logged in once in a terminal. The main account (~/.claude) is always present and is not listed.
public sealed record ClaudeAccount(string Label, string ConfigDir, string? Folder = null)
{
    public string Id => ClaudeSources.IdFor(ConfigDir);
}
// Key compares accounts; Masked is the only text meant for the screen (never ids or tokens).
public sealed record ClaudeIdentity(string Key, string Masked);

public static class ClaudeSources
{
    public const string MainId = "claude";
    public const int MaximumAccounts = 8;
    public static bool IsClaudeId(string id) => id == MainId || id.StartsWith(MainId + ":", StringComparison.Ordinal);
    public static string IdFor(string configDir) =>
        MainId + ":" + Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(Normalize(configDir)?.ToLowerInvariant() ?? configDir.ToLowerInvariant())))[..8].ToLowerInvariant();
    public static string? Normalize(string? directory)
    {
        if (string.IsNullOrWhiteSpace(directory) || directory.Length > 260 || directory.Any(char.IsControl)) return null;
        try { return Path.IsPathFullyQualified(directory.Trim()) ? Path.GetFullPath(directory.Trim()).TrimEnd('\\', '/') : null; }
        catch (Exception e) when (e is ArgumentException or NotSupportedException or PathTooLongException) { return null; }
    }
    // Drops invalid, repeated or excess entries; the main config dir is never an extra account.
    public static List<ClaudeAccount> Sanitize(IEnumerable<ClaudeAccount>? accounts, string mainConfigDir)
    {
        List<ClaudeAccount> result = []; var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase) { Normalize(mainConfigDir) ?? mainConfigDir };
        foreach (var account in accounts ?? [])
        {
            if (account is null || Normalize(account.ConfigDir) is not { } dir || !seen.Add(dir) || result.Count >= MaximumAccounts) continue;
            result.Add(new(Preferences.SafeLabel(account.Label, "Claude " + (result.Count + 2)), dir, Normalize(account.Folder)));
        }
        return result;
    }
    public static string MainConfigDir(string home) => Path.Combine(home, ".claude");
    // The CLI keeps its global config in <CLAUDE_CONFIG_DIR>/.claude.json, or in ~/.claude.json for the default directory.
    public static string ConfigFile(string? configDir, string home) => configDir is null ? Path.Combine(home, ".claude.json") : Path.Combine(configDir, ".claude.json");
    public static ClaudeIdentity? Identity(string? configDir, string home)
    {
        try
        {
            string path = ConfigFile(configDir, home);
            if (!File.Exists(path) || new FileInfo(path).Length > 4 * 1024 * 1024) return null;
            // JsonDocument tolerates the duplicate project keys the CLI writes (D:/workspace and d:/workspace).
            using var document = JsonDocument.Parse(File.ReadAllBytes(path));
            if (!document.RootElement.TryGetProperty("oauthAccount", out var account) || account.ValueKind != JsonValueKind.Object) return null;
            string? uuid = Text(account, "accountUuid"), organization = Text(account, "organizationUuid"), email = Text(account, "emailAddress");
            string? key = uuid ?? (email is null ? null : "email:" + email.ToLowerInvariant());
            if (key is null) return null;
            return new(key + "|" + (organization ?? ""), MaskEmail(email) ?? "conta " + key[..Math.Min(4, key.Length)] + "…");
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or JsonException) { return null; }
    }
    static string? Text(JsonElement element, string name) => element.TryGetProperty(name, out var value) && value.ValueKind == JsonValueKind.String && value.GetString() is { Length: > 0 and <= 256 } text ? text : null;
    public static string? MaskEmail(string? email)
    {
        if (email is null || email.IndexOf('@') is not (> 0 and var at)) return null;
        return email[0] + "***" + email[at..];
    }
    // For each id, the label of the earlier source that already reads the same account; sources without identity are never merged.
    public static IReadOnlyDictionary<string, string> Duplicates(IReadOnlyList<(string Id, string Label, ClaudeIdentity? Identity)> sources)
    {
        Dictionary<string, string> result = []; Dictionary<string, string> first = [];
        foreach (var (id, label, identity) in sources)
        {
            if (identity is null) continue;
            if (first.TryGetValue(identity.Key, out var owner)) result[id] = owner; else first[identity.Key] = label;
        }
        return result;
    }
}
