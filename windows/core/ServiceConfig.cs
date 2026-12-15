using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace NexoBar.Core;

// Where the telemetry service keeps its files (contract section 3): the one resolution for the strip, the Options page, the query lock,
// the request files and --diagnose-claude. NEXOBAR_CONFIG and TELEMETRIA_DIR win, as in the Rust service.
// A profile outside the default data folder (--data-directory, tests) keeps the folders beside its indicators.json, so no real file is touched.
// PrivateDirectory is where the service writes atual/ia/estado when "Publicar telemetria em arquivo" is off; null when TELEMETRIA_DIR or an isolated profile decides.
public sealed record ServicePaths(string ConfigDirectory, string StateDirectory, string? PrivateDirectory = null)
{
    public string ConfigFile => Path.Combine(ConfigDirectory, "servico.json");
    public string StateFile => Path.Combine(StateDirectory, "estado.json");
    public string RequestsDirectory => Path.Combine(StateDirectory, "pedidos");
    public string RemotesDirectory => Path.Combine(StateDirectory, "remotos");
    public string ComplementsDirectory => Path.Combine(StateDirectory, "complementos");
    // Folders the strip probes, canonical first; the private one only where a service may use it.
    public IReadOnlyList<string> TelemetryFolders => PrivateDirectory is null ? [StateDirectory] : [StateDirectory, PrivateDirectory];
    public string EffectiveDirectory(bool publish) => publish || PrivateDirectory is null ? StateDirectory : PrivateDirectory;
    // The folder the service writes now, by the "publicar" key of servico.json (a file that cannot be read counts as publishing, the default).
    public string EffectiveDirectory() => EffectiveDirectory(PublishNow());
    public string EffectiveStateFile => Path.Combine(EffectiveDirectory(), "estado.json");
    public string EffectiveRequestsDirectory => Path.Combine(EffectiveDirectory(), "pedidos");
    private bool PublishNow()
    {
        var (doc, error) = new ServiceConfigFile(ConfigFile).Read();
        return error is not null || ServiceTuning.FromDocument(doc).Publish;
    }

    public static ServicePaths Resolve(string? preferencesPath, Func<string, string?>? environment = null, string? home = null, string? localAppData = null)
    {
        environment ??= Environment.GetEnvironmentVariable;
        home ??= Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
        localAppData ??= Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        string? configured = environment("NEXOBAR_CONFIG") is { Length: > 0 } c ? c : null, state = environment("TELEMETRIA_DIR") is { Length: > 0 } t ? t : null;
        string? beside = null;
        if (preferencesPath is not null && Path.GetDirectoryName(Path.GetFullPath(preferencesPath)) is { } folder &&
            !string.Equals(folder.TrimEnd('\\', '/'), Path.Combine(localAppData, "NexoBar"), StringComparison.OrdinalIgnoreCase)) beside = folder;
        string? privateFolder = state is not null ? null : beside is null ? Path.Combine(localAppData, "NexoBar", "vivo") : Path.Combine(beside, "vivo");
        return new(configured ?? (beside is null ? Path.Combine(home, ".config", "nexobar") : Path.Combine(beside, "servico")),
            state ?? (beside is null ? Path.Combine(home, ".local", "state", "telemetria") : Path.Combine(beside, "telemetria")), privateFolder);
    }
}

// The five keys the menu edits (contract section 4). Seconds everywhere except AiMinutes, which is how the page shows it.
public sealed record ServiceTuning(int MachineS, int HistoryS, int AiS, int RetentionDays, bool Publish)
{
    public const int MachineMin = 2, MachineMax = 15, MachineDefault = 5;
    public const int AiMin = 120, AiMax = 3600, AiDefault = 300;
    public const int RetentionMin = 1, RetentionMax = 365, RetentionDefault = 14;
    public const int HistoryMax = 300, HistoryDefault = 30;
    public static ServiceTuning Default { get; } = new(MachineDefault, HistoryDefault, AiDefault, RetentionDefault, true);
    public int AiMinutes => AiS / 60;
    // Out of range values go to the nearest limit; the history step never goes below the machine step.
    public ServiceTuning Normalized()
    {
        int machine = Math.Clamp(MachineS, MachineMin, MachineMax);
        return new(machine, Math.Clamp(HistoryS, machine, HistoryMax), Math.Clamp(AiS, AiMin, AiMax), Math.Clamp(RetentionDays, RetentionMin, RetentionMax), Publish);
    }
    public static ServiceTuning FromDocument(JsonObject doc)
    {
        int Read(string key, int fallback) => doc[key] is JsonValue v && v.TryGetValue<long>(out long n) ? (int)Math.Clamp(n, int.MinValue, int.MaxValue) : fallback;
        bool publish = doc["publicar"] is JsonValue p && p.TryGetValue<bool>(out bool b) ? b : true;
        return new ServiceTuning(Read("maquina_s", MachineDefault), Read("historico_s", HistoryDefault), Read("ia_s", AiDefault), Read("retencao_dias", RetentionDefault), publish).Normalized();
    }
    // Writes only the keys that differ from the baseline, as integers (the conformance check refuses doubles).
    public bool WriteChanges(JsonObject doc, ServiceTuning baseline)
    {
        var now = Normalized(); bool changed = false;
        void Set(string key, JsonNode value, bool different) { if (different) { doc[key] = value; changed = true; } }
        Set("maquina_s", now.MachineS, now.MachineS != baseline.MachineS);
        Set("historico_s", now.HistoryS, now.HistoryS != baseline.HistoryS);
        Set("ia_s", now.AiS, now.AiS != baseline.AiS);
        Set("retencao_dias", now.RetentionDays, now.RetentionDays != baseline.RetentionDays);
        Set("publicar", now.Publish, now.Publish != baseline.Publish);
        return changed;
    }
}

// servico.json: read, change one part, write back. Every key the caller does not touch stays as it was (remotos belongs to ~/.agents).
// A file that does not parse is never overwritten.
public sealed class ServiceConfigFile(string path)
{
    public const int MaximumBytes = 1024 * 1024;
    public string Path { get; } = path;

    public (JsonObject Document, string? Error) Read()
    {
        try
        {
            if (!File.Exists(Path)) return (new JsonObject { ["v"] = 1 }, null);
            using var stream = new FileStream(Path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete);
            if (stream.Length > MaximumBytes) return (new JsonObject { ["v"] = 1 }, "servico.json grande demais (acima de 1 MiB)");
            using var memory = new MemoryStream(); stream.CopyTo(memory);
            if (JsonNode.Parse(memory.ToArray()) is JsonObject doc && doc["v"] is JsonValue v && v.TryGetValue<long>(out long version) && version == 1) return (doc, null);
            return (new JsonObject { ["v"] = 1 }, "servico.json fora do contrato (v == 1, objeto JSON)");
        }
        catch (Exception e) when (e is JsonException or ArgumentException or IOException or UnauthorizedAccessException) { return (new JsonObject { ["v"] = 1 }, "servico.json ilegível: " + e.Message); }
    }

    // Reads again just before writing, so a change made by another tool in the meantime survives. mutate returns true when it changed something.
    public string? Update(Func<JsonObject, bool> mutate)
    {
        var (doc, error) = Read();
        if (error is not null) return error;
        if (!mutate(doc)) return null;
        string? temporary = null;
        try
        {
            Directory.CreateDirectory(System.IO.Path.GetDirectoryName(System.IO.Path.GetFullPath(Path))!);
            string written = temporary = System.IO.Path.Combine(System.IO.Path.GetDirectoryName(System.IO.Path.GetFullPath(Path))!, $".servico.json.{Environment.ProcessId}.tmp");
            File.WriteAllBytes(written, new UTF8Encoding(false).GetBytes(doc.ToJsonString(new JsonSerializerOptions { WriteIndented = true }) + "\n"));
            for (int attempt = 0; ; attempt++)
            {
                try { File.Move(written, Path, true); temporary = null; return null; }
                catch (IOException) when (attempt < 4) { Thread.Sleep(60); }
            }
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { return "Não foi possível gravar o servico.json: " + e.Message; }
        finally { if (temporary is not null) try { File.Delete(temporary); } catch (Exception e) when (e is IOException or UnauthorizedAccessException) { } }
    }
}
