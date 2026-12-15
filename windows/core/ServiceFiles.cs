using System.Globalization;
using System.Text.Json;

namespace NexoBar.Core;

// What the Windows UI reads from the NexoBar service (docs/SERVICO-TELEMETRIA.md, sections 3, 5, 6 and 10). It never measures hardware
// and never queries a provider while a service writes these files; the old in-process collectors only run when no service exists.
public enum ServiceState
{
    // No fresh file from a "nexobar/" producer and no heartbeat: the app collects by itself (the pre-service behavior).
    Absent,
    // The service is alive (fresh estado.json) but atual.json is not fresh yet or any more: nothing is collected, readings age out.
    Waiting,
    // atual.json is fresh and written by a "nexobar/" producer: the files are the only source.
    Active
}

public sealed record TelemetryEnvironment(Func<string, string?> Variable, string Home, string LocalAppData, bool UseDefaults = true, IReadOnlyList<string>? Resolved = null)
{
    // The app builds it from the one ServicePaths resolution (data directory, NEXOBAR_CONFIG, TELEMETRIA_DIR); the variable-based form stays for the service-file tests.
    public static TelemetryEnvironment For(ServicePaths paths) => new(_ => null, "", "", false, paths.TelemetryFolders);
    public static TelemetryEnvironment Current(bool useDefaults = true) => new(Environment.GetEnvironmentVariable,
        Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), useDefaults);
    // TELEMETRIA_DIR (the service honors the same variable) replaces the canonical folder; tests and isolated runs set it.
    public string? Override => Variable("TELEMETRIA_DIR") is { Length: > 0 } value ? value : null;
    public string Canonical => Path.Combine(Home, ".local", "state", "telemetria");
    // Private folder the service writes to when "Publicar telemetria em arquivo" is off (contract, section 4): NEXOBAR_VIVO, else beside TELEMETRIA_DIR, else the default one.
    public string Live => Variable("NEXOBAR_VIVO") is { Length: > 0 } folder ? folder : Override is { } state ? ActiveFolder.PrivateBeside(state) : Path.Combine(LocalAppData, "NexoBar", "vivo");
    public IReadOnlyList<string> Folders => Resolved ?? (Override is { } folder ? [folder, Live] : UseDefaults ? [Canonical, Live] : []);
}

public sealed record ServiceGpu(string Id, string? Name, string? Pci, GpuVendor Vendor, bool Integrated, double? TotalMb);

// The old in-process collectors run only when no service is writing the files and none has ever been seen here (its heartbeat file is not there).
// A service that stopped, crashed or is being replaced by the installer leaves the values unavailable; the app never queries a provider in its place.
public static class ServiceFallback
{
    public static bool ShouldCollect(ServiceState state, bool serviceExpected) => state == ServiceState.Absent && !serviceExpected;

    // Every query of the fallback goes through the service's per-client lock (ia.<client>.lock in the effective folder), so a service that starts
    // while the app is querying, or the reverse, never doubles a provider query. The folder is created: the lock must exist before the first service does.
    public static async Task<T> GuardedQuery<T>(string folder, string client, Func<Task<T>> query, Func<T> busy)
    {
        try { Directory.CreateDirectory(folder); }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { }
        using var gate = QueryLock.Acquire(folder, client, TimeSpan.Zero);
        return gate is null ? busy() : await query();
    }
}

public sealed record ServiceProbe(ServiceState State, ServiceView? View, bool ServiceExpected, string Detail);

public sealed record AiAccount(string Client, string Id, string? Label, string? Plan, string? Key, long? Read, string? Error,
    IReadOnlyList<QuotaWindow> Windows, string? Activity, string? Origin);

public sealed class ServiceView
{
    public const string ProducerPrefix = "nexobar/";
    public const int MaximumBytes = 64 * 1024;
    internal readonly Dictionary<string, Reading> hardware = [];
    internal Dictionary<string, AiAccount> accounts = [];
    internal string[] consulting = [];
    public string Folder { get; init; } = "";
    public string Producer { get; init; } = "";
    public DateTimeOffset At { get; init; }
    public int CadenceSeconds { get; init; } = 5;
    public IReadOnlyList<ServiceGpu> Gpus { get; init; } = [];
    public bool IaPresent { get; internal set; }
    public int IaCadenceSeconds { get; internal set; } = 300;
    // Files seen when this view was built (length and time); an unchanged set is not parsed again.
    internal string Stamp { get; set; } = "";
    public TimeSpan SensorLimit => TimeSpan.FromSeconds(Math.Max(3 * CadenceSeconds, 15));
    public TimeSpan QuotaLimit => TimeSpan.FromSeconds(IaCadenceSeconds + 120);
    public bool IsFresh(DateTimeOffset now) => now - At <= SensorLimit && At - now <= TimeSpan.FromSeconds(10);
    public IReadOnlyCollection<string> DeviceIds => hardware.Keys.Where(Preferences.IsDevice).ToArray();
    public IEnumerable<Reading> HardwareReadings => hardware.Values;
    public bool Has(string id) => hardware.ContainsKey(id);
    public bool Consulting(string id) => consulting.Contains(id, StringComparer.Ordinal);

    // Hardware reading, or null when the file has none for the id. A reading older than the contract allows is unavailable, never current.
    public Reading? Hardware(string id, DateTimeOffset now)
    {
        if (!hardware.TryGetValue(id, out var reading)) return null;
        return IsFresh(now) ? reading : reading with { Percent = null, Temperature = null, UsedBytes = null, TotalBytes = null, FreeBytes = null, ReadRate = null, WriteRate = null,
            SharedUsedBytes = null, Unavailable = "O serviço NexoBar não atualiza a leitura há mais de " + (int)SensorLimit.TotalSeconds + "s" };
    }

    // Quota reading for an indicator id (claude, claude:<hash8>, codex, kiro, antigravity, copilot).
    public Reading Quota(string id, string label, DateTimeOffset now)
    {
        string source = "Serviço NexoBar · ia.json";
        if (!accounts.TryGetValue(id, out var account))
            return new(id, label, now, Source: source, Unavailable: !IaPresent ? "Aguardando a primeira leitura do serviço NexoBar" :
                Consulting(id) ? "Consultando…" : "Conta não informada pelo serviço NexoBar");
        string name = account.Label ?? label;
        var owner = Duplicate(account);
        if (owner is not null)
            return new(id, name, now, Source: source, Unavailable: "Mesma conta do indicador " + (accounts[owner].Label ?? owner), DuplicateOf: owner);
        if (account.Error is not null) return new(id, name, now, Source: source + " · " + (account.Origin ?? ""), Unavailable: account.Error);
        if (account.Read is not { } read)
            return new(id, name, now, Source: source, Unavailable: Consulting(id) ? "Consultando…" : "Sem leitura ainda");
        var captured = DateTimeOffset.FromUnixTimeSeconds(read);
        if (now - captured > QuotaLimit)
            return new(id, name, captured, Source: source, Unavailable: Consulting(id) ? "Consultando…" : "O serviço NexoBar não entregou uma leitura recente");
        var windows = account.Windows;
        // A window whose reset passed says nothing about the new one; only the Claude indicator keeps this rule (as before the service).
        if (ClaudeSources.IsClaudeId(id) && windows.Count > 0)
        {
            windows = windows.Where(w => w.ResetsAt is null || w.ResetsAt > now).ToArray();
            if (!windows.Any(w => w.AccountWindow)) return new(id, name, captured, Source: source, Unavailable: "As janelas Claude venceram; aguardando nova consulta");
        }
        var headline = windows.FirstOrDefault(w => w.AccountWindow);
        return new(id, name, captured, Percent: headline?.UsedPercent, Windows: windows.Count == 0 ? null : windows,
            Source: source + (account.Origin is { Length: > 0 } origin ? " · " + origin : ""), Plan: account.Plan,
            Activity: account.Activity switch
            {
                "ativo" => "Atividade: sessão em uso",
                "aguardando" => "Atividade: aguardando",
                _ => "Atividade não informada pela fonte"
            });
    }

    // The first account (principal first, as the contract orders them) owns a key; a later one with the same key is the same account.
    private string? Duplicate(AiAccount account)
    {
        if (account.Key is not { Length: > 0 } key) return null;
        foreach (var other in accounts.Values)
        {
            if (other.Id == account.Id) return null;
            if (other.Key == key) return other.Id;
        }
        return null;
    }
}

public static class ServiceFiles
{
    // Cheap signature of a file: length and write time. Used to skip parsing an unchanged file.
    private static string Stamp(string path)
    {
        try { var info = new FileInfo(path); return info.Exists ? info.Length + "|" + info.LastWriteTimeUtc.Ticks : "-"; }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { return "?"; }
    }

    // Opens with every share flag: the service replaces the file by rename, and a reader that does not share DELETE would refuse it.
    internal static byte[]? ReadLimited(string path)
    {
        try
        {
            using var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete);
            var buffer = new byte[ServiceView.MaximumBytes + 1]; int total = 0, read;
            while (total < buffer.Length && (read = stream.Read(buffer, total, buffer.Length - total)) > 0) total += read;
            return total > ServiceView.MaximumBytes ? null : buffer[..total];
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { return null; }
    }

    public static ServiceProbe Probe(TelemetryEnvironment environment, DateTimeOffset now, ServiceView? previous = null)
    {
        bool expected = false;
        foreach (string folder in environment.Folders)
        {
            string atualPath = Path.Combine(folder, "atual.json"), iaPath = Path.Combine(folder, "ia.json"), statePath = Path.Combine(folder, "estado.json");
            string stamp = Stamp(atualPath) + "/" + Stamp(iaPath) + "/" + Stamp(statePath);
            var state = ReadState(statePath, now);
            expected |= state.Producer;
            ServiceView? view = previous is not null && previous.Folder == folder && previous.Stamp == stamp ? previous : Build(folder, atualPath, iaPath, statePath, stamp);
            // A transient read failure keeps the view already shown while it is still within the contract's age.
            if (view is null && previous is { } kept && kept.Folder == folder && kept.IsFresh(now) && Stamp(atualPath) != "-") view = kept;
            if (view is not null && view.IsFresh(now)) return new(ServiceState.Active, view, true, "Serviço NexoBar · " + view.Producer);
            if (state.Alive) return new(ServiceState.Waiting, view, true, "O serviço NexoBar está ativo, mas ainda não atualizou a leitura");
        }
        return new(ServiceState.Absent, null, expected, expected ? "Serviço NexoBar parado" : "Sem serviço NexoBar");
    }

    private sealed record ServiceHeartbeat(bool Producer, bool Alive);

    // estado.json is the service's heartbeat (written every tick); the "nexobar/" producer and a recent ultimo_tique mean it is running.
    private static ServiceHeartbeat ReadState(string path, DateTimeOffset now)
    {
        if (ReadLimited(path) is not { } bytes) return new(false, false);
        try
        {
            using var document = JsonDocument.Parse(bytes);
            var root = document.RootElement;
            if (root.ValueKind != JsonValueKind.Object || Integer(root, "v") != 1 || Text(root, "produtor") is not { } producer ||
                !producer.StartsWith(ServiceView.ProducerPrefix, StringComparison.Ordinal)) return new(false, false);
            long? tick = Integer(root, "ultimo_tique");
            // The tick period is not in the file; the longest cadence the contract accepts (15 s) bounds the heartbeat.
            bool alive = tick is { } value && Math.Abs(now.ToUnixTimeSeconds() - value) <= 45;
            return new(true, alive);
        }
        catch (JsonException) { return new(false, false); }
    }

    private static ServiceView? Build(string folder, string atualPath, string iaPath, string statePath, string stamp)
    {
        if (ReadLimited(atualPath) is not { } bytes) return null;
        try
        {
            using var document = JsonDocument.Parse(bytes);
            var root = document.RootElement;
            if (root.ValueKind != JsonValueKind.Object || Integer(root, "v") != 1) return null;
            // The producer test is exact: "nexobar-windows/0.8.0" and other writers do not turn the file mode on.
            if (Text(root, "produtor") is not { } producer || !producer.StartsWith(ServiceView.ProducerPrefix, StringComparison.Ordinal)) return null;
            if (Integer(root, "ts") is not { } ts || ts < 0 || ts > 253402300799) return null;
            int cadence = (int)Math.Clamp(Integer(root, "cadencia_s") ?? 5, 1, 3600);
            var at = DateTimeOffset.FromUnixTimeSeconds(ts);
            var gpus = ParseGpus(root);
            var view = new ServiceView { Folder = folder, Producer = SafeText(producer, 80), At = at, CadenceSeconds = cadence, Gpus = gpus, Stamp = stamp };
            Hardware(root, at, view, gpus);
            Accounts(iaPath, view);
            view.consulting = Consulting(statePath);
            return view;
        }
        catch (JsonException) { return null; }
    }

    // ---- hardware -------------------------------------------------------------------------------------------------------------
    private static List<ServiceGpu> ParseGpus(JsonElement root)
    {
        List<ServiceGpu> result = [];
        if (root.TryGetProperty("gpus", out var list) && list.ValueKind == JsonValueKind.Array)
            foreach (var item in list.EnumerateArray().Take(16))
            {
                if (item.ValueKind != JsonValueKind.Object || Text(item, "id") is not { } id || !DeviceId.IsCanonical(id, "gpu") || result.Any(g => g.Id == id)) continue;
                string? name = Text(item, "nome") is { } n ? SafeText(n, 80) : null, pci = Text(item, "pci") is { } p && DeviceId.PciKey(p) is { } key ? key : null;
                var vendor = DeviceId.VendorOf(pci, name);
                double? total = Number(item, "vram_total_mb");
                result.Add(new(id, name, pci, vendor, DeviceId.IsIntegrated(vendor, name, total), total));
            }
        return result;
    }

    private static void Hardware(JsonElement root, DateTimeOffset at, ServiceView view, IReadOnlyList<ServiceGpu> gpus)
    {
        string source = "Serviço NexoBar · atual.json";
        var cpu = Object(root, "cpu");
        double? uso = Number(cpu, "uso"), cpuTemp = SensorProtocol.Temperature(Number(cpu, "temp"));
        string cpuSource = source + (cpuTemp is null ? " · temperatura " + (Text(cpu, "motivo") is { } why ? SafeText(why, 120) : "indisponível") : "");
        view.hardware["cpu"] = new("cpu", "CPU", at, uso is { } u ? Clamp(u) : null, cpuTemp, Source: cpuSource,
            Unavailable: uso is null ? "Aguardando amostra ou contador indisponível" : null, HardwareName: Text(cpu, "nome") is { } cpuName ? SafeText(cpuName, 80) : null);
        var ram = Object(root, "ram");
        double? used = Number(ram, "usada_gb"), total = Number(ram, "total_gb");
        if (used is >= 0 && total is > 0)
            view.hardware["memory"] = new("memory", "Memória", at, Math.Clamp(used.Value * 100 / total.Value, 0, 100), UsedBytes: Bytes(used.Value * 1073741824d),
                TotalBytes: Bytes(total.Value * 1073741824d), Source: source);
        else view.hardware["memory"] = new("memory", "Memória", at, Source: source, Unavailable: "Contador indisponível");
        var items = root.TryGetProperty("gpus", out var list) && list.ValueKind == JsonValueKind.Array ? list.EnumerateArray().ToArray() : [];
        foreach (var gpu in gpus)
        {
            var item = items.FirstOrDefault(x => x.ValueKind == JsonValueKind.Object && Text(x, "id") == gpu.Id);
            double? load = Number(item, "uso"), temp = SensorProtocol.Temperature(Number(item, "temp")), vram = Number(item, "vram_mb"), vramTotal = gpu.TotalMb;
            string note = Text(item, "motivo") is { } reason ? " · " + SafeText(reason, 120) : "";
            view.hardware[gpu.Id] = new(gpu.Id, gpu.Name ?? "GPU", at, load is { } l ? Clamp(l) : null, temp,
                vram is >= 0 ? Bytes(vram.Value * 1048576d) : null, vramTotal is > 0 ? Bytes(vramTotal.Value * 1048576d) : null,
                Source: source + " · " + gpu.Id + (gpu.Pci is null ? "" : " · pci " + gpu.Pci) + note,
                Unavailable: load is null && temp is null && vram is null ? "GPU detectada; o serviço não obteve sensores" + note : null,
                HardwareName: gpu.Name, Vendor: gpu.Vendor, Integrated: gpu.Integrated);
        }
        var disks = root.TryGetProperty("discos", out var diskList) && diskList.ValueKind == JsonValueKind.Array ? diskList.EnumerateArray().Take(32).ToArray() : [];
        var valid = disks.Where(d => d.ValueKind == JsonValueKind.Object && Text(d, "id") is { } id && DeviceId.IsCanonical(id, "disk")).DistinctBy(d => Text(d, "id")).ToArray();
        foreach (var disk in valid)
        {
            string id = Text(disk, "id")!;
            string kind = Text(disk, "tipo")?.ToLowerInvariant() switch { "ssd" or "nvme" => "SSD", "hdd" => "HD", _ => "Disco" };
            string name = valid.Length == 1 ? kind : kind + " " + id["disk:".Length..];
            double? free = Number(disk, "livre_gb"), read = Number(disk, "leitura_bs"), write = Number(disk, "escrita_bs"), active = Number(disk, "ativo");
            string note = Text(disk, "motivo") is { } reason ? " · temperatura: " + SafeText(reason, 120) : "";
            view.hardware[id] = new(id, name, at, active is { } a ? Clamp(a) : null, SensorProtocol.Temperature(Number(disk, "temp")),
                FreeBytes: free is >= 0 ? Bytes(free.Value * 1073741824d) : null, Source: source + " · disco " + id["disk:".Length..] + note,
                ReadRate: read is >= 0 ? read : null, WriteRate: write is >= 0 ? write : null, HardwareName: Text(disk, "nome") is { } label ? SafeText(label, 80) : null);
        }
    }

    // ---- quotas ---------------------------------------------------------------------------------------------------------------
    private static void Accounts(string iaPath, ServiceView view)
    {
        view.accounts = [];
        if (ReadLimited(iaPath) is not { } bytes) return;
        try
        {
            using var document = JsonDocument.Parse(bytes);
            var root = document.RootElement;
            if (root.ValueKind != JsonValueKind.Object || Integer(root, "v") != 1) return;
            view.IaPresent = true;
            view.IaCadenceSeconds = (int)Math.Clamp(Integer(root, "cadencia_s") ?? 300, 1, 86400);
            if (!root.TryGetProperty("contas", out var list) || list.ValueKind != JsonValueKind.Array) return;
            foreach (var item in list.EnumerateArray().Take(32))
            {
                if (item.ValueKind != JsonValueKind.Object || Text(item, "cliente") is not { } client) continue;
                string id = Text(item, "id") ?? client;
                if (!WidgetPaging.ValidId(id) || view.accounts.ContainsKey(id)) continue;
                List<QuotaWindow> windows = [];
                if (item.TryGetProperty("janelas", out var rows) && rows.ValueKind == JsonValueKind.Array)
                    foreach (var row in rows.EnumerateArray().Take(32))
                    {
                        if (row.ValueKind != JsonValueKind.Object || Text(row, "id") is not { } windowId) continue;
                        windows.Add(new(windowId, SafeText(Text(row, "nome") ?? WindowLabel(windowId), 64), Number(row, "uso") is { } used && used >= 0 ? Math.Clamp(used, 0, 100) : null,
                            Integer(row, "reset") is { } reset && reset > 0 ? DateTimeOffset.FromUnixTimeSeconds(reset) : null, AccountWindow: Text(row, "escopo") != "modelo"));
                    }
                view.accounts[id] = new(client, id, Text(item, "rotulo") is { } label ? Preferences.SafeLabel(label, id) : null,
                    Presentation.PlanName(Text(item, "plano")), Text(item, "chave"), Integer(item, "lido"),
                    Text(item, "erro") is { Length: > 0 } error ? SafeText(error, 120) : null, windows, Text(item, "atividade"), Text(item, "origem") is { } origin ? SafeText(origin, 24) : null);
            }
        }
        catch (JsonException) { view.IaPresent = false; view.accounts = []; }
    }

    private static string WindowLabel(string id) => id switch
    {
        "session" => "Sessão", "weekly" => "Semana", "credits" => "Créditos", "bonus" => "Bônus", "primary" => "Principal", "secondary" => "Secundária",
        "premium" => "Premium", "chat" => "Chat", "completions" => "Completamentos", _ => id
    };

    // Ids of the accounts with a query in flight (estado.json "consultando"); missing or empty means none.
    private static string[] Consulting(string statePath)
    {
        if (ReadLimited(statePath) is not { } bytes) return [];
        try
        {
            using var document = JsonDocument.Parse(bytes);
            if (document.RootElement.ValueKind != JsonValueKind.Object || !document.RootElement.TryGetProperty("consultando", out var list) || list.ValueKind != JsonValueKind.Array) return [];
            return list.EnumerateArray().Where(x => x.ValueKind == JsonValueKind.String).Select(x => x.GetString()!).Where(WidgetPaging.ValidId).Take(32).ToArray();
        }
        catch (JsonException) { return []; }
    }

    // ---- requests -------------------------------------------------------------------------------------------------------------
    public static readonly string[] Clients = ["claude", "codex", "kiro", "antigravity", "copilot"];
    // The only write the UI makes in the folder: an empty request file the service consumes on its next tick ("Atualizar agora").
    public static bool Request(string folder, string? client)
    {
        string name = client is null ? "ia-todos.pedido" : Clients.Contains(client, StringComparer.Ordinal) ? "ia-" + client + ".pedido" : "";
        if (name.Length == 0 || !Path.IsPathFullyQualified(folder)) return false;
        try
        {
            string directory = Path.Combine(folder, "pedidos");
            Directory.CreateDirectory(directory);
            using var _ = new FileStream(Path.Combine(directory, name), FileMode.Create, FileAccess.Write, FileShare.ReadWrite | FileShare.Delete);
            return true;
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { return false; }
    }
    // Client name of an indicator id: claude:<hash8> asks the claude client.
    public static string? ClientOf(string id) => ClaudeSources.IsClaudeId(id) ? "claude" : Clients.Contains(id, StringComparer.Ordinal) ? id : null;

    // ---- json helpers ---------------------------------------------------------------------------------------------------------
    internal static JsonElement Object(JsonElement parent, string name) =>
        parent.ValueKind == JsonValueKind.Object && parent.TryGetProperty(name, out var value) && value.ValueKind == JsonValueKind.Object ? value : default;
    internal static double? Number(JsonElement parent, string name) =>
        parent.ValueKind == JsonValueKind.Object && parent.TryGetProperty(name, out var value) && value.ValueKind == JsonValueKind.Number && value.TryGetDouble(out double number) && double.IsFinite(number) ? number : null;
    internal static long? Integer(JsonElement parent, string name) =>
        parent.ValueKind == JsonValueKind.Object && parent.TryGetProperty(name, out var value) && value.ValueKind == JsonValueKind.Number && value.TryGetInt64(out long number) ? number : null;
    internal static string? Text(JsonElement parent, string name) =>
        parent.ValueKind == JsonValueKind.Object && parent.TryGetProperty(name, out var value) && value.ValueKind == JsonValueKind.String ? value.GetString() : null;
    internal static string SafeText(string text, int limit) => new string(text.Where(c => !char.IsControl(c)).Take(limit).ToArray()).Trim();
    private static double Clamp(double percent) => Math.Clamp(percent, 0, 100);
    private static ulong? Bytes(double value) => double.IsFinite(value) && value is >= 0 and < 1e18 ? (ulong)value : null;
}

// ia.<client>.lock: the service holds it only while it queries that client (opened with no sharing, as nexobar-armazem does). The manual
// --diagnose-claude waits for it, so a diagnostic never doubles the service's query. No folder (no service ever ran) means nothing to wait for.
public sealed class QueryLock : IDisposable
{
    private readonly FileStream? stream;
    private QueryLock(FileStream? stream) { this.stream = stream; }
    public static QueryLock? Acquire(string? folder, string client, TimeSpan wait)
    {
        if (folder is null || !Directory.Exists(folder)) return new QueryLock(null);
        string path = Path.Combine(folder, "ia." + client + ".lock");
        var deadline = DateTime.UtcNow + wait;
        int delay = 10;
        while (true)
        {
            try { return new QueryLock(new FileStream(path, FileMode.OpenOrCreate, FileAccess.ReadWrite, FileShare.None)); }
            catch (IOException) when (DateTime.UtcNow < deadline) { Thread.Sleep(delay); delay = Math.Min(delay * 2, 250); }
            catch (IOException) { return null; }
            catch (UnauthorizedAccessException) { return null; }
        }
    }
    public void Dispose() => stream?.Dispose();
}

// Identity of a GPU or disk. The file always carries gpu:<n> and disk:<n>; the profile written before the service carries the
// LibreHardwareMonitor identifier (gpu:/gpu-nvidia/0, ...) and is migrated once (DeviceIdMigration).
public static class DeviceId
{
    public static bool IsCanonical(string id, string kind) => id.Length > kind.Length + 1 && id.Length <= kind.Length + 5 && id.StartsWith(kind + ":", StringComparison.Ordinal) &&
        id[(kind.Length + 1)..].All(char.IsAsciiDigit);
    // <vendor>:<device>@<bus>:<dev>.<fn> in lower-case hexadecimal (contract, section 5); anything else is not an identity.
    public static string? PciKey(string text)
    {
        var match = System.Text.RegularExpressions.Regex.Match(text, "^([0-9a-f]{4}):([0-9a-f]{4})@([0-9a-f]{2}):([0-9a-f]{2})\\.([0-7])$");
        return match.Success ? text : null;
    }
    public static (string Vendor, string Device, int Bus)? PciParts(string key)
    {
        var match = System.Text.RegularExpressions.Regex.Match(key, "^([0-9a-f]{4}):([0-9a-f]{4})@([0-9a-f]{2}):");
        return match.Success ? (match.Groups[1].Value, match.Groups[2].Value, Convert.ToInt32(match.Groups[3].Value, 16)) : null;
    }
    public static GpuVendor VendorOf(string? pci, string? name)
    {
        if (pci is not null && PciParts(pci) is { } parts)
            return parts.Vendor switch { "10de" => GpuVendor.Nvidia, "1002" or "1022" => GpuVendor.Amd, "8086" => GpuVendor.Intel, _ => GpuVendor.Unknown };
        string text = name ?? "";
        if (text.Contains("NVIDIA", StringComparison.OrdinalIgnoreCase) || text.Contains("GeForce", StringComparison.OrdinalIgnoreCase)) return GpuVendor.Nvidia;
        if (text.Contains("AMD", StringComparison.OrdinalIgnoreCase) || text.Contains("Radeon", StringComparison.OrdinalIgnoreCase)) return GpuVendor.Amd;
        return text.Contains("Intel", StringComparison.OrdinalIgnoreCase) ? GpuVendor.Intel : GpuVendor.Unknown;
    }
    // "Integrada" without the LibreHardwareMonitor identifier. The dedicated memory segment decides when the service reports it: more than 4 GiB is a
    // discrete card whatever the name says. The name is the reserve for a missing or small figure: NVIDIA has no integrated part on Windows; Intel is
    // integrated unless the name is a discrete Arc model ("Arc A770", "Arc B580"; "Arc(TM) Graphics" and "Arc(TM) 140V" are the iGPU of Core Ultra);
    // AMD when the name says so ("Radeon Graphics", "Radeon 780M", "Vega N") or the dedicated segment is at most 1 GiB. A heuristic, applied only to name a new GPU.
    public static bool IsIntegrated(GpuVendor vendor, string? name, double? dedicatedMb)
    {
        if (dedicatedMb is > 4096) return false;
        string text = name ?? "";
        return vendor switch
        {
            GpuVendor.Nvidia => false,
            GpuVendor.Intel => !System.Text.RegularExpressions.Regex.IsMatch(text, @"\bArc(\(TM\))?\s+(Pro\s+)?[AB]\d{2,3}\b", System.Text.RegularExpressions.RegexOptions.IgnoreCase),
            GpuVendor.Amd => System.Text.RegularExpressions.Regex.IsMatch(text, @"Radeon(\(TM\))?\s+Graphics|Radeon\s+\d{3,4}M\b|\bVega\s+\d+\b", System.Text.RegularExpressions.RegexOptions.IgnoreCase) ||
                dedicatedMb is > 0 and <= 1024,
            _ => false
        };
    }
}
