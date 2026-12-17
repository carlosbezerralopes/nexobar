using System.Globalization;
using System.Text.Json;

namespace NexoBar.Core;

public enum GpuVendor { Unknown, Nvidia, Amd, Intel }
public static class GpuBrand
{
    // Manufacturer identity comes from the hardware backend, never from an editable display label.
    public static string? Wordmark(GpuVendor vendor) => vendor switch
    {
        GpuVendor.Nvidia => "NVIDIA", GpuVendor.Amd => "AMD", GpuVendor.Intel => "intel", _ => null
    };
}
public sealed record QuotaWindow(string Id, string Label, double? UsedPercent, DateTimeOffset? ResetsAt,
    double? Used = null, double? Limit = null, string? Unit = null, double? Remaining = null, bool AccountWindow = true);
public sealed record Reading(string Id, string Name, DateTimeOffset CapturedAt, double? Percent = null,
    double? Temperature = null, ulong? UsedBytes = null, ulong? TotalBytes = null,
    IReadOnlyList<QuotaWindow>? Windows = null, string Source = "", string? Unavailable = null,
    string Activity = "Atividade não informada pela fonte", GpuVendor Vendor = GpuVendor.Unknown, string? Plan = null,
    double? ReadRate = null, double? WriteRate = null, string? HardwareName = null, ulong? SharedUsedBytes = null, string? DuplicateOf = null,
    // Free space of a disk when the source gives no total (the service's discos[].livre_gb). Integrated: null = decide by the id text (the old rule).
    ulong? FreeBytes = null, bool? Integrated = null);
public sealed record IndicatorPreference(string Id, string Label, bool Enabled = true, bool ShowTemperature = true, bool ShowFreeSpace = true, bool ShowRates = false);
public sealed class Preferences
{
    public int SchemaVersion { get; set; } = 1;
    public string? MonitorId { get; set; }
    public string? ClaudeWorkingDirectory { get; set; }
    public string? CodexWorkingDirectory { get; set; }
    // True once the CLI folders and Claude accounts were handed to servico.json (ServiceBinding). Those fields stay here as a mirror for the bar until the UI reads the service files.
    public bool ServiceMigrated { get; set; }
    // Where this profile was loaded from or saved to; the service files of an isolated profile sit beside it. Not part of the file.
    [System.Text.Json.Serialization.JsonIgnore] public string? SourcePath { get; set; }
    public DisplayOptions Displays { get; set; } = new();
    public bool MemoryNominal { get; set; } = true;
    public bool StackedQuotas { get; set; } = true;
    public bool DetailedCountdown { get; set; } = true;
    public bool ShowQuotaReset { get; set; } = true;
    public bool ResetAlerts { get; set; } = true;
    // Opt-in, off by default: writes only the current physical reading to atual.json every 5 s (see TelemetryExport).
    public bool ExportTelemetry { get; set; }
    // Theme of the options window only: "dark" (factory) or "system". Strip, tray and detail follow the system as before.
    public string SettingsTheme { get; set; } = "dark";
    public static string NormalizeSettingsTheme(string? theme) => theme == "system" ? "system" : "dark";
    // GPU memory shown on the strip, tray and widget: "dedicated" (factory), "shared" or "both". Absent or unknown = dedicated.
    // Shared use is read from the D3D counters; its limit and a combined total are not exposed by the sensor backend, so "total" is not offered.
    public string GpuMemory { get; set; } = "dedicated";
    public static string NormalizeGpuMemory(string? mode) => mode is "shared" or "both" ? mode : "dedicated";
    // GPU identity bookkeeping (R4c). DevicePci: indicator id -> "<vendor>:<device>@<bus>:<dev>.<fn>" of the GPU it was last matched to, so a
    // changed gpu:<n> order is matched again by the PCI address. GpuAliases: LibreHardwareMonitor id of the old profile -> migrated id, used only
    // when the app collects by itself (no service), so the old collector never adds the same GPU a second time.
    public Dictionary<string, string> DevicePci { get; set; } = [];
    public Dictionary<string, string> GpuAliases { get; set; } = [];
    public string CanonicalId(string id) => GpuAliases is not null && GpuAliases.TryGetValue(id, out var target) ? target : id;
    public List<IndicatorPreference> Indicators { get; set; } = Defaults();
    // Extra Claude accounts (CLAUDE_CONFIG_DIR + label). The main account (~/.claude) is the "claude" indicator and is never listed. Factory default: none.
    public List<ClaudeAccount> ClaudeAccounts { get; set; } = [];
    // Folders the person told NexoBar to stop offering after automatic detection.
    public List<string> IgnoredClaudeDirs { get; set; } = [];
    // Adds logged-in accounts found in the usual places. Runs at app start and when the options open, never per query cycle.
    public bool DetectClaudeAccounts(string? home = null, IEnumerable<string>? environmentDirs = null)
    {
        home ??= Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
        environmentDirs ??= new[] { EnvironmentVariableTarget.Process, EnvironmentVariableTarget.User, EnvironmentVariableTarget.Machine }
            .Select(t => Environment.GetEnvironmentVariable("CLAUDE_CONFIG_DIR", t)).OfType<string>();
        IgnoredClaudeDirs = (IgnoredClaudeDirs ?? []).Select(ClaudeSources.Normalize).OfType<string>().Distinct(StringComparer.OrdinalIgnoreCase).Take(ClaudeSources.MaximumIgnored).ToList();
        bool changed = false;
        foreach (var (dir, _) in ClaudeSources.Discover(home, environmentDirs, ClaudeAccounts, IgnoredClaudeDirs))
        {
            if (ClaudeAccounts.Count >= ClaudeSources.MaximumAccounts) break;
            ClaudeAccounts.Add(new("Claude " + (ClaudeAccounts.Count + 2), dir, null, true)); changed = true;
        }
        changed |= SyncClaudeAccounts(home);
        return MarkDesktopAccount(ClaudeSources.DesktopIdentity(), home) | changed;
    }
    // Ids whose default label was already swapped for "Claude Desktop"; a name the person chose later is never touched again.
    public List<string> DesktopMarkedIds { get; set; } = [];
    public const string DesktopLabel = "Claude Desktop";
    // "claude" (main) or the id of the CLI account that reads the same account as the Desktop; null when none or no Desktop.
    public string? DesktopSourceId(ClaudeIdentity? desktop, string? home = null)
    {
        if (desktop is null) return null;
        home ??= Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
        if (ClaudeSources.Identity(null, home)?.Key == desktop.Key) return ClaudeSources.MainId;
        return ClaudeAccounts.FirstOrDefault(a => ClaudeSources.Identity(a.ConfigDir, home)?.Key == desktop.Key)?.Id;
    }
    // Suggests the "Claude Desktop" label once, only over the default names ("Claude", "Claude N").
    public bool MarkDesktopAccount(ClaudeIdentity? desktop, string? home = null)
    {
        DesktopMarkedIds ??= [];
        if (DesktopSourceId(desktop, home) is not { } id || DesktopMarkedIds.Contains(id)) return false;
        DesktopMarkedIds.Add(id); if (DesktopMarkedIds.Count > 64) DesktopMarkedIds.RemoveAt(0);
        int at = Indicators.FindIndex(p => p.Id == id);
        if (at >= 0 && System.Text.RegularExpressions.Regex.IsMatch(Indicators[at].Label, @"^Claude( \d+)?$"))
        {
            Indicators[at] = Indicators[at] with { Label = DesktopLabel };
            int account = ClaudeAccounts.FindIndex(a => a.Id == id);
            if (account >= 0) ClaudeAccounts[account] = ClaudeAccounts[account] with { Label = DesktopLabel };
        }
        return true;
    }
    public bool IgnoreClaudeAccount(string configDir)
    {
        if (ClaudeSources.Normalize(configDir) is not { } dir) return false;
        if (!IgnoredClaudeDirs.Contains(dir, StringComparer.OrdinalIgnoreCase) && IgnoredClaudeDirs.Count < ClaudeSources.MaximumIgnored) IgnoredClaudeDirs.Add(dir);
        ClaudeAccounts.RemoveAll(a => string.Equals(ClaudeSources.Normalize(a.ConfigDir), dir, StringComparison.OrdinalIgnoreCase));
        return SyncClaudeAccounts();
    }
    public static bool IsProvider(string id) => Providers.Contains(id) || ClaudeSources.IsClaudeId(id);
    // Keeps one indicator per extra account (after the last Claude one) and drops indicators of removed accounts.
    public bool SyncClaudeAccounts(string? home = null)
    {
        home ??= Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
        var clean = ClaudeSources.Sanitize(ClaudeAccounts, ClaudeSources.MainConfigDir(home));
        bool changed = !clean.SequenceEqual(ClaudeAccounts ?? []);
        ClaudeAccounts = clean;
        var ids = clean.Select(a => a.Id).ToHashSet();
        changed |= Indicators.RemoveAll(p => p.Id.StartsWith("claude:", StringComparison.Ordinal) && !ids.Contains(p.Id)) > 0;
        foreach (var account in clean.Where(a => !Indicators.Any(p => p.Id == a.Id)))
        {
            Indicators.Insert(Indicators.FindLastIndex(p => ClaudeSources.IsClaudeId(p.Id)) + 1, new(account.Id, account.Label));
            changed = true;
        }
        return SyncWidgetSlots() | changed;
    }
    public static readonly string[] Providers = ["claude", "codex", "kiro", "copilot", "antigravity", "cursor", "grok", "opencode", "glm"];
    public static List<IndicatorPreference> Defaults() => [new("cpu", "CPU"), new("memory", "RAM"),
        new("claude", "Claude"), new("codex", "Codex"), new("kiro", "Kiro"), new("copilot", "Copilot", false),
        new("antigravity", "Antigravity"), new("cursor", "Cursor", false), new("grok", "Grok", false),
        new("opencode", "OpenCode Go", false), new("glm", "GLM", false)];
    // Missing GPUs stay in preferences, so rediscovery never loses label/order/visibility.
    // GPUs and disks are discovered devices: shown only while present in the latest reading.
    public static bool IsDevice(string id) => id.StartsWith("gpu:", StringComparison.Ordinal) || id.StartsWith("disk:", StringComparison.Ordinal);
    public bool Discover(IEnumerable<Reading> readings)
    {
        bool changed = false;
        var all = readings.ToArray();
        foreach (var reading in all.Where(r => IsDevice(r.Id)))
            if (!Indicators.Any(p => p.Id == reading.Id))
            {
                // Short default names (GPU, SSD) in the order CPU · GPU · SSD · RAM; the hardware name stays restorable.
                bool gpu = reading.Id.StartsWith("gpu:", StringComparison.Ordinal), integrated = gpu && IsIntegrated(reading);
                string label = gpu ? integrated ? "GPU integrada" : "GPU" : reading.Name;
                for (int n = 2; Indicators.Any(p => p.Label == label); n++) label = (gpu ? integrated ? "GPU integrada" : "GPU" : reading.Name) + " " + n;
                bool enabled = !(integrated && all.Any(r => r.Id.StartsWith("gpu:", StringComparison.Ordinal) && !IsIntegrated(r)));
                int index = Indicators.FindLastIndex(p => p.Id == "cpu" || p.Id.StartsWith("gpu:", StringComparison.Ordinal) || (!gpu && IsDevice(p.Id))) + 1;
                Indicators.Insert(index, new(reading.Id, label, enabled));
                changed = true;
            }
        return SyncWidgetSlots() | changed;
    }
    // The service says it by manufacturer and memory (DeviceId.IsIntegrated); the old collector's identifier still carries the word.
    static bool IsIntegrated(Reading reading) => reading.Integrated ?? reading.Id.Contains("integrated", StringComparison.OrdinalIgnoreCase);
    // Ids of the enabled indicators in preference order (what the slots can show) and of all indicators.
    public List<string> EnabledIds() => Indicators.Where(p => p.Enabled).Select(p => p.Id).ToList();
    // Fresh profile: three factory slots from the enabled indicators; every current indicator is already known.
    public void EnsureWidgetSlots()
    {
        Displays ??= new();
        if (Displays.WidgetSlots is not null) return;
        Displays.WidgetSlots = WidgetSlotOps.Factory(EnabledIds());
        Displays.WidgetKnownIds = WidgetSlotOps.NormalizeKnownIds(Indicators.Select(p => p.Id));
        Displays.WidgetRotate = false;
        Displays.Normalize();
    }
    // Keeps the slots in step with the indicators: new ones join slots that accept them, removed Claude accounts leave. No-op before migration.
    public bool SyncWidgetSlots()
    {
        if (Displays?.WidgetSlots is null) return false;
        var all = Indicators.Select(p => p.Id).ToList();
        bool changed = WidgetSlotOps.Forget(Displays, all);
        return WidgetSlotOps.AutoAddNew(Displays, EnabledIds(), all) | changed;
    }
    public static string DefaultLabel(string id) => Defaults().FirstOrDefault(p => p.Id == id)?.Label ?? id;
    public void Move(string id, int direction)
    {
        int from = Indicators.FindIndex(x => x.Id == id), to = from + Math.Sign(direction);
        if (from >= 0 && to >= 0 && to < Indicators.Count) (Indicators[from], Indicators[to]) = (Indicators[to], Indicators[from]);
    }
    public static Preferences Load(string path)
    {
        var loaded = LoadFile(path); loaded.SourcePath = path; return loaded;
    }
    static Preferences LoadFile(string path)
    {
        try
        {
            if (!File.Exists(path) || new FileInfo(path).Length > 128 * 1024) return Fresh();
            var result = JsonSerializer.Deserialize<Preferences>(File.ReadAllText(path));
            if (result is null || result.SchemaVersion != 1 || result.Indicators is null) return Fresh();
            result.Indicators = result.Indicators.Where(x => x is not null && !string.IsNullOrWhiteSpace(x.Id))
                .DistinctBy(x => x.Id).Select(x => x with { Label = SafeLabel(x.Label, x.Id) }).Take(128).ToList();
            foreach (var item in Defaults()) if (!result.Indicators.Any(p => p.Id == item.Id)) result.Indicators.Add(item);
            result.GpuMemory = NormalizeGpuMemory(result.GpuMemory);
            result.ClaudeAccounts ??= []; result.IgnoredClaudeDirs ??= []; result.DesktopMarkedIds ??= [];
            result.DevicePci = (result.DevicePci ?? []).Where(x => WidgetPaging.ValidId(x.Key) && DeviceId.PciKey(x.Value) is not null).Take(64).ToDictionary(x => x.Key, x => x.Value);
            result.GpuAliases = (result.GpuAliases ?? []).Where(x => WidgetPaging.ValidId(x.Key) && WidgetPaging.ValidId(x.Value) && IsDevice(x.Value)).Take(64).ToDictionary(x => x.Key, x => x.Value);
            // Displays is cleaned before the sync so the slot sync never meets corrupt data (and never re-normalizes on the sensor tick).
            result.Displays ??= new();
            result.Displays.Normalize();
            result.SyncClaudeAccounts();
            result.SettingsTheme = NormalizeSettingsTheme(result.SettingsTheme);
            // Once, after the accounts are synced: three slots from the old global layout. SchemaVersion stays 1 so an older version still loads the file.
            if (result.Displays.WidgetSlots is null) WidgetSlotOps.Migrate(result.Displays, result.EnabledIds(), result.Indicators.Select(p => p.Id).ToList());
            else result.SyncWidgetSlots();
            result.Displays.Normalize();
            return result;
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or JsonException) { return Fresh(); }
    }
    static Preferences Fresh() { var fresh = new Preferences(); fresh.EnsureWidgetSlots(); return fresh; }
    public void Save(string path)
    {
        SourcePath = path;
        Displays ??= new();
        Displays.Normalize();
        Directory.CreateDirectory(Path.GetDirectoryName(path)!);
        string temporary = path + ".new";
        File.WriteAllText(temporary, JsonSerializer.Serialize(this, new JsonSerializerOptions { WriteIndented = true }));
        File.Move(temporary, path, true);
    }
    public static string SafeLabel(string? label, string fallback) => string.IsNullOrWhiteSpace(label) ? fallback :
        new string(label.Where(c => !char.IsControl(c)).Take(64).ToArray()).Trim();
}

public static class Presentation
{
    // The plan is shown only as the client reported it in the same reading; a failed reading drops it.
    public static string Name(string label, Reading reading) => string.IsNullOrWhiteSpace(reading.Plan) ? label : label + " " + reading.Plan;
    public static string? PlanName(string? raw)
    {
        string text = (raw ?? "").Trim();
        return text.Length is 0 or > 40 || text.Any(char.IsControl) ? null : CultureInfo.InvariantCulture.TextInfo.ToTitleCase(text.ToLowerInvariant());
    }
    // Thin spaces (U+2009) keep the top row narrow: CPU · GPU · SSD · RAM must fit the default width.
    public const string Separator = "\u2009·\u2009";
    public static string Percent(double? value) => value is not { } v || !double.IsFinite(v) || v < 0 ? "—" :
        v is > 0 and < 1 ? "<1%" : v is > 99 and < 100 ? "99%" : $"{v:0}%";
    public static string Bytes(ulong? value) => value is { } v ? (v / 1073741824d).ToString("0.#", CultureInfo.CurrentCulture) + " GB" : "—";
    // Whole unit names (MB/GB/TB): a bare "G" was ambiguous on the bar.
    public static string Size(ulong bytes) => bytes switch
    {
        >= 1UL << 40 => (bytes / 1099511627776d).ToString("0.#", CultureInfo.CurrentCulture) + " TB",
        >= 1UL << 30 => $"{bytes / 1073741824d:0} GB",
        _ => $"{bytes / 1048576d:0} MB",
    };
    public static string Countdown(DateTimeOffset? reset, DateTimeOffset now, bool detailed)
    {
        if (reset is null) return "";
        var span = reset.Value - now;
        if (span <= TimeSpan.Zero) return "aguardando confirmação";
        int days = (int)span.TotalDays, hours = (int)span.TotalHours, minutes = (int)span.TotalMinutes;
        return days > 0 ? $"{days}d" + (detailed ? $"{span.Hours}h" : "") :
            hours > 0 ? $"{hours}h" + (detailed ? $"{span.Minutes}m" : "") : minutes > 0 ? $"{minutes}m" : "<1m";
    }
    public static IReadOnlyList<string> QuotaLines(Reading r, Preferences p, DateTimeOffset now)
        => QuotaDisplayLines(r, now, p.StackedQuotas, includeWindowLabels: true,
            showQuotaReset: p.ShowQuotaReset, detailedCountdown: p.DetailedCountdown);
    public static IReadOnlyList<string> QuotaDisplayLines(Reading reading, DateTimeOffset now,
        bool stacked, bool includeWindowLabels, bool showQuotaReset, bool detailedCountdown)
    {
        if (reading.Unavailable is not null) return ["—"];
        var strings = (reading.Windows ?? []).Where(window => window.AccountWindow).Select(window =>
            (includeWindowLabels ? window.Label + " " : "") + QuotaValue(window) +
            (showQuotaReset && window.ResetsAt is not null ? Separator + Countdown(window.ResetsAt, now, detailedCountdown) : "")).ToArray();
        if (strings.Length == 0) return ["—"];
        return stacked && strings.Length > 1 ? strings : [string.Join("  |  ", strings)];
    }
    public static string QuotaValue(QuotaWindow w) => w.UsedPercent is not null ? Percent(w.UsedPercent) :
        w.Remaining is { } remaining ? $"{remaining:0.#} restantes" : w.Used is { } used ? $"{used:0.#} utilizados" : "—";
    public static string Metric(Reading r, IndicatorPreference pref, Preferences p)
    {
        string value = r.Id == "memory" && p.MemoryNominal ? r.UsedBytes is { } used && r.TotalBytes is { } total ?
            $"{used / 1073741824d:0.#}/{total / 1073741824d:0} GB" : "—" : Percent(r.Percent);
        bool disk = r.Id.StartsWith("disk:", StringComparison.Ordinal);
        // Disks: active time, read/write rates (Resource Monitor), temperature, then free space when enabled.
        if (disk && pref.ShowRates && r.ReadRate is { } read && r.WriteRate is { } write) value += Separator + Rates(read, write);
        value += pref.ShowTemperature && r.Id != "memory" && r.Temperature is { } temperature ? $"{Separator}{temperature:0}°C" : "";
        if (disk && pref.ShowFreeSpace && FreeSpace(r) is { } free) value += $"{Separator}{Size(free)} livre";
        // GPUs: dedicated memory used/total in GB, the same shape as the nominal Memória ("1,7/24 GB"); only when the sensor reports both.
        if (r.Id.StartsWith("gpu:", StringComparison.Ordinal) && GpuMemoryText(r, p.GpuMemory) is { } vram) value += Separator + vram;
        return value;
    }
    // The free bytes of a disk: given directly (service) or total minus used (the old collector).
    public static ulong? FreeSpace(Reading r) => r.FreeBytes ?? (r.UsedBytes is { } used && r.TotalBytes is { } total && total >= used ? total - used : null);
    public static string? GpuMemoryText(Reading r, string? mode)
    {
        string? dedicated = r.UsedBytes is { } used && r.TotalBytes is { } total && total > 0 && total >= used ? $"{used / 1073741824d:0.#}/{total / 1073741824d:0} GB" : null;
        string? shared = r.SharedUsedBytes is { } s ? $"{s / 1073741824d:0.#} GB comp." : null;
        return Preferences.NormalizeGpuMemory(mode) switch
        {
            "shared" => shared ?? dedicated,
            "both" => dedicated is not null && shared is not null ? dedicated + Separator + shared : dedicated ?? shared,
            _ => dedicated
        };
    }
    // GPU detail: dedicated and shared memory apart, as Task Manager shows them. The strip and the widget keep only the dedicated figure.
    public static IReadOnlyList<string> GpuMemoryLines(Reading r)
    {
        List<string> lines = [];
        if (r.UsedBytes is not null || r.TotalBytes is not null) lines.Add("Dedicada: " + Bytes1(r.UsedBytes) + " / " + Bytes1(r.TotalBytes) + " GB");
        if (r.SharedUsedBytes is { } shared) lines.Add("Compartilhada: " + Bytes1(shared) + " GB em uso");
        return lines;
    }
    private static string Bytes1(ulong? value) => value is { } v ? (v / 1073741824d).ToString("0.0", CultureInfo.CurrentCulture) : "—";
    public static IReadOnlyList<string> MetricLines(Reading r, IndicatorPreference pref, Preferences p) => [Metric(r, pref, p)];
    // One shared unit keeps the pair short: "L 1,2 E 0,4 MB/s".
    public static string Rates(double read, double write)
    {
        bool mega = Math.Max(read, write) >= 1048576; double unit = mega ? 1048576 : 1024;
        string Format(double v) => (v / unit).ToString(mega && v / unit < 10 ? "0.0" : "0", CultureInfo.CurrentCulture);
        return $"L {Format(read)} E {Format(write)} {(mega ? "MB/s" : "KB/s")}";
    }
}

public sealed class History
{
    private readonly Dictionary<string, Queue<(DateTimeOffset At, double Value)>> samples = [];
    public void Add(Reading reading, DateTimeOffset now)
    {
        Prune(now);
        if (reading.Unavailable is not null || reading.Percent is not { } value || !double.IsFinite(value)) return;
        if (!samples.TryGetValue(reading.Id, out var queue)) samples[reading.Id] = queue = new();
        queue.Enqueue((now, value));
    }
    public void Prune(DateTimeOffset now)
    {
        foreach (var queue in samples.Values) while (queue.TryPeek(out var first) && now - first.At >= TimeSpan.FromMinutes(5)) queue.Dequeue();
    }
    public IReadOnlyList<(DateTimeOffset At, double Value)> Get(string id, DateTimeOffset now)
    {
        Prune(now); return samples.TryGetValue(id, out var queue) ? queue.ToArray() : [];
    }
}

public sealed class ResetWatcher
{
    private readonly Dictionary<string, QuotaWindow> previous = [];
    public IReadOnlyList<string> Observe(Reading reading)
    {
        if (reading.Unavailable is not null) return [];
        List<string> resets = [];
        foreach (var window in reading.Windows ?? [])
        {
            string key = reading.Id + ":" + window.Id;
            // A clock reaching zero alone is never evidence; require a new reset AND reduced usage.
            if (previous.TryGetValue(key, out var old) && old.ResetsAt is { } oldReset && window.ResetsAt is { } newReset &&
                newReset > oldReset && old.UsedPercent is { } oldUsed && window.UsedPercent is { } newUsed && newUsed < oldUsed)
                resets.Add(window.Label);
            previous[key] = window;
        }
        return resets;
    }
}
