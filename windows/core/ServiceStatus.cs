using System.Text.Json.Nodes;

namespace NexoBar.Core;

public sealed record ServiceRemote(string Name, string? Label, string State, long Since);
public sealed record ServiceError(long Timestamp, string Message);

// What the service says about itself in estado.json, plus the remotes and complements it reports. Read only; nothing here queries a provider.
public sealed record ServiceStatus(
    bool Present, string? Problem, long? Pid, string? Producer, long? Started, long? LastTick, int? MachineS, int? AiS, int? HistoryS, int? RetentionDays, bool? Publish,
    IReadOnlyDictionary<string, long> Next, IReadOnlyList<string> Querying, IReadOnlyList<ServiceError> Errors, IReadOnlyList<string> Adjustments,
    IReadOnlyList<string> ComplementsOut, IReadOnlyList<string> Complements, IReadOnlyList<ServiceRemote> Remotes)
{
    public const int MaximumBytes = 256 * 1024;
    private static readonly IReadOnlyDictionary<string, long> NoNext = new Dictionary<string, long>();
    public static ServiceStatus Absent(string? problem = null) => new(false, problem, null, null, null, null, null, null, null, null, null, NoNext, [], [], [], [], [], []);

    // Fresh as the contract says for readers: ultimo_tique within max(3 x maquina_s, 15) s.
    public bool IsRunning(long nowEpoch) => Present && LastTick is { } tick && nowEpoch - tick <= Math.Max(3 * (MachineS ?? ServiceTuning.MachineDefault), 15);
    public long? AgeSeconds(long nowEpoch) => LastTick is { } tick ? Math.Max(0, nowEpoch - tick) : null;

    private static JsonNode? ReadJson(string path, out string? problem)
    {
        problem = null;
        try
        {
            if (!File.Exists(path)) return null;
            // Share DELETE: a reader that does not makes the service's rename fail (contract section 5).
            using var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete);
            if (stream.Length > MaximumBytes) { problem = Path.GetFileName(path) + " grande demais"; return null; }
            using var memory = new MemoryStream(); stream.CopyTo(memory);
            var node = JsonNode.Parse(memory.ToArray());
            if (node is JsonObject o && o["v"] is JsonValue v && v.TryGetValue<long>(out long version) && version == 1) return node;
            problem = Path.GetFileName(path) + " fora do contrato"; return null;
        }
        catch (Exception e) when (e is System.Text.Json.JsonException or ArgumentException or IOException or UnauthorizedAccessException) { problem = Path.GetFileName(path) + " ilegível"; return null; }
    }
    private static long? Long(JsonNode? n) => n is JsonValue v && v.TryGetValue<long>(out long l) ? l : null;
    private static int? Int(JsonNode? n) => Long(n) is { } l ? (int)Math.Clamp(l, int.MinValue, int.MaxValue) : null;
    private static string? Str(JsonNode? n) => n is JsonValue v && v.TryGetValue<string>(out var s) ? s : null;

    public static ServiceStatus Read(ServicePaths paths)
    {
        var remotes = new List<ServiceRemote>(); var complements = new List<string>();
        try
        {
            if (Directory.Exists(paths.RemotesDirectory))
                foreach (string file in Directory.EnumerateFiles(paths.RemotesDirectory, "*.estado.json").Take(32))
                    if (ReadJson(file, out _) is JsonObject r && Str(r["estado"]) is { } state)
                        remotes.Add(new(Str(r["nome"]) ?? Path.GetFileName(file)[..^".estado.json".Length], Str(r["rotulo"]), state, Long(r["desde"]) ?? 0));
            if (Directory.Exists(paths.ComplementsDirectory))
                complements.AddRange(Directory.EnumerateFiles(paths.ComplementsDirectory, "*.json").Take(32).Select(f => Path.GetFileNameWithoutExtension(f)));
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { }
        if (ReadJson(paths.StateFile, out string? problem) is not JsonObject state0) return Absent(problem) with { Remotes = remotes, Complements = complements };
        var next = new Dictionary<string, long>();
        if (state0["proximo"] is JsonObject map) foreach (var (id, value) in map) if (Long(value) is { } t) next[id] = t;
        var errors = (state0["erros"] as JsonArray)?.OfType<JsonObject>().Select(e => new ServiceError(Long(e["ts"]) ?? 0, Str(e["msg"]) ?? "")).TakeLast(20).ToList() ?? [];
        var adjustments = (state0["ajustes"] as JsonArray)?.OfType<JsonObject>().Select(a => $"{Str(a["campo"])}: {Long(a["de"])} → {Long(a["para"])}").ToList() ?? [];
        var out0 = (state0["complementos_fora"] as JsonArray)?.OfType<JsonObject>().Select(c => $"{Str(c["nome"])}: {Str(c["motivo"])}").ToList() ?? [];
        var querying = (state0["consultando"] as JsonArray)?.Select(Str).OfType<string>().ToList() ?? [];
        return new(true, problem, Long(state0["pid"]), Str(state0["produtor"]), Long(state0["inicio"]), Long(state0["ultimo_tique"]), Int(state0["maquina_s"]), Int(state0["ia_s"]), Int(state0["historico_s"]),
            Int(state0["retencao_dias"]), state0["publicar"] is JsonValue p && p.TryGetValue<bool>(out bool b) ? b : null, next, querying, errors, adjustments, out0, complements, remotes);
    }
}

// "Atualizar agora": a request file for the service. The service decides when to query (it respects 30 s since the last try); the UI never queries.
public static class ServiceRequests
{
    public static readonly IReadOnlyList<string> Clients = ["claude", "codex", "kiro", "antigravity", "copilot"];
    public static string? Ask(ServicePaths paths, string client = "todos")
    {
        if (client != "todos" && !Clients.Contains(client)) return "Cliente de IA desconhecido.";
        try
        {
            Directory.CreateDirectory(paths.RequestsDirectory);
            using var _ = new FileStream(Path.Combine(paths.RequestsDirectory, $"ia-{client}.pedido"), FileMode.Create, FileAccess.Write, FileShare.ReadWrite | FileShare.Delete);
            return null;
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { return "Não foi possível criar o pedido: " + e.Message; }
    }
}
