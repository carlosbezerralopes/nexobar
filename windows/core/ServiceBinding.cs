using System.Text.Json.Nodes;

namespace NexoBar.Core;

// Ties the Options to servico.json: the service tuning and the Claude/Codex folders and accounts live there (contract section 4).
// Preferences stays the in-memory model that the bar still reads, and indicators.json keeps a mirror of it until the UI reads the service files (W3).
// Open merges what the file holds with what the profile holds; Persist writes back only what changed since Open.
public sealed class ServiceBinding
{
    private readonly Preferences preferences;
    private readonly string home;
    private string baseline = "";
    private ServiceTuning baselineTuning = ServiceTuning.Default;
    private string? baselineClaudeFolder, baselineCodexFolder;
    public ServicePaths Paths { get; }
    public ServiceConfigFile Config { get; }
    // Edited by the service page; written by Persist.
    public ServiceTuning Tuning { get; set; } = ServiceTuning.Default;
    // Set when servico.json cannot be read: nothing is written to it until the person fixes the file.
    public string? Error { get; private set; }

    public ServiceBinding(Preferences preferences, ServicePaths paths, string? home = null)
    {
        this.preferences = preferences; Paths = paths; Config = new(paths.ConfigFile);
        this.home = home ?? Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
    }

    public string ExpandHome(string? path)
    {
        if (string.IsNullOrEmpty(path) || path[0] != '~') return path ?? "";
        if (path.Length == 1) return home;
        return path[1] is '/' or '\\' ? Path.Combine(home, path[2..].Replace('/', '\\')) : path;
    }
    private string? Folder(JsonNode? node) => node is JsonValue v && v.TryGetValue<string>(out var s) && !string.IsNullOrWhiteSpace(s) ? ClaudeSources.Normalize(ExpandHome(s.Trim())) : null;
    private static string? Text(JsonNode? node) => node is JsonValue v && v.TryGetValue<string>(out var s) ? s : null;

    private string Snapshot(string? claudeFolder, string? codexFolder, string? mainLabel, IEnumerable<ClaudeAccount> accounts, IEnumerable<string> ignored) =>
        string.Join("\n", [claudeFolder ?? "", codexFolder ?? "", mainLabel ?? "", .. accounts.Select(a => $"{a.ConfigDir}|{a.Label}|{a.Folder}|{a.Detected}"), .. ignored.Select(d => ClaudeSources.Normalize(d) ?? d).Order(StringComparer.OrdinalIgnoreCase)]);
    private string MainLabel => preferences.Indicators.FirstOrDefault(p => p.Id == ClaudeSources.MainId)?.Label ?? "Claude";
    private string CurrentSnapshot() => Snapshot(ClaudeSources.Normalize(preferences.ClaudeWorkingDirectory), ClaudeSources.Normalize(preferences.CodexWorkingDirectory), MainLabel, preferences.ClaudeAccounts, preferences.IgnoredClaudeDirs);

    // Reads servico.json and joins it with the profile. The file wins where it speaks; accounts and ignored folders only in the profile are kept (the bar detects them).
    // Returns an error text when the file cannot be read; the profile is left as it was.
    public string? Open()
    {
        var (doc, error) = Config.Read();
        Error = error;
        if (error is not null) { baseline = CurrentSnapshot(); return error; }
        Tuning = baselineTuning = ServiceTuning.FromDocument(doc);
        var claude = doc["claude"] as JsonObject; var codex = doc["codex"] as JsonObject;
        string? fileClaudeFolder = Folder(claude?["pasta_trabalho"]), fileCodexFolder = Folder(codex?["pasta_trabalho"]);
        var fileAccounts = new List<ClaudeAccount>(); string? fileMainLabel = null;
        if (claude?["contas"] is JsonArray entries)
            foreach (var entry in entries.OfType<JsonObject>())
            {
                string? label = Text(entry["rotulo"]), dir = Folder(entry["pasta"]);
                if (Text(entry["id"]) == ClaudeSources.MainId) { fileMainLabel = label; continue; }
                if (dir is null) continue;
                fileAccounts.Add(new(Preferences.SafeLabel(label, "Claude " + (fileAccounts.Count + 2)), dir, Folder(entry["pasta_trabalho"]), entry["detectada"] is JsonValue d && d.TryGetValue<bool>(out bool b) && b));
            }
        var fileIgnored = (claude?["ignoradas"] as JsonArray)?.Select(Text).Select(t => t is null ? null : ClaudeSources.Normalize(t)).OfType<string>().ToList() ?? [];
        baseline = Snapshot(fileClaudeFolder, fileCodexFolder, fileMainLabel ?? MainLabel, fileAccounts, fileIgnored);
        baselineClaudeFolder = fileClaudeFolder; baselineCodexFolder = fileCodexFolder;

        // The file wins where it speaks: the main account's label too, or the next Persist would write the profile's label over an outside edit.
        if (fileMainLabel is not null && preferences.Indicators.FindIndex(p => p.Id == ClaudeSources.MainId) is >= 0 and int main)
            preferences.Indicators[main] = preferences.Indicators[main] with { Label = Preferences.SafeLabel(fileMainLabel, "Claude") };
        if (fileClaudeFolder is not null) preferences.ClaudeWorkingDirectory = fileClaudeFolder;
        if (fileCodexFolder is not null) preferences.CodexWorkingDirectory = fileCodexFolder;
        var accounts = fileAccounts.ToList();
        foreach (var own in preferences.ClaudeAccounts) if (!accounts.Any(a => string.Equals(a.ConfigDir, own.ConfigDir, StringComparison.OrdinalIgnoreCase))) accounts.Add(own);
        preferences.ClaudeAccounts = accounts;
        foreach (string dir in fileIgnored) if (!preferences.IgnoredClaudeDirs.Contains(dir, StringComparer.OrdinalIgnoreCase)) preferences.IgnoredClaudeDirs.Add(dir);
        // An account the file ignores is not an account of the profile.
        preferences.ClaudeAccounts.RemoveAll(a => fileIgnored.Contains(a.ConfigDir, StringComparer.OrdinalIgnoreCase) && !fileAccounts.Contains(a));
        preferences.SyncClaudeAccounts(home);
        return null;
    }

    // Writes the tuning keys and the accounts that changed since Open. The first call after a profile without the migration flag always writes
    // the accounts, so nothing is lost when the service already created a default servico.json. Returns an error text, or null.
    public string? Persist()
    {
        if (Error is not null) return Error;
        bool migrate = !preferences.ServiceMigrated;
        bool accountsChanged = migrate || CurrentSnapshot() != baseline;
        var tuning = Tuning.Normalized();
        string? failure = Config.Update(doc =>
        {
            bool changed = tuning.WriteChanges(doc, baselineTuning);
            if (accountsChanged) changed |= WriteAccounts(doc);
            return changed;
        });
        if (failure is not null) return failure;
        baselineTuning = tuning; baseline = CurrentSnapshot(); preferences.ServiceMigrated = true;
        baselineClaudeFolder = ClaudeSources.Normalize(preferences.ClaudeWorkingDirectory); baselineCodexFolder = ClaudeSources.Normalize(preferences.CodexWorkingDirectory);
        return null;
    }

    // A folder changed in the Options is written as it is now, cleared (null) included. One that did not change is written only to hand a profile folder over to a file that has none.
    private static void SetFolder(JsonObject block, string? current, string? baseFolder)
    {
        bool changed = !string.Equals(current, baseFolder, StringComparison.OrdinalIgnoreCase);
        if (changed || (current is not null && !block.ContainsKey("pasta_trabalho")) || (current is not null && block["pasta_trabalho"] is null)) block["pasta_trabalho"] = current;
        else if (!block.ContainsKey("pasta_trabalho")) block["pasta_trabalho"] = null;
    }

    // For the bar's startup: hands the profile's accounts and folders to servico.json once, before anything reads them from there. Returns an error text; the flag is set only on success.
    public static string? MigrateIfNeeded(Preferences preferences, ServicePaths paths, string? home = null)
    {
        if (preferences.ServiceMigrated) return null;
        var binding = new ServiceBinding(preferences, paths, home);
        return binding.Open() ?? binding.Persist();
    }

    private bool WriteAccounts(JsonObject doc)
    {
        string before = doc.ToJsonString();
        var claude = doc["claude"] as JsonObject ?? new JsonObject(); doc["claude"] = claude;
        var codex = doc["codex"] as JsonObject ?? new JsonObject(); doc["codex"] = codex;
        string? claudeFolder = ClaudeSources.Normalize(preferences.ClaudeWorkingDirectory), codexFolder = ClaudeSources.Normalize(preferences.CodexWorkingDirectory);
        SetFolder(claude, claudeFolder, baselineClaudeFolder); SetFolder(codex, codexFolder, baselineCodexFolder);
        var existing = (claude["contas"] as JsonArray)?.OfType<JsonObject>().ToList() ?? [];
        var contas = new JsonArray();
        var principal = existing.FirstOrDefault(e => Text(e["id"]) == ClaudeSources.MainId)?.DeepClone() as JsonObject ?? new JsonObject { ["id"] = ClaudeSources.MainId, ["pasta"] = ClaudeSources.MainConfigDir(home), ["principal"] = true };
        principal["rotulo"] = MainLabel; contas.Add(principal);
        foreach (var account in preferences.ClaudeAccounts)
        {
            var entry = existing.FirstOrDefault(e => Text(e["id"]) == account.Id)?.DeepClone() as JsonObject ?? new JsonObject { ["id"] = account.Id };
            entry["pasta"] = account.ConfigDir; entry["rotulo"] = account.Label;
            if (account.Folder is not null) entry["pasta_trabalho"] = account.Folder; else entry.Remove("pasta_trabalho");
            if (account.Detected) entry["detectada"] = true; else entry.Remove("detectada");
            contas.Add(entry);
        }
        claude["contas"] = contas;
        // Entries that are not folders (account ids written by other tools) stay; the folders are the profile's.
        var ignored = new JsonArray();
        foreach (var entry in (claude["ignoradas"] as JsonArray)?.Select(Text).OfType<string>().Where(t => ClaudeSources.Normalize(t) is null) ?? []) ignored.Add(entry);
        foreach (string dir in preferences.IgnoredClaudeDirs) ignored.Add(dir);
        claude["ignoradas"] = ignored;
        return doc.ToJsonString() != before;
    }
}
