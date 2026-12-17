using System.Security.Cryptography;
using System.Text;
using System.Text.Json;

namespace NexoBar.Core;

// One extra Claude account: a CLAUDE_CONFIG_DIR the person logged in once in a terminal. The main account (~/.claude) is always present and is not listed.
public sealed record ClaudeAccount(string Label, string ConfigDir, string? Folder = null, bool Detected = false)
{
    public string Id => ClaudeSources.IdFor(ConfigDir);
}
// Key compares accounts; Masked is the only text meant for the screen (never ids or tokens).
public sealed record ClaudeIdentity(string Key, string Masked, string? Email = null);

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
            result.Add(new(Preferences.SafeLabel(account.Label, "Claude " + (result.Count + 2)), dir, Normalize(account.Folder), account.Detected));
        }
        return result;
    }
    public const int MaximumIgnored = 32, MaximumCandidates = 64, MaximumSiblings = 200;
    // Cheap, bounded discovery: ~/.claude*, ~/claude-*, CLAUDE_CONFIG_DIR values and the sibling folders of registered accounts. Never a disk scan.
    // A candidate needs oauthAccount in its .claude.json plus the existence (never the content) of .credentials.json, i.e. a finished CLI login.
    public static List<(string Dir, ClaudeIdentity Identity)> Discover(string home, IEnumerable<string> environmentDirs, IEnumerable<ClaudeAccount> registered, IEnumerable<string> ignored)
    {
        string main = Normalize(MainConfigDir(home)) ?? MainConfigDir(home);
        var skip = new HashSet<string>(StringComparer.OrdinalIgnoreCase) { main };
        foreach (var dir in ignored ?? []) if (Normalize(dir) is { } n) skip.Add(n);
        var known = (registered ?? []).Select(a => Normalize(a.ConfigDir)).OfType<string>().ToList();
        foreach (var dir in known) skip.Add(dir);
        var seenIdentity = new HashSet<string>(StringComparer.Ordinal);
        if (Identity(null, home) is { } mainIdentity) seenIdentity.Add(mainIdentity.Key);
        foreach (var account in registered ?? []) if (Identity(account.ConfigDir, home) is { } known1) seenIdentity.Add(known1.Key);
        var candidates = new List<string>();
        void AddChildren(string parent, string pattern, int limit)
        {
            try { candidates.AddRange(new DirectoryInfo(parent).EnumerateDirectories(pattern).Take(limit).Select(d => d.FullName)); }
            catch (Exception e) when (e is IOException or UnauthorizedAccessException or ArgumentException) { }
        }
        AddChildren(home, ".claude*", MaximumCandidates); AddChildren(home, "claude-*", MaximumCandidates);
        candidates.AddRange(environmentDirs ?? []);
        foreach (var dir in known) if (Path.GetDirectoryName(dir) is { } parent) AddChildren(parent, "*", MaximumSiblings);
        var found = new List<(string, ClaudeIdentity)>();
        foreach (var candidate in candidates.Select(Normalize).OfType<string>().Distinct(StringComparer.OrdinalIgnoreCase).Take(MaximumCandidates * 4))
        {
            if (skip.Contains(candidate) || found.Count >= MaximumAccounts) continue;
            try { if (!File.Exists(Path.Combine(candidate, ".credentials.json"))) continue; } catch (Exception e) when (e is IOException or UnauthorizedAccessException) { continue; }
            if (Identity(candidate, home) is { } identity && seenIdentity.Add(identity.Key)) found.Add((candidate, identity));
        }
        return found;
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
            return new(key + "|" + (organization ?? ""), MaskEmail(email) ?? "conta " + key[..Math.Min(4, key.Length)] + "…", email);
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or JsonException) { return null; }
    }
    static string? Text(JsonElement element, string name) => element.TryGetProperty(name, out var value) && value.ValueKind == JsonValueKind.String && value.GetString() is { Length: > 0 and <= 256 } text ? text : null;
    // Claude Desktop identity: only two plain identifier keys of its config.json. The oauth:* token caches, cookies and Local State are never opened.
    public static ClaudeIdentity? DesktopIdentity(string? claudeDataRoot = null)
    {
        try
        {
            claudeDataRoot ??= Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Claude-Data");
            if (!Directory.Exists(claudeDataRoot)) return null;
            foreach (var directory in new DirectoryInfo(claudeDataRoot).EnumerateDirectories("claude_*").Take(8))
            {
                string file = Path.Combine(directory.FullName, "config.json");
                if (!File.Exists(file) || new FileInfo(file).Length > 1024 * 1024) continue;
                using var document = JsonDocument.Parse(File.ReadAllBytes(file));
                if (document.RootElement.ValueKind != JsonValueKind.Object) continue;
                string? uuid = Text(document.RootElement, "lastKnownAccountUuid"), organization = Text(document.RootElement, "lastActiveOrgUuid");
                if (uuid is not null) return new(uuid + "|" + (organization ?? ""), "conta " + uuid[..Math.Min(6, uuid.Length)] + "…");
            }
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or JsonException) { }
        return null;
    }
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
