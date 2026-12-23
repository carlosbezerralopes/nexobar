using System.Runtime.CompilerServices;
using System.Text.Json;
using System.Text.Json.Nodes;
using NexoBar.Core;

int count = 0;
void Check(bool condition, string label) { if (!condition) throw new Exception("FAIL " + label); count++; Console.WriteLine("PASS " + label); }
void Reject(Action action, string label)
{
    try { action(); } catch (Exception e) when (e is FormatException or JsonException) { Check(true, label); return; }
    throw new Exception("FAIL " + label + " accepted invalid input");
}
var now = DateTimeOffset.Parse("2026-10-23T12:00:00Z");
string Claude(string captured, string windows, int version = 1, string provider = "claude") =>
    $$"""{"schemaVersion":{{version}},"provider":"{{provider}}","capturedAt":"{{captured}}","windows":{{windows}}} """;
const string weekly = """[{"id":"weekly_all","usedPercent":0,"resetsAt":1793000000}]""";
var single = QuotaParsers.Claude(Claude("2026-10-23T11:59:00Z", weekly), now);
Check(single.Windows is { Count: 1 } && single.Windows[0].Id == "weekly_all" && single.Windows[0].UsedPercent == 0, "Claude weekly only and explicit zero");
var prefs = new Preferences { StackedQuotas = true };
Check(Presentation.QuotaLines(single, prefs, now).Count == 1, "weekly only no phantom session in stacked layout");
var dual = QuotaParsers.Claude(Claude("2026-10-23T11:59:00.123Z", """[{"id":"weekly_all","usedPercent":12.3,"resetsAt":1793000000},{"id":"session","usedPercent":38,"resetsAt":null}]"""), now);
Check(dual.Windows is { Count: 2 } && dual.Windows[0].Id == "session", "Claude session sorted before weekly");
Check(Presentation.QuotaLines(dual, prefs, now).Count == 2, "two real windows stacked");
prefs.StackedQuotas = false;
Check(Presentation.QuotaLines(dual, prefs, now).Count == 1 && Presentation.QuotaLines(dual, prefs, now)[0].Contains('|'), "two windows horizontal default");
Check(new Preferences().StackedQuotas && new Preferences().DetailedCountdown && new Preferences().MemoryNominal && new Preferences().ResetAlerts, "presentation defaults");
Reject(() => QuotaParsers.Claude(Claude("2026-10-23T11:30:00Z", weekly), now), "Claude age exactly 30m refused");
Reject(() => QuotaParsers.Claude(Claude("2026-10-23T11:29:00Z", weekly), now), "Claude stale refused");
Reject(() => QuotaParsers.Claude(Claude("2026-10-23T12:00:01Z", weekly), now), "Claude future refused");
Reject(() => QuotaParsers.Claude(Claude("2026-10-23T11:59:00", weekly), now), "Claude local timestamp refused");
Reject(() => QuotaParsers.Claude(Claude("2026-10-23T11:59:00+00:00", weekly), now), "Claude UTC receipt requires Z");
Reject(() => QuotaParsers.Claude(Claude("2026-10-23T11:59:00Z", "[]"), now), "Claude empty refused");
Reject(() => QuotaParsers.Claude(Claude("2026-10-23T11:59:00Z", weekly, 2), now), "Claude unknown schema refused");
Reject(() => QuotaParsers.Claude(Claude("2026-10-23T11:59:00Z", weekly, provider: "codex"), now), "Claude wrong provider refused");
foreach (string value in new[] { "null", "-1", "101", "\"20\"", "true" })
    Reject(() => QuotaParsers.Claude(Claude("2026-10-23T11:59:00Z", "[{\"id\":\"session\",\"usedPercent\":" + value + ",\"resetsAt\":null}]"), now), "Claude invalid percent " + value);
Reject(() => QuotaParsers.Claude(Claude("2026-10-23T11:59:00Z", """[{"id":"session","resetsAt":null}]"""), now), "Claude missing percent");
Reject(() => QuotaParsers.Claude(Claude("2026-10-23T11:59:00Z", """[{"id":"session","usedPercent":0}]"""), now), "Claude missing resetsAt rejected");
Reject(() => QuotaParsers.Claude(Claude("2026-10-23T11:59:00Z", """[{"id":"session","usedPercent":0,"resetsAt":1793000000000}]"""), now), "Claude milliseconds rejected");
Reject(() => QuotaParsers.Claude(Claude("2026-10-23T11:59:00Z", """[{"id":"session","usedPercent":0,"resetsAt":"2026-10-24"}]"""), now), "Claude string reset rejected");
Reject(() => QuotaParsers.Claude(Claude("2026-10-23T11:59:00Z", """[{"id":"session","usedPercent":0,"resetsAt":null},{"id":"session","usedPercent":1,"resetsAt":null}]"""), now), "Claude duplicate id rejected");
Reject(() => QuotaParsers.Claude(Claude("2026-10-23T11:59:00Z", """[{"id":"model_x","usedPercent":0,"resetsAt":null}]"""), now), "Claude unknown window rejected");
Reject(() => QuotaParsers.Claude(Claude("2026-10-23T11:59:00Z", weekly).Replace("\"provider\":", "\"extra\":1,\"provider\":"), now), "Claude unknown root field rejected");
Reject(() => QuotaParsers.Claude(Claude("2026-10-23T11:59:00Z", """[{"id":"session","usedPercent":0,"resetsAt":null,"extra":1}]"""), now), "Claude unknown window field rejected");
Reject(() => QuotaParsers.Claude(Claude("2026-10-23T11:59:00Z", weekly).Replace("\"provider\":", "\"provider\":\"claude\",\"provider\":"), now), "Claude duplicate root field rejected");
Check(QuotaParsers.Claude(Claude("2026-10-23T11:59:00Z", """[{"id":"session","usedPercent":0.4,"resetsAt":1793000000.25}]"""), now).Windows![0].ResetsAt == DateTimeOffset.UnixEpoch.AddSeconds(1793000000.25), "Claude fractional Unix seconds match producer");
Reject(() => QuotaParsers.Claude(new string(' ', 16385), now), "Claude bounded payload");
Reject(() => QuotaParsers.Claude(Claude("2026-10-23T11:59:00Z", """[{"id":"session","usedPercent":20,"resetsAt":1790000000}]"""), now), "Claude expired window not reused");
Reject(() => QuotaParsers.Claude("{", now), "Claude corrupt json");
Check(QuotaParsers.Claude(Claude("2026-10-23T11:30:01Z", weekly), now).Unavailable is null, "Claude just below 30m fresh");
var codex = QuotaParsers.Codex("""{"id":2,"result":{"rateLimitsByLimitId":{"codex":{"limitId":"codex","secondary":{"usedPercent":23,"windowDurationMins":10080,"resetsAt":1793000000}},"spark":{"primary":{"usedPercent":99,"resetsAt":1793000000}}}}} """, now);
Check(codex.Windows is { Count: 2 } && codex.Windows[0].Label == "Semanal" && !codex.Windows[1].AccountWindow, "Codex weekly and model quotas preserve roles");
Check(Presentation.QuotaLines(codex, prefs, now).Count == 1 && !Presentation.QuotaLines(codex, prefs, now)[0].Contains("spark"), "Codex model quota never substitutes account session");
Check(QuotaParsers.Codex("""{"result":{"rateLimits":{"primary":{"usedPercent":0}}}}""", now).Percent == 0, "Codex legacy bucket explicit zero");
Reject(() => QuotaParsers.Codex("""{"result":{"rateLimitsByLimitId":{"spark":{"primary":{"usedPercent":3}}}}}""", now), "Codex no account limits rejected");
Reject(() => QuotaParsers.Codex("""{"result":{"rateLimits":{"primary":{"usedPercent":null}}}}""", now), "Codex null not zero");
Reject(() => QuotaParsers.Codex("""{"error":{"code":401}}""", now), "Codex RPC error no stale fallback");
var copilot = QuotaParsers.Copilot("""{"quota_reset_date":"2026-11-01T00:00:00Z","quota_snapshots":{"premium_interactions":{"entitlement":300,"remaining":240},"chat":{"unlimited":true}}}""", now);
Check(copilot.Windows is { Count: 1 } && copilot.Percent == 20 && copilot.Windows[0].Used == 60, "Copilot explicit entitlement remaining calculation");
var remainingOnly = QuotaParsers.Copilot("""{"quota_snapshots":{"premium_interactions":{"remaining":12}}}""", now);
Check(remainingOnly.Windows![0].UsedPercent is null && Presentation.QuotaValue(remainingOnly.Windows[0]) == "12 restantes", "Copilot no invented denominator");
Reject(() => QuotaParsers.Copilot("""{"quota_snapshots":{"chat":{"unlimited":true}}}""", now), "Copilot unlimited not fake zero");
var kiro = QuotaParsers.Kiro("Credits\n████░░ 22% (11 of 50 covered)\nresets on 2026-11-01\nBonus credits: 2/10", now);
Check(kiro.Percent == 22 && kiro.Windows is { Count: 2 } && kiro.Windows[0].Limit == 50, "Kiro own usage and bonus preserved");
Check(QuotaParsers.Kiro("░░ 0% resets on 1/2", now).Windows![0].ResetsAt?.Year == 2027, "Kiro next-year reset MM/DD");
Reject(() => QuotaParsers.Kiro("login required ███ 20%", now), "Kiro auth failure rejected");
Reject(() => ClaudeNativeUsage.RejectBlocked("Welcome to Claude Code\nLet's get started.\nChoose the text style that looks best with your terminal"), "Claude first-run theme screen refused without answering");
try { ClaudeNativeUsage.RejectBlocked("Choose the text style"); } catch (FormatException e) { Check(e.Message.Contains("configuração inicial"), "first-run message tells the person to finish setup in the terminal"); }
var agy = QuotaParsers.Antigravity("Gemini Models\tWeekly Limit Remaining\t0%\t2026-12-19T17:13:10Z\n", now);
Check(agy.Id == "antigravity" && agy.Windows is [{ Label: "Semana", UsedPercent: 100 }] && agy.Windows[0].ResetsAt == new DateTimeOffset(2026, 12, 19, 17, 13, 10, TimeSpan.Zero) && agy.Percent == 100, "Antigravity agy output: remaining becomes used, weekly window with reset");
var agyTwo = QuotaParsers.Antigravity("Quota:\n\u001b[0mGemini Models\tFive Hour Limit Remaining\t75.5%\t2026-12-14T20:00:00Z\nGemini Models\tWeekly Limit Remaining\t40%\t2026-12-19T17:00:00Z\n", now);
Check(agyTwo.Windows!.Count == 2 && agyTwo.Windows[0].Label == "5h" && Math.Abs(agyTwo.Windows[0].UsedPercent!.Value - 24.5) < 1e-9 && agyTwo.Windows[1].UsedPercent == 60, "Antigravity two windows, optional Quota header and ANSI ignored");
Reject(() => QuotaParsers.Antigravity("nothing useful", now), "Antigravity unrecognised output rejected");
Reject(() => QuotaParsers.Antigravity("Please log in", now), "Antigravity login prompt rejected");
Check(ProviderSetup.HasWindowsReader("antigravity") && !ProviderSetup.HasWindowsReader("cursor") && ProviderSetup.Requirement("claude")!.Contains("pasta") && ProviderSetup.Requirement("antigravity")!.Contains("agy") &&
    ProviderSetup.Requirement("copilot")!.Contains("gh auth login") && ProviderSetup.Requirement("cpu") is null && Preferences.Providers.All(id => ProviderSetup.Requirement(id) is not null), "every AI indicator explains what to set up in the terminal");
Check(ProviderSetup.UnavailableText("claude") == "indisponível · login na CLI" && ProviderSetup.UnavailableText("cursor") == "sem leitura no Windows" && ProviderSetup.UnavailableText("cpu") == "indisponível", "widget unavailable text points at the CLI login");
// Factory defaults (the owner's layout, by indicator type, never by device id).
var factory = new Preferences(); var factoryDisplays = factory.Displays;
Check(factoryDisplays.WidgetLayout == "customRows" && factoryDisplays.WidgetWidth == 600 && factoryDisplays.WidgetItemsPerPage == 8 && factoryDisplays.WidgetRowGap == 4 && factoryDisplays.WidgetAlignment == "left" &&
    !factoryDisplays.WidgetRotate && factoryDisplays.WidgetRotationSeconds == 5 && factoryDisplays.WidgetPauseOnHover && factory.StackedQuotas && factory.DetailedCountdown && factory.ShowQuotaReset && factory.ResetAlerts && factory.MemoryNominal, "factory widget defaults");
Check(factory.Indicators.Where(p => p.Enabled).Select(p => p.Id).SequenceEqual(["cpu", "memory", "claude", "codex", "kiro", "antigravity"]) && factory.Indicators.First(p => p.Id == "memory").Label == "RAM", "factory enabled indicators");
var factoryIds = new List<string> { "cpu", "memory", "claude", "antigravity", "kiro", "codex" };
factoryDisplays.EnsurePlacements(["gpu:/gpu-nvidia/0", "disk:0"]);
var factoryCells = WidgetPaging.LayoutPage(["cpu", "gpu:/gpu-nvidia/0", "memory", "disk:0", "claude", "antigravity", "kiro", "codex"], x => x, 0, factoryDisplays.WidgetItemsPerPage, factoryDisplays.WidgetLayout, factoryDisplays.WidgetPlacements);
Check(string.Join(",", factoryCells.Where(c => c.Row == 0).OrderBy(c => c.Column).Select(c => c.Item)) == "cpu,gpu:/gpu-nvidia/0,memory,disk:0" &&
    string.Join(",", factoryCells.Where(c => c.Row == 1).OrderBy(c => c.Column).Select(c => c.Item)) == "claude,antigravity,kiro,codex", "factory layout: CPU GPU RAM SSD above Claude Antigravity Kiro Codex");
Check(!DisplayOptions.DefaultPlacements().Any(x => Preferences.IsDevice(x.Id)), "factory placements carry no machine-specific device id");
var sensorNow = DateTimeOffset.UtcNow;
var sensorJson = SensorProtocol.Serialize(new(1, sensorNow, 71.5, [new(0, "ADATA SM2P41D3", 44), new(1, "\u0007HD", 900)]));
var sensorSnapshot = SensorProtocol.Parse(sensorJson, sensorNow);
Check(sensorSnapshot is { CpuTemperature: 71.5 } && sensorSnapshot.Disks[0].Temperature == 44 && sensorSnapshot.Disks[1].Temperature is null && sensorSnapshot.Disks[1].Name == "HD", "sensor snapshot sanitized: out-of-range temperature and control chars dropped");
Check(SensorProtocol.Parse(sensorJson, sensorNow.AddMinutes(1)) is null && SensorProtocol.Parse("{\"SchemaVersion\":2}", sensorNow) is null && SensorProtocol.Parse("not json", sensorNow) is null, "sensor snapshot stale/unknown/invalid refused");
// Same text as crates/nexobar-sensores-cpu/src/amostra.rs (DOURADA): the Rust helper's output parses here.
const string rustSensorGolden = """{"SchemaVersion":1,"CapturedAt":"2026-12-15T12:00:00.5000000+00:00","CpuTemperature":47.0,"Disks":[{"DiskNumber":0,"Name":"Samsung SSD 9100 PRO 2TB","Temperature":32.0},{"DiskNumber":1,"Name":"Disco 1","Temperature":null}],"CpuStatus":null}""";
var rustSensor = SensorProtocol.Parse(rustSensorGolden, new DateTimeOffset(2026, 12, 15, 12, 0, 10, TimeSpan.Zero));
Check(rustSensor is { CpuTemperature: 47, CpuStatus: null, Disks.Count: 2 } && rustSensor.Disks[0] is { DiskNumber: 0, Name: "Samsung SSD 9100 PRO 2TB", Temperature: 32 } && rustSensor.Disks[1] is { Name: "Disco 1", Temperature: null } &&
    rustSensor.CapturedAt == new DateTimeOffset(2026, 12, 15, 12, 0, 0, 500, TimeSpan.Zero), "Rust sensor helper golden sample parses with the C# protocol");
var activity = DiskCounters.Delta(new(1000, 2000, 0, 0), new(1000 + 3 * 1048576, 2000 + 1048576, 8_000_000, 10_000_000))!;
Check(Math.Abs(activity.ActivePercent - 20) < 1e-9 && Math.Abs(activity.ReadRate - 3 * 1048576) < 1 && Math.Abs(activity.WriteRate - 1048576) < 1, "disk active time and read/write rates from counters");
Check(DiskCounters.Delta(new(5, 5, 5, 10), new(4, 5, 5, 20)) is null && DiskCounters.Delta(new(0, 0, 0, 10), new(0, 0, 0, 10)) is null, "disk counter reset or zero interval refused");
var disks = DiskReadings.Build([new(0, 400, 100), new(0, 100, 50)], new Dictionary<int, bool?> { [0] = true }, sensorSnapshot, sensorNow, new Dictionary<int, DiskActivity> { [0] = activity });
Check(disks.Count == 1 && disks[0].Id == "disk:0" && disks[0].Name == "SSD" && Math.Abs(disks[0].Percent!.Value - 20) < 1e-9 && disks[0].UsedBytes == 350 && disks[0].TotalBytes == 500 && disks[0].Temperature == 44 && disks[0].HardwareName == "ADATA SM2P41D3", "disk activity, capacity and service temperature");
var ssd = disks[0] with { UsedBytes = 404UL << 30, TotalBytes = 475UL << 30 };
Check(Presentation.Metric(ssd, new("disk:0", "SSD"), new()) == "20%\u2009·\u200944°C\u2009·\u200971 GB livre", "disk default: active time, temperature, compact free space; rates off");
string diskLine = Presentation.Metric(ssd, new("disk:0", "SSD", ShowRates: true), new());
Check(diskLine.StartsWith("20%") && diskLine.Contains("L 3") && diskLine.Contains("E 1") && diskLine.Contains("MB/s\u2009·\u200944°C"), "read/write rates only when enabled");
Check(!Presentation.Metric(ssd, new("disk:0", "SSD", ShowFreeSpace: false), new()).Contains("livre") && Presentation.Rates(300 * 1024, 20 * 1024) == "L 300 E 20 KB/s", "free space flag off; small rates in KB/s");
Check(Presentation.Metric(new("memory", "RAM", now, 70, UsedBytes: (ulong)(22.4 * 1073741824), TotalBytes: (ulong)(31.7 * 1073741824)), new("memory", "RAM"), prefs) == (22.4).ToString("0.#") + "/32 GB", "memory total rounded to whole GB to fit the top row");
Check(Presentation.Size(512UL * 1048576) == "512 MB" && Presentation.Size(64UL * 1073741824) == "64 GB" && Presentation.Size(1536UL * 1073741824) == (1.5).ToString("0.#") + " TB", "free space uses whole unit names");
Check(DiskReadings.Build([new(0, 100, 10)], new Dictionary<int, bool?>(), null, sensorNow)[0].Percent is null, "disk activity absent before second sample, never zero");
// Real layout of the reported machine: C: (200 GiB, 97.3 GB free) and D: (1.62 TiB, almost empty) on one physical disk; free space sums both.
var cd = DiskReadings.Build([new(0, 214748364800, 97331703808), new(0, 1784390086656, 1784147296256)], new Dictionary<int, bool?> { [0] = true }, null, sensorNow);
Check(cd.Count == 1 && cd[0].TotalBytes == 1999138451456 && cd[0].UsedBytes == 214748364800 - 97331703808 + 1784390086656 - 1784147296256 &&
    Presentation.Metric(cd[0], new("disk:0", "SSD"), new()).EndsWith(" TB livre") && !Presentation.Metric(cd[0], new("disk:0", "SSD"), new()).Contains(" GB livre"), "C: and D: on one physical disk are summed into one free-space figure");
var gpuVram = new Reading("gpu:fixture", "GPU", sensorNow, 42, 65, UsedBytes: 1772093440UL, TotalBytes: 25655508992UL);
var gpuLines = Presentation.GpuMemoryLines(gpuVram with { SharedUsedBytes = 132UL << 20 }); var decimalSep = System.Globalization.CultureInfo.CurrentCulture.NumberFormat.NumberDecimalSeparator;
Check(gpuLines.Count == 2 && gpuLines[0] == "Dedicada: 1" + decimalSep + "7 / 23" + decimalSep + "9 GB" && gpuLines[1] == "Compartilhada: 0" + decimalSep + "1 GB em uso" && Presentation.GpuMemoryLines(gpuVram).Count == 1 &&
    Presentation.Metric(gpuVram with { SharedUsedBytes = 132UL << 20 }, new("gpu:fixture", "GPU"), new()) == Presentation.Metric(gpuVram, new("gpu:fixture", "GPU"), new()), "GPU detail separates dedicated and shared memory; the strip text keeps only the dedicated figure");
var gpuShared = gpuVram with { SharedUsedBytes = 132UL << 20 };
Check(Presentation.Metric(gpuShared, new("gpu:fixture", "GPU"), new() { GpuMemory = "shared" }).EndsWith("0" + decimalSep + "1 GB comp.") && !Presentation.Metric(gpuShared, new("gpu:fixture", "GPU"), new() { GpuMemory = "shared" }).Contains("/24") &&
    Presentation.Metric(gpuShared, new("gpu:fixture", "GPU"), new() { GpuMemory = "both" }).EndsWith("1" + decimalSep + "7/24 GB\u2009·\u20090" + decimalSep + "1 GB comp.") &&
    Presentation.Metric(gpuVram, new("gpu:fixture", "GPU"), new() { GpuMemory = "shared" }).EndsWith("/24 GB") &&
    Presentation.Metric(gpuShared, new("gpu:fixture", "GPU"), new() { GpuMemory = "bogus" }).EndsWith("/24 GB") && new Preferences().GpuMemory == "dedicated", "GPU memory option: dedicated by default; shared; both; falls back when shared is unreported or the value is unknown");
var vramSep = System.Globalization.CultureInfo.CurrentCulture.NumberFormat.NumberDecimalSeparator;
Check(Presentation.Metric(gpuVram, new("gpu:fixture", "GPU"), new()) == "42%\u2009·\u200965°C\u2009·\u20091" + vramSep + "7/24 GB", "GPU shows VRAM used/total in GB like Memória");
Check(Presentation.Metric(gpuVram with { UsedBytes = null }, new("gpu:fixture", "GPU"), new()) == "42%\u2009·\u200965°C" &&
    Presentation.Metric(gpuVram with { TotalBytes = 0 }, new("gpu:fixture", "GPU"), new()) == "42%\u2009·\u200965°C" &&
    Presentation.Metric(gpuVram, new("gpu:fixture", "GPU", ShowTemperature: false), new()).EndsWith("1" + vramSep + "7/24 GB"), "GPU VRAM absent when not reported; independent of temperature flag");
var discovered = new Preferences();
discovered.Discover([new("gpu:/gpu-intel-integrated/1", "Intel(R) Graphics", sensorNow), new("gpu:/gpu-nvidia/0", "NVIDIA GeForce RTX 3050", sensorNow), new("disk:0", "SSD", sensorNow)]);
Check(discovered.Indicators.Take(5).Select(p => p.Label).SequenceEqual(["CPU", "GPU integrada", "GPU", "SSD", "RAM"]) && !discovered.Indicators.First(p => p.Label == "GPU integrada").Enabled && discovered.Indicators.First(p => p.Label == "GPU").Enabled, "short default names in CPU · GPU · SSD · RAM order; integrated GPU off beside a discrete one");
var placementsDefault = new DisplayOptions(); placementsDefault.UseHardwareAgentsPreset(["gpu:/gpu-nvidia/0", "disk:0"]);
Check(placementsDefault.WidgetPlacements.Where(p => p.Row == 0).OrderBy(p => p.Order).Select(p => p.Id).SequenceEqual(["cpu", "gpu:/gpu-nvidia/0", "disk:0", "memory"]) &&
    placementsDefault.WidgetPlacements.Where(p => p.Row == 1).OrderBy(p => p.Order).Select(p => p.Id).Take(3).SequenceEqual(["claude", "codex", "kiro"]), "preset rows CPU · GPU · SSD · RAM and Claude · Codex · Kiro");
placementsDefault.EnsurePlacements(["disk:1"]);
Check(placementsDefault.WidgetPlacements.Where(p => p.Row == 0).OrderBy(p => p.Order).Select(p => p.Id).SequenceEqual(["cpu", "gpu:/gpu-nvidia/0", "disk:0", "memory", "disk:1"]), "new disk joins the end of the hardware row");
placementsDefault.EnsurePlacements(["gpu:/gpu-nvidia/1"]);
Check(placementsDefault.WidgetPlacements.Where(p => p.Row == 0).OrderBy(p => p.Order).Select(p => p.Id).SequenceEqual(["cpu", "gpu:/gpu-nvidia/0", "disk:0", "gpu:/gpu-nvidia/1", "memory", "disk:1"]), "new GPU joins before RAM");
Check(new DisplayOptions().WidgetAlignment == "left" && WidgetPaging.NormalizeAlignment("right") == "right" && WidgetPaging.NormalizeAlignment("diagonal") == "left", "widget alignment defaults to left");
var twoDisks = DiskReadings.Build([new(0, 100, 10), new(2, 100, 90)], new Dictionary<int, bool?> { [2] = false }, null, sensorNow);
Check(twoDisks.Select(d => d.Name).SequenceEqual(["Disco 0", "HD 2"]) && twoDisks.All(d => d.Temperature is null), "disks without service have usage and no invented temperature");
Check(Preferences.IsDevice("disk:0") && Preferences.IsDevice("gpu:/x") && !Preferences.IsDevice("cpu"), "disks and GPUs are discovered devices");
var kiroPlan =QuotaParsers.Kiro("Estimated Usage | resets on 2026-12-01 | KIRO PRO MAX\nCredits (541.87 of 5000 covered in plan), 10.8%", now);
Check(kiroPlan.Plan == "Pro Max" && kiroPlan.Windows![0].ResetsAt == new DateTimeOffset(2026, 12, 1, 0, 0, 0, TimeSpan.Zero) && Math.Abs(kiroPlan.Percent!.Value - 10.8374) < 0.01 && Presentation.Name("Kiro", kiroPlan) == "Kiro Pro Max", "Kiro plan from usage header");
Check(QuotaParsers.Kiro("Credits\n████░░ 22% (11 of 50 covered)", now).Plan is null && Presentation.Name("Kiro", kiroPlan with { Plan = null }) == "Kiro", "Kiro absent plan keeps label");
Check(ClaudeNativeUsage.Plan("Claude Code v2.1.316\nOpus 5.5 · Claude Ultra\n~\\workspace") == "Ultra" && ClaudeNativeUsage.Plan("Claude Code\nSonnet 5.5 · Claude Max") == "Max", "Claude plan from startup header");
Check(ClaudeNativeUsage.Plan("Claude Code\nOpus 5.5 · API Usage Billing") is null, "Claude non-plan header ignored");
Reject(() => QuotaParsers.Kiro("some unrelated 40%", now), "Kiro arbitrary model text not quota");
const string kiroUsage = """{"jsonrpc":"2.0","id":2,"result":{"success":true,"data":{"planName":"KIRO PRO MAX","billingCycleReset":"2026-12-01","usageBreakdowns":[{"resourceType":"CREDIT","used":3631.75,"limit":5000,"percentage":72,"hasLimit":true}],"bonusCredits":[]}}}""";
string KiroLines(params string[] lines) => string.Join("\n", lines);
const string kiroInit = """{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}""";
const string kiroPeer = """{"jsonrpc":"2.0","id":2,"method":"session/request_permission","params":{}}""";
const string kiroNotice = """{"jsonrpc":"2.0","method":"_kiro/notice","params":{"id":2}}""";
var acp = QuotaParsers.KiroAcp(KiroLines(kiroInit, kiroNotice, kiroPeer, "42", """{"id":"x","method":"ping"}""", "not json", kiroUsage), now);
Check(acp.Windows is { Count: 1 } && acp.Windows[0].Id == "credits" && acp.Windows[0].Label == "Créditos" && Math.Abs(acp.Percent!.Value - 72.635) < 1e-9 &&
    acp.Windows[0].Used == 3631.75 && acp.Windows[0].Limit == 5000 && acp.Windows[0].Unit == "créditos" &&
    acp.Windows[0].ResetsAt == new DateTimeOffset(2026, 12, 1, 0, 0, 0, TimeSpan.Zero), "Kiro ACP credits recomputed from used/limit with UTC cycle reset");
Check(acp.Plan == "Pro Max" && acp.Source == "Kiro CLI v3 · Pro Max · utilizado" && Presentation.Name("Kiro", acp) == "Kiro Pro Max", "Kiro ACP plan and source");
Check(QuotaParsers.KiroAcp(kiroUsage, now).Percent == acp.Percent, "Kiro ACP single response line");
var acpBonus = QuotaParsers.KiroAcp(kiroUsage.Replace("\"bonusCredits\":[]", "\"bonusCredits\":[{\"name\":\"Welcome\",\"used\":0},{\"name\":\"Promo\",\"used\":25,\"total\":100,\"daysUntilExpiry\":10}]"), now);
Check(acpBonus.Windows is { Count: 2 } && acpBonus.Windows[1].Id == "bonus" && acpBonus.Windows[1].Label == "Bônus" && acpBonus.Windows[1].UsedPercent == 25 &&
    acpBonus.Windows[1].Limit == 100 && acpBonus.Windows[1].ResetsAt == now.AddDays(10), "Kiro ACP first valid bonus with expiry");
var acpUnlimited = QuotaParsers.KiroAcp(kiroUsage.Replace("\"hasLimit\":true", "\"hasLimit\":false"), now);
Check(acpUnlimited.Percent is null && acpUnlimited.Windows![0].UsedPercent is null && acpUnlimited.Windows[0].Limit is null && acpUnlimited.Windows[0].Used == 3631.75, "Kiro ACP without limit has no percent, never zero");
Check(QuotaParsers.KiroAcp(kiroUsage.Replace("KIRO PRO MAX", "Unknown"), now) is { Plan: null, Source: "Kiro CLI v3 · utilizado" }, "Kiro ACP unknown plan omitted");
Check(QuotaParsers.KiroAcp(kiroUsage.Replace("2026-12-01", "2026-02-30"), now).Windows![0].ResetsAt is null, "Kiro ACP invalid civil reset dropped");
void KiroAcpFails(string raw, bool refused, string label)
{
    try { QuotaParsers.KiroAcp(raw, now); }
    catch (FormatException e) { Check((e is QuotaRefusedException) == refused && KiroQuery.AllowsFallback(e) == !refused, label); return; }
    throw new Exception("FAIL " + label + " accepted invalid input");
}
KiroAcpFails("""{"jsonrpc":"2.0","id":2,"result":{"success":true}}""", false, "Kiro ACP success without data unavailable with fallback");
KiroAcpFails("""{"jsonrpc":"2.0","id":2,"result":{"success":true,"data":{"usageBreakdowns":[]}}}""", false, "Kiro ACP without credits malformed");
KiroAcpFails("""{"jsonrpc":"2.0","id":2,"result":{"success":false,"message":"Your plan is managed by admin"}}""", false, "Kiro ACP success false neutral unavailable");
KiroAcpFails("""{"jsonrpc":"2.0","id":2,"result":{"success":false,"message":"Not logged in"}}""", true, "Kiro ACP success false auth refused");
KiroAcpFails("""{"jsonrpc":"2.0","id":2,"result":{"success":false,"message":"Rate limit exceeded"}}""", true, "Kiro ACP success false rate limit refused");
KiroAcpFails("""{"jsonrpc":"2.0","id":2,"error":{"code":-32601,"message":"Method not found"}}""", false, "Kiro ACP JSON-RPC error malformed with fallback");
KiroAcpFails("""{"jsonrpc":"2.0","id":2,"error":{"code":-32000,"message":"Request throttled"}}""", true, "Kiro ACP JSON-RPC throttling refused");
KiroAcpFails(KiroLines(kiroInit, kiroPeer, "42"), false, "Kiro ACP without id 2 response malformed");
var kiroExchange = RpcExchange.KiroAcp("0.7.0");
Check(kiroExchange.ErrorReachesParser && kiroExchange.FollowUp.Count == 1 && !string.Join("\n", kiroExchange.FollowUp.Prepend(kiroExchange.Initialize)).Contains("session/") &&
    kiroExchange.FollowUp[0] == """{"jsonrpc":"2.0","id":2,"method":"_kiro/account/getUsage","params":{}}""", "Kiro ACP sends only initialize and getUsage");
using (var init = JsonDocument.Parse(kiroExchange.Initialize))
    Check(init.RootElement.GetProperty("method").GetString() == "initialize" && init.RootElement.GetProperty("id").GetInt32() == 1 &&
        init.RootElement.GetProperty("params").GetProperty("protocolVersion").GetInt32() == 1 &&
        init.RootElement.GetProperty("params").GetProperty("clientInfo").GetProperty("version").GetString() == "0.7.0" &&
        !init.RootElement.GetProperty("params").GetProperty("clientCapabilities").GetProperty("terminal").GetBoolean(), "Kiro ACP initialize without fs or terminal");
Check(RpcExchange.Codex.Initialize == "{\"id\":1,\"method\":\"initialize\",\"params\":{\"clientInfo\":{\"name\":\"nexobar\",\"version\":\"0.3.1\"},\"capabilities\":{\"experimentalApi\":true}}}" &&
    RpcExchange.Codex.FollowUp.SequenceEqual(["{\"method\":\"initialized\",\"params\":{}}", "{\"id\":2,\"method\":\"account/rateLimits/read\",\"params\":{}}"]) &&
    !RpcExchange.Codex.ErrorReachesParser, "Codex RPC lines unchanged");
Check(KiroQuery.AcpArguments.SequenceEqual(["acp", "--agent-engine", "v3"]) && KiroQuery.FallbackArguments.SequenceEqual(["chat", "--agent-engine", "v2", "--no-interactive", "/usage"]), "Kiro primary and fallback arguments");
bool IsResponse(string line, out int id) { using var d = JsonDocument.Parse(line); return RpcExchange.TryResponse(d.RootElement, out id, out _); }
Check(!IsResponse(kiroPeer, out _) && !IsResponse(kiroNotice, out _) && !IsResponse("42", out _) && !IsResponse("""{"id":"x","result":{}}""", out _) &&
    !IsResponse("""{"id":2}""", out _) && IsResponse(kiroUsage, out int responseId) && responseId == 2, "RPC transport ignores peer requests and notifications");
const string kiroV2 = "Credits\n████░░ 22% (11 of 50 covered)";
int fallbackRuns = 0;
Reading KiroRead(Func<Task<string>> primary) => KiroQuery.Read(primary, () => { fallbackRuns++; return Task.FromResult(kiroV2); }, now).GetAwaiter().GetResult();
Check(KiroRead(() => Task.FromResult(kiroUsage)).Source.StartsWith("Kiro CLI v3") && fallbackRuns == 0, "Kiro v3 success does not run v2");
Check(KiroRead(() => throw new IOException("RPC fechado")).Percent == 22 && fallbackRuns == 1, "Kiro closed ACP falls back to v2");
Check(KiroRead(() => Task.FromResult("""{"jsonrpc":"2.0","id":2,"error":{"code":-32601,"message":"Method not found"}}""")).Percent == 22 && fallbackRuns == 2, "Kiro ACP method missing falls back to v2");
Check(KiroRead(() => Task.FromResult("""{"jsonrpc":"2.0","id":2,"result":{"success":true}}""")).Source == "Kiro CLI · /usage · utilizado" && fallbackRuns == 3, "Kiro ACP without data falls back to v2");
foreach (var (failure, label) in new (Exception, string)[] { (new QuotaRefusedException("Sessão Kiro indisponível"), "refusal"),
    (new QuotaOutputLimitException("RPC excedeu limite"), "output limit"), (new OperationCanceledException(), "timeout or cancellation") })
{
    try { KiroRead(() => throw failure); throw new Exception("FAIL Kiro " + label + " accepted"); }
    catch (Exception e) when (e.GetType() == failure.GetType()) { Check(fallbackRuns == 3, "Kiro " + label + " never runs v2"); }
}
Check(Presentation.Countdown(now.AddHours(2).AddMinutes(13), now, false) == "2h", "compact hours");
Check(Presentation.Countdown(now.AddHours(2).AddMinutes(13), now, true) == "2h13m", "detailed hours");
Check(Presentation.Countdown(now.AddDays(3).AddHours(4), now, true) == "3d4h", "detailed days");
Check(Presentation.Countdown(now, now, true) == "aguardando confirmação", "zero timer not renewal");
Check(Presentation.Countdown(null, now, true) == "", "absent reset no invented timer");
Check(Presentation.Percent(null) == "—" && Presentation.Percent(0) == "0%", "unknown distinct explicit zero");
Check(Presentation.Percent(0.4) == "<1%" && Presentation.Percent(0.999) == "<1%", "positive fractions never display zero");
Check(Presentation.Percent(99.9) == "99%" && Presentation.Percent(100) == "100%", "only actual 100 displays full usage");
Check(Presentation.Percent(-1) == "—", "negative percentage unavailable");
Check(Presentation.Metric(new("memory", "Memória", now, 40d/48*100, UsedBytes: 40UL*1073741824, TotalBytes:48UL*1073741824), new("memory", "Memória"), prefs) == "40/48 GB", "nominal memory compact unit");
var gpus = new[] { new Reading("gpu:/gpu-intel/0", "Intel UHD", now, 5, 45, Vendor: GpuVendor.Intel), new Reading("gpu:/gpu-nvidia/0", "RTX 4080", now, 83, 72, Vendor: GpuVendor.Nvidia) };
Check(GpuBrand.Wordmark(gpus[0].Vendor) == "intel" && GpuBrand.Wordmark(gpus[1].Vendor) == "NVIDIA", "GPU manufacturer wordmarks from explicit vendor identity");
Check(GpuBrand.Wordmark(GpuVendor.Amd) == "AMD", "AMD wordmark");
Check(GpuBrand.Wordmark(new Reading("gpu:/unknown/0", "NVIDIA in editable label", now).Vendor) is null, "unknown GPU generic fallback never guesses vendor from name");
var sameVendor = new[] { gpus[1], new Reading("gpu:/gpu-nvidia/1", "RTX 4080 second", now, 15, 50, Vendor: GpuVendor.Nvidia) };
var sameVendorPreferences = new Preferences();
sameVendorPreferences.Discover(sameVendor);
Check(sameVendorPreferences.Indicators.Count(p => p.Id.StartsWith("gpu:", StringComparison.Ordinal)) == 2 && sameVendor.Select(g => g.Id).Distinct().Count() == 2 &&
    sameVendor.All(g => GpuBrand.Wordmark(g.Vendor) == "NVIDIA"), "two NVIDIA GPUs retain separate identities with same brand");
var gpuPrefs = new Preferences();
Check(gpuPrefs.Discover(gpus), "discover all GPUs");
Check(gpuPrefs.Indicators.Count(p => p.Id.StartsWith("gpu:")) == 2, "no multiGPU max collapse");
int index = gpuPrefs.Indicators.FindIndex(p => p.Id == gpus[1].Id);
gpuPrefs.Indicators[index] = gpuPrefs.Indicators[index] with { Label = "Minha RTX", Enabled = false, ShowTemperature = false };
gpuPrefs.Move(gpus[1].Id, -1);
var before = gpuPrefs.Indicators.ToArray();
Check(!gpuPrefs.Discover([gpus[0]]), "disappearance preserves settings");
Check(!gpuPrefs.Discover(gpus.Reverse()), "rediscovery stable hardware identity");
Check(gpuPrefs.Indicators.SequenceEqual(before), "GPU reorder label visibility temp survive reverse discovery");
Check(gpus.Reverse().Select(g => (g.Id, GpuBrand.Wordmark(g.Vendor))).OrderBy(g => g.Id).SequenceEqual(gpus.Select(g => (g.Id, GpuBrand.Wordmark(g.Vendor))).OrderBy(g => g.Id)), "GPU vendor survives enumeration reorder independently from preferences");
Check(!Presentation.Metric(gpus[1], gpuPrefs.Indicators.First(p => p.Id == gpus[1].Id), gpuPrefs).Contains("°C"), "temperature child disabled");
Check(Presentation.Metric(new("cpu", "CPU", now), new("cpu", "CPU"), prefs) == "—", "missing hardware reading not zero");
var history = new History();
history.Add(new("cpu", "CPU", now, 10), now);
history.Add(new("cpu", "CPU", now.AddSeconds(3), 20), now.AddSeconds(3));
Check(history.Get("cpu", now.AddMinutes(4)).Count == 2, "history RAM retains fresh values");
Check(history.Get("cpu", now.AddMinutes(5)).Count == 1, "history expires at five minutes");
Check(history.Get("cpu", now.AddMinutes(6)).Count == 0, "history expires even after sensor stalls");
history.Add(new("cpu", "CPU", now, 0, Unavailable: "error"), now);
Check(history.Get("cpu", now).Count == 0, "failed sample not charted as zero");
var watcher = new ResetWatcher();
var oldReading = new Reading("claude", "Claude", now, Windows: [new("session", "Sessão", 80, now.AddMinutes(1))]);
Check(watcher.Observe(oldReading).Count == 0, "first quota not reset alert");
Check(watcher.Observe(oldReading with { CapturedAt = now.AddMinutes(2) }).Count == 0, "clock crossing reset not alert");
Check(watcher.Observe(oldReading with { Windows = [new("session", "Sessão", 80, now.AddHours(5))] }).Count == 0, "later reset with same usage not confirmed");
Check(watcher.Observe(oldReading with { Windows = [new("session", "Sessão", 1, now.AddHours(10))] }).Count == 1, "new reset and reduced usage confirmed");
Check(watcher.Observe(oldReading with { Unavailable = "CLI error" }).Count == 0, "failed quota no alert");
string directory = args.Length > 0 ? args[0] : throw new ArgumentException("Pass isolated test directory");
Directory.CreateDirectory(directory);
var gpuModePath = Path.Combine(directory, "gpu-mode.json"); File.WriteAllText(gpuModePath, """{"SchemaVersion":1,"GpuMemory":"nonsense","Indicators":[]}""");
var gpuModeSaved = new Preferences { GpuMemory = "both" }; gpuModeSaved.Save(Path.Combine(directory, "gpu-mode2.json"));
Check(Preferences.Load(gpuModePath).GpuMemory == "dedicated" && Preferences.Load(Path.Combine(directory, "gpu-mode2.json")).GpuMemory == "both", "GPU memory option persists; unknown or absent value migrates to dedicated");
string path = Path.Combine(directory, "preferences.json");
gpuPrefs.Save(path);
var loaded = Preferences.Load(path);
Check(loaded.Indicators.SequenceEqual(gpuPrefs.Indicators), "preferences atomic roundtrip GPU identity order");
Check(!File.Exists(path + ".new"), "atomic temporary moved");
File.WriteAllText(path, "{broken");
Check(Preferences.Load(path).Indicators.Count == Preferences.Defaults().Count, "invalid preferences recover safely");
Check(Preferences.SafeLabel("\nRTX\t4080", "gpu") == "RTX4080", "labels strip control characters");

// Native /usage fixtures: no client installation, session, credential, or Windows API needed.
string nativeWeekly = "Current week (all models)\r\n0% used\r\nResets Oct 24 at 9am (America/Fortaleza)";
var ultraNow = new DateTimeOffset(2026, 11, 2, 12, 0, 0, TimeSpan.FromHours(-3));
var day5 = ClaudeNativeUsage.Parse("Current week (all models)\n85% used\nResets Dec 17, 2am (America/Sao_Paulo) · day 5 of 7\nCurrent week (Fable)\n0% used\nResets Dec 17, 2am (America/Sao_Paulo)", DateTimeOffset.Parse("2026-12-14T14:00:00Z"));
Check(day5.Windows![0].UsedPercent == 85 && day5.Windows[0].ResetsAt == DateTimeOffset.Parse("2026-12-17T05:00:00Z") && day5.Windows[1].ResetsAt == day5.Windows[0].ResetsAt, "Claude 2.1.346 reset line with the day-of-week suffix keeps its renewal");
var ultra = ClaudeNativeUsage.Parse("Current week (all models)\n34% 34% used\nResets Nov 4, 1pm (America/Sao_Paulo)\nCurrent week (Fable)\n0% 0% used\nResets Nov 4, 1pm (America/Sao_Paulo)", ultraNow);
Check(ultra.Windows!.All(w => w.ResetsAt == new DateTimeOffset(2026, 11, 4, 13, 0, 0, TimeSpan.FromHours(-3))) && ultra.Percent == 34, "native comma reset without at (2.1.316)");
var native = ClaudeNativeUsage.Parse(nativeWeekly, now);
Check(native.Windows is { Count: 1 } && native.Percent == 0 && native.Windows[0].Id == "weekly_all", "native weekly only explicit zero");
Check(native.Windows![0].ResetsAt == DateTimeOffset.Parse("2026-10-24T12:00:00Z"), "native IANA Fortaleza reset");
var nativeDual = ClaudeNativeUsage.Parse("Current session\n13% used\nResets 11am (America/Fortaleza)\n" + nativeWeekly + "\nCurrent week (Sonnet)\n22% used", now);
Check(nativeDual.Windows is { Count: 3 } && nativeDual.Percent == 13 && !nativeDual.Windows[2].AccountWindow, "native model limits preserve account slots");
Check(nativeDual.Windows![0].ResetsAt == now.AddHours(2), "native session clock local timezone");
// Claude Code 2.1.357 (tela medida no Windows): o título da geral leva ` · Up to 2x`.
var promo = ClaudeNativeUsage.Parse("you: /usage\nCurrent week (all models) · Up to 2x\n42% used\nResets Dec 24, 2am (America/Fortaleza) · day 7 of 7\nUp to 2x usage until Jan 3, 4pm PT · Terms apply: clau.de/2x-terms\nCurrent week (Fable)\n7% used\nResets Dec 24, 2am (America/Fortaleza)", DateTimeOffset.Parse("2026-12-23T12:00:00Z"));
Check(promo.Windows is { Count: 2 } && promo.Windows[0].Id == "weekly_all" && promo.Windows[0].UsedPercent == 42 && promo.Windows[1].UsedPercent == 7 && promo.Percent == 42 && promo.Windows[0].ResetsAt == DateTimeOffset.Parse("2026-12-24T05:00:00Z"), "native promo suffix on the weekly title");
Check(ClaudeNativeUsage.Parse("Current session · Up to 2x\n40% used", now).Percent == 40, "native promo suffix on the session title");
Reject(() => ClaudeNativeUsage.Parse("Current session (5h)\n40% used", now), "native session title with scope refused");
Reject(() => ClaudeNativeUsage.Parse("Current session\n" + nativeWeekly, now), "native partial section refused");
foreach (string token in new[] { "-1", "+2", "1e2", "101", "NaN", ".5", "1.2.3", "−1", "1/2" })
    Reject(() => ClaudeNativeUsage.Parse("Current session\n" + token + "% used", now), "native malformed percent " + token);
Reject(() => ClaudeNativeUsage.Parse("Current session\n12% 13% used", now), "native conflicting percent refused");
Check(ClaudeNativeUsage.Parse("Current session\n12% 12% used", now).Percent == 12, "native duplicated screen-reader percent accepted only when equal");
Reject(() => ClaudeNativeUsage.Parse(nativeWeekly + "\n" + nativeWeekly, now), "native duplicate section refused");
foreach (string blocked in new[] { "Refreshing...", "Loading usage data", "Failed to load usage", "Error loading usage", "please log in", "run /login", "do you trust this folder", "choose a theme", "let’s get started" })
    Reject(() => ClaudeNativeUsage.Parse(nativeWeekly + "\n" + blocked, now), "native blocked screen " + blocked);
try { ClaudeNativeUsage.RejectBlocked("Permission Required: Make auto mode your default permission mode?"); Check(false, "native permission choice rejected"); }
catch (FormatException e) { Check(e.Message.Contains("escolha de permissão"), "native permission choice is not reported as folder trust"); }
Check(!ClaudeNativeUsage.InitialPrompt("Claude Code Max\nordinary model output"), "native command requires empty prompt");
Check(!ClaudeNativeUsage.InitialPrompt("❯"), "native empty prompt requires client identity");
Check(ClaudeNativeUsage.InitialPrompt("Claude Code v2.1.316\nOpus 5.5 · Claude Ultra\nbypass permissions on (shift+tab to cycle)\n$"), "native Ultra plan prompt recognized");
Check(ClaudeNativeUsage.InitialPrompt("Claude Code v2.1.316\nOpus 5.5 with medium effort · Claude Team\n~\\workspace\n❯\nauto mode on (shift+tab to cycle)") && ClaudeNativeUsage.Plan("Opus 5.5 with medium effort · Claude Team") == "Team", "Team plan header recognized; any Claude plan name counts");
Check(!ClaudeNativeUsage.InitialPrompt("Claude Code v2.1.316\nOpus 5.5 · API Usage Billing\n❯"), "header without a Claude plan does not trigger /usage");
var protocol = new ClaudeUsageProtocol();
Check(!protocol.Observe("Claude Code", TimeSpan.Zero), "native waits for initial reliable prompt");
Check(protocol.Observe("Claude Code Max\n❯", TimeSpan.FromSeconds(1)), "native submits usage once");
Check(!protocol.Observe("Claude Code Max\n❯", TimeSpan.FromSeconds(4)) && !protocol.Ready(TimeSpan.FromSeconds(4)), "native stale initial frame cannot complete");
Check(!protocol.Observe(nativeWeekly + "\nRefreshing...", TimeSpan.FromSeconds(5)) && !protocol.Ready(TimeSpan.FromSeconds(7)), "native waits until refresh disappears");
Check(!protocol.Observe(nativeWeekly, TimeSpan.FromSeconds(8)) && !protocol.Ready(TimeSpan.FromSeconds(8.9)), "native waits stable frame");
Check(protocol.Ready(TimeSpan.FromSeconds(9)) && !protocol.Observe(nativeWeekly, TimeSpan.FromSeconds(10)), "native completed stable refresh no second command");
var terminal = new ClaudeTerminalScreen();
byte[] terminalBytes = System.Text.Encoding.UTF8.GetBytes("\u001b[2J\u001b[H" + nativeWeekly + "\r\n❯");
foreach (byte b in terminalBytes) terminal.Feed([b]);
Check(terminal.Text.Contains("❯") && ClaudeNativeUsage.Parse(terminal.Text, now).Percent == 0, "native incremental VT and split UTF8");
terminal.Feed(System.Text.Encoding.UTF8.GetBytes("\u001b[2J\u001b[HRefreshing..."));
Check(!terminal.Text.Contains("Current week"), "native redraw clears previous quotas");
terminal.Feed(System.Text.Encoding.UTF8.GetBytes("\r\u001b[2Kdone\u001b]0;secret-title\u0007"));
Check(terminal.Text == "done", "native line erase and OSC excluded");
terminal.Feed(System.Text.Encoding.UTF8.GetBytes("\u001b[2J\u001b[H123\u001b[1;2HX"));
Check(terminal.Text == "1X3", "native cursor repaint");
Check(ClaudeNativeUsage.Parse(nativeWeekly.Replace("America/Fortaleza", "Unknown/Zone"), now).Windows![0].ResetsAt is null, "native unknown timezone no invented reset");
Check(ClaudeNativeUsage.Parse(nativeWeekly.Replace("Oct 24", "Feb 30"), now).Windows![0].ResetsAt is null, "native invalid calendar no invented reset");
Check(ClaudeNativeUsage.Parse("Current session\n5% used\nResets today at 1am (UTC)", now).Windows![0].ResetsAt is null, "native expired today not tomorrow");
Check(ClaudeNativeUsage.Parse("Current session\n5% used\nResets 11pm (UTC)", DateTimeOffset.Parse("2026-10-23T22:00:00Z")).Windows![0].ResetsAt == DateTimeOffset.Parse("2026-10-23T23:00:00Z"), "native 12h clock");
Check(ClaudeNativeUsage.Parse("Current session\n5% used\nResets 1am (UTC)", DateTimeOffset.Parse("2026-10-23T23:00:00Z")).Windows![0].ResetsAt == DateTimeOffset.Parse("2026-10-24T01:00:00Z"), "native midnight rollover");
Check(ClaudeNativeUsage.Parse("Current week (all models)\n5% used\nResets Jan 1 at 1am (UTC)", DateTimeOffset.Parse("2026-12-31T23:00:00Z")).Windows![0].ResetsAt == DateTimeOffset.Parse("2027-01-01T01:00:00Z"), "native year rollover");
Check(ClaudeNativeUsage.Parse("Current session\n5% used\nResets 2:30am (America/New_York)", DateTimeOffset.Parse("2026-03-08T06:00:00Z")).Windows![0].ResetsAt is null, "native skipped DST reset unknown");
Check(ClaudeNativeUsage.Parse("Current session\n5% used\nResets 1:30am (America/New_York)", DateTimeOffset.Parse("2026-11-01T04:00:00Z")).Windows![0].ResetsAt is null, "native ambiguous DST reset unknown");
Check(CLIWorkingDirectories.Validate(null, true, "Claude") is not null && CLIWorkingDirectories.Validate(null, false, "Codex") is null, "native no automatic personal folder");
Check(CLIWorkingDirectories.Validate("relative/path", true, "Claude") is not null, "native relative folder refused");
Check(CLIWorkingDirectories.Validate(directory, true, "Claude") is null, "native explicit existing folder accepted");
var nativePreferences = new Preferences { ClaudeWorkingDirectory = directory, CodexWorkingDirectory = directory };
nativePreferences.Save(path);
Check(Preferences.Load(path).ClaudeWorkingDirectory == directory && Preferences.Load(path).CodexWorkingDirectory == directory, "native folders persist in isolated preferences only");
// Display preferences migrate in place and do not reset unrelated choices.
File.WriteAllText(path, """{"SchemaVersion":1,"MonitorId":"DISPLAY2","MemoryNominal":false,"StackedQuotas":true,"ClaudeWorkingDirectory":"trusted-folder","Indicators":[{"Id":"cpu","Label":"Meu processador","Enabled":false,"ShowTemperature":false}]}""");
var legacyDisplays = Preferences.Load(path);
Check(legacyDisplays.Displays.BarEnabled && !legacyDisplays.Displays.BarReserveSpace && legacyDisplays.Displays.BarOpacity == .75 &&
    !legacyDisplays.Displays.TrayEnabled && !legacyDisplays.Displays.WidgetEnabled, "legacy preferences migrate to independent default displays");
Check(legacyDisplays.MonitorId == "DISPLAY2" && !legacyDisplays.MemoryNominal && legacyDisplays.StackedQuotas && legacyDisplays.ClaudeWorkingDirectory == "trusted-folder" &&
    legacyDisplays.Indicators.First(p => p.Id == "cpu") is { Enabled: false, ShowTemperature: false, Label: "Meu processador" }, "display migration preserves existing preferences");
File.WriteAllText(path, """{"Displays":null}""");
Check(Preferences.Load(path).Displays.BarEnabled, "null display options recover to defaults");
var clampedDisplays = new DisplayOptions { BarOpacity = double.NaN, WidgetItemsPerPage = 99, WidgetLayout = "unknown", WidgetRotationSeconds = 0, WidgetWidth = 900 };
clampedDisplays.Normalize();
Check(clampedDisplays.BarOpacity == .75 && clampedDisplays.WidgetItemsPerPage == 8 && clampedDisplays.WidgetLayout == "horizontal" &&
    clampedDisplays.WidgetRotationSeconds == 2 && clampedDisplays.WidgetWidth == 600, "display options normalize corrupt values");
clampedDisplays.BarOpacity = -1; clampedDisplays.WidgetItemsPerPage = -1; clampedDisplays.WidgetWidth = 1; clampedDisplays.WidgetRotationSeconds = 90;
clampedDisplays.WidgetLayout = "twoRows"; clampedDisplays.Normalize();
Check(clampedDisplays.BarOpacity == .1 && clampedDisplays.WidgetItemsPerPage == 1 && clampedDisplays.WidgetWidth == 120 &&
    clampedDisplays.WidgetRotationSeconds == 60 && clampedDisplays.WidgetLayout == "twoRows", "display minimum and maximum bounds preserve valid layout");
for (int mask = 0; mask < 8; mask++)
{
    legacyDisplays.Displays.BarEnabled = (mask & 1) != 0; legacyDisplays.Displays.TrayEnabled = (mask & 2) != 0;
    legacyDisplays.Displays.WidgetEnabled = (mask & 4) != 0; legacyDisplays.Displays.BarOpacity = 1.5;
    legacyDisplays.Save(path);
    var roundTrip = Preferences.Load(path);
    Check(roundTrip.Displays.BarEnabled == ((mask & 1) != 0) && roundTrip.Displays.TrayEnabled == ((mask & 2) != 0) &&
        roundTrip.Displays.WidgetEnabled == ((mask & 4) != 0) && roundTrip.Displays.BarOpacity == 1, "three independent display switches roundtrip " + mask);
}
Check(WidgetPaging.PageCount(0, 2) == 0 && WidgetPaging.PageCount(5, 2) == 3, "widget page count includes partial final page");
Check(WidgetPaging.Page(new[] { 0, 1, 2, 3, 4 }, 2, 2).SequenceEqual(new[] { 4 }) &&
    WidgetPaging.Page(new[] { 0, 1, 2, 3, 4 }, 3, 2).SequenceEqual(new[] { 0, 1 }), "widget pages rotate and final page has no duplicated slots");
Check(WidgetPaging.Page(new[] { 0, 1, 2 }, -1, 2).SequenceEqual(new[] { 2 }) && WidgetPaging.Page(Array.Empty<int>(), 9, 2).Count == 0, "widget negative and empty page handled");
Check(WidgetPaging.Cell(0, 4, "twoRows") == (0, 0) && WidgetPaging.Cell(1, 4, "twoRows") == (1, 0) &&
    WidgetPaging.Cell(2, 4, "twoRows") == (0, 1) && WidgetPaging.Cell(3, 4, "horizontal") == (0, 3), "widget layouts use horizontal or two-row cells");
var monitorBounds = new OverlayRectangle(0, 0, 1920, 1080);
var workingBounds = new OverlayRectangle(0, 0, 1920, 1040);
var ordinaryBounds = new OverlayRectangle(100, 100, 1200, 900);
Check(!OverlayPolicy.ShouldDefer(2, false, true, true, monitorBounds, monitorBounds), "overlay BUSY own maximized settings remains topmost");
Check(!OverlayPolicy.ShouldDefer(2, true, true, true, monitorBounds, monitorBounds), "overlay maximized external window is not fullscreen even with auto-hide taskbar");
Check(!OverlayPolicy.ShouldDefer(2, true, true, false, ordinaryBounds, monitorBounds), "overlay ordinary restored window remains topmost");
Check(!OverlayPolicy.ShouldDefer(2, true, true, false, workingBounds, monitorBounds), "overlay working area alone does not cover monitor");
foreach (int? state in new int?[] { 1, 2, 5, 6, 7, null, 99 })
{
    Check(OverlayPolicy.ShouldDefer(state, true, true, false, monitorBounds, monitorBounds), "overlay full monitor restored external window defers state " + state);
    Check(!OverlayPolicy.ShouldDefer(state, false, true, false, monitorBounds, monitorBounds), "overlay rejects ineligible foreground state " + state);
    Check(!OverlayPolicy.ShouldDefer(state, true, false, false, monitorBounds, monitorBounds), "overlay rejects other monitor state " + state);
    Check(!OverlayPolicy.ShouldDefer(state, true, true, false, null, monitorBounds), "overlay missing geometry is not fullscreen state " + state);
    Check(!OverlayPolicy.ShouldDefer(state, true, true, true, monitorBounds, monitorBounds), "overlay excludes maximized geometry state " + state);
}
Check(OverlayPolicy.ShouldDefer(3, true, true, true, null, monitorBounds), "overlay D3D eligible same monitor requires no geometry");
Check(!OverlayPolicy.ShouldDefer(3, true, false, false, monitorBounds, monitorBounds), "overlay D3D other monitor remains topmost");
Check(!OverlayPolicy.ShouldDefer(3, false, true, false, monitorBounds, monitorBounds), "overlay D3D ineligible foreground remains topmost");
Check(OverlayPolicy.ShouldDefer(4, false, false, false, null, monitorBounds), "overlay presentation mode defers globally without foreground");
var negativeMonitor = new OverlayRectangle(-1920, -1080, 0, 0);
Check(OverlayPolicy.ShouldDefer(2, true, true, false, negativeMonitor, negativeMonitor), "overlay exact negative monitor coordinates cover");
Check(OverlayPolicy.ShouldDefer(null, true, true, false, new(-1921, -1081, 1, 1), negativeMonitor), "overlay enclosing bounds cover negative monitor");
foreach (var shortBounds in new[] { new OverlayRectangle(1, 0, 1920, 1080), new(0, 1, 1920, 1080), new(0, 0, 1919, 1080), new(0, 0, 1920, 1079) })
    Check(!OverlayPolicy.ShouldDefer(2, true, true, false, shortBounds, monitorBounds), "overlay missing one pixel at any edge is not fullscreen " + shortBounds);
foreach (var invalidBounds in new[] { new OverlayRectangle(0, 0, 0, 1080), new(0, 0, 1920, 0), new(1920, 0, 0, 1080), new(0, 1080, 1920, 0) })
{
    Check(!OverlayPolicy.ShouldDefer(2, true, true, false, invalidBounds, monitorBounds), "overlay empty or inverted foreground rejected " + invalidBounds);
    Check(!OverlayPolicy.ShouldDefer(2, true, true, false, monitorBounds, invalidBounds), "overlay empty or inverted monitor rejected " + invalidBounds);
}
// M06: custom rows are an additive preference; physical identity remains stable.
string[] customIds = ["cpu", "memory", "claude", "codex", "kiro"];
var custom = new DisplayOptions { WidgetWidth = 402, BarEnabled = false, TrayEnabled = true, WidgetEnabled = true };
custom.UseHardwareAgentsPreset();
var customCells = WidgetPaging.LayoutPage(customIds, x => x, 0, custom.WidgetItemsPerPage, custom.WidgetLayout, custom.WidgetPlacements);
Check(customCells.Count(x => x.Row == 0) == 2 && customCells.Count(x => x.Row == 1) == 3 &&
    customCells.Select(x => x.Item).SequenceEqual(customIds), "custom preset retains all five IDs in independent 2+3 rows");
Check(custom.WidgetWidth == 402 && !custom.BarEnabled && custom.TrayEnabled && custom.WidgetEnabled,
    "custom preset preserves width and presentation switches");
Check(custom.WidgetItemsPerPage == 5 && custom.WidgetLayout == "customRows", "custom preset sets five slots and custom layout");
foreach (int size in new[] { 0, 1, 5, 8, 9 })
{
    var ids = Enumerable.Range(0, size).Select(i => "item:" + i).ToArray();
    var positions = ids.Select((id, i) => new WidgetPlacement(id, i % 2, i / 2)).ToArray();
    var pages = Enumerable.Range(0, WidgetPaging.PageCount(size, 8)).SelectMany(p =>
        WidgetPaging.LayoutPage(ids, x => x, p, 8, "customRows", positions)).ToArray();
    Check(pages.Length == size && pages.Select(x => x.Item).Distinct().Count() == size, "custom pages cover once size " + size);
}
var secondPage = WidgetPaging.LayoutPage(Enumerable.Range(0, 9).Select(i => "id" + i).ToArray(), x => x, 1, 8, "customRows");
Check(secondPage is [{ Item: "id8", Row: 0, Column: 0 }], "custom final page partial without duplicate slot");
var bottomOnly = WidgetPaging.LayoutPage(new[] { "claude", "codex" }, x => x, 0, 8, "customRows", custom.WidgetPlacements);
Check(bottomOnly.All(x => x.Row == 1) && bottomOnly.Select(x => x.Row).Distinct().Count() == 1 &&
    bottomOnly.Select(x => x.Column).SequenceEqual(new[] { 0, 1 }), "empty top row has no cells or reserved column");
Check(WidgetPaging.LayoutPage(Array.Empty<string>(), x => x, -9, 8, "customRows").Count == 0, "empty custom layout safe");
var malformedPositions = new List<WidgetPlacement> { new("cpu", 9, 10), new("cpu", 0, -100), new(" ", 0, 0),
    new(new string('x', 257), 0, 0), new("control\n", 0, 0), new("memory", -7, int.MaxValue), null! };
var normalizedPositions = WidgetPaging.NormalizePlacements(malformedPositions);
Check(normalizedPositions.Count == 2 && normalizedPositions.Single(x => x.Id == "cpu").Row == 1 &&
    normalizedPositions.Single(x => x.Id == "memory").Row == 0 && normalizedPositions.All(x => x.Order == 0),
    "placement normalization first duplicate wins and clamps row with per-row reindex");
Check(WidgetPaging.NormalizePlacements(Enumerable.Range(0, 150).Select(i => new WidgetPlacement("id" + i, 0, i))).Count == 128,
    "placement count bounded at 128");
Check(WidgetPaging.NormalizePlacements([new("b", 0, 0), new("a", 0, 0)]).Select(x => x.Id).SequenceEqual(new[] { "a", "b" }),
    "placement ties use ordinal ID");
custom.MoveWidget("codex", -1, customIds);
Check(custom.WidgetPlacements.Where(x => x.Row == 1).Select(x => x.Id).Take(3).SequenceEqual(new[] { "codex", "claude", "kiro" }),
    "custom arrow moves within row");
custom.MoveWidget("codex", -1, customIds);
Check(custom.WidgetPlacements.First(x => x.Row == 1).Id == "codex", "custom row boundary does not wrap");
custom.ChangeWidgetRow("cpu", customIds);
Check(custom.WidgetPlacements.Single(x => x.Id == "cpu") is { Row: 1, Order: 4 }, "custom change row appends and keeps ID");
custom.WidgetPlacements.Add(new("gpu:physical-1", 1, 5)); custom.Normalize();
var hiddenPositions = custom.WidgetPlacements.ToArray();
var disconnected = WidgetPaging.LayoutPage(customIds, x => x, 0, 8, "customRows", custom.WidgetPlacements);
var reconnected = WidgetPaging.LayoutPage(customIds.Append("gpu:physical-1").ToArray(), x => x, 0, 8, "customRows", custom.WidgetPlacements);
Check(disconnected.Count == 5 && reconnected.Single(x => x.Item == "gpu:physical-1").Row == 1 &&
    custom.WidgetPlacements.SequenceEqual(hiddenPositions), "GPU disappearance and return preserve placement identity");
var appended = WidgetPaging.LayoutPage(new[] { "fresh", "kiro", "cpu", "unknown" }, x => x, 0, 8, "customRows", [new("cpu", 0, 0), new("kiro", 1, 0)]);
Check(appended.Select(x => x.Item).SequenceEqual(new[] { "cpu", "fresh", "unknown", "kiro" }), "missing placements append row zero in snapshot order");
var migratedLayout = new DisplayOptions { WidgetLayout = "twoRows", WidgetItemsPerPage = 4, WidgetWidth = 402, WidgetPlacements = [] };
migratedLayout.UseCustomLayout(customIds);
Check(migratedLayout.WidgetPlacements.Single(x => x.Id == "cpu").Row == 0 && migratedLayout.WidgetPlacements.Single(x => x.Id == "memory").Row == 1 &&
    migratedLayout.WidgetPlacements.Single(x => x.Id == "codex").Row == 1 && migratedLayout.WidgetWidth == 402, "first custom selection converts legacy column-first layout");
var persistedCustom = new Preferences { Displays = custom }; persistedCustom.Save(path);
var loadedCustom = Preferences.Load(path);
Check(loadedCustom.Displays.WidgetPlacements.SequenceEqual(custom.WidgetPlacements) && loadedCustom.Displays.WidgetLayout == "customRows" &&
    loadedCustom.Displays.WidgetItemsPerPage == 5 && loadedCustom.Displays.WidgetWidth == 402, "custom placement preferences roundtrip without migration loss");
// P01: additive presentation contract and existing-profile compatibility.
Check(new Preferences().ShowQuotaReset && new DisplayOptions().WidgetRowGap == 4 &&
    new IndicatorPreference("cpu", "CPU").ShowTemperature, "additive presentation defaults preserve existing behavior");
var contractReading = new Reading("claude", "Claude", now, Windows:
    [new("session", "Sessão", 0, now.AddHours(3)), new("weekly_all", "Semanal", 38, null),
        new("model", "Modelo", 99, now.AddDays(1), AccountWindow: false)]);
foreach (bool labels in new[] { false, true })
foreach (bool reset in new[] { false, true })
foreach (bool stacked in new[] { false, true })
{
    var result = Presentation.QuotaDisplayLines(contractReading, now, stacked, labels, reset, true);
    string[] expected = [(labels ? "Sessão " : "") + "0%" + (reset ? "\u2009·\u20093h0m" : ""),
        (labels ? "Semanal " : "") + "38%"];
    Check(result.SequenceEqual(stacked ? expected : [string.Join("  |  ", expected)]),
        $"quota matrix labels={labels} reset={reset} stacked={stacked}");
    var p01prefs = new Preferences { StackedQuotas = stacked, ShowQuotaReset = reset, DetailedCountdown = true };
    Check(Presentation.QuotaLines(contractReading, p01prefs, now).SequenceEqual(
        Presentation.QuotaDisplayLines(contractReading, now, stacked, true, reset, true)), "bar uses shared formatter " + reset + stacked + labels);
}
foreach (bool stacked in new[] { false, true })
{
    var weeklyCodex = contractReading with { Id = "codex", Windows = [new("week", "Semanal", 38, null)] };
    Check(Presentation.QuotaDisplayLines(weeklyCodex, now, stacked, false, true, false).SequenceEqual(new[] { "38%" }),
        "weekly-only Codex one real line stacked=" + stacked);
    Check(Presentation.QuotaDisplayLines(contractReading with { Windows = [new("model", "Modelo", 99, null, AccountWindow: false)] },
        now, stacked, false, true, false).SequenceEqual(new[] { "—" }), "model window never account fallback stacked=" + stacked);
}
Check(Presentation.QuotaDisplayLines(contractReading with { Windows = [new("week", "Semanal", null, null)] },
    now, true, false, true, true).SequenceEqual(new[] { "—" }), "unknown percentage and absent reset remain unknown");
Check(Presentation.QuotaDisplayLines(contractReading with { Unavailable = "failure" }, now, true, false, true, true)
    .SequenceEqual(new[] { "—" }), "unavailable ignores numbers and resets");
Check(Presentation.QuotaDisplayLines(contractReading with { Windows = [new("session", "Sessão", 0, now)] },
    now, true, false, true, true).SequenceEqual(new[] { "0%\u2009·\u2009aguardando confirmação" }), "expired reset never claims renewal");
const string oldProfile = """
{"SchemaVersion":1,"MonitorId":"monitor-fixture","ClaudeWorkingDirectory":"C:/fixture/claude","CodexWorkingDirectory":"C:/fixture/codex",
 "MemoryNominal":false,"StackedQuotas":true,"DetailedCountdown":true,"ResetAlerts":true,
 "Displays":{"WidgetWidth":402,"WidgetItemsPerPage":5,"WidgetLayout":"customRows","WidgetEnabled":true,
 "WidgetPlacements":[{"Id":"cpu","Row":0,"Order":0},{"Id":"memory","Row":0,"Order":1},{"Id":"claude","Row":1,"Order":0},{"Id":"codex","Row":1,"Order":1},{"Id":"kiro","Row":1,"Order":2}]},
 "Indicators":[{"Id":"codex","Label":"Codex personalizado","Enabled":false,"ShowTemperature":true},{"Id":"cpu","Label":"Processador","Enabled":true,"ShowTemperature":false}]}
""";
File.WriteAllText(path, oldProfile);
var oldLoaded = Preferences.Load(path);
Check(File.ReadAllText(path) == oldProfile, "loading old preferences does not rewrite file");
Check(oldLoaded.SchemaVersion == 1 && oldLoaded.ShowQuotaReset && oldLoaded.Displays.WidgetRowGap == 4,
    "old JSON gets additive defaults without schema change");
Check(oldLoaded.MonitorId == "monitor-fixture" && oldLoaded.ClaudeWorkingDirectory == "C:/fixture/claude" &&
    oldLoaded.CodexWorkingDirectory == "C:/fixture/codex" && !oldLoaded.MemoryNominal && oldLoaded.StackedQuotas &&
    oldLoaded.DetailedCountdown && oldLoaded.ResetAlerts, "old profile keeps monitor folders and presentation choices");
Check(oldLoaded.Indicators.Take(2).SequenceEqual(new[] {new IndicatorPreference("codex", "Codex personalizado", false),
    new IndicatorPreference("cpu", "Processador", true, false)}), "old profile keeps order labels enabled and CPU temperature off");
Check(oldLoaded.Displays.WidgetWidth == 402 && oldLoaded.Displays.WidgetPlacements.SequenceEqual(new[] {
    new WidgetPlacement("cpu",0,0), new("memory",0,1), new("claude",1,0), new("codex",1,1), new("kiro",1,2) }),
    "old profile keeps width 402 and exact 2+3 placements");
oldLoaded.ShowQuotaReset = false; oldLoaded.Displays.WidgetRowGap = 12; oldLoaded.Save(path);
var newLoaded = Preferences.Load(path);
Check(!newLoaded.ShowQuotaReset && newLoaded.Displays.WidgetRowGap == 12 && newLoaded.Displays.WidgetWidth == 402 &&
    newLoaded.Indicators.SequenceEqual(oldLoaded.Indicators) && newLoaded.Displays.WidgetPlacements.SequenceEqual(oldLoaded.Displays.WidgetPlacements),
    "new presentation fields roundtrip without changing existing profile");
foreach (var (input, expected) in new[] { (-1,0), (0,0), (4,4), (12,12), (13,12) })
{
    var gapOptions = new DisplayOptions { WidgetRowGap = input }; gapOptions.Normalize();
    Check(gapOptions.WidgetRowGap == expected && new DisplayWidgetOptions(RowGap:input).Normalize().RowGap == expected,
        "row gap clamps equally preferences and bridge " + input);
}
// Contas do Claude: identidade, dedupe, migracao e ids estaveis (fixtures sinteticas; nenhum token).
{
    string home = Path.Combine(Path.GetTempPath(), "nexobar-claude-accounts-" + Guid.NewGuid().ToString("N")); Directory.CreateDirectory(home);
    string second = Path.Combine(home, "conta2"), same = Path.Combine(home, "copia"), anon = Path.Combine(home, "semlogin");
    foreach (var d in new[] { second, same, anon }) Directory.CreateDirectory(d);
    // Main config has duplicate-case project keys, as the real CLI writes on Windows.
    File.WriteAllText(Path.Combine(home, ".claude.json"), "{\"projects\":{\"D:/w\":{},\"d:/w\":{}},\"oauthAccount\":{\"accountUuid\":\"aaaaaaaa-1\",\"organizationUuid\":\"org-1\",\"emailAddress\":\"main@example.test\"}}");
    File.WriteAllText(Path.Combine(second, ".claude.json"), "{\"oauthAccount\":{\"accountUuid\":\"bbbbbbbb-2\",\"organizationUuid\":\"org-2\",\"emailAddress\":\"other@example.test\"}}");
    File.WriteAllText(Path.Combine(same, ".claude.json"), "{\"oauthAccount\":{\"accountUuid\":\"aaaaaaaa-1\",\"organizationUuid\":\"org-1\",\"emailAddress\":\"main@example.test\"}}");
    File.WriteAllText(Path.Combine(anon, ".claude.json"), "{\"hasCompletedOnboarding\":true}");
    var idMain = ClaudeSources.Identity(null, home); var id2 = ClaudeSources.Identity(second, home);
    Check(idMain is not null && id2 is not null && idMain.Key != id2.Key && idMain.Masked == "m***@example.test" && !idMain.Masked.Contains("main@") && !id2.Masked.Contains("bbbbbbbb"),
        "claude accounts: distinct identities and masked label, even with duplicate-case JSON keys");
    Check(ClaudeSources.Identity(anon, home) is null && ClaudeSources.Identity(Path.Combine(home, "ausente"), home) is null, "claude accounts: no identity without oauthAccount or file");
    var dup = ClaudeSources.Duplicates([("claude", "Claude", idMain), ("claude:x", "Claude 2", id2), ("claude:y", "Cópia", ClaudeSources.Identity(same, home)), ("claude:z", "Sem login", null), ("claude:w", "Sem login 2", null)]);
    Check(dup.Count == 1 && dup["claude:y"] == "Claude", "claude accounts: same account/org is flagged once; sources without identity are never merged");
    Check(ClaudeSources.IdFor(second) == ClaudeSources.IdFor(second.ToUpperInvariant() + "\\") && ClaudeSources.IdFor(second) != ClaudeSources.IdFor(same) && ClaudeSources.IdFor(second).StartsWith("claude:") && ClaudeSources.IdFor(second).Length == 15,
        "claude accounts: id is stable per folder (case/trailing slash) and carries no path");
    var clean = ClaudeSources.Sanitize([new("A", second), new("B", second + "\\"), new("C", "relativo"), new("D", Path.Combine(home, ".claude")), new("E", same)], Path.Combine(home, ".claude"));
    Check(clean.Count == 2 && clean[0].ConfigDir == second && clean[1].ConfigDir == same, "claude accounts: sanitize drops repeated, relative and the main folder");
    var fresh = new Preferences();
    Check(fresh.ClaudeAccounts.Count == 0 && fresh.Indicators.Count(p => ClaudeSources.IsClaudeId(p.Id)) == 1, "claude accounts: factory default is one Claude");
    string prefsPath = Path.Combine(home, "indicators.json");
    fresh.ClaudeAccounts = [new("Claude Pessoal", second)]; fresh.SyncClaudeAccounts(home); fresh.Save(prefsPath);
    var reloaded = Preferences.Load(prefsPath);
    int claudeAt = reloaded.Indicators.FindIndex(p => p.Id == "claude"), extraAt = reloaded.Indicators.FindIndex(p => p.Id == ClaudeSources.IdFor(second));
    Check(reloaded.ClaudeAccounts.Count == 1 && extraAt == claudeAt + 1 && reloaded.Indicators[extraAt].Label == "Claude Pessoal" && reloaded.Indicators[extraAt].Enabled,
        "claude accounts: roundtrip keeps the account and its indicator right after Claude");
    reloaded.ClaudeAccounts.Clear(); reloaded.SyncClaudeAccounts(home);
    Check(!reloaded.Indicators.Any(p => p.Id.StartsWith("claude:")) && reloaded.Indicators.Any(p => p.Id == "claude"), "claude accounts: removing the account removes only its indicator");
    var old = Preferences.Load(Path.Combine(home, "nao-existe.json"));
    Check(old.ClaudeAccounts.Count == 0 && Preferences.IsProvider("claude:abcd1234") && ProviderSetup.UnavailableText("claude:abcd1234") == ProviderSetup.UnavailableText("claude"), "claude accounts: profiles without the field load with none; account ids behave as providers");
    var options = new DisplayOptions(); options.EnsurePlacements(["cpu", "memory", "claude", "antigravity", "claude:abcd1234"]);
    var claudePlace = options.WidgetPlacements.First(x => x.Id == "claude"); var extraPlace = options.WidgetPlacements.First(x => x.Id == "claude:abcd1234");
    Check(extraPlace.Row == claudePlace.Row && extraPlace.Order == claudePlace.Order + 1 && options.WidgetPlacements.First(x => x.Id == "antigravity").Order == extraPlace.Order + 1,
        "claude accounts: widget places the extra account right after Claude, pushing the next indicator");
    // Deteccao automatica: so pastas logadas (oauthAccount + .credentials.json existente), sem varrer disco.
    string D(string n, string uuid, bool creds, string org = "o") { string d = Path.Combine(home, n); Directory.CreateDirectory(d); File.WriteAllText(Path.Combine(d, ".claude.json"), "{\"oauthAccount\":{\"accountUuid\":\"" + uuid + "\",\"organizationUuid\":\"" + org + "\",\"emailAddress\":\"" + uuid + "@example.test\"}}"); if (creds) File.WriteAllText(Path.Combine(d, ".credentials.json"), "{}"); return d; }
    Directory.CreateDirectory(Path.Combine(home, ".claude")); File.WriteAllText(Path.Combine(home, ".claude", ".credentials.json"), "{}");
    string work = D(".claude-work", "work1", true), nologin = D(".claude-nologin", "nologin1", false), twin = D("claude-copia", "aaaaaaaa-1", true, "org-1"), envDir = D("fora-env", "env1", true);
    string reg = Path.Combine(home, "contas", "um"); Directory.CreateDirectory(reg); File.WriteAllText(Path.Combine(reg, ".claude.json"), "{\"oauthAccount\":{\"accountUuid\":\"reg1\",\"organizationUuid\":\"o\"}}");
    string sibling = Path.Combine(home, "contas", "dois"); Directory.CreateDirectory(sibling); File.WriteAllText(Path.Combine(sibling, ".claude.json"), "{\"oauthAccount\":{\"accountUuid\":\"sib1\",\"organizationUuid\":\"o\"}}"); File.WriteAllText(Path.Combine(sibling, ".credentials.json"), "{}");
    var found = ClaudeSources.Discover(home, [envDir, Path.Combine(home, "nao-existe"), "relativo"], [new("Reg", reg)], []);
    var names = found.Select(f => Path.GetFileName(f.Dir)).OrderBy(x => x).ToArray();
    Check(names.SequenceEqual(new[] { ".claude-work", "dois", "fora-env" }) , "claude detection: finds .claude*, CLAUDE_CONFIG_DIR and sibling folders; skips no-login, main, same-account copy and registered");
    Check(!ClaudeSources.Discover(home, [], [new("Reg", reg)], [work]).Any(f => f.Dir == work), "claude detection: ignored folders are not offered again");
    var detect = new Preferences(); bool added = detect.DetectClaudeAccounts(home, [envDir]);
    Check(added && detect.ClaudeAccounts.Count == 2 && detect.ClaudeAccounts.All(a => a.Detected && a.Label.StartsWith("Claude ")) && detect.Indicators.Count(p => p.Id.StartsWith("claude:")) == 2 && !detect.DetectClaudeAccounts(home, [envDir]),
        "claude detection: adds detected accounts with initial labels and indicators, and is idempotent");
    detect.IgnoreClaudeAccount(work); detect.Save(prefsPath); var after = Preferences.Load(prefsPath);
    Check(after.ClaudeAccounts.Count == 1 && !after.DetectClaudeAccounts(home, [envDir]) && after.IgnoredClaudeDirs.Count == 1 && after.ClaudeAccounts.All(a => a.Detected),
        "claude detection: ignore persists, removes the indicator and detection does not bring it back");
    // Claude Desktop: identidade por duas chaves em texto simples; nenhum token e lido.
    string dataRoot = Path.Combine(home, "Claude-Data"), dsk = Path.Combine(dataRoot, "claude_fixture"); Directory.CreateDirectory(dsk);
    Check(ClaudeSources.DesktopIdentity(Path.Combine(home, "sem-desktop")) is null && ClaudeSources.DesktopIdentity(dataRoot) is null, "claude desktop: absent folder or file shows nothing and raises nothing");
    File.WriteAllText(Path.Combine(dsk, "config.json"), "{\"oauth:tokenCache\":\"AAAA-segredo-falso\",\"lastKnownAccountUuid\":\"bbbbbbbb-2\",\"lastActiveOrgUuid\":\"org-2\"}");
    var desk = ClaudeSources.DesktopIdentity(dataRoot);
    Check(desk is not null && desk.Key == id2!.Key && !desk.Masked.Contains("segredo") && !desk.Masked.Contains("bbbbbbbb-2"), "claude desktop: identity equals the CLI account of the same uuid/org and exposes no secret");
    File.WriteAllText(Path.Combine(dsk, "config.json"), "{ nao e json"); Check(ClaudeSources.DesktopIdentity(dataRoot) is null, "claude desktop: malformed config.json is ignored");
    File.WriteAllText(Path.Combine(dsk, "config.json"), "{\"lastKnownAccountUuid\":\"bbbbbbbb-2\",\"lastActiveOrgUuid\":\"org-2\"}");
    var dp = new Preferences { ClaudeAccounts = [new("Claude 2", second)] }; dp.SyncClaudeAccounts(home);
    string accId = ClaudeSources.IdFor(second);
    Check(dp.DesktopSourceId(desk, home) == accId && dp.DesktopSourceId(null, home) is null && dp.DesktopSourceId(new("zzz|y", "x"), home) is null, "claude desktop: source resolves to the matching CLI account, or none");
    Check(dp.MarkDesktopAccount(desk, home) && dp.Indicators.First(p => p.Id == accId).Label == "Claude Desktop" && dp.ClaudeAccounts[0].Label == "Claude Desktop" && !dp.MarkDesktopAccount(desk, home), "claude desktop: default label becomes Claude Desktop, once");
    var named = new Preferences { ClaudeAccounts = [new("Pessoal", second)] }; named.SyncClaudeAccounts(home); named.MarkDesktopAccount(desk, home);
    Check(named.Indicators.First(p => p.Id == accId).Label == "Pessoal" && named.DesktopMarkedIds.Contains(accId), "claude desktop: a name the person chose is not renamed");
    dp.Indicators.First(p => p.Id == accId); dp.Indicators[dp.Indicators.FindIndex(p => p.Id == accId)] = dp.Indicators.First(p => p.Id == accId) with { Label = "Trabalho" };
    dp.MarkDesktopAccount(desk, home); Check(dp.Indicators.First(p => p.Id == accId).Label == "Trabalho", "claude desktop: later renames are never overwritten");
    // Assistente de contas: pastas .claude-<nome>, terminal e auth status falsos, estado por conta.
    Check(ClaudeAccountHelper.Slug("Conta Pessoal Ção") == "conta-pessoal-cao" && ClaudeAccountHelper.Slug("  !!  ") == "" && ClaudeAccountHelper.Slug("A__B  C") == "a-b-c" && ClaudeAccountHelper.Slug(null) == "", "claude helper: slug is lowercase, accent-free, hyphenated, [a-z0-9-] only");
    Check(ClaudeAccountHelper.ParseAuthStatus("{\"loggedIn\":true,\"authMethod\":\"claude.ai\",\"subscriptionType\":\"max\",\"x\":1}") is { LoggedIn: true, Subscription: "max" } && ClaudeAccountHelper.ParseAuthStatus("aviso\n{\"loggedIn\":false}") is { LoggedIn: false } && ClaudeAccountHelper.ParseAuthStatus("lixo") is null && ClaudeAccountHelper.ParseAuthStatus("{\"loggedIn\":\"sim\"}") is null, "claude helper: auth status parser accepts the CLI JSON, tolerates noise and rejects malformed output");
    var hp = new Preferences();
    var created = ClaudeAccountHelper.CreateAccount(hp, home, "Trabalho Ção");
    var created2 = ClaudeAccountHelper.CreateAccount(hp, home, "Trabalho Cao");
    var created3 = ClaudeAccountHelper.CreateAccount(hp, home, "");
    Check(created is not null && created2 is not null && created3 is not null && Path.GetFileName(created.ConfigDir) == ".claude-trabalho-cao" && Path.GetFileName(created2.ConfigDir) == ".claude-trabalho-cao-2" && Path.GetFileName(created3.ConfigDir) == ".claude-conta4" &&
        Directory.GetFileSystemEntries(created.ConfigDir).Length == 0 && hp.Indicators.Any(p => p.Id == created.Id && p.Label == "Trabalho Ção"), "claude helper: creates empty .claude-<name> folders with numeric suffix and registers them, copying nothing");
    Check(!OperatingSystem.IsWindows() || File.GetAttributes(created!.ConfigDir).HasFlag(FileAttributes.Hidden), "claude helper: new folder is marked hidden on Windows");
    var script = ClaudeAccountHelper.LoginScript(created!.ConfigDir, "C:\\pasta d'obra", "C:\\bin\\claude.exe");
    Check(script.Contains("$env:CLAUDE_CONFIG_DIR = '" + created.ConfigDir + "'") && script.Contains("'C:\\pasta d''obra'") && script.Contains("1) escolha o tema  2) aceite a confianca da pasta  3) /login  4) /exit") && script.TrimEnd().EndsWith("& 'C:\\bin\\claude.exe'") && !script.Contains("token", StringComparison.OrdinalIgnoreCase) && ClaudeAccountHelper.LoginScript(null, "C:\\w", "C:\\c.exe").Contains("Remove-Item Env:CLAUDE_CONFIG_DIR"),
        "claude helper: login script sets only the config dir and folder, quotes safely, shows the 4 steps and passes no credential");
    var fakeTerminal = new FakeTerminal();
    Check(ClaudeAccountHelper.Login(fakeTerminal, created.ConfigDir, "C:\\w", "C:\\c.exe") && fakeTerminal.Opened.Count == 1 && fakeTerminal.Opened[0].Dir == created.ConfigDir && !ClaudeAccountHelper.Login(fakeTerminal, null, "", "C:\\c.exe") && !ClaudeAccountHelper.Login(fakeTerminal, null, "C:\\w", null) && fakeTerminal.Opened.Count == 1,
        "claude helper: login opens the terminal for the account only with a working folder and claude.exe");
    // Confianca por conta, com pasta ancestral e caixa diferente.
    string work2 = Path.Combine(home, "obra", "sub"); Directory.CreateDirectory(work2);
    File.WriteAllText(Path.Combine(second, ".claude.json"), "{\"projects\":{\"" + Path.Combine(home, "OBRA").Replace('\\', '/') + "\":{\"hasTrustDialogAccepted\":true},\"x:/y\":{\"hasTrustDialogAccepted\":false}},\"oauthAccount\":{\"accountUuid\":\"bbbbbbbb-2\",\"organizationUuid\":\"org-2\",\"emailAddress\":\"other@example.test\"}}");
    Check(ClaudeAccountHelper.FolderTrusted(second, work2, home) && !ClaudeAccountHelper.FolderTrusted(same, work2, home) && ClaudeAccountHelper.FolderTrusted(second, null, home) && !ClaudeAccountHelper.FolderTrusted(Path.Combine(home, "nada"), work2, home), "claude helper: trust is read per account, accepts ancestors and ignores case");
    Check(ClaudeSources.Identity(second, home)!.Email == "other@example.test" && ClaudeSources.Identity(second, home)!.Masked == "o***@example.test", "claude identity: full e-mail is available for the options while the masked form stays the default");
    // Estado por conta com auth status falso.
    var vp = new Preferences { ClaudeWorkingDirectory = work2, ClaudeAccounts = [new("Dois", second), new("Copia", same), new("Anon", anon)] }; vp.SyncClaudeAccounts(home);
    string id2x = ClaudeSources.IdFor(second), idSame = ClaudeSources.IdFor(same), idAnon = ClaudeSources.IdFor(anon);
    var probe = new FakeProbe { [second] = new(true, "claude.ai", "max"), [same] = new(true, "claude.ai", "max"), [anon] = new(false, "none", null), [""] = new(true, "claude.ai", "pro") };
    var st2 = await ClaudeAccountHelper.Verify(vp, id2x, probe, home, desk, default);
    var stSame = await ClaudeAccountHelper.Verify(vp, idSame, probe, home, desk, default);
    var stAnon = await ClaudeAccountHelper.Verify(vp, idAnon, probe, home, desk, default);
    var stMain = await ClaudeAccountHelper.Verify(vp, "claude", probe, home, desk, default);
    var stMissing = await ClaudeAccountHelper.Verify(vp, "claude:00000000", probe, home, desk, default);
    var stError = await ClaudeAccountHelper.Verify(vp, id2x, new FakeProbe(), home, desk, default);
    Check(st2.Kind == "ok" && st2.Text == "logado · max · conta do Claude Desktop" && stSame.Kind == "duplicate" && stSame.Text.StartsWith("duplicada · mesma conta de Claude") && stAnon.Kind == "nologin" && stMain.Kind == "trust" && stMissing.Kind == "error" && stError.Kind == "error",
        "claude helper: state per account (ok, desktop mark, duplicate, no login, missing trust, unknown account, unreadable status)");
    string removable = Path.Combine(home, ".claude-apagar"); Directory.CreateDirectory(removable); File.WriteAllText(Path.Combine(removable, "x"), "1");
    Check(!ClaudeAccountHelper.CanDeleteFolder(home, second) && !ClaudeAccountHelper.CanDeleteFolder(home, Path.Combine(home, ".claude")) && !ClaudeAccountHelper.CanDeleteFolder(home, Path.GetTempPath()) && ClaudeAccountHelper.CanDeleteFolder(home, removable) && ClaudeAccountHelper.DeleteFolder(home, removable) && !Directory.Exists(removable) && !ClaudeAccountHelper.DeleteFolder(home, second) && Directory.Exists(second),
        "claude helper: only helper-style ~/.claude-* folders can be deleted; others are refused and kept");
    Directory.Delete(home, true);
}
// ---- Widget slots (S1): model, operations, migration and bridge contract ----
{
    string[] RowOf(WidgetSlot s, int row) => WidgetSlotOps.RowIds(s, row).ToArray();
    string slotDir = Path.Combine(directory, "slots"); Directory.CreateDirectory(slotDir);
    Check(WidgetLimits.SlotCount == 3 && WidgetLimits.MaxItemsPerSlot == 12 && WidgetLimits.MaxRows == 2 && WidgetLimits.ColumnWidth == 150 && WidgetLimits.MinWidth == 120 && WidgetLimits.MaxWidth == 600, "slots: limits are 3 slots, 12 items, 2 rows, 150 px columns, 120 to 600 px");

    // Fresh profile: factory slots.
    string freshPath = Path.Combine(slotDir, "fresh.json");
    var fresh = Preferences.Load(freshPath);
    var f1 = fresh.Displays.WidgetSlots![0]; var f2 = fresh.Displays.WidgetSlots[1]; var f3 = fresh.Displays.WidgetSlots[2];
    Check(fresh.Displays.WidgetSlots.Count == 3 && fresh.Displays.WidgetSlots.Select(s => s.Id).SequenceEqual(["1", "2", "3"]) && f1.Name == "Principal" && f2.Name == "Hardware" && f3.Name == "IA" &&
        f1.Rows == 2 && f2.Rows == 1 && f3.Rows == 2 && f1.AutoAdd == "all" && f2.AutoAdd == "hardware" && f3.AutoAdd == "ai" && fresh.Displays.WidgetSlots.All(s => s.Enabled && s.Width is null && s.ShowNames && s.Alignment == "left" && s.RowGap == 4), "slots: fresh profile gets the factory slots (Principal, Hardware, IA)");
    Check(RowOf(f1, 0).SequenceEqual(["cpu", "memory"]) && RowOf(f1, 1).SequenceEqual(["claude", "antigravity", "kiro", "codex"]) && RowOf(f2, 0).SequenceEqual(["cpu", "memory"]) && RowOf(f3, 0).SequenceEqual(["claude"]) && RowOf(f3, 1).SequenceEqual(["antigravity", "kiro", "codex"]), "slots: factory content skips disabled providers and splits Claude from the other agents in the IA slot");
    Check(fresh.SchemaVersion == 1 && !fresh.Displays.WidgetRotate && fresh.SettingsTheme == "dark" && fresh.Displays.WidgetKnownIds.Contains("copilot") && fresh.Displays.WidgetKnownIds.Contains("cpu") && Preferences.Load(freshPath).Displays.WidgetSlots!.Count == 3, "slots: fresh profile keeps schema 1, rotation off, dark settings theme and knows every current indicator");
    var factoryHw = WidgetSlotOps.Factory(["claude:ab12cd34", "disk:0", "kiro", "gpu:a", "memory", "claude", "cpu", "antigravity", "codex"]);
    Check(RowOf(factoryHw[0], 0).SequenceEqual(["cpu", "gpu:a", "memory", "disk:0"]) && RowOf(factoryHw[0], 1).SequenceEqual(["claude:ab12cd34", "claude", "antigravity", "kiro", "codex"]) && RowOf(factoryHw[2], 0).SequenceEqual(["claude:ab12cd34", "claude"]), "slots: factory order is CPU, GPUs, RAM, disks and Claude accounts before the other agents");

    // Migration of the real profile shape: 9 items, rotation on, 8 per page, width 600.
    string home = Path.Combine(slotDir, "home"); string accountDir = Path.Combine(home, ".claude-desktop"); Directory.CreateDirectory(accountDir);
    string accountId = ClaudeSources.IdFor(accountDir);
    var legacy = new Preferences { ClaudeAccounts = [new("Claude Desktop", accountDir)] };
    legacy.Indicators = [new("cpu", "CPU"), new("gpu:x", "GPU"), new("memory", "RAM"), new("disk:0", "SSD"), new("claude", "Claude"), new(accountId, "Claude Desktop"),
        new("antigravity", "Antigravity"), new("kiro", "Kiro"), new("codex", "Codex"), new("copilot", "Copilot", false)];
    legacy.Displays = new DisplayOptions { WidgetRotate = true, WidgetItemsPerPage = 8, WidgetWidth = 600, WidgetLayout = "customRows", WidgetEnabled = true, WidgetRowGap = 6, WidgetAlignment = "center",
        WidgetPlacements = [new("cpu", 0, 0), new("gpu:x", 0, 1), new("memory", 0, 2), new("disk:0", 0, 3), new("claude", 1, 0), new(accountId, 1, 1), new("antigravity", 1, 2), new("kiro", 1, 3), new("codex", 1, 4)] };
    string legacyPath = Path.Combine(slotDir, "legacy.json"); legacy.Save(legacyPath);
    var legacyJson = JsonNode.Parse(File.ReadAllText(legacyPath))!;
    Check(legacyJson["Displays"]!["WidgetSlots"] is null && legacyJson["Displays"]!["WidgetRotate"]!.GetValue<bool>(), "slots: legacy fixture has no slots and rotation on");
    var migrated = Preferences.Load(legacyPath);
    var m1 = migrated.Displays.WidgetSlots![0]; var m2 = migrated.Displays.WidgetSlots[1]; var m3 = migrated.Displays.WidgetSlots[2];
    Check(RowOf(m1, 0).SequenceEqual(["cpu", "gpu:x", "memory", "disk:0"]) && RowOf(m1, 1).SequenceEqual(["claude", accountId, "antigravity", "kiro", "codex"]) && m1.Rows == 2 && m1.Width == 600 && m1.Name == "Principal" && m1.AutoAdd == "all", "slots: migration keeps all 9 items of the real profile in Slot 1, 2 rows, width 600");
    Check(RowOf(m2, 0).SequenceEqual(["cpu", "gpu:x", "memory", "disk:0"]) && m2.Rows == 1 && m2.Width is null && m2.AutoAdd == "hardware", "slots: migration Slot 2 is the hardware in one row with automatic width");
    Check(RowOf(m3, 0).SequenceEqual(["claude", accountId, "antigravity", "kiro", "codex"]) && m3.Rows == 1 && m3.Items.All(x => x.Row == 0) && m3.Width is null && m3.AutoAdd == "ai", "slots: migration Slot 3 compacts the agents into one row of 5");
    Check(migrated.Displays.WidgetSlots.All(s => s.Alignment == "center" && s.RowGap == 6 && s.Enabled && s.ShowNames) && !migrated.Displays.WidgetRotate && migrated.Displays.WidgetMigrationDropped == 0 && migrated.Displays.WidgetKnownIds.Contains("copilot") && migrated.Displays.WidgetKnownIds.Contains(accountId), "slots: migration keeps alignment and gap, turns rotation off and records every indicator as known");
    var enabledMigrated = migrated.EnabledIds();
    Check(WidgetSlotOps.EffectiveWidth(m1, enabledMigrated) == 600 && WidgetSlotOps.EffectiveWidth(m2, enabledMigrated) == 600 && WidgetSlotOps.EffectiveWidth(m3, enabledMigrated) == 600, "slots: effective widths of the migrated profile are 600 px");
    // Idempotence, schema 1 and old fields intact.
    string savedPath = Path.Combine(slotDir, "migrated.json"); migrated.Save(savedPath);
    var savedJson = JsonNode.Parse(File.ReadAllText(savedPath))!;
    string[] touched = ["WidgetRotate", "WidgetSlots", "WidgetKnownIds", "WidgetMigrationDropped", "WidgetMigratedAt"];
    bool oldIntact = legacyJson["Displays"]!.AsObject().Where(p => !touched.Contains(p.Key)).All(p => savedJson["Displays"]![p.Key]?.ToJsonString() == p.Value?.ToJsonString());
    Check(migrated.Displays.WidgetMigratedAt is not null && Preferences.Load(Path.Combine(directory, "nonexistent-profile.json")).Displays.WidgetMigratedAt is null, "slots: migration records its date for the overview notice; a fresh profile has none");
    Check(oldIntact && savedJson["SchemaVersion"]!.GetValue<int>() == 1 && savedJson["Displays"]!["WidgetSlots"]!.AsArray().Count == 3 && !savedJson["Displays"]!["WidgetRotate"]!.GetValue<bool>() && savedJson["ClaudeAccounts"]![0]!["Id"]!.GetValue<string>() == accountId, "slots: migration leaves schema 1 and every old field in the JSON, only rotation changes");
    var again = Preferences.Load(savedPath); string again1 = JsonSerializer.Serialize(again.Displays.WidgetSlots);
    Check(again1 == JsonSerializer.Serialize(migrated.Displays.WidgetSlots) && !WidgetSlotOps.Migrate(again.Displays, again.EnabledIds(), again.Indicators.Select(p => p.Id).ToList()) && JsonSerializer.Serialize(again.Displays.WidgetSlots) == again1, "slots: migration is idempotent and round-trips");
    Check(!again1.Contains("HighlightUntil"), "slots: Identificar highlight is never persisted");
    // Horizontal and twoRows layouts, and more than 12 items.
    var hz = new DisplayOptions { WidgetLayout = "horizontal", WidgetWidth = 402 }; WidgetSlotOps.Migrate(hz, ["cpu", "claude", "kiro"], ["cpu", "claude", "kiro"]);
    Check(hz.WidgetSlots![0].Rows == 1 && RowOf(hz.WidgetSlots[0], 0).SequenceEqual(["cpu", "claude", "kiro"]) && hz.WidgetSlots[0].Width == 402 && RowOf(hz.WidgetSlots[2], 0).SequenceEqual(["claude", "kiro"]), "slots: horizontal layout migrates to one row");
    var tr = new DisplayOptions { WidgetLayout = "twoRows" }; WidgetSlotOps.Migrate(tr, ["cpu", "memory", "claude", "kiro"], ["cpu", "memory", "claude", "kiro"]);
    Check(RowOf(tr.WidgetSlots![0], 0).SequenceEqual(["cpu", "claude"]) && RowOf(tr.WidgetSlots[0], 1).SequenceEqual(["memory", "kiro"]), "slots: twoRows layout alternates rows like the old pages");
    string[] many = Enumerable.Range(0, 14).Select(n => "disk:" + n).ToArray(); var big = new DisplayOptions(); WidgetSlotOps.Migrate(big, many, many);
    Check(big.WidgetSlots![0].Items.Count == 12 && big.WidgetSlots[1].Items.Count == 12 && big.WidgetMigrationDropped == 2 && big.WidgetSlots[0].Items.Select(x => x.Id).SequenceEqual(many.Take(12)), "slots: migration caps Slot 1 at 12 items and records how many were left out");

    // Normalization.
    var junk = new List<WidgetSlot>
    {
        new() { Id = "1", Name = "  \u0007Bad\nName that is far too long for a slot label  ", Rows = 5, Width = 9999, Alignment = "nope", RowGap = 99, AutoAdd = "weird",
            Items = Enumerable.Range(0, 20).Select(n => new WidgetPlacement("id" + n, n % 2 + 3, 20 - n)).Append(new("id0", 0, 0)).Append(new("", 0, 0)).ToList() },
        new() { Id = "1", Name = "Dup" }, new() { Id = "7", Name = "Seven" },
        new() { Id = "3", Rows = 0, Width = 5, Items = [new("cpu", 1, 4), new("cpu", 0, 0), new("kiro", 0, 2)] },
    };
    var normal = WidgetSlotOps.Normalize(junk);
    Check(normal.Select(s => s.Id).SequenceEqual(["1", "2", "3"]) && normal[0].Name.Length <= 32 && !normal[0].Name.Any(char.IsControl) && normal[0].Rows == 2 && normal[0].Width == 600 && normal[0].Alignment == "left" && normal[0].RowGap == 12 && normal[0].AutoAdd == "all" &&
        normal[1].Name == "Hardware" && normal[1].Rows == 1 && normal[1].Items.Count == 0, "slots: normalize forces three slots with valid names, rows, width, alignment, gap and mode");
    Check(normal[0].Items.Count == 12 && normal[0].Items.Select(x => x.Id).Distinct().Count() == 12 && normal[0].Items.All(x => x.Row is 0 or 1) && normal[0].Items.GroupBy(x => x.Row).All(g => g.Select(x => x.Order).SequenceEqual(Enumerable.Range(0, g.Count()))), "slots: normalize drops duplicates and invalid ids, caps 12 items, clamps rows and compacts order");
    Check(normal[2].Rows == 1 && normal[2].Width == 120 && normal[2].Items.Select(x => x.Id).SequenceEqual(["kiro", "cpu"]) && normal[2].Items.All(x => x.Row == 0), "slots: normalize keeps the first repeat, folds rows to the slot's row count and enforces the minimum width");
    Check(WidgetSlotOps.Normalize(null).Count == 3 && WidgetSlotOps.Normalize([]).All(s => s.Items.Count == 0), "slots: normalize completes a missing list with the factory slots");

    // Operations.
    var ops = WidgetSlotOps.Clone(WidgetSlotOps.Factory(["cpu", "memory", "claude", "kiro"]));
    Check(WidgetSlotOps.Add(ops[1], "disk:0", 0, 1) && RowOf(ops[1], 0).SequenceEqual(["cpu", "disk:0", "memory"]) && !WidgetSlotOps.Add(ops[1], "cpu", 0, 0) && !WidgetSlotOps.Add(ops[1], "", 0, 0) && WidgetSlotOps.SlotsWith(ops, "cpu") == 2, "slots: Add inserts at an index and refuses repeats and invalid ids");
    Check(WidgetSlotOps.Move(ops[1], "memory", 0, 0) && RowOf(ops[1], 0).SequenceEqual(["memory", "cpu", "disk:0"]) && WidgetSlotOps.Move(ops[1], "memory", 0, 2) && RowOf(ops[1], 0).SequenceEqual(["cpu", "disk:0", "memory"]) && !WidgetSlotOps.Move(ops[1], "ghost", 0, 0), "slots: Move reorders inside a slot (index counts the row after removal)");
    Check(WidgetSlotOps.Move(ops, "kiro", "1", "2", 0, 0) && !WidgetSlotOps.Contains(ops[0], "kiro") && RowOf(ops[1], 0)[0] == "kiro" && WidgetSlotOps.Move(ops, "cpu", "2", "1", 1, 0) && !WidgetSlotOps.Contains(ops[1], "cpu") && RowOf(ops[0], 0).SequenceEqual(["cpu", "memory"]), "slots: Move works between slots; a target that already shows the indicator only loses it from the source");
    var packed = WidgetSlotOps.Clone(WidgetSlotOps.Factory(["cpu"])); for (int n = 0; n < 11; n++) WidgetSlotOps.Add(packed[1], "disk:" + n, 0, 99);
    WidgetSlotOps.Add(packed[0], "zz", 0, 0); string[] packedBefore = packed[1].Items.Select(x => x.Id).ToArray();
    Check(packed[1].Items.Count == 12 && !WidgetSlotOps.Add(packed[1], "extra", 0, 0) && !WidgetSlotOps.Move(packed, "zz", "1", "2", 0, 0) && WidgetSlotOps.Contains(packed[0], "zz") && packed[1].Items.Select(x => x.Id).SequenceEqual(packedBefore), "slots: a full slot refuses Add and cross-slot Move, changing nothing");
    var rows = WidgetSlotOps.Clone(WidgetSlotOps.Factory(["cpu", "memory", "claude", "kiro"]))[0];
    WidgetSlotOps.SetRows(rows, 1);
    Check(rows.Rows == 1 && RowOf(rows, 0).SequenceEqual(["cpu", "memory", "claude", "kiro"]) && rows.Items.All(x => x.Row == 0), "slots: SetRows 2 to 1 appends the second row to the first");
    WidgetSlotOps.SetRows(rows, 2); Check(rows.Rows == 2 && RowOf(rows, 1).Length == 0 && WidgetSlotOps.Move(new[] { rows }, "kiro", "1", "1", 1, 0) && RowOf(rows, 1).SequenceEqual(["kiro"]), "slots: SetRows 1 to 2 adds an empty row to drag into");
    Check(WidgetSlotOps.Remove(rows, "kiro") && !WidgetSlotOps.Contains(rows, "kiro") && !WidgetSlotOps.Remove(rows, "kiro"), "slots: Remove takes an item out once");

    // Presets with undo.
    var presetOptions = new DisplayOptions(); string[] ids = ["cpu", "gpu:a", "memory", "claude", "claude:ab12cd34", "antigravity", "kiro", "codex"];
    presetOptions.WidgetSlots = WidgetSlotOps.Factory(ids); string beforePreset = JsonSerializer.Serialize(presetOptions.WidgetSlots);
    var undo = WidgetSlotOps.ApplyPreset(presetOptions, "two", ids); var two = presetOptions.WidgetSlots!;
    Check(!two[0].Enabled && two[1].Enabled && two[2].Enabled && two[1].Rows == 1 && two[2].Rows == 2 && RowOf(two[1], 0).SequenceEqual(["cpu", "gpu:a", "memory"]) && RowOf(two[2], 0).SequenceEqual(["claude", "claude:ab12cd34"]) && RowOf(two[2], 1).SequenceEqual(["antigravity", "kiro", "codex"]), "slots: preset Dois widgets turns Slot 1 off and keeps Hardware in 1 row and IA in 2");
    presetOptions.WidgetSlots = undo; Check(JsonSerializer.Serialize(presetOptions.WidgetSlots) == beforePreset, "slots: the previous slots returned by a preset restore exactly (Desfazer)");
    var three = WidgetSlotOps.Preset("three", ids); var one = WidgetSlotOps.Preset("one", ids); var factoryAgain = WidgetSlotOps.Preset("factory", ids);
    Check(three.Select(s => s.Name).SequenceEqual(["Hardware", "Claude", "Outras IAs"]) && three.All(s => s.Enabled && s.Rows == 1) && RowOf(three[1], 0).SequenceEqual(["claude", "claude:ab12cd34"]) && RowOf(three[2], 0).SequenceEqual(["antigravity", "kiro", "codex"]), "slots: preset Tres widgets splits Hardware, Claude and the other agents");
    Check(one[0].Enabled && !one[1].Enabled && !one[2].Enabled && one[0].Rows == 2 && one[0].Items.Count == 8 && JsonSerializer.Serialize(factoryAgain) == beforePreset && WidgetSlotOps.PresetNames.Length == 4, "slots: preset Um widget keeps everything in Slot 1 and the factory preset equals the factory slots");

    // New indicators.
    var auto = new DisplayOptions(); string[] known = ["cpu", "memory", "claude", "kiro"]; auto.WidgetSlots = WidgetSlotOps.Factory(known); auto.WidgetKnownIds = known.ToList();
    string[] current = ["cpu", "memory", "claude", "kiro", "gpu:new", "claude:11112222", "disk:0"];
    Check(WidgetSlotOps.AutoAddNew(auto, current, current) && RowOf(auto.WidgetSlots[0], 0).SequenceEqual(["cpu", "gpu:new", "memory", "disk:0"]) && RowOf(auto.WidgetSlots[0], 1).SequenceEqual(["claude", "claude:11112222", "kiro"]) &&
        RowOf(auto.WidgetSlots[1], 0).SequenceEqual(["cpu", "gpu:new", "memory", "disk:0"]) && RowOf(auto.WidgetSlots[2], 0).SequenceEqual(["claude", "claude:11112222"]) && RowOf(auto.WidgetSlots[2], 1).SequenceEqual(["kiro"]), "slots: a new GPU goes before RAM, a new Claude account after the last Claude, by the slot's accepted category");
    WidgetSlotOps.Remove(auto.WidgetSlots[1], "gpu:new");
    Check(!WidgetSlotOps.AutoAddNew(auto, current, current) && !WidgetSlotOps.Contains(auto.WidgetSlots[1], "gpu:new") && auto.WidgetKnownIds.Contains("gpu:new"), "slots: an item the person removed never comes back");
    string[] later = [.. current, "gpu:late"]; auto.WidgetSlots[0].AutoAdd = "none"; auto.WidgetSlots[2].Enabled = false;
    Check(WidgetSlotOps.AutoAddNew(auto, later, later) && !WidgetSlotOps.Contains(auto.WidgetSlots[0], "gpu:late") && WidgetSlotOps.Contains(auto.WidgetSlots[1], "gpu:late") && !WidgetSlotOps.Contains(auto.WidgetSlots[2], "gpu:late"), "slots: AutoAdd none and disabled slots ignore new indicators");
    var roomy = new DisplayOptions { WidgetSlots = WidgetSlotOps.Factory(["cpu"]), WidgetKnownIds = ["cpu"] };
    for (int n = 0; n < 11; n++) WidgetSlotOps.Add(roomy.WidgetSlots[1], "disk:" + n, 0, 99);
    WidgetSlotOps.AutoAddNew(roomy, ["cpu", "gpu:z"], ["cpu", "gpu:z"]);
    Check(roomy.WidgetSlots[1].Items.Count == 12 && !WidgetSlotOps.Contains(roomy.WidgetSlots[1], "gpu:z") && WidgetSlotOps.Contains(roomy.WidgetSlots[0], "gpu:z") && !WidgetSlotOps.AutoAddNew(new DisplayOptions(), ["cpu"], ["cpu"]), "slots: a slot without room is skipped and an unmigrated profile is untouched");
    var disabledNew = new DisplayOptions { WidgetSlots = WidgetSlotOps.Factory(["cpu"]), WidgetKnownIds = ["cpu"] };
    WidgetSlotOps.AutoAddNew(disabledNew, ["cpu"], ["cpu", "gpu:igpu"]);
    Check(!WidgetSlotOps.Contains(disabledNew.WidgetSlots[0], "gpu:igpu") && disabledNew.WidgetKnownIds.Contains("gpu:igpu"), "slots: a new indicator that is off becomes known but is not placed");
    // Glue in Preferences: Discover and account sync.
    var glue = Preferences.Load(Path.Combine(slotDir, "glue.json")); glue.Indicators = [new("cpu", "CPU"), new("memory", "RAM"), new("claude", "Claude")]; glue.Displays.WidgetSlots = WidgetSlotOps.Factory(glue.EnabledIds()); glue.Displays.WidgetKnownIds = ["cpu", "memory", "claude"];
    var gpuReading = new Reading("gpu:0", "NVIDIA", now);
    bool glueFound = glue.Discover([gpuReading]); bool discoveredAgain = glue.Discover([gpuReading]);
    Check(glueFound && !discoveredAgain && RowOf(glue.Displays.WidgetSlots![1], 0).SequenceEqual(["cpu", "gpu:0", "memory"]) && glue.Displays.WidgetSlots[0].Items.Count(x => x.Id == "gpu:0") == 1, "slots: Discover places a new GPU once");
    string extra = Path.Combine(home, ".claude-extra"); Directory.CreateDirectory(extra); string extraId = ClaudeSources.IdFor(extra);
    glue.ClaudeAccounts = [new("Extra", extra)]; bool synced = glue.SyncClaudeAccounts(home);
    Check(synced && WidgetSlotOps.Contains(glue.Displays.WidgetSlots[2], extraId) && glue.Displays.WidgetKnownIds.Contains(extraId), "slots: a new Claude account joins the slots that accept IA");
    glue.ClaudeAccounts = []; glue.SyncClaudeAccounts(home);
    Check(glue.Displays.WidgetSlots.All(s => !WidgetSlotOps.Contains(s, extraId)) && !glue.Displays.WidgetKnownIds.Contains(extraId), "slots: a removed Claude account leaves the slots and the known list");

    var threeOptions = new DisplayOptions { WidgetSlots = WidgetSlotOps.Preset("three", ids), WidgetKnownIds = ids.ToList() };
    string[] withNew = [.. ids, "claude:99998888"];
    WidgetSlotOps.AutoAddNew(threeOptions, withNew, withNew);
    Check(WidgetSlotOps.Contains(threeOptions.WidgetSlots[1], "claude:99998888") && !WidgetSlotOps.Contains(threeOptions.WidgetSlots[2], "claude:99998888") && !WidgetSlotOps.Contains(threeOptions.WidgetSlots[0], "claude:99998888"), "slots: after the Tres widgets preset a new Claude account joins the Claude slot");

    // Instance resolution and widths.
    Check(WidgetGroups.DefaultSlot(WidgetGroup.All) == "1" && WidgetGroups.DefaultSlot(WidgetGroup.Hardware) == "2" && WidgetGroups.DefaultSlot(WidgetGroup.Ai) == "3" &&
        WidgetGroups.ResolveSlot(WidgetGroup.Hardware, "auto") == "2" && WidgetGroups.ResolveSlot(WidgetGroup.Hardware, null) == "2" && WidgetGroups.ResolveSlot(WidgetGroup.Hardware, "3") == "3" && WidgetGroups.ResolveSlot(WidgetGroup.Ai, "9") == "3" && WidgetGroups.ResolveSlot(WidgetGroup.All, "") == "1", "slots: ResolveSlot uses the catalog item for auto and the instance choice otherwise");
    Check(WidgetGroups.EffectiveWidth(null, 450) == 450 && WidgetGroups.EffectiveWidth(300, 450) == 300 && WidgetGroups.EffectiveWidth(9999, 450) == 600 && WidgetGroups.EffectiveWidth(5, 450) == 120 && WidgetGroups.EffectiveWidth(null, 9999) == 600, "slots: instance width wins over the slot width and both stay in 120 to 600");
    var autoWidth = WidgetSlotOps.Factory(["cpu", "memory", "claude"])[1]; var widthIds = new[] { "cpu", "memory" };
    Check(WidgetSlotOps.EffectiveWidth(autoWidth, widthIds) == 300 && WidgetSlotOps.EffectiveWidth(autoWidth, new[] { "cpu" }) == 150 && WidgetSlotOps.EffectiveWidth(new WidgetSlot { Width = 420 }, widthIds) == 420 && WidgetSlotOps.EffectiveWidth(new WidgetSlot { Items = Enumerable.Range(0, 6).Select(n => new WidgetPlacement("a" + n, 0, n)).ToList() }, Enumerable.Range(0, 6).Select(n => "a" + n).ToArray()) == 600, "slots: automatic width is 150 px per column of the widest enabled row, within 150 to 600");

    // Bridge contract.
    string key = "slot-test";
    string legacyIdentity = Environment.UserDomainName + "\\" + Environment.UserName + "\n" + key;
    string independent = "NexoBar.Display.v1." + Convert.ToHexString(System.Security.Cryptography.SHA256.HashData(System.Text.Encoding.UTF8.GetBytes(legacyIdentity)))[..24];
    string independentDefault = "NexoBar.Display.v1." + Convert.ToHexString(System.Security.Cryptography.SHA256.HashData(System.Text.Encoding.UTF8.GetBytes(Environment.UserDomainName + "\\" + Environment.UserName + "\ndefault")))[..24];
    Check(DisplayBridge.PipeName(key) == independent && DisplayBridge.PipeName() == independentDefault && DisplayBridge.PipeName(key, null) == independent, "slots: the legacy pipe name is unchanged");
    var slotPipes = new[] { "1", "2", "3" }.Select(id => DisplayBridge.PipeName(key, id)).ToArray();
    Check(slotPipes.Append(independent).Distinct().Count() == 4 && slotPipes.All(p => p.StartsWith("NexoBar.Display.v1.") && p.Length == independent.Length) && DisplayBridge.PipeName(key, "2") == slotPipes[1], "slots: each slot has its own stable pipe, distinct from the legacy one");
    var optionsNew = new DisplayWidgetOptions(ItemsPerPage: 99, Layout: "customRows", Width: 9999, SlotId: "2", SlotName: "  Meu\u0007 Slot  ", ShowNames: false, HighlightUntil: now.AddSeconds(5)).Normalize();
    Check(optionsNew.ItemsPerPage == 12 && optionsNew.Width == 600 && optionsNew.SlotId == "2" && optionsNew.SlotName == "Meu Slot" && optionsNew.ShowNames == false && optionsNew.HighlightUntil == now.AddSeconds(5) && new DisplayWidgetOptions(SlotId: "9", SlotName: "x").Normalize() is { SlotId: null, SlotName: null } && new DisplayWidgetOptions(ItemsPerPage: -3).Normalize().ItemsPerPage == 1, "slots: frame options allow 12 items and clean the slot id and name");
    string[] twelve = Enumerable.Range(0, 12).Select(n => "id" + n).ToArray();
    Check(WidgetPaging.PageCount(12, 12) == 1 && WidgetPaging.Page(twelve, 0, 12).Count == 12 && WidgetPaging.PageCount(14, 8) == 2 && WidgetPaging.LayoutPage(twelve, x => x, 0, 12, "customRows", twelve.Select((id, i) => new WidgetPlacement(id, i / 6, i % 6))).Count == 12, "slots: layout pages hold up to 12 items while the old 8-per-page pages still count the same");
    var frame = new DisplaySnapshot(1, DateTimeOffset.UtcNow, true, new DisplayWidgetOptions(SlotId: "1", SlotName: "Principal"), [], true, true, true, Slots: [new("1", "Principal", true, 9), new("2", "Hardware", false, 0), new("3", "IA", true, 5)]);
    var oldReader = JsonSerializer.Deserialize<DisplaySnapshot>(JsonSerializer.SerializeToUtf8Bytes(frame));
    string oldShapeJson = """{"SchemaVersion":1,"CapturedAt":"2026-01-01T00:00:00Z","WidgetEnabled":true,"WidgetOptions":{"ItemsPerPage":5,"Layout":"customRows","Width":402},"Indicators":[],"MemoryNominal":true,"StackedQuotas":false,"DetailedCountdown":false}""";
    var oldFrame = JsonSerializer.Deserialize<DisplaySnapshot>(oldShapeJson)!;
    Check(DisplayBridge.IsFresh(frame, DateTimeOffset.UtcNow) && oldReader!.Slots!.Count == 3 && oldReader.WidgetOptions.SlotName == "Principal" && oldFrame.Slots is null && oldFrame.WidgetOptions.SlotId is null && oldFrame.WidgetOptions.ShowNames is null && !DisplayBridge.IsFresh(frame with { Slots = Enumerable.Range(0, 4).Select(n => new DisplaySlotSummary("1", "x", true, 0)).ToArray() }, DateTimeOffset.UtcNow), "slots: the frame carries a slot summary additively; a frame without the new fields still parses and a long summary is refused");

    // Settings theme and corrupt values.
    Check(Preferences.NormalizeSettingsTheme("system") == "system" && Preferences.NormalizeSettingsTheme("light") == "dark" && Preferences.NormalizeSettingsTheme(null) == "dark", "slots: the settings theme is dark or system");
    string corruptPath = Path.Combine(slotDir, "corrupt.json"); File.WriteAllText(corruptPath, """{"SchemaVersion":1,"SettingsTheme":"neon","Indicators":[{"Id":"cpu","Label":"CPU"}],"Displays":{"WidgetSlots":[{"Id":"2","Name":"X","Rows":9,"Items":[{"Id":"cpu","Row":4,"Order":-1}]}],"WidgetKnownIds":["a","a","",null]}}""");
    var corrupt = Preferences.Load(corruptPath);
    Check(corrupt.SettingsTheme == "dark" && corrupt.Displays.WidgetSlots!.Count == 3 && corrupt.Displays.WidgetSlots[1].Rows == 2 && corrupt.Displays.WidgetSlots[1].Items[0] is { Row: 1, Order: 0 } && corrupt.Displays.WidgetKnownIds.Contains("a") && corrupt.Displays.WidgetKnownIds.Count(x => x == "a") == 1, "slots: corrupt slot data loads normalized instead of failing");
}

// App command: grammar, validator, pipe and protocol.
{
    AppCommand? Round(AppCommand c) => AppCommand.FromJson(c.ToJson()) is { } j && j == c && AppCommand.FromUri(c.ToUri()) == c ? c : null;
    AppCommand? Args(params string[] a) => AppCommand.FromArgs(a) is { Kind: AppCommandParseKind.Command } r ? r.Command : null;
    bool Invalid(params string[] a) => AppCommand.FromArgs(a) is { Kind: AppCommandParseKind.Invalid, Error: { Length: > 0 } };
    var cases = new (string[] Args, AppCommand Expected, string Label)[]
    {
        (["--settings"], new("settings"), "settings without page"),
        (["--settings", "--page", "format"], new("settings", "format"), "settings with page"),
        (["--settings", "--page", "widgets", "--slot", "2"], new("settings", "widgets", "2"), "settings with page and slot"),
        (["--settings", "--page", "indicators", "--indicator", "gpu:/gpu-nvidia/0"], new("settings", "indicators", null, "gpu:/gpu-nvidia/0"), "settings with GPU indicator"),
        (["--settings", "--page", "widgets", "--slot", "3", "--indicator", "claude:1a2b3c4d"], new("settings", "widgets", "3", "claude:1a2b3c4d"), "settings with page, slot and indicator"),
        (["--detail", "gpu:/gpu-nvidia/0"], new("detail", null, null, "gpu:/gpu-nvidia/0"), "detail GPU"),
        (["--detail", "claude:1a2b3c4d"], new("detail", null, null, "claude:1a2b3c4d"), "detail Claude"),
        (["--slot", "2"], new("settings", "widgets", "2"), "slot alone implies the widgets page"),
        (["--data-directory", @"C:\x", "--settings"], new("settings"), "foreign flags are ignored with their values"),
        (["--diagnose", "--output", "--settings", "--settings", "--page", "about"], new("settings", "about"), "foreign flag value is skipped"),
    };
    foreach (var (a, expected, label) in cases)
        Check(Args(a) == expected && Round(expected) == expected, "app command: " + label + " round trip args, URI and JSON");
    Check(AppCommand.FromArgs([]).Kind == AppCommandParseKind.None && AppCommand.FromArgs(["--diagnose", "--output", "x"]).Kind == AppCommandParseKind.None, "app command: no command arguments give None");
    Check(Args("NEXOBAR://Settings/?page=about") == new AppCommand("settings", "about") && Args("nexobar://detail?id=gpu%3A%2Fgpu-nvidia%2F0") == new AppCommand("detail", null, null, "gpu:/gpu-nvidia/0"), "app command: URI positional argument is case-insensitive and unescaped");
    Check(AppCommand.Pages.SequenceEqual(["overview", "widgets", "indicators", "stripTray", "format", "accounts", "service", "about"]), "app command: pages follow the settings window");
    Check(new string[][] { ["--settings", "--page", "xyz"], ["--settings", "--slot", "0"], ["--slot", "4"], ["--slot", "a"], ["--settings", "--slot", "2", "--page", "format"],
        ["--settings", "--indicator"], ["--settings", "--indicator", "--page"], ["--settings", "--indicator", "a\u0007b"], ["--settings", "--indicator", new string('x', 257)], ["--settings", "--indicator", " x"],
        ["--detail", "x", "--settings"], ["--detail"], ["--detail", "--settings"], ["--detail", new string('x', 257)], ["--settings", "--settings"], ["nexobar://settings", "--settings"], ["nexobar://detail", "nexobar://settings"],
        ["nexobar://" + new string('a', 2048)], ["nexobar:x", "http://settings"]
    }.All(x => Invalid(x)), "app command: invalid arguments are refused with a message");
    // A nexobar: link is exclusive: no flag rides along, not even the ones the grammar otherwise skips.
    Check(new string[][] { ["nexobar://settings", "--data-directory", @"C:\x"], ["--data-directory", @"C:\x", "nexobar://settings"], ["nexobar://settings", "--diagnose-claude", "--output", @"C:\x\o.json"],
        ["--diagnose", "--output", @"C:\x\o.json", "nexobar://settings"], ["nexobar://settings", "--claude-id", "claude"], ["NEXOBAR://settings", "--detail", "cpu"], ["nexobar://settings", "x"], ["nexobar://settings", "nexobar://settings"] }
        .All(x => Invalid(x) && AppCommand.MixesUriWithOtherArguments(x)), "app command: a nexobar: argument refuses any other argument");
    Check(Args("nexobar://settings?page=about") == new AppCommand("settings", "about") && !AppCommand.MixesUriWithOtherArguments(["nexobar://settings"]) && !AppCommand.MixesUriWithOtherArguments(["--data-directory", @"C:\x", "--diagnose"]) && !AppCommand.MixesUriWithOtherArguments([]), "app command: a lone nexobar: argument is still accepted");
    Check(AppCommandChannel.IsolationKey(@"C:\Fixture\X\") == AppCommandChannel.IsolationKey(@"c:\fixture\x") && AppCommandChannel.IsolationKey(@"C:\Fixture\X") != AppCommandChannel.IsolationKey(@"C:\Fixture\Y")
        && AppCommandChannel.PipeName(AppCommandChannel.IsolationKey(@"C:\Fixture\X\")) == AppCommandChannel.PipeName(AppCommandChannel.IsolationKey(@"c:\fixture\x")), "app command: the isolation key ignores case and a trailing separator");
    Check(Args("--settings", "--indicator", new string('x', 256)) is not null, "app command: indicator id of 256 characters is accepted");
    foreach (string uri in new[] { "http://settings", "nexobar://unknown", "nexobar://settings?x=1", "nexobar://settings?page=about&page=about", "nexobar://settings?page=xyz", "nexobar://settings?slot=2&page=format",
        "nexobar://detail", "nexobar://detail?page=about", "nexobar://settings#x", "nexobar://settings:80", "nexobar://detail?id=%0A", "nexobar://settings?page", "nexobar://settings?page=about&", "nexobar://settings/extra",
        "nexobar://settings?indicator=" + new string('a', 2048), "nexobar:settings" })
        Check(AppCommand.FromUri(uri) is null, "app command: URI refused " + (uri.Length > 60 ? uri[..60] : uri));
    Check(AppCommand.FromUri("nexobar://settings?slot=1") == new AppCommand("settings", "widgets", "1") && new AppCommand("settings", "widgets", "2", "claude:1a2b3c4d").ToUri() == "nexobar://settings?page=widgets&slot=2&indicator=claude%3A1a2b3c4d", "app command: URI canonical form");
    string J(string s) => s;
    foreach (string json in new[] { """{"v":2,"action":"settings"}""", """{"v":1,"action":"reboot"}""", """{"v":1,"action":"settings""", """{"action":"settings"}""", """{"v":1,"action":"settings","extra":1}""",
        """{"v":1,"action":"settings","page":"xyz"}""", """{"v":1,"action":"settings","slot":2}""", """{"v":1,"action":"settings","action":"settings"}""", """{"v":1,"action":"detail"}""", """[1]""", "", """{"v":1,"action":"settings"} x""",
        """{"v":1,"action":"settings","slot":"2","page":"format"}""", """{"v":1,"action":"settings","page":null}""" })
        Check(AppCommand.FromJson(System.Text.Encoding.UTF8.GetBytes(J(json))) is null, "app command: JSON refused " + (json.Length > 40 ? json[..40] : json));
    Check(System.Text.Encoding.UTF8.GetString(new AppCommand("settings", "widgets", "2", "claude").ToJson()) == """{"v":1,"action":"settings","page":"widgets","slot":"2","indicator":"claude"}""" && AppCommand.FromJson("""{"v":1,"action":"settings","slot":"2"}"""u8) == new AppCommand("settings", "widgets", "2"), "app command: JSON shape and slot normalization");

    // Real pipe, isolated by key.
    string pipeKey = "fixture-" + Guid.NewGuid().ToString("N"), otherKey = "fixture-" + Guid.NewGuid().ToString("N");
    var received = new List<AppCommand>();
    var fakeNow = DateTimeOffset.Parse("2026-12-14T12:00:00Z");
    int explode = 0;
    using (var server = new AppCommandServer(c => { lock (received) received.Add(c); if (Volatile.Read(ref explode) == 1) throw new InvalidOperationException("boom"); }, pipeKey, () => fakeNow))
    using (var other = new AppCommandServer(c => throw new Exception("must not receive"), otherKey, () => fakeNow))
    {
        Check(AppCommandChannel.PipeName(pipeKey) != AppCommandChannel.PipeName(otherKey) && AppCommandChannel.PipeName(pipeKey).StartsWith("NexoBar.Command.v1.") && AppCommandChannel.PipeName(pipeKey).Length == "NexoBar.Command.v1.".Length + 24 && AppCommandChannel.PipeName() != DisplayBridge.PipeName(), "app command: pipe name is stable, isolated and distinct from the display pipe");
        var full = new AppCommand("settings", "widgets", "2", "gpu:/gpu-nvidia/0");
        int reportedPid = -1;
        var r1 = await AppCommandClient.SendAsync(full, pipeKey, onServerProcess: pid => reportedPid = pid);
        AppCommand? got; lock (received) got = received.Count == 1 ? received[0] : null;
        Check(r1 == AppCommandSendResult.Delivered && got == full && reportedPid == Environment.ProcessId, "app command: pipe delivers the command with all fields and reports the server PID");
        fakeNow = fakeNow.AddMilliseconds(100);
        var r2 = await AppCommandClient.SendAsync(new AppCommand("settings"), pipeKey);
        lock (received) Check(r2 == AppCommandSendResult.Ignored && received.Count == 1, "app command: a second command within 250 ms is ignored and not delivered");
        fakeNow = fakeNow.AddMilliseconds(260);
        var r3 = await AppCommandClient.SendAsync(new AppCommand("detail", null, null, "claude:1a2b3c4d"), pipeKey);
        lock (received) Check(r3 == AppCommandSendResult.Delivered && received.Count == 2 && received[1].Action == "detail", "app command: the debounce measures from the last accepted command");

        async Task<string> Raw(byte[] bytes, int millis = 2000)
        {
            using var raw = new System.IO.Pipes.NamedPipeClientStream(".", AppCommandChannel.PipeName(pipeKey), System.IO.Pipes.PipeDirection.InOut, System.IO.Pipes.PipeOptions.Asynchronous | System.IO.Pipes.PipeOptions.CurrentUserOnly);
            using var cts = new CancellationTokenSource(millis);
            await raw.ConnectAsync(millis, cts.Token);
            await raw.WriteAsync(bytes, cts.Token);
            byte[] head = new byte[4];
            await raw.ReadExactlyAsync(head, cts.Token);
            byte[] body = new byte[System.Buffers.Binary.BinaryPrimitives.ReadInt32LittleEndian(head)];
            await raw.ReadExactlyAsync(body, cts.Token);
            return System.Text.Encoding.UTF8.GetString(body);
        }
        byte[] Header(int size) { byte[] h = new byte[4]; System.Buffers.Binary.BinaryPrimitives.WriteInt32LittleEndian(h, size); return h; }
        fakeNow = fakeNow.AddSeconds(1);
        string big = await Raw(Header(AppCommandChannel.MaximumFrameBytes + 1));
        byte[] garbage = System.Text.Encoding.UTF8.GetBytes("{not json");
        string bad = await Raw(Header(garbage.Length).Concat(garbage).ToArray());
        byte[] unknown = System.Text.Encoding.UTF8.GetBytes("""{"v":1,"action":"reboot"}""");
        string unknownAction = await Raw(Header(unknown.Length).Concat(unknown).ToArray());
        string zero = await Raw(Header(0));
        Check(big == """{"v":1,"ok":false}""" && bad == """{"v":1,"ok":false}""" && unknownAction == """{"v":1,"ok":false}""" && zero == """{"v":1,"ok":false}""", "app command: oversized, malformed, unknown and empty frames are refused");
        lock (received) Check(received.Count == 2, "app command: refused frames never reach onCommand");
        var r4 = await AppCommandClient.SendAsync(new AppCommand("settings", "about"), pipeKey);
        lock (received) Check(r4 == AppCommandSendResult.Delivered && received.Count == 3 && received[2].Page == "about", "app command: the server keeps accepting after bad frames");
        Volatile.Write(ref explode, 1);
        fakeNow = fakeNow.AddSeconds(1);
        var r5 = await AppCommandClient.SendAsync(new AppCommand("settings"), pipeKey);
        Volatile.Write(ref explode, 0);
        fakeNow = fakeNow.AddSeconds(1);
        var r6 = await AppCommandClient.SendAsync(new AppCommand("settings", "format"), pipeKey);
        Check(r5 == AppCommandSendResult.Rejected && r6 == AppCommandSendResult.Delivered, "app command: an exception in onCommand is a rejection and does not stop the loop");
        var cross = await AppCommandClient.SendAsync(new AppCommand("settings", "format"), otherKey);
        lock (received) Check(cross == AppCommandSendResult.Rejected && received.Count == 5, "app command: servers with other isolation keys stay separate");
    }
    var watch = System.Diagnostics.Stopwatch.StartNew();
    int unreported = 0;
    var none = await AppCommandClient.SendAsync(new AppCommand("settings"), "fixture-" + Guid.NewGuid().ToString("N"), TimeSpan.FromMilliseconds(300), _ => unreported++);
    Check(none == AppCommandSendResult.NoServer && unreported == 0 && watch.Elapsed < TimeSpan.FromSeconds(5), "app command: no server gives NoServer within the timeout");

    // Protocol registration helpers.
    string root = @"C:\Users\fixture\AppData\Local\NexoBar", exe = root + @"\versions\0.8.0\NexoBar.exe", oldExe = root + @"\versions\0.7.2\NexoBar.exe", spaced = @"C:\Program Files\Nexo Bar\NexoBar.exe";
    Check(AppProtocol.Scheme == "nexobar" && AppProtocol.KeyPath == @"Software\Classes\nexobar" && AppProtocol.FriendlyName == "URL:NexoBar" && AppProtocol.CommandFor(spaced) == "\"" + spaced + "\" \"%1\"" && AppProtocol.IconFor(spaced) == "\"" + spaced + "\",0", "protocol: constants, command and icon values");
    Check(AppProtocol.TryExecutable(AppProtocol.CommandFor(spaced), out string parsedExe) && parsedExe == spaced && !AppProtocol.TryExecutable(null, out _) && !AppProtocol.TryExecutable("", out _) && !AppProtocol.TryExecutable(spaced + " \"%1\"", out _) && !AppProtocol.TryExecutable("\"\" \"%1\"", out _) && !AppProtocol.TryExecutable("\"" + spaced, out _), "protocol: TryExecutable reads the quoted path with spaces");
    string Cmd(string e) => AppProtocol.CommandFor(e);
    Check(AppProtocol.IsOwned(Cmd(exe), root) && AppProtocol.IsOwned(Cmd(exe.ToUpperInvariant()), root.ToLowerInvariant()) && AppProtocol.IsOwned(Cmd(exe), root + @"\"), "protocol: IsOwned accepts a versioned executable under the install root");
    Check(!AppProtocol.IsOwned(null, root) && !AppProtocol.IsOwned(Cmd(exe), @"C:\Other\NexoBar") && !AppProtocol.IsOwned(Cmd(root + @"\versions\0.8.0\Other.exe"), root) && !AppProtocol.IsOwned(Cmd(root + @"\versions\0.8.0\..\0.7.2\NexoBar.exe"), root) &&
        !AppProtocol.IsOwned(Cmd(root + @"\versions\..\versions\0.8.0\NexoBar.exe"), root) && !AppProtocol.IsOwned(Cmd(@"versions\0.8.0\NexoBar.exe"), root) && !AppProtocol.IsOwned(Cmd(exe), "NexoBar") && !AppProtocol.IsOwned(Cmd(root + @"\versions\latest\NexoBar.exe"), root) &&
        !AppProtocol.IsOwned(Cmd(root + @"\versions\0.8.0\x\NexoBar.exe"), root) && !AppProtocol.IsOwned(Cmd(root + @"\versions\NexoBar.exe"), root) && !AppProtocol.IsOwned(Cmd(root + @"2\versions\0.8.0\NexoBar.exe"), root), "protocol: IsOwned refuses other roots, other names, .., relative paths and invalid versions");
    Check(AppProtocol.NeedsRepair(Cmd(oldExe), exe, root) && !AppProtocol.NeedsRepair(Cmd(exe), exe, root) && !AppProtocol.NeedsRepair(Cmd(exe), exe.ToUpperInvariant(), root) && !AppProtocol.NeedsRepair(Cmd(spaced), exe, root) && !AppProtocol.NeedsRepair(Cmd(oldExe), spaced, root) && !AppProtocol.NeedsRepair(null, exe, root) && !AppProtocol.NeedsRepair(Cmd(oldExe), @"C:\Other\versions\0.8.0\NexoBar.exe", root), "protocol: NeedsRepair only for our older command while a versioned copy runs");
}
ServiceTests.Run(directory, Check);

// Service page and servico.json (W4a, W4b): tuning, accounts, migration, state. Every path is under the isolated test directory.
{
    string svcRoot = Path.GetFullPath(Path.Combine(directory, "servico-w4")); if (Directory.Exists(svcRoot)) Directory.Delete(svcRoot, true); Directory.CreateDirectory(svcRoot);
    Check(ClaudeSources.IdFor(@"D:\dados\claude-trabalho") == "claude:1226f8b3", "service: account id matches the contract vector");
    var envPaths = ServicePaths.Resolve(Path.Combine(svcRoot, "indicators.json"), n => n == "NEXOBAR_CONFIG" ? svcRoot + @"\cfg" : n == "TELEMETRIA_DIR" ? svcRoot + @"\tel" : null, @"D:\fx", @"D:\fx\AppData\Local");
    var besidePaths = ServicePaths.Resolve(Path.Combine(svcRoot, "indicators.json"), _ => null, @"D:\fx", @"D:\fx\AppData\Local");
    var homePaths = ServicePaths.Resolve(@"D:\fx\AppData\Local\NexoBar\indicators.json", _ => null, @"D:\fx", @"D:\fx\AppData\Local");
    Check(envPaths.ConfigFile == svcRoot + @"\cfg\servico.json" && envPaths.StateDirectory == svcRoot + @"\tel" && besidePaths.ConfigFile == Path.Combine(svcRoot, "servico", "servico.json") && besidePaths.StateFile == Path.Combine(svcRoot, "telemetria", "estado.json") &&
        homePaths.ConfigFile == @"D:\fx\.config\nexobar\servico.json" && homePaths.RequestsDirectory == @"D:\fx\.local\state\telemetria\pedidos", "service: paths follow NEXOBAR_CONFIG/TELEMETRIA_DIR, an isolated profile, or the home folders");

    Check(new ServiceTuning(1, 1, 60, 999, true).Normalized() == new ServiceTuning(2, 2, 120, 365, true) && new ServiceTuning(9, 5, 300, 14, false).Normalized().HistoryS == 9 && ServiceTuning.Default.AiMinutes == 5, "service: tuning clamps to the contract ranges and history never goes below the machine step");
    var tuned = JsonNode.Parse("""{"v":1,"maquina_s":5,"ia_s":300.5,"retencao_dias":"x","publicar":"sim"}""")!.AsObject();
    Check(ServiceTuning.FromDocument(tuned) == ServiceTuning.Default, "service: odd types in servico.json fall back to the defaults");
    var written = new JsonObject { ["v"] = 1, ["remotos"] = new JsonArray(), ["extra"] = "fica" };
    bool wroteKeys = (ServiceTuning.Default with { MachineS = 7, AiS = 600 }).WriteChanges(written, ServiceTuning.Default);
    Check(wroteKeys && written["maquina_s"]!.ToJsonString() == "7" && written["ia_s"]!.ToJsonString() == "600" && written["retencao_dias"] is null && written["publicar"] is null && written["remotos"] is JsonArray && !ServiceTuning.Default.WriteChanges(new JsonObject { ["v"] = 1 }, ServiceTuning.Default),
        "service: only changed keys are written, as integers");

    // Migration over a servico.json that the service already created: nothing it holds is lost, and the profile's accounts are added.
    string svcHome = Path.Combine(svcRoot, "home"); Directory.CreateDirectory(svcHome);
    string accountA = Path.Combine(svcHome, ".claude-a"), accountB = Path.Combine(svcHome, "outra", "b"), ignoredDir = Path.Combine(svcHome, ".claude-velha"), work = Path.Combine(svcHome, "trabalho"); Directory.CreateDirectory(work);
    var paths = new ServicePaths(Path.Combine(svcRoot, "cfg"), Path.Combine(svcRoot, "tel")); Directory.CreateDirectory(paths.ConfigDirectory);
    File.WriteAllText(paths.ConfigFile, """{"v":1,"publicar":true,"maquina_s":5,"futuro":{"x":1},"claude":{"detectar_contas":true,"contas":[{"id":"claude","pasta":"D:\\fx\\.claude","rotulo":"Claude","principal":true}],"ignoradas":["claude:deadbeef"]},"remotos":[{"nome":"note","sistema":"linux","tentativas":[["note"]]}]}""");
    var legacy = new Preferences { ClaudeWorkingDirectory = work, CodexWorkingDirectory = null, ClaudeAccounts = [new("Pessoal", accountA, null, false), new("Detectada", accountB, null, true)], IgnoredClaudeDirs = [ignoredDir] };
    legacy.SyncClaudeAccounts(svcHome);
    var binding = new ServiceBinding(legacy, paths, svcHome);
    Check(binding.Open() is null && binding.Tuning == ServiceTuning.Default && !legacy.ServiceMigrated, "service: open reads the tuning and leaves the migration for the first apply");
    Check(binding.Persist() is null && legacy.ServiceMigrated, "service: first persist writes and sets the migration flag");
    var afterMigration = JsonNode.Parse(File.ReadAllText(paths.ConfigFile))!.AsObject();
    var contas = afterMigration["claude"]!["contas"]!.AsArray();
    Check(contas.Count == 3 && contas[0]!["id"]!.ToString() == "claude" && contas[0]!["principal"]!.ToJsonString() == "true" && contas[1]!["id"]!.ToString() == ClaudeSources.IdFor(accountA) && contas[1]!["rotulo"]!.ToString() == "Pessoal" && contas[2]!["detectada"]!.ToJsonString() == "true" &&
        afterMigration["claude"]!["pasta_trabalho"]!.ToString() == work && afterMigration["codex"]!["pasta_trabalho"] is null && afterMigration["claude"]!["ignoradas"]!.AsArray().Select(n => n!.ToString()).SequenceEqual(["claude:deadbeef", ignoredDir]),
        "service: migration adds the profile's accounts, folders and ignored list to the file the service created");
    Check(afterMigration["futuro"]!["x"]!.ToJsonString() == "1" && afterMigration["remotos"]!.AsArray().Count == 1 && afterMigration["remotos"]![0]!["nome"]!.ToString() == "note" && afterMigration["maquina_s"]!.ToJsonString() == "5" && afterMigration["claude"]!["detectar_contas"]!.ToJsonString() == "true",
        "service: unknown keys, remotos and the other settings survive the write");
    string svcBytes = File.ReadAllText(paths.ConfigFile); var svcStamp = File.GetLastWriteTimeUtc(paths.ConfigFile); Thread.Sleep(30);
    Check(binding.Persist() is null && File.ReadAllText(paths.ConfigFile) == svcBytes && File.GetLastWriteTimeUtc(paths.ConfigFile) == svcStamp && !svcBytes.StartsWith('\uFEFF') && svcBytes.EndsWith('\n'), "service: persist with no change does not touch the file, and the file is UTF-8 without BOM");
    Check(Directory.GetFiles(paths.ConfigDirectory, "*.tmp").Length == 0, "service: no temporary file is left behind");

    // A second profile (another machine step, a rename, a removal) changes only what it changed; an outside edit made while the window was open is kept.
    var second = new Preferences { ServiceMigrated = true }; var secondBinding = new ServiceBinding(second, paths, svcHome);
    Check(secondBinding.Open() is null && second.ClaudeAccounts.Select(a => a.Label).SequenceEqual(["Pessoal", "Detectada"]) && second.ClaudeWorkingDirectory == work && second.IgnoredClaudeDirs.SequenceEqual([ignoredDir]), "service: open brings the accounts, folders and ignored list from the file into an empty profile");
    var outside = JsonNode.Parse(File.ReadAllText(paths.ConfigFile))!.AsObject(); outside["retencao_dias"] = 30; File.WriteAllText(paths.ConfigFile, outside.ToJsonString());
    secondBinding.Tuning = secondBinding.Tuning with { MachineS = 3 };
    second.ClaudeAccounts[0] = second.ClaudeAccounts[0] with { Label = "Renomeada" };
    Check(secondBinding.Persist() is null, "service: second persist works");
    var afterSecond = JsonNode.Parse(File.ReadAllText(paths.ConfigFile))!.AsObject();
    Check(afterSecond["maquina_s"]!.ToJsonString() == "3" && afterSecond["retencao_dias"]!.ToJsonString() == "30" && afterSecond["claude"]!["contas"]![1]!["rotulo"]!.ToString() == "Renomeada" && afterSecond["remotos"]!.AsArray().Count == 1, "service: a persist writes what changed and keeps an outside edit and remotos");

    // A file that does not parse is never overwritten.
    File.WriteAllText(paths.ConfigFile, "{ isto nao e json"); string badBytes = File.ReadAllText(paths.ConfigFile);
    var third = new Preferences { ClaudeAccounts = [new("X", accountA)] }; var badBinding = new ServiceBinding(third, paths, svcHome);
    Check(badBinding.Open() is { Length: > 0 } && badBinding.Persist() is { Length: > 0 } && File.ReadAllText(paths.ConfigFile) == badBytes && third.ClaudeAccounts.Count == 1 && !third.ServiceMigrated, "service: an invalid servico.json is reported and left alone, and the profile keeps its accounts");
    File.WriteAllText(paths.ConfigFile, """{"v":2}""");
    Check(new ServiceBinding(new Preferences(), paths, svcHome).Open() is { Length: > 0 }, "service: servico.json with another version is refused");

    // ~ in the file is expanded to the home folder when read; the profile never keeps a relative path.
    File.WriteAllText(paths.ConfigFile, """{"v":1,"claude":{"pasta_trabalho":"~/trabalho","contas":[{"id":"claude:x","pasta":"~/.claude-a","rotulo":"Til"}]},"codex":{"pasta_trabalho":"relativo"}}""");
    var tilde = new Preferences { ServiceMigrated = true }; new ServiceBinding(tilde, paths, svcHome).Open();
    Check(tilde.ClaudeWorkingDirectory == work && tilde.ClaudeAccounts.Count == 1 && tilde.ClaudeAccounts[0].ConfigDir == accountA && tilde.ClaudeAccounts[0].Label == "Til" && tilde.CodexWorkingDirectory is null, "service: ~ is expanded on read and a relative folder is dropped");

    // Missing file: the first persist creates it with the contract version.
    string freshConfig = Path.Combine(svcRoot, "novo"); var freshPaths = new ServicePaths(freshConfig, Path.Combine(svcRoot, "novo-tel"));
    var freshPrefs = new Preferences(); var freshBinding = new ServiceBinding(freshPrefs, freshPaths, svcHome); freshBinding.Open(); freshBinding.Tuning = freshBinding.Tuning with { Publish = false };
    var freshOut = freshBinding.Persist() is null ? JsonNode.Parse(File.ReadAllText(freshPaths.ConfigFile))!.AsObject() : null;
    Check(freshOut is not null && freshOut["v"]!.ToJsonString() == "1" && freshOut["publicar"]!.ToJsonString() == "false" && freshOut["claude"]!["contas"]![0]!["id"]!.ToString() == "claude", "service: a missing servico.json is created by the first persist");

    // Clearing a folder reaches the file and stays cleared; migrating at startup needs no Options window; Remover is a persistent ignore.
    var cfgClear = new ServicePaths(Path.Combine(svcRoot, "limpa"), Path.Combine(svcRoot, "limpa-tel"));
    var clearing = new Preferences { CodexWorkingDirectory = work, ClaudeWorkingDirectory = work, ClaudeAccounts = [new("Pessoal", accountA), new("Outra", accountB)] };
    Check(ServiceBinding.MigrateIfNeeded(clearing, cfgClear, svcHome) is null && clearing.ServiceMigrated && JsonNode.Parse(File.ReadAllText(cfgClear.ConfigFile))!["codex"]!["pasta_trabalho"]!.ToString() == work, "service: MigrateIfNeeded hands the profile to servico.json at startup and sets the flag");
    string migratedBytes = File.ReadAllText(cfgClear.ConfigFile);
    Check(ServiceBinding.MigrateIfNeeded(clearing, cfgClear, svcHome) is null && File.ReadAllText(cfgClear.ConfigFile) == migratedBytes, "service: MigrateIfNeeded does nothing once migrated");
    var clearBinding = new ServiceBinding(clearing, cfgClear, svcHome); clearBinding.Open();
    clearing.CodexWorkingDirectory = null; clearing.ClaudeWorkingDirectory = null;
    Check(clearBinding.Persist() is null && JsonNode.Parse(File.ReadAllText(cfgClear.ConfigFile))!["codex"]!["pasta_trabalho"] is null && JsonNode.Parse(File.ReadAllText(cfgClear.ConfigFile))!["claude"]!["pasta_trabalho"] is null, "service: a cleared CLI folder is written as null");
    var reopened = new Preferences { ServiceMigrated = true }; new ServiceBinding(reopened, cfgClear, svcHome).Open();
    Check(reopened.CodexWorkingDirectory is null && reopened.ClaudeWorkingDirectory is null && reopened.ClaudeAccounts.Count == 2, "service: a cleared folder stays cleared when the Options open again");
    var removing = new ServiceBinding(reopened, cfgClear, svcHome); removing.Open();
    reopened.IgnoreClaudeAccount(accountA);
    Check(removing.Persist() is null, "service: Remover do NexoBar persists");
    var removed = JsonNode.Parse(File.ReadAllText(cfgClear.ConfigFile))!.AsObject();
    Check(removed["claude"]!["contas"]!.AsArray().Select(n => n!["id"]!.ToString()).SequenceEqual(["claude", ClaudeSources.IdFor(accountB)]) && removed["claude"]!["ignoradas"]!.AsArray().Select(n => n!.ToString()).SequenceEqual([accountA]), "service: a removed account leaves contas and enters ignoradas, the other stays");
    var stale = new Preferences { ClaudeAccounts = [new("Pessoal", accountA), new("Outra", accountB)] }; var staleBinding = new ServiceBinding(stale, cfgClear, svcHome);
    Check(staleBinding.Open() is null && stale.ClaudeAccounts.Select(a => a.ConfigDir).SequenceEqual([accountB]) && stale.IgnoredClaudeDirs.SequenceEqual([accountA]), "service: a stale mirror does not bring a removed account back");
    var tabbed = new JsonObject { ["v"] = 1, ["ia_s"] = 150 };
    Check(!ServiceTuning.FromDocument(tabbed).WriteChanges(tabbed, ServiceTuning.FromDocument(tabbed)) && tabbed["ia_s"]!.ToJsonString() == "150", "service: a value that was not edited is not rewritten");

    // Profile fields: the migration flag is saved, the source path is not.
    string profilePath = Path.Combine(svcRoot, "perfil", "indicators.json"); var profile = new Preferences { ServiceMigrated = true }; profile.Save(profilePath);
    var profileBack = Preferences.Load(profilePath);
    Check(profileBack.ServiceMigrated && profileBack.SourcePath == profilePath && !File.ReadAllText(profilePath).Contains("SourcePath"), "service: Preferences keeps the migration flag and knows its own path without saving it");

    // State of the service and the request for an update.
    var live = new ServicePaths(Path.Combine(svcRoot, "c2"), Path.Combine(svcRoot, "t2")); Directory.CreateDirectory(Path.Combine(live.RemotesDirectory)); Directory.CreateDirectory(live.ComplementsDirectory);
    Check(!ServiceStatus.Read(live).Present && ServiceStatus.Read(live).IsRunning(1000) == false, "service status: no estado.json reads as absent");
    long tick = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
    File.WriteAllText(live.StateFile, $$"""{"v":1,"pid":4242,"produtor":"nexobar/0.8.0 (windows)","inicio":{{tick - 600}},"ultimo_tique":{{tick - 4}},"maquina_s":5,"ia_s":300,"historico_s":30,"retencao_dias":14,"publicar":true,"ajustes":[{"campo":"ia_s","de":60,"para":120}],"proximo":{"claude":{{tick + 120}},"codex":{{tick - 5}}},"consultando":["codex"],"complementos_fora":[{"nome":"fila","motivo":"velho"}],"erros":[{"ts":{{tick - 30}},"msg":"falha curta"}]}""");
    File.WriteAllText(Path.Combine(live.RemotesDirectory, "note.estado.json"), $$"""{"v":1,"nome":"note","rotulo":"Note","estado":"conectado","desde":{{tick - 100}}}""");
    File.WriteAllText(Path.Combine(live.ComplementsDirectory, "fila.json"), "{}");
    var info = ServiceStatus.Read(live);
    Check(info.Present && info.IsRunning(tick) && !info.IsRunning(tick + 100) && info.Pid == 4242 && info.AgeSeconds(tick) == 4 && info.Next["claude"] == tick + 120 && info.Querying.SequenceEqual(["codex"]) && info.Adjustments.Single() == "ia_s: 60 → 120" &&
        info.Errors.Single().Message == "falha curta" && info.ComplementsOut.Single() == "fila: velho" && info.Complements.SequenceEqual(["fila"]) && info.Remotes.Single().State == "conectado" && info.Remotes[0].Label == "Note" && info.Publish == true,
        "service status: estado.json, remotes and complements are read; freshness follows 3 x maquina_s");
    File.WriteAllText(live.StateFile, """{"v":2,"pid":1,"produtor":"x"}""");
    Check(!ServiceStatus.Read(live).Present && ServiceStatus.Read(live).Problem is { Length: > 0 }, "service status: another schema version is not read");
    Check(ServiceRequests.Ask(live) is null && File.Exists(Path.Combine(live.RequestsDirectory, "ia-todos.pedido")) && ServiceRequests.Ask(live, "claude") is null && File.Exists(Path.Combine(live.RequestsDirectory, "ia-claude.pedido")) && ServiceRequests.Ask(live, "../x") is not null && ServiceRequests.Ask(live, "cursor") is not null &&
        new FileInfo(Path.Combine(live.RequestsDirectory, "ia-todos.pedido")).Length == 0, "service request: an empty ia-<cliente>.pedido is created, and unknown clients are refused");
}
// Opt-in telemetry export: pure serializer, compared with the fixture the Mac tests decode (fixtures/telemetria/atual-rev2-windows-exportado.json).
Check(!new Preferences().ExportTelemetry && !JsonSerializer.Serialize(new Preferences()).Contains("\"ExportTelemetry\":true"), "telemetry export off by default");
var exportPrefsPath = Path.Combine(directory, "export-indicators.json");
new Preferences { ExportTelemetry = true }.Save(exportPrefsPath);
Check(Preferences.Load(exportPrefsPath).ExportTelemetry && !Preferences.Load(path).ExportTelemetry, "telemetry export preference roundtrips; old profile stays off");
var exportNow = new DateTimeOffset(2026, 12, 14, 16, 0, 0, TimeSpan.FromHours(-3));
ulong Gib(double gb) => (ulong)(gb * 1073741824);
Reading[] exportReadings =
[
    new("cpu", "CPU", exportNow, 12.34, 54),
    new("memory", "RAM", exportNow, 33.4, UsedBytes: Gib(21.4), TotalBytes: Gib(64)),
    new("disk:0", "SSD", exportNow, 3, 41, Gib(360), Gib(500), ReadRate: 120000, WriteRate: 800000),
    new("disk:1", "HD", exportNow, 1, null, Gib(100), Gib(1000), ReadRate: 0, WriteRate: 0),
    new("gpu:/gpu-intel-integrated/0", "Intel Graphics", exportNow, 2, null),
    new("gpu:/gpu-nvidia/0", "GPU Exemplo", exportNow, 7, 48, 2100UL * 1048576, 24576UL * 1048576),
    new("claude", "Claude", exportNow, 80, Windows: [new QuotaWindow("session", "Sessão", 80, exportNow.AddHours(1))], Plan: "Max"),
];
string exported = TelemetryExport.Build(exportReadings, "host-exemplo-win", exportNow, 86400.9, "nexobar-windows/0.7.1");
string exportFixture = Path.Combine(Path.GetDirectoryName(SourceFile())!, "..", "..", "fixtures", "telemetria", "atual-rev2-windows-exportado.json");
if (Environment.GetEnvironmentVariable("NEXOBAR_WRITE_TELEMETRY_FIXTURE") == "1") File.WriteAllText(exportFixture, exported, new System.Text.UTF8Encoding(false));
Check(File.ReadAllText(exportFixture) == exported, "export matches fixtures/telemetria/atual-rev2-windows-exportado.json byte for byte");
Check(exported.EndsWith('\n') && exported.Count(c => c == '\n') == 1 && !exported.StartsWith('\uFEFF') && exported.Length < TelemetryExport.MaxBytes, "export is one LF-terminated line, no BOM, under 64 KiB");
using (var doc = JsonDocument.Parse(exported))
{
    var root = doc.RootElement;
    Check(root.GetProperty("v").GetInt32() == 1 && root.GetProperty("rev").GetInt32() == 2 && root.GetProperty("ts").GetInt64() == 1797274800 &&
        root.GetProperty("hora").GetString() == "2026-12-14T16:00:00-03:00" && root.GetProperty("cadencia_s").GetInt32() == 5, "export header: v 1, rev 2, integer ts, local hour with offset, cadence 5 s");
    Check(root.GetProperty("cpu").GetProperty("uso").GetDouble() == 12.3 && root.GetProperty("cpu").GetProperty("load1").ValueKind == JsonValueKind.Null, "export CPU rounded; load1 null, not zero");
    Check(root.GetProperty("ram").GetProperty("usada_gb").GetDouble() == 21.4 && root.GetProperty("ram").GetProperty("total_gb").GetDouble() == 64 && root.GetProperty("ram").GetProperty("swap_gb").ValueKind == JsonValueKind.Null, "export RAM in GiB, swap null");
    Check(root.GetProperty("ssd").GetProperty("livre_gb").GetDouble() == 140 && root.GetProperty("ssd").GetProperty("leitura_bs").GetDouble() == 120000 && root.GetProperty("ssd").GetProperty("temp").GetDouble() == 41, "export ssd is the first disk: free GiB, bytes/s, temperature");
    Check(root.GetProperty("gpu").GetProperty("vram_total_mb").GetDouble() == 24576 && root.GetProperty("gpu").GetProperty("uso").GetDouble() == 7, "export gpu prefers the dedicated adapter over the integrated one");
    var gpusExported = root.GetProperty("gpus").EnumerateArray().ToArray();
    Check(gpusExported.Length == 2 && gpusExported[0].GetProperty("id").GetString() == "gpu:0" && gpusExported[1].GetProperty("id").GetString() == "gpu:1" && gpusExported[0].GetProperty("vram_mb").ValueKind == JsonValueKind.Null, "export gpus use gpu:N ids; missing VRAM stays null");
    Check(root.GetProperty("discos").GetArrayLength() == 2 && root.GetProperty("discos")[1].GetProperty("id").GetString() == "disk:1" && root.GetProperty("uptime_s").GetDouble() == 86400, "export discos use disk:N ids; uptime in whole seconds");
    foreach (string forbidden in new[] { "ia", "claude", "top_cpu", "ventoinhas_rpm", "claude_sessoes", "windows", "Plan" })
        Check(!root.TryGetProperty(forbidden, out _), "export never carries " + forbidden);
}
string shuffled = TelemetryExport.Build(exportReadings.Reverse().Append(exportReadings[0]).Take(exportReadings.Length).ToArray(), "host-exemplo-win", exportNow, 86400.9, "nexobar-windows/0.7.1");
Check(shuffled == exported, "export is identical whatever the order of the readings (ssd, gpu:N ids stable)");
Check(!exported.Contains("Max") && !exported.Contains("Sessão"), "export never carries AI quota or plan text");
var edge = TelemetryExport.Build([new("cpu", "CPU", exportNow, double.NaN, double.PositiveInfinity), new("memory", "RAM", exportNow.AddSeconds(-16), 10, UsedBytes: 1, TotalBytes: 2),
    new("gpu:/gpu-amd/0", "GPU", exportNow, Unavailable: "sensores inacessíveis"), new("disk:0", "SSD", exportNow, null, null, 10, 5)], "h", exportNow, null, "nexobar-windows/0");
using (var doc = JsonDocument.Parse(edge))
{
    var root = doc.RootElement;
    Check(root.GetProperty("cpu").GetProperty("uso").ValueKind == JsonValueKind.Null && root.GetProperty("cpu").GetProperty("temp").ValueKind == JsonValueKind.Null, "export NaN and Infinity become null");
    Check(!root.TryGetProperty("ram", out _) && !root.TryGetProperty("gpu", out _) && !root.TryGetProperty("gpus", out _), "export drops stale (over 15 s) and unavailable readings");
    Check(root.GetProperty("uptime_s").ValueKind == JsonValueKind.Null && root.GetProperty("ssd").GetProperty("livre_gb").ValueKind == JsonValueKind.Null, "export unknown uptime and inconsistent capacity stay null");
}
string exportDirectory = Path.Combine(directory, "export-state", ".local", "state", "telemetria");
string exportFile = Path.Combine(exportDirectory, "atual.json");
Check(TelemetryExport.Write(exportFile, exported) && File.ReadAllText(exportFile) == exported && !File.Exists(exportFile + ".new"), "export write creates the folder and leaves no temporary file");
Check(TelemetryExport.Write(exportFile, edge) && File.ReadAllText(exportFile) == edge && Directory.GetFiles(exportDirectory).Length == 1, "export write replaces the file in place");
Check(!TelemetryExport.RemoveOwn(Path.Combine(exportDirectory, "inexistente.json")), "removing a missing export file is a no-op");
string foreignFile = Path.Combine(exportDirectory, "alheio.json");
File.WriteAllText(foreignFile, "{\"v\":1,\"produtor\":\"telemetria.sh\"}\n");
Check(!TelemetryExport.RemoveOwn(foreignFile) && File.Exists(foreignFile), "export cleanup never deletes a file written by another producer");
Check(!TelemetryExport.Write(foreignFile, exported) && File.ReadAllText(foreignFile).Contains("telemetria.sh") && !File.Exists(foreignFile + ".new"), "export write never replaces a file written by another producer");
File.WriteAllText(Path.Combine(exportDirectory, "lixo.json"), "nao e json");
Check(!TelemetryExport.RemoveOwn(Path.Combine(exportDirectory, "lixo.json")), "export cleanup ignores a non-JSON file");
Check(TelemetryExport.Write(exportFile, exported) && TelemetryExport.RemoveOwn(exportFile) && !File.Exists(exportFile), "export cleanup removes the file this exporter wrote");
Check(TelemetryExport.Write(exportFile, exported), "export write after cleanup");
File.WriteAllBytes(exportFile + ".new", []);
using (var lockHandle = new FileStream(exportFile, FileMode.Open, FileAccess.Read, FileShare.None))
{
    bool locked = OperatingSystem.IsWindows();
    Check(!locked || !TelemetryExport.Write(exportFile, exported), "export write tolerates a locked target (retries next tick)");
}
File.Delete(exportFile + ".new");
Check(TelemetryExport.DefaultPath(Path.Combine("C:", "Users", "work")) == Path.Combine("C:", "Users", "work", ".local", "state", "telemetria", "atual.json"), "default export path under the user profile");
static string SourceFile([CallerFilePath] string file = "") => file;
Console.WriteLine($"SUCCESS {count} checks; no authenticated CLI or native Windows calls executed.");
sealed class FakeTerminal : IClaudeTerminal { public List<(string? Dir, string Work, string Script)> Opened = []; public bool Open(string? configDir, string workingDirectory, string script) { Opened.Add((configDir, workingDirectory, script)); return true; } }
sealed class FakeProbe : Dictionary<string, ClaudeAuthStatus>, IClaudeAuthProbe { public Task<ClaudeAuthStatus?> Probe(string? configDir, CancellationToken c) => Task.FromResult(TryGetValue(configDir ?? "", out var v) ? v : null); }
