using System.Globalization;
using System.Text;
using System.Text.Json;
using System.Text.RegularExpressions;

namespace NexoBar.Core;

public sealed record ClaudeAuthStatus(bool LoggedIn, string? Method, string? Subscription);
// Kind: ok | nologin | trust | duplicate | error. Text is short, ready for the options list.
public sealed record ClaudeAccountState(string Kind, string Text);
public interface IClaudeAuthProbe { Task<ClaudeAuthStatus?> Probe(string? configDir, CancellationToken cancellation); }
public interface IClaudeTerminal { bool Open(string? configDir, string workingDirectory, string script); }

// Helper for new Claude terminal environments. It only creates empty folders and opens a visible terminal;
// the person logs in there. NexoBar never copies, reads or stores a credential.
public static class ClaudeAccountHelper
{
    public static ClaudeAuthStatus? ParseAuthStatus(string? output)
    {
        try
        {
            if (string.IsNullOrWhiteSpace(output)) return null;
            string text = output.Trim(); int start = text.IndexOf('{'), end = text.LastIndexOf('}');
            if (start < 0 || end < start) return null;
            using var document = JsonDocument.Parse(text[start..(end + 1)]);
            var root = document.RootElement;
            if (!root.TryGetProperty("loggedIn", out var logged) || logged.ValueKind is not (JsonValueKind.True or JsonValueKind.False)) return null;
            string? Read(string name) => root.TryGetProperty(name, out var v) && v.ValueKind == JsonValueKind.String && v.GetString() is { Length: > 0 and <= 64 } s ? s : null;
            return new(logged.GetBoolean(), Read("authMethod"), Read("subscriptionType"));
        }
        catch (JsonException) { return null; }
    }
    // ".claude-<name>": lowercase, no accents, spaces to hyphen, [a-z0-9-] only; empty becomes "conta<n>"; an existing name gets a numeric suffix.
    public static string Slug(string? label)
    {
        var builder = new StringBuilder();
        foreach (char c in (label ?? "").Normalize(NormalizationForm.FormD))
        {
            if (CharUnicodeInfo.GetUnicodeCategory(c) == UnicodeCategory.NonSpacingMark) continue;
            char lower = char.ToLowerInvariant(c);
            builder.Append(lower is >= 'a' and <= 'z' or >= '0' and <= '9' ? lower : lower is ' ' or '-' or '_' ? '-' : '\0');
        }
        string slug = Regex.Replace(builder.ToString().Replace("\0", ""), "-{2,}", "-").Trim('-');
        return slug.Length > 40 ? slug[..40].Trim('-') : slug;
    }
    public static string NewFolder(string home, string? label, IEnumerable<string> registered, int accountNumber)
    {
        string slug = Slug(label); if (slug.Length == 0) slug = "conta" + accountNumber;
        var taken = new HashSet<string>(registered.Select(ClaudeSources.Normalize).OfType<string>(), StringComparer.OrdinalIgnoreCase);
        for (int n = 1; n < 1000; n++)
        {
            string candidate = Path.Combine(home, ".claude-" + slug + (n == 1 ? "" : "-" + n));
            if (!Directory.Exists(candidate) && !File.Exists(candidate) && !taken.Contains(ClaudeSources.Normalize(candidate) ?? candidate)) return candidate;
        }
        throw new IOException("Sem nome livre para a pasta da conta");
    }
    // Creates the empty folder (hidden on Windows) and registers it. Returns null when the account limit is reached.
    public static ClaudeAccount? CreateAccount(Preferences preferences, string home, string? label)
    {
        if (preferences.ClaudeAccounts.Count >= ClaudeSources.MaximumAccounts) return null;
        string folder = NewFolder(home, label, preferences.ClaudeAccounts.Select(a => a.ConfigDir), preferences.ClaudeAccounts.Count + 2);
        Directory.CreateDirectory(folder);
        if (OperatingSystem.IsWindows()) File.SetAttributes(folder, File.GetAttributes(folder) | FileAttributes.Hidden);
        string name = Preferences.SafeLabel(label, "Claude " + (preferences.ClaudeAccounts.Count + 2));
        var account = new ClaudeAccount(name, folder);
        preferences.IgnoredClaudeDirs.RemoveAll(d => string.Equals(ClaudeSources.Normalize(d), ClaudeSources.Normalize(folder), StringComparison.OrdinalIgnoreCase));
        preferences.ClaudeAccounts.Add(account); preferences.SyncClaudeAccounts(home);
        return preferences.ClaudeAccounts.FirstOrDefault(a => a.ConfigDir == ClaudeSources.Normalize(folder));
    }
    static string Quote(string value) => "'" + value.Replace("'", "''") + "'";
    // PowerShell script for the visible terminal. No credential is passed: only the config directory and the working folder.
    public static string LoginScript(string? configDir, string workingDirectory, string claudeBinary) => string.Join("\n",
        configDir is null ? "Remove-Item Env:CLAUDE_CONFIG_DIR -ErrorAction SilentlyContinue" : "$env:CLAUDE_CONFIG_DIR = " + Quote(configDir),
        "Set-Location -LiteralPath " + Quote(workingDirectory),
        "Write-Host 'NexoBar: 1) escolha o tema  2) aceite a confianca da pasta  3) /login  4) /exit' -ForegroundColor Cyan",
        "& " + Quote(claudeBinary));
    public static bool Login(IClaudeTerminal terminal, string? configDir, string? workingDirectory, string? claudeBinary)
    {
        if (string.IsNullOrWhiteSpace(workingDirectory) || string.IsNullOrWhiteSpace(claudeBinary)) return false;
        return terminal.Open(configDir, workingDirectory, LoginScript(configDir, workingDirectory, claudeBinary));
    }
    // Trust is per account: the folder (or an ancestor) must carry hasTrustDialogAccepted in that account's .claude.json.
    public static bool FolderTrusted(string? configDir, string? folder, string home)
    {
        try
        {
            if (string.IsNullOrWhiteSpace(folder)) return true;
            string path = ClaudeSources.ConfigFile(configDir, home);
            if (!File.Exists(path) || new FileInfo(path).Length > 4 * 1024 * 1024) return false;
            using var document = JsonDocument.Parse(File.ReadAllBytes(path));
            if (!document.RootElement.TryGetProperty("projects", out var projects) || projects.ValueKind != JsonValueKind.Object) return false;
            var trusted = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            foreach (var project in projects.EnumerateObject())
                if (project.Value.ValueKind == JsonValueKind.Object && project.Value.TryGetProperty("hasTrustDialogAccepted", out var flag) && flag.ValueKind == JsonValueKind.True)
                    trusted.Add(project.Name.Replace('/', '\\').TrimEnd('\\'));
            var starts = new List<string> { folder };
            try { if (new DirectoryInfo(folder).ResolveLinkTarget(true)?.FullName is { } target) starts.Add(target); } catch (IOException) { }
            foreach (string start in starts)
                for (string? current = Path.GetFullPath(start).TrimEnd('\\'); !string.IsNullOrEmpty(current); current = Path.GetDirectoryName(current)?.TrimEnd('\\'))
                    if (trusted.Contains(current)) return true;
            return false;
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or JsonException or ArgumentException or NotSupportedException) { return false; }
    }
    // State of one source: configDir null is the main account. Order: no login, duplicate, folder trust, ok.
    public static async Task<ClaudeAccountState> Verify(Preferences preferences, string id, IClaudeAuthProbe probe, string home, ClaudeIdentity? desktop, CancellationToken cancellation)
    {
        string? configDir = id == ClaudeSources.MainId ? null : preferences.ClaudeAccounts.FirstOrDefault(a => a.Id == id)?.ConfigDir;
        if (id != ClaudeSources.MainId && configDir is null) return new("error", "conta não cadastrada");
        bool isDesktop = preferences.DesktopSourceId(desktop, home) == id;
        string desktopText = isDesktop ? " · conta do Claude Desktop" : "";
        var status = await probe.Probe(configDir, cancellation);
        if (status is null) return new("error", "não foi possível verificar (claude.exe indisponível?)");
        if (!status.LoggedIn) return new("nologin", "sem login · use Entrar / refazer login" + desktopText);
        var sources = new List<(string Id, string Label, ClaudeIdentity? Identity)> { (ClaudeSources.MainId, preferences.Indicators.FirstOrDefault(p => p.Id == ClaudeSources.MainId)?.Label ?? "Claude", ClaudeSources.Identity(null, home)) };
        sources.AddRange(preferences.ClaudeAccounts.Select(a => (a.Id, a.Label, ClaudeSources.Identity(a.ConfigDir, home))));
        if (ClaudeSources.Duplicates(sources).TryGetValue(id, out var owner)) return new("duplicate", "duplicada · mesma conta de " + owner + desktopText);
        string? folder = preferences.ClaudeAccounts.FirstOrDefault(a => a.Id == id)?.Folder ?? preferences.ClaudeWorkingDirectory;
        if (!FolderTrusted(configDir, folder, home)) return new("trust", "logado · falta confiança da pasta de trabalho (abra Entrar e aceite)" + desktopText);
        return new("ok", "logado · " + (status.Subscription ?? "plano ?") + desktopText);
    }
    // Only helper-style folders (~/.claude-*) inside the user profile, never a link, and only after an explicit confirmation in the UI.
    public static bool CanDeleteFolder(string home, string dir)
    {
        try
        {
            if (ClaudeSources.Normalize(dir) is not { } full || ClaudeSources.Normalize(home) is not { } root) return false;
            if (!string.Equals(Path.GetDirectoryName(full), root, StringComparison.OrdinalIgnoreCase)) return false;
            if (!Path.GetFileName(full).StartsWith(".claude-", StringComparison.OrdinalIgnoreCase)) return false;
            var info = new DirectoryInfo(full);
            return info.Exists && !info.Attributes.HasFlag(FileAttributes.ReparsePoint);
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { return false; }
    }
    public static bool DeleteFolder(string home, string dir)
    {
        if (!CanDeleteFolder(home, dir)) return false;
        try { Directory.Delete(dir, true); return true; } catch (Exception e) when (e is IOException or UnauthorizedAccessException) { return false; }
    }
}
