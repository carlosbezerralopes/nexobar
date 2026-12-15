using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace NexoBar.Core;

// Where the telemetry service keeps its files (contract section 3): the one resolution for the strip, the Options page, the query lock,
// the request files and --diagnose-claude. NEXOBAR_CONFIG, TELEMETRIA_DIR and NEXOBAR_VIVO win, as in the Rust service.
// A profile outside the default data folder (--data-directory, tests) keeps the folders beside its indicators.json, so no real file is touched.
// PrivateDirectory is where the service writes atual/ia/estado when "Publicar telemetria em arquivo" is off (contract section 4, D4): NEXOBAR_VIVO,
// else "<TELEMETRIA_DIR>-vivo" beside the state folder (an isolated profile counts as TELEMETRIA_DIR=<profile>\telemetria), else %LOCALAPPDATA%\NexoBar\vivo.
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
    // The folder the service writes now: servico.json says it ("publicar"); a servico.json that cannot be read (missing, invalid) hands over to the
    // estado.json the service keeps in the active folder (ActiveFolder.Active), so a service that kept its old setting is still followed.
    public string EffectiveDirectory() => PrivateDirectory is null ? StateDirectory : ActiveFolder.Active(ConfigFile, StateDirectory, PrivateDirectory);
    public string EffectiveStateFile => Path.Combine(EffectiveDirectory(), "estado.json");
    public string EffectiveRequestsDirectory => Path.Combine(EffectiveDirectory(), "pedidos");

    public static ServicePaths Resolve(string? preferencesPath, Func<string, string?>? environment = null, string? home = null, string? localAppData = null)
    {
        environment ??= Environment.GetEnvironmentVariable;
        string? Variable(string name) => environment(name) is { Length: > 0 } value ? value : null;
        home ??= Variable("USERPROFILE") ?? Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
        localAppData ??= Variable("LOCALAPPDATA") ?? Path.Combine(home, "AppData", "Local");
        string? configured = Variable("NEXOBAR_CONFIG"), state = Variable("TELEMETRIA_DIR");
        string? beside = null;
        if (preferencesPath is not null && Path.GetDirectoryName(Path.GetFullPath(preferencesPath)) is { } folder &&
            !string.Equals(folder.TrimEnd('\\', '/'), Path.Combine(localAppData, "NexoBar"), StringComparison.OrdinalIgnoreCase)) beside = folder;
        string stateFolder = state ?? (beside is null ? Path.Combine(home, ".local", "state", "telemetria") : Path.Combine(beside, "telemetria"));
        string privateFolder = Variable("NEXOBAR_VIVO") ?? (state is not null || beside is not null ? ActiveFolder.PrivateBeside(stateFolder) : Path.Combine(localAppData, "NexoBar", "vivo"));
        return new(configured ?? (beside is null ? Path.Combine(home, ".config", "nexobar") : Path.Combine(beside, "servico")), stateFolder, privateFolder);
    }
}

// The rules for which of the two folders is the active one (contract sections 4 and 10); shared with the installer (/check and the wait of /silent), which links this file.
public static class ActiveFolder
{
    public const string PrivateSuffix = "-vivo";
    public const int MaximumConfigBytes = 1024 * 1024, MaximumStateBytes = 256 * 1024;

    // "<TELEMETRIA_DIR>-vivo", beside it and never the root of the disk (a folder without a name keeps the private one inside it). A trailing separator does not count.
    public static string PrivateBeside(string telemetry)
    {
        string trimmed = telemetry.TrimEnd('\\', '/');
        string name = Path.GetFileName(trimmed);
        bool root = name.Length == 0 || string.Equals(Path.GetPathRoot(trimmed)?.TrimEnd('\\', '/'), trimmed, StringComparison.OrdinalIgnoreCase);
        return root ? Path.Combine(telemetry, "vivo") : trimmed + PrivateSuffix;
    }

    // The active folder: servico.json decides when it can be read; otherwise the estado.json of the service; otherwise the canonical folder.
    public static string Active(string configFile, string canonical, string privateFolder) => ReadPublish(configFile) switch
    {
        true => canonical,
        false => privateFolder,
        null => FromState(canonical, privateFolder) ?? canonical
    };

    // "publicar" of servico.json (true when the key is missing or null), read as the Rust service reads it (ler::<Servico>). Null: the file cannot
    // be read (missing, over 1 MiB, with a BOM, not JSON, not an object, v other than 1, or any known key with a value of the wrong type); the
    // service then runs on its defaults or keeps its previous setting, so its estado.json decides.
    public static bool? ReadPublish(string configFile)
    {
        if (Read(configFile, MaximumConfigBytes) is not { } bytes || bytes.AsSpan().StartsWith((ReadOnlySpan<byte>)[0xEF, 0xBB, 0xBF])) return null;
        try
        {
            using var doc = JsonDocument.Parse(bytes);
            var root = doc.RootElement;
            if (root.ValueKind != JsonValueKind.Object || !root.TryGetProperty("v", out var v) || !v.TryGetInt64Strict(out long version) || version != 1 || !ServiceShape.Fits(root)) return null;
            return root.TryGetProperty("publicar", out var p) && p.ValueKind == JsonValueKind.False ? false : true;
        }
        catch (Exception e) when (e is JsonException or ArgumentException) { return null; }
    }

    // The folder whose estado.json is valid (v 1, a producer, and a "publicar" that fits the folder: the canonical one also accepts a missing key from older producers,
    // the private one needs false). With both (a switch under way or a removal that was refused) the newer ultimo_tique wins; a tie goes to the private one. Null: neither.
    public static string? FromState(string canonical, string privateFolder) => (Tick(canonical, false), Tick(privateFolder, true)) switch
    {
        (null, null) => null,
        ({ } a, { } b) => a > b ? canonical : privateFolder,
        (null, _) => privateFolder,
        _ => canonical
    };

    private static long? Tick(string folder, bool isPrivate)
    {
        if (Read(Path.Combine(folder, "estado.json"), MaximumStateBytes) is not { } bytes) return null;
        try
        {
            if (JsonNode.Parse(bytes) is not JsonObject doc || doc["v"] is not JsonValue v || !v.TryGetValue<long>(out long version) || version != 1) return null;
            if (doc["produtor"] is not JsonValue producer || !producer.TryGetValue<string>(out var name) || name.Length == 0) return null;
            bool fits = doc["publicar"] switch
            {
                null => !isPrivate,
                JsonValue p when p.TryGetValue<bool>(out bool publish) => publish != isPrivate,
                _ => false
            };
            if (!fits) return null;
            return doc["ultimo_tique"] is JsonValue t && t.TryGetValue<long>(out long tick) ? tick : 0;
        }
        catch (Exception e) when (e is JsonException or InvalidOperationException or FormatException) { return null; }
    }

    // Shares DELETE as well: the service replaces its files by rename, and a reader that does not share it would make that rename fail.
    private static byte[]? Read(string path, int maximum)
    {
        try
        {
            using var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete);
            var buffer = new byte[maximum + 1]; int total = 0, read;
            while (total < buffer.Length && (read = stream.Read(buffer, total, buffer.Length - total)) > 0) total += read;
            return total > maximum ? null : buffer[..total];
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { return null; }
    }
}

// The types of servico.json as the Rust struct Servico declares them (nexobar-contrato, servico.rs). The service refuses the whole file when one
// known key has the wrong type, so a reader must refuse it too. Unknown keys pass (serde flatten); a repeated key counts by its last value, as in serde_json.
internal static class ServiceShape
{
    public static bool Fits(JsonElement root) =>
        Opt(root, "publicar", Bool) && Opt(root, "maquina_s", Int) && Opt(root, "historico_s", Int) && Opt(root, "ia_s", Int) && Opt(root, "retencao_dias", Int) &&
        Opt(root, "provedores", p => Obj(p) && Opt(p, "claude", Bool) && Opt(p, "codex", Bool) && Opt(p, "kiro", Bool) && Opt(p, "antigravity", Bool) && Opt(p, "copilot", Bool)) &&
        Opt(root, "claude", c => Obj(c) && Opt(c, "pasta_trabalho", Str) && Opt(c, "detectar_contas", Bool) && Opt(c, "ignoradas", i => All(i, Str)) &&
            Opt(c, "contas", contas => All(contas, a => Obj(a) && Need(a, "id", Str) && Opt(a, "pasta", Str) && Opt(a, "rotulo", Str) && Opt(a, "principal", Bool)))) &&
        Opt(root, "codex", c => Obj(c) && Opt(c, "pasta_trabalho", Str)) &&
        Opt(root, "remotos", remotos => All(remotos, r => Obj(r) && Need(r, "nome", Str) && Opt(r, "rotulo", Str) && Need(r, "sistema", Str) && Opt(r, "ia", Bool) &&
            Need(r, "tentativas", t => All(t, a => All(a, Str))) && Opt(r, "acordar", a => All(a, Str))));

    private static bool Obj(JsonElement e) => e.ValueKind == JsonValueKind.Object;
    private static bool Bool(JsonElement e) => e.ValueKind is JsonValueKind.True or JsonValueKind.False;
    private static bool Int(JsonElement e) => e.TryGetInt64Strict(out _);
    private static bool Str(JsonElement e) => e.ValueKind == JsonValueKind.String;
    private static bool All(JsonElement e, Func<JsonElement, bool> each) => e.ValueKind == JsonValueKind.Array && e.EnumerateArray().All(each);
    // Option<T> and Nulavel<T>: missing or null is fine. A required field (String, Vec) refuses missing and null.
    private static bool Opt(JsonElement o, string key, Func<JsonElement, bool> fits) => !o.TryGetProperty(key, out var e) || e.ValueKind == JsonValueKind.Null || fits(e);
    private static bool Need(JsonElement o, string key, Func<JsonElement, bool> fits) => o.TryGetProperty(key, out var e) && fits(e);

    // An i64 written as an integer: 5.0, 1e2 and values beyond i64 do not fit, as in serde_json.
    public static bool TryGetInt64Strict(this JsonElement e, out long value)
    {
        value = 0;
        return e.ValueKind == JsonValueKind.Number && e.GetRawText().AsSpan().IndexOfAny('.', 'e', 'E') < 0 && e.TryGetInt64(out value);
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
