using System.Buffers.Binary;
using System.Diagnostics;
using System.IO.Pipes;
using System.Text.Json;
using NexoBar.Core;
using NexoBar.Widget;
int passed = 0;
void Check(bool value, string name) { if (!value) throw new Exception(name); Console.WriteLine("PASS " + name); passed++; }
DisplaySnapshot Fresh() => new(1, DateTimeOffset.UtcNow, true, new(), [new("cpu", "CPU", new("cpu", "CPU", DateTimeOffset.UtcNow, Percent:42, Temperature:60), true)], true, false, false);
var serializedFresh = JsonSerializer.Deserialize<DisplaySnapshot>(JsonSerializer.Serialize(Fresh()));
Check(serializedFresh is { ShowQuotaReset:true, WidgetOptions.RowGap:4 } && DisplayBridge.IsFresh(serializedFresh, DateTimeOffset.UtcNow),
    "additive record constructor and freshness roundtrip");
string key = "fixture-" + Guid.NewGuid();
var current = Fresh();
using (var server = new DisplayBridgeServer(() => Volatile.Read(ref current), key))
{
    var got = await DisplayBridge.ReadAsync(isolationKey:key);
    Check(got?.Indicators.Single().Reading.Percent == 42, "actual pipe response");
    Check(server.HasClient && server.LastClientAt is not null, "observed client heartbeat");
    current = Fresh() with { WidgetEnabled=false };
    got = await DisplayBridge.ReadAsync(isolationKey:key);
    Check(got is { WidgetEnabled:false, Indicators.Count:0 }, "disabled clears all numbers");
    current = Fresh() with { CapturedAt=DateTimeOffset.UtcNow.AddSeconds(-16) };
    Check(await DisplayBridge.ReadAsync(isolationKey:key) is null, "stale frame rejected");
    current = Fresh() with { SchemaVersion=2 };
    Check(await DisplayBridge.ReadAsync(isolationKey:key) is null, "future schema rejected");
    current = Fresh() with { Indicators=[null!] };
    Check(await DisplayBridge.ReadAsync(isolationKey:key) is null, "null indicator rejected");
    current = Fresh() with { Indicators=[new("cpu",new string('x',300000), new("cpu","CPU",DateTimeOffset.UtcNow),true)] };
    Check(await DisplayBridge.ReadAsync(isolationKey:key) is null, "oversized server frame rejected");
}
Check(DisplayBridge.PipeName(key) != DisplayBridge.PipeName(), "isolated channel distinct from host");
var watch = Stopwatch.StartNew();
Check(await DisplayBridge.ReadAsync(isolationKey:key) is null && watch.Elapsed < TimeSpan.FromSeconds(2), "offline bounded timeout");
async Task Raw(byte[] payload, int? advertised = null, bool slow=false)
{
    string channel = "raw-"+Guid.NewGuid();
    using var server = new NamedPipeServerStream(DisplayBridge.PipeName(channel),PipeDirection.Out,1,PipeTransmissionMode.Byte,PipeOptions.Asynchronous|PipeOptions.CurrentUserOnly);
    var read = DisplayBridge.ReadAsync(isolationKey:channel);
    await server.WaitForConnectionAsync();
    if (slow) { Check(await read is null, "stalled connected server timeout"); return; }
    byte[] header=new byte[4]; BinaryPrimitives.WriteInt32LittleEndian(header,advertised??payload.Length);
    await server.WriteAsync(header); if(payload.Length>0) await server.WriteAsync(payload);
    Check(await read is null, advertised is > DisplayBridge.MaximumFrameBytes ? "oversized client frame rejected" : "malformed JSON rejected");
}
await Raw([],DisplayBridge.MaximumFrameBytes+1);
await Raw("invalid"u8.ToArray());
await Raw([],slow:true);
watch.Restart(); using(var server = new DisplayBridgeServer(Fresh,"dispose-"+key)) { }
Check(watch.Elapsed < TimeSpan.FromSeconds(1), "server disposal cancels listener");
Check(!DisplayBridge.IsFresh(Fresh() with { Indicators=[new("cpu","CPU",null!,true)] },DateTimeOffset.UtcNow),"null reading rejected");
var availability = new WidgetAvailabilityPolicy();
Check(availability.IsPreviewVisible, "unknown enable state allows offline explanation");
Check(availability.LastKnownEnabled is null && availability.KeepAvailabilityProbe,
    "unknown enable state keeps discovery polling when host preview starts hidden");
availability.Observe(null);
Check(availability.LastKnownEnabled is null && availability.IsPreviewVisible && availability.KeepAvailabilityProbe,
    "initial offline result preserves discovery until main app becomes available");
availability.Observe(true);
Check(availability.LastKnownEnabled == true && availability.IsPreviewVisible && !availability.KeepAvailabilityProbe,
    "initial offline then enabled recovers configuration and permits hidden preview to pause");
availability.Observe(false);
availability.Observe(null);
Check(!availability.IsPreviewVisible && availability.KeepAvailabilityProbe, "disabled then offline preserves hidden slot and probe");
availability.Observe(false);
Check(!availability.IsPreviewVisible, "repeated disabled frame stays hidden");
availability.Observe(true);
Check(availability.IsPreviewVisible && !availability.KeepAvailabilityProbe, "new explicit enable restores preview");
availability.Observe(null);
Check(availability.IsPreviewVisible, "enabled then offline allows unavailable state");
availability.Observe(false);
availability.Observe(null);
Check(!availability.IsPreviewVisible, "enable disable expiry never reopens disabled slot");
// M06 additive schema and bounded placement validation.
var originalWidget = Fresh();
var oldJson = JsonSerializer.Serialize(originalWidget);
var oldFrame = JsonSerializer.Deserialize<DisplaySnapshot>(oldJson)!;
Check(DisplayBridge.IsFresh(oldFrame, DateTimeOffset.UtcNow) && oldFrame.WidgetOptions.Placements is null &&
    oldFrame.WidgetOptions.Normalize().Placements!.Count == 0, "old schema one snapshot remains compatible without placements");
current = Fresh() with { WidgetOptions = new(5, "customRows", Width:402, Placements:
    [new("cpu", 0, 0), new("memory", 0, 1), new("claude", 1, 0), new("codex", 1, 1), new("kiro", 1, 2)]) };
using (var server = new DisplayBridgeServer(() => Volatile.Read(ref current), key))
{
    var got = await DisplayBridge.ReadAsync(isolationKey:key);
    Check(got is { WidgetOptions.ItemsPerPage:5, WidgetOptions.Width:402, WidgetOptions.Layout:"customRows" } &&
        got.WidgetOptions.Placements!.Count == 5, "custom placements travel through actual same-user pipe schema one");
    Check(got!.Indicators is System.Collections.ObjectModel.ReadOnlyCollection<DisplayIndicator> &&
        got.WidgetOptions.Placements is System.Collections.ObjectModel.ReadOnlyCollection<WidgetPlacement>, "bridge exposes read-only indicators and placements");
    current = current with { WidgetOptions = current.WidgetOptions with { Placements = [new("cpu", 5, 80), new("cpu", 0, -99)] } };
    got = await DisplayBridge.ReadAsync(isolationKey:key);
    Check(got?.WidgetOptions.Placements is [{ Id:"cpu", Row:1, Order:0 }], "bridge normalizes row and first duplicate position");
    current = current with { WidgetOptions = current.WidgetOptions with { Placements = [new(new string('x', 257), 0, 0)] } };
    Check(await DisplayBridge.ReadAsync(isolationKey:key) is null, "bridge rejects overlong placement ID");
    current = current with { WidgetOptions = current.WidgetOptions with { Placements = [null!] } };
    Check(await DisplayBridge.ReadAsync(isolationKey:key) is null, "bridge rejects null placement");
    current = current with { WidgetOptions = current.WidgetOptions with { Placements = Enumerable.Range(0, 129).Select(i => new WidgetPlacement("id" + i, 0, i)).ToArray() } };
    Check(await DisplayBridge.ReadAsync(isolationKey:key) is null, "bridge rejects oversized placement list");
}
// P01: old schema-one wire frame omits both additive fields.
var oldWire = System.Text.Json.Nodes.JsonNode.Parse(JsonSerializer.Serialize(Fresh()))!.AsObject();
oldWire.Remove("ShowQuotaReset"); oldWire["WidgetOptions"]!.AsObject().Remove("RowGap");
var legacyFrame = JsonSerializer.Deserialize<DisplaySnapshot>(oldWire.ToJsonString())!;
Check(legacyFrame.ShowQuotaReset && legacyFrame.WidgetOptions.RowGap == 4 && legacyFrame.SchemaVersion == 1,
    "old wire frame receives true reset and gap four defaults");
string legacyKey = "legacy-" + Guid.NewGuid();
using (var legacyServer = new NamedPipeServerStream(DisplayBridge.PipeName(legacyKey), PipeDirection.Out, 1,
    PipeTransmissionMode.Byte, PipeOptions.Asynchronous | PipeOptions.CurrentUserOnly))
{
    var readLegacy = DisplayBridge.ReadAsync(isolationKey:legacyKey);
    await legacyServer.WaitForConnectionAsync();
    byte[] payload = System.Text.Encoding.UTF8.GetBytes(oldWire.ToJsonString());
    byte[] header = new byte[4]; BinaryPrimitives.WriteInt32LittleEndian(header,payload.Length);
    await legacyServer.WriteAsync(header); await legacyServer.WriteAsync(payload);
    var got = await readLegacy;
    Check(got is { ShowQuotaReset:true, WidgetOptions.RowGap:4 }, "old frame defaults through real same-user pipe");
}
current = Fresh() with { ShowQuotaReset = false, WidgetOptions = new(5, "customRows", Width:402, RowGap:13,
    Placements:[new("cpu",0,0),new("claude",1,0)]) };
using (var server = new DisplayBridgeServer(() => Volatile.Read(ref current), key))
{
    var got = await DisplayBridge.ReadAsync(isolationKey:key);
    Check(got is { ShowQuotaReset:false, WidgetOptions.RowGap:12, WidgetOptions.Width:402 } &&
        got.WidgetOptions.Placements!.SequenceEqual(current.WidgetOptions.Placements!), "new fields cross pipe with bounded gap and width placements preserved");
    current = current with { ShowQuotaReset = true, WidgetOptions = current.WidgetOptions with { RowGap = -1 } };
    got = await DisplayBridge.ReadAsync(isolationKey:key);
    Check(got is { ShowQuotaReset:true, WidgetOptions.RowGap:0 }, "pipe reset true and negative gap normalized");
}
var inherited = WidgetInstanceSettings.Parse(null);
Check(inherited.WidthOverride is null && inherited.ShowNamesFor(null) && inherited.EffectiveWidth(402) == 402 && WidgetInstanceSettings.Parse("""{"schemaVersion":1,"widthOverride":240,"showNames":false}""").ShowNamesFor(null) == false,
    "instance defaults inherit real snapshot width 402 and show names; an explicit false is kept");
var firstInstance = WidgetInstanceSettings.Parse("""{"schemaVersion":1,"widthOverride":240,"showNames":true,"future":{"keep":42}}""");
var secondInstance = WidgetInstanceSettings.Parse(null);
Check(firstInstance.EffectiveWidth(402) == 240 && firstInstance.ShowNamesFor(null) && secondInstance.EffectiveWidth(402) == 402 && secondInstance.ShowNamesFor(null) && !firstInstance.With(null, null, false).ShowNamesFor(null),
    "plugin instances have independent overrides and names");
var edited = firstInstance.With(null, 550, false);
using (var json = JsonDocument.Parse(edited.ToJson()))
    Check(json.RootElement.GetProperty("future").GetProperty("keep").GetInt32() == 42 &&
        json.RootElement.GetProperty("schemaVersion").GetInt32() == 2, "instance settings preserve unknown fields when editing and write schema 2");
Check(WidgetInstanceSettings.Parse("""{"schemaVersion":1,"widthOverride":1}""").EffectiveWidth(402) == 120 &&
    WidgetInstanceSettings.Parse("""{"schemaVersion":1,"widthOverride":999}""").EffectiveWidth(402) == 600, "instance width clamps 120 to 600");
Check(WidgetInstanceSettings.Parse("""{"schemaVersion":1,"widthOverride":"bad","showNames":{}}""").EffectiveWidth(402) == 402 &&
    WidgetInstanceSettings.Parse("{broken").ShowNamesFor(null), "malformed instance settings fall back to inherited safe values");
foreach (string schema in new[] { "3", "\"1\"", "null", "-1", "1.5", "{}" })
{
    var futureSettings = WidgetInstanceSettings.Parse("{\"schemaVersion\":" + schema + ",\"widthOverride\":240,\"showNames\":true}");
    Check(futureSettings.EffectiveWidth(402) == 402 && futureSettings.ShowNamesFor(null) && futureSettings.Slot == "auto", "unknown or invalid settings schema inherits safely " + schema);
}
Check(WidgetInstanceSettings.Parse("""{"schemaVersion":1,"schemaVersion":2,"widthOverride":240}""").EffectiveWidth(402) == 402,
    "duplicate settings keys fall back safely");
Check(edited.With(null, null, false).EffectiveWidth(402) == 402, "restore inherited width clears instance override");
var previewNow = DateTimeOffset.Parse("2026-10-23T12:00:00Z");
var weeklyOnly = new Reading("claude", "Claude", previewNow, Windows:
    [new("week", "Semana", 38, previewNow.AddDays(2))]);
var twoWindows = weeklyOnly with { Windows = [new("session", "Sessão", 12, previewNow.AddHours(3)),
    new("week", "Semana", 38, previewNow.AddDays(2)), new("model", "Modelo", 99, previewNow.AddDays(1), AccountWindow:false)] };
foreach (bool names in new[] {false, true})
foreach (bool reset in new[] {false, true})
foreach (bool stacked in new[] {false, true})
{
    var instance = inherited.With(null, null, names);
    string[] expected = ["12%" + (reset ? "\u2009·\u20093h0m" : ""), "38%" + (reset ? "\u2009·\u20092d0h" : "")];
    Check(instance.PreviewQuotaLines(twoWindows, previewNow, true, stacked, reset)
        .SequenceEqual(stacked ? expected : [string.Join("  |  ", expected)]),
        $"preview matrix names={names} reset={reset} stacked={stacked}");
    Check(instance.PreviewQuotaLines(weeklyOnly, previewNow, true, stacked, reset)
        .SequenceEqual(new[] {"38%" + (reset ? "\u2009·\u20092d0h" : "")}), "weekly-only preview has one real line " + names + reset + stacked);
}
Check(inherited.PreviewQuotaValues(twoWindows, previewNow, true).SequenceEqual(firstInstance.PreviewQuotaValues(twoWindows, previewNow, true)),
    "legacy adapter reset is independent of names");
Check(inherited.PreviewQuotaLines(twoWindows with { Windows = [new("unknown", "Sem percentual", null, null)] }, previewNow, true, true, true)
    .SequenceEqual(new[] { "—" }), "missing percentage and reset remain unknown");
Check(inherited.PreviewQuotaLines(twoWindows with { Unavailable = "sem fonte" }, previewNow, true, true, true).SequenceEqual(new[] { "—" }),
    "failed quota remains unavailable");
string committedJson = firstInstance.ToJson();
var activeDraft = WidgetInstanceSettings.Parse(edited.ToJson());
Check(activeDraft.EffectiveWidth(402) == 550 && !activeDraft.ShowNamesFor(null) && firstInstance.EffectiveWidth(402) == 240,
    "live draft reparse does not mutate original settings");
activeDraft = WidgetInstanceSettings.Parse(committedJson);
Check(activeDraft.EffectiveWidth(402) == 240 && activeDraft.ShowNamesFor(null), "cancel reparse restores original width and names");
Check(ProviderIconPaths.All.Count == 9 && ProviderIconPaths.All.Keys.Order().SequenceEqual(Preferences.Providers.Order()),
    "all nine provider IDs have vector outlines");
Check(ProviderIconPaths.All.Values.All(loops => loops.Length > 0 && loops.All(loop => loop.Length >= 3 &&
    loop.All(p => double.IsFinite(p.X) && double.IsFinite(p.Y)))), "generated loops contain only finite points");
Check(ProviderIconPaths.All["codex"].SelectMany(x => x).Any(p => p.X < 0 || p.Y < 0) &&
    ProviderIconPaths.All["claude"].SelectMany(x => x).Any(p => p.X > 1 || p.Y > 1), "generator preserves original negative and above-one coordinates");
Check(ProviderIconPaths.All.Values.Any(loops => loops.Length > 1), "generator preserves separate loops for even-odd holes");
foreach (var (id, loops) in ProviderIconPaths.All)
{
    double minX = loops.SelectMany(x => x).Min(p => p.X), minY = loops.SelectMany(x => x).Min(p => p.Y);
    double width = loops.SelectMany(x => x).Max(p => p.X) - minX, height = loops.SelectMany(x => x).Max(p => p.Y) - minY;
    double scale = 16 / Math.Max(width, height);
    Check(loops.SelectMany(x => x).All(p => (p.X - minX) * scale + (16 - width * scale) / 2 is >= -0.000001 and <= 16.000001 &&
        (p.Y - minY) * scale + (16 - height * scale) / 2 is >= -0.000001 and <= 16.000001), "complete vector bounding box fits sixteen pixels " + id);
}
// P02: demonstration semantics and geometry only; no host/collector access.
var demoPrefs = new Preferences { StackedQuotas = true, ShowQuotaReset = true };
var demoClaude = PresentationDemo.Reading("claude", "Claude");
var demoCodex = PresentationDemo.Reading("codex", "Codex");
Check(demoClaude.Windows is { Count: 2 } && demoClaude.Windows.All(window => window.AccountWindow), "demo Claude contains exactly two real account windows");
Check(demoCodex.Windows is [{ Id: "weekly" }] && PresentationDemo.Lines(new("codex", "Codex"), demoPrefs).Count == 1, "demo Codex is weekly only even when stacked");
Check(PresentationDemo.Lines(new("claude", "Claude"), demoPrefs).Count == 2, "demo Claude stacked has two lines");
foreach (string id in new[] { "cpu", "gpu:fixture-a", "gpu:fixture-b" })
{
    var on = PresentationDemo.Lines(new(id, id, true, true), demoPrefs).Single();
    var off = PresentationDemo.Lines(new(id, id, true, false), demoPrefs).Single();
    Check(on.Contains(id == "cpu" ? "60°C" : "65°C") && !off.Contains("°C"), "demo temperature follows preference " + id);
}
Check(PresentationDemo.Lines(new("memory", "Memória"), demoPrefs).Single() == "12/32 GB", "demo nominal memory fixture");
Check(PresentationDemo.Lines(new("gpu:fixture-a", "GPU"), demoPrefs).Single().EndsWith("6/24 GB") && PresentationDemo.Lines(new("disk:0", "SSD"), demoPrefs).Single().Contains("livre"), "demo GPU preview shows VRAM; demo disk shows free space");
demoPrefs.MemoryNominal = false;
Check(PresentationDemo.Lines(new("memory", "Memória"), demoPrefs).Single() == Presentation.Percent(37.5), "demo memory percentage follows option");
demoPrefs.ShowQuotaReset = false;
Check(PresentationDemo.Lines(new("claude", "Claude"), demoPrefs).SequenceEqual(new[] { "12%", "38%" }), "demo reset hidden keeps both actual quota windows");
demoPrefs.StackedQuotas = false;
Check(PresentationDemo.Lines(new("claude", "Claude"), demoPrefs).Count == 1, "demo horizontal is one text line");
IReadOnlyList<IReadOnlyList<int>> presetShape = new IReadOnlyList<int>[] { new[] { 1, 1 }, new[] { 2, 1, 1 } };
double Required(IReadOnlyList<IReadOnlyList<int>> rows, double gap) => PreviewLayoutMeasurement.Required(rows, 16, 12, 0, 0, gap);
Check(Required(presetShape, 4) == 44 && Required(presetShape, 0) == 40 && Required(presetShape, 12) == 52, "2+3 geometry gap zero four twelve");
Check(Required(new IReadOnlyList<int>[] { new[] { 2 }, new[] { 2 } }, 4) == 52, "two quota-heavy outer rows need fifty-two pixels");
Check(Required(new IReadOnlyList<int>[] { Array.Empty<int>(), new[] { 2 } }, 12) == 24, "one nonempty row never reserves outer gap");
PreviewLayoutMeasurement Measure(double height = 44, double width = 402, double top = 0, double bottom = 44,
    bool compressed = false, int revision = 1, int currentRevision = 1, bool loaded = true, bool visible = true) =>
    PreviewLayoutMeasurement.Measure(1, revision, currentRevision, loaded, visible, width, height, 44, 44, 2, 2, 4, top, bottom, compressed);
foreach (double invalid in new[] { 0d, double.NaN, double.PositiveInfinity, double.NegativeInfinity })
    Check(Measure(height: invalid).State == PreviewLayoutState.NotMeasured && Measure(width: invalid).State == PreviewLayoutState.NotMeasured, "invalid root dimension cannot pass " + invalid);
Check(Measure(43).State == PreviewLayoutState.InsufficientHeight && Measure(43).MissingHeight == 1, "height forty-three reports one missing pixel");
Check(Measure(44).State == PreviewLayoutState.FitsMeasuredRoot && Measure(48).State == PreviewLayoutState.FitsMeasuredRoot, "height forty-four and forty-eight fit measured root");
Check(Measure(48, bottom: 49).State == PreviewLayoutState.InsufficientHeight && Measure(48, top: -1).State == PreviewLayoutState.InsufficientHeight, "own bounds overflow alerts even when requirement fits");
Check(Measure(48, compressed: true).State == PreviewLayoutState.InsufficientHeight, "compressed text alerts even with nominal free height");
Check(Measure(revision: 1, currentRevision: 2).State == PreviewLayoutState.NotMeasured, "old revision cannot validate new draft");
Check(Measure(loaded: false).State == PreviewLayoutState.NotMeasured && Measure(visible: false).State == PreviewLayoutState.NotMeasured, "unloaded hidden root cannot pass");
var priorMeasurement = Measure().Invalidate();
Check(priorMeasurement.WasValidWhenMeasured && priorMeasurement.State == PreviewLayoutState.NotMeasured && priorMeasurement.Caption(false).StartsWith("Última altura medida:"), "invalidation retains previous geometric sample with explicit historical caption");
Check(priorMeasurement.Caption(false).Contains("conteúdo: 44 px") && priorMeasurement.Caption(false).Contains("cabia") &&
    priorMeasurement.Caption(false).Contains(priorMeasurement.MeasuredAt.ToLocalTime().ToString("HH:mm:ss")) &&
    priorMeasurement.Caption(false).Contains("Aguardando medir este ajuste"), "previous measurement caption retains requirement result time and pending draft");
Check(Measure(43).Invalidate().Caption(false).Contains("insuficiente na medição"), "previous insufficient measurement retains classification");
// Tres widgets no catalogo: grupo vem do pipe do host, filtro, linhas compactadas e largura por conteudo.
{
    DisplayIndicator Ind(string id) => new(id, id, new(id, id, DateTimeOffset.UtcNow, Percent: 10), true);
    string[] ids = ["cpu", "gpu:x", "memory", "disk:0", "claude", "claude:abcd1234", "antigravity", "kiro", "codex"];
    var placements = new WidgetPlacement[] { new("cpu",0,0), new("gpu:x",0,1), new("memory",0,2), new("disk:0",0,3), new("claude",1,0), new("claude:abcd1234",1,1), new("antigravity",1,2), new("kiro",1,3), new("codex",1,4) };
    var all = new DisplaySnapshot(1, DateTimeOffset.UtcNow, true, new DisplayWidgetOptions(ItemsPerPage: 8, Layout: "customRows", Placements: placements, Width: 600), ids.Select(Ind).ToArray(), true, false, false);
    Check(WidgetGroups.FromCommandLine(["x.exe", "--widbar-pipe=widbar.com.nexobar.ai.657aced4823a4804b55efc4ef956ecc7"]) == WidgetGroup.Ai &&
        WidgetGroups.FromCommandLine(["--widbar-pipe=widbar.com.nexobar.hardware.abc"]) == WidgetGroup.Hardware &&
        WidgetGroups.FromCommandLine(["--widbar-pipe=widbar.com.nexobar.indicators.abc"]) == WidgetGroup.All &&
        WidgetGroups.FromCommandLine(["--widbar-pipe=widbar.com.outro.abc"]) == WidgetGroup.All && WidgetGroups.FromCommandLine(null) == WidgetGroup.All && WidgetGroups.FromCommandLine(["--sem-pipe"]) == WidgetGroup.All,
        "widget group is read from the host pipe name; unknown or absent means the full widget");
    var hardware = WidgetGroups.Filter(all, WidgetGroup.Hardware)!; var ai = WidgetGroups.Filter(all, WidgetGroup.Ai)!;
    Check(hardware.Indicators.Select(i => i.Id).SequenceEqual(["cpu", "gpu:x", "memory", "disk:0"]) && ai.Indicators.Select(i => i.Id).SequenceEqual(["claude", "claude:abcd1234", "antigravity", "kiro", "codex"]) && ReferenceEquals(WidgetGroups.Filter(all, WidgetGroup.All), all) && WidgetGroups.Filter(null, WidgetGroup.Ai) is null,
        "group filter keeps hardware and AI apart (Claude accounts included in AI), and the full widget keeps all");
    Check(ai.WidgetOptions.Placements!.All(p => p.Row == 0) && hardware.WidgetOptions.Placements!.All(p => p.Row == 0) && ai.WidgetOptions.Placements!.Select(p => p.Order).SequenceEqual([0, 1, 2, 3, 4]), "group filter compacts rows so the first non-empty row starts at 0");
    Check(WidgetGroups.DefaultWidth(hardware, WidgetGroup.Hardware) == 600 && WidgetGroups.DefaultWidth(ai, WidgetGroup.Ai) == 600 && WidgetGroups.DefaultWidth(all, WidgetGroup.All) == 600 &&
        WidgetGroups.DefaultWidth(WidgetGroups.Filter(all with { Indicators = all.Indicators.Take(2).ToArray(), WidgetOptions = all.WidgetOptions with { Placements = placements.Take(2).ToArray() } }, WidgetGroup.Hardware), WidgetGroup.Hardware) == 300 && WidgetGroups.DefaultWidth(null, WidgetGroup.Ai) == 600,
        "default width follows the widest row (150 px per column), capped by the NexoBar width");
    var paged = WidgetPaging.LayoutPage(ai.Indicators, x => x.Id, 0, ai.WidgetOptions.ItemsPerPage, ai.WidgetOptions.Layout, ai.WidgetOptions.Placements);
    Check(paged.Count == 5 && WidgetPaging.PageCount(ai.Indicators.Count, ai.WidgetOptions.ItemsPerPage) == 1 && !new DisplayWidgetOptions().Rotate && !new DisplayOptions().WidgetRotate, "everything that fits is one page and rotation is off by default");
    var tinyAi = WidgetGroups.Filter(all with { WidgetOptions = all.WidgetOptions with { ItemsPerPage = 2 } }, WidgetGroup.Ai)!;
    Check(tinyAi.WidgetOptions.ItemsPerPage == 5, "a page that fits the group's items is never split");
    var wide = WidgetGroups.Filter(all with { Indicators = [.. all.Indicators, .. Enumerable.Range(0, 6).Select(n => Ind("disk:" + (n + 1)))], WidgetOptions = all.WidgetOptions with { ItemsPerPage = 3 } }, WidgetGroup.Hardware)!;
    Check(wide.WidgetOptions.ItemsPerPage == 8 && WidgetPaging.PageCount(wide.Indicators.Count, wide.WidgetOptions.ItemsPerPage) == 2, "more than eight items still split into pages (rotation stays optional)");
    // O pacote declara os tres widgets com plugin.json proprio e o mesmo executavel.
    string manifestPath = Path.Combine(AppContext.BaseDirectory, "..", "..", "..", "..", "..", "..", "windows", "widbar", "Package.appxmanifest");
    string? found = new[] { manifestPath }.Concat(Enumerable.Range(0, 8).Select(n => Path.Combine(Enumerable.Repeat("..", n).Prepend(AppContext.BaseDirectory).ToArray()) + "/windows/widbar/Package.appxmanifest")).FirstOrDefault(File.Exists);
    if (found is not null)
    {
        var doc = System.Xml.Linq.XDocument.Load(found);
        var ext = doc.Descendants().Where(e => e.Name.LocalName == "AppExtension").ToArray();
        string?[] pluginIds = ext.Select(e => e.Descendants().FirstOrDefault(x => x.Name.LocalName == "WidBarPluginId")?.Value).ToArray();
        Check(ext.Length == 3 && ext.All(e => (string?)e.Attribute("Name") == "com.widbar.widget") && ext.Select(e => (string?)e.Attribute("Id")).Distinct().Count() == 3 && ext.Select(e => (string?)e.Attribute("PublicFolder")).Distinct().Count() == 3 &&
            pluginIds.Order().SequenceEqual(new[] { WidgetGroups.AiId, WidgetGroups.AllId, WidgetGroups.HardwareId }.Order()) && ext.Any(e => (string?)e.Attribute("Id") == "nexobar" && (string?)e.Attribute("PublicFolder") == "Public"),
            "package manifest declares the three widgets, keeps the existing id nexobar/Public, with distinct ids and folders");
    }
    else Check(true, "package manifest not reachable from this run (checked by build.ps1 and setup/build.ps1)");
}
// Slots: um canal por slot, frames so com os itens do slot, legado igual ao Slot 1.
{
    DisplayIndicator Ind(string id, double percent = 10) => new(id, id, new(id, id, DateTimeOffset.UtcNow, Percent: percent), true);
    var now = DateTimeOffset.UtcNow;
    var prefs = new Preferences(); prefs.Displays.WidgetEnabled = true;
    string[] pool = ["cpu", "gpu:x", "memory", "disk:0", "claude", "claude:abcd1234", "antigravity", "kiro", "codex"];
    var present = pool.Select(i => Ind(i)).ToArray();
    prefs.Displays.WidgetSlots = WidgetSlotOps.Normalize([
        new WidgetSlot { Id = "1", Name = "Principal", Rows = 2, Items = [new("codex", 1, 0), new("cpu", 0, 1), new("claude", 0, 0), new("ghost", 1, 1)] },
        new WidgetSlot { Id = "2", Name = "Hardware", Rows = 1, Enabled = false, Items = [new("cpu", 0, 0), new("memory", 0, 1)] },
        new WidgetSlot { Id = "3", Name = "IA", Rows = 2, Width = 300, ShowNames = false, Alignment = "right", RowGap = 8, Items = [new("kiro", 1, 0), new("antigravity", 1, 1)] }]);
    var set = SlotSnapshots.BuildAll(prefs, present, now);
    var s1 = set.For("1"); var s2 = set.For("2"); var s3 = set.For("3");
    Check(s1.Indicators.Select(i => i.Id).SequenceEqual(["claude", "cpu", "codex"]) && s1.WidgetOptions.Placements!.Select(p => (p.Id, p.Row, p.Order)).SequenceEqual([("claude", 0, 0), ("cpu", 0, 1), ("codex", 1, 0)]),
        "slot frame has only its present items, in slot order (row, position); an absent id is skipped");
    Check(s3.Indicators.Select(i => i.Id).SequenceEqual(["kiro", "antigravity"]) && s3.WidgetOptions.Placements!.All(p => p.Row == 0) && s3.WidgetOptions is { Width: 300, RowGap: 8, Alignment: "right", ShowNames: false, SlotId: "3", SlotName: "IA", Layout: "customRows", Rotate: false, ItemsPerPage: 2 },
        "slot frame carries layout, width, alignment, gap, names and identity; an empty first row is compacted");
    Check(s1.WidgetOptions.Width == 300 && s1.WidgetOptions.ItemsPerPage == 3 && set.Slots.Count == 3 && set.Slots.Select(s => s.WidgetOptions.SlotId).SequenceEqual(["1", "2", "3"]),
        "automatic width follows the widest present row; one frame per slot");
    Check(s1.Slots!.Select(s => (s.Id, s.Name, s.Enabled, s.Count)).SequenceEqual([("1", "Principal", true, 3), ("2", "Hardware", false, 2), ("3", "IA", true, 2)]) && DisplayBridge.IsFresh(s1, now),
        "frame lists a light summary of the three slots and passes the freshness check");
    Check(!s2.WidgetEnabled && s2.Indicators.Count == 0 && s2.WidgetOptions.Placements!.Count == 2 && s2.Slots!.Count == 3,
        "disabled slot frame has no numbers even before the server clears them");
    Check(set.Legacy is { WidgetEnabled: true } && set.Legacy.WidgetOptions is { Rotate: false, SlotId: "1", ItemsPerPage: 5, Width: 300 } &&
        set.Legacy.Indicators.Select(i => i.Id).SequenceEqual(["cpu", "claude", "codex", "kiro", "antigravity"]) &&
        set.Legacy.WidgetOptions.Placements!.Select(p => (p.Id, p.Row, p.Order)).SequenceEqual([("cpu", 0, 0), ("claude", 1, 0), ("codex", 1, 1), ("kiro", 1, 2), ("antigravity", 1, 3)]),
        "legacy frame is the union of the enabled slots (hardware row 0, agents row 1), keeps Slot 1's id and does not rotate up to 8 items");
    {
        var all = pool.Select(i => Ind(i)).ToArray();
        var twoPrefs = new Preferences(); twoPrefs.Displays.WidgetEnabled = true; twoPrefs.Displays.WidgetSlots = WidgetSlotOps.Preset("two", pool);
        var twoSet = SlotSnapshots.BuildAll(twoPrefs, all, now);
        Check(!twoSet.For("1").WidgetEnabled && twoSet.Legacy.WidgetEnabled && twoSet.Legacy.Indicators.Count == 9 && twoSet.Legacy.WidgetOptions is { Rotate: true, ItemsPerPage: 8, SlotId: "1", HighlightUntil: null },
            "model 'two' (Slot 1 off): the legacy frame still carries Hardware and IA, paged by 8 and rotating like the old companion");
        var lg = twoSet.Legacy;
        var pages = Enumerable.Range(0, 2).SelectMany(page => WidgetPaging.LayoutPage(lg.Indicators, x => x.Id, page, lg.WidgetOptions.ItemsPerPage, lg.WidgetOptions.Layout, lg.WidgetOptions.Placements).Select(c => c.Item.Id)).ToArray();
        Check(pages.Length == 9 && pages.Distinct().Count() == 9 && pages.Contains("codex"), "old companion paging of the legacy frame (pages 0 and 1) shows all 9 indicators, Codex included");
        var fewer = SlotSnapshots.BuildAll(twoPrefs, all.Where(i => i.Id != "codex").ToArray(), now).Legacy;
        Check(fewer.Indicators.Count == 8 && fewer.WidgetOptions is { Rotate: false, ItemsPerPage: 8 }, "legacy frame with 8 items fits one page and does not rotate");
        twoPrefs.Displays.WidgetEnabled = false;
        Check(!SlotSnapshots.BuildAll(twoPrefs, [], now).Legacy.WidgetEnabled, "legacy frame is off when the WidBar display is off");
    }
    prefs.Displays.WidgetEnabled = false;
    var off = SlotSnapshots.BuildAll(prefs, [], now);
    Check(off.Slots.All(s => !s.WidgetEnabled && s.Indicators.Count == 0) && !off.Legacy.WidgetEnabled, "display off: every frame is disabled and empty");
    prefs.Displays.WidgetEnabled = true;
    prefs.Displays.WidgetSlots![2].HighlightUntil = now.AddSeconds(5);
    Check(SlotSnapshots.Build(prefs, present, "3", now).WidgetOptions.HighlightUntil == now.AddSeconds(5) && SlotSnapshots.Build(prefs, present, "3", now.AddSeconds(6)).WidgetOptions.HighlightUntil is null &&
        SlotSnapshots.Build(prefs, present, "1", now).WidgetOptions.HighlightUntil is null, "highlight reaches only its slot and only until its deadline");
    prefs.Displays.WidgetSlots = null;
    var unmigrated = SlotSnapshots.BuildAll(prefs, present, now);
    Check(unmigrated.Slots.Count == 3 && unmigrated.For("2").Indicators.Select(i => i.Id).SequenceEqual(["cpu", "gpu:x", "memory", "disk:0"]) && unmigrated.For("3").Indicators.Count == 5,
        "profile without slots shows the factory slots instead of empty ones");
    var reading = new Reading("claude", "Claude", now, 5, Source: @"C:\Users\x\.claude", Unavailable: "token abc", Activity: "prompt text");
    var clean = SlotSnapshots.Indicator(new("claude", "Claude"), reading, "Claude").Reading;
    Check(clean.Source == "" && clean.Unavailable == "Fonte indisponível" && clean.Activity == "Atividade não informada pela fonte", "bridge indicator carries no source path, activity text or failure detail");

    // Cliente antigo: record local com a forma anterior do frame; o JSON novo continua legivel.
    string json = JsonSerializer.Serialize(s1);
    var old = JsonSerializer.Deserialize<OldSnapshot>(json);
    Check(old is { SchemaVersion: 1, WidgetEnabled: true } && old.WidgetOptions.Placements!.Count == 3 && old.WidgetOptions.Layout == "customRows" && old.WidgetOptions.Width == 300 && old.Indicators.Count == 3,
        "an older client still deserializes the new frame (additive fields ignored)");

    // Canais reais: um por slot, legado inalterado, LastClientAt por slot, slot desligado sem numeros.
    string channel = "slots-" + Guid.NewGuid();
    var names = new[] { DisplayBridge.PipeName(channel), DisplayBridge.PipeName(channel, "1"), DisplayBridge.PipeName(channel, "2"), DisplayBridge.PipeName(channel, "3") };
    Check(names.Distinct().Count() == 4 && DisplayBridge.PipeName(channel, null) == DisplayBridge.PipeName(channel), "each slot has its own pipe and the legacy name is unchanged");
    var frames = set;
    var servers = new Dictionary<string, DisplayBridgeServer> { [""] = new(() => frames.Legacy, channel) };
    foreach (string id in WidgetSlotOps.Ids) { string captured = id; servers[id] = new(() => frames.For(captured), channel, captured); }
    try
    {
        Check(servers.Values.All(s => s.LastClientAt is null), "no slot channel reports a reader before any connection");
        var got2 = await DisplayBridge.ReadAsync(isolationKey: channel, slotId: "2");
        Check(got2 is { WidgetEnabled: false, Indicators.Count: 0 } && got2.WidgetOptions.SlotId == "2" && got2.Slots!.Count == 3, "disabled slot over the real pipe has no numbers");
        Check(servers["2"].LastClientAt is not null && servers["1"].LastClientAt is null && servers["3"].LastClientAt is null && servers[""].LastClientAt is null, "LastClientAt is per slot: only the slot that was read reports a client");
        var got3 = await DisplayBridge.ReadAsync(isolationKey: channel, slotId: "3");
        var gotLegacy = await DisplayBridge.ReadAsync(isolationKey: channel);
        Check(got3?.Indicators.Select(i => i.Id).SequenceEqual(["kiro", "antigravity"]) == true && gotLegacy?.WidgetOptions.SlotId == "1" && gotLegacy.Indicators.Count == 5 && servers["3"].LastClientAt is not null && servers[""].LastClientAt is not null,
            "each channel serves its own frame; the legacy channel serves the union of the enabled slots");
    }
    finally { foreach (var server in servers.Values) server.Dispose(); }

    // Pior caso: 3 slots x 12 itens, cada um com janelas de cota realistas, abaixo do limite do quadro.
    var big = new Preferences(); big.Displays.WidgetEnabled = true;
    var ids = Enumerable.Range(0, 12).Select(n => "claude:" + n.ToString("x8")).ToArray();
    big.Displays.WidgetSlots = WidgetSlotOps.Normalize(WidgetSlotOps.Ids.Select(id => new WidgetSlot { Id = id, Rows = 2, Items = ids.Select((x, n) => new WidgetPlacement(x, n % 2, n / 2)).ToList() }));
    var windows = Enumerable.Range(0, 4).Select(n => new QuotaWindow("w" + n, "Janela de cota " + n + " " + new string('x', 40), 50 + n, now.AddHours(n + 1))).ToArray();
    var heavy = ids.Select(x => new DisplayIndicator(x, "Conta " + x, new(x, "Claude " + x, now, 40, Windows: windows, Plan: "Max 20x", HardwareName: new string('h', 60)), false)).ToArray();
    var bigSet = SlotSnapshots.BuildAll(big, heavy, now);
    int largest = bigSet.Slots.Append(bigSet.Legacy).Max(f => JsonSerializer.SerializeToUtf8Bytes(f).Length);
    Check(bigSet.Slots.All(f => f.Indicators.Count == 12 && f.WidgetOptions.ItemsPerPage == 12) && largest < DisplayBridge.MaximumFrameBytes / 4 && bigSet.Slots.All(f => DisplayBridge.IsFresh(f, now)),
        "a 3 x 12 item frame stays far below the 256 KiB bridge limit");
}
// Instancia: slot, largura propria e nomes (schema 2 da instancia; o 1 continua legivel).
{
    var v1 = WidgetInstanceSettings.Parse("""{"schemaVersion":1,"widthOverride":240,"showNames":true,"future":{"keep":7}}""");
    var v1Hidden = WidgetInstanceSettings.Parse("""{"schemaVersion":1,"showNames":false}""");
    Check(v1.Slot == "auto" && v1.WidthOverride == 240 && v1.ShowNamesOverride is null && v1Hidden.ShowNamesOverride == false && v1Hidden.WidthOverride is null,
        "instance schema 1 reads as schema 2: slot auto, width kept, names true inherits, names false is kept");
    using (var up = JsonDocument.Parse(v1.ToJson()))
    {
        var root = up.RootElement;
        Check(root.GetProperty("schemaVersion").GetInt32() == 2 && root.GetProperty("slot").GetString() == "auto" && root.GetProperty("widthOverride").GetInt32() == 240 &&
            root.GetProperty("showNames").ValueKind == JsonValueKind.Null && root.GetProperty("future").GetProperty("keep").GetInt32() == 7,
            "instance schema 1 is rewritten as schema 2 and keeps unknown fields");
    }
    var v2 = WidgetInstanceSettings.Parse("""{"schemaVersion":2,"slot":"3","widthOverride":300,"showNames":true,"future":{"keep":9}}""");
    Check(v2.Slot == "3" && v2.WidthOverride == 300 && v2.ShowNamesOverride == true, "instance schema 2 keeps slot, width and names");
    var again = WidgetInstanceSettings.Parse(v2.With("2", 500, null).ToJson());
    using (var round = JsonDocument.Parse(again.ToJson()))
        Check(again.Slot == "2" && again.WidthOverride == 500 && again.ShowNamesOverride is null && round.RootElement.GetProperty("future").GetProperty("keep").GetInt32() == 9,
            "instance schema 2 round trip preserves unknown fields");
    foreach (string bad in new[] { "\"9\"", "\"auto2\"", "3", "null", "{}" })
        Check(WidgetInstanceSettings.Parse("{\"schemaVersion\":2,\"slot\":" + bad + "}").Slot == "auto", "invalid slot becomes auto " + bad);
    Check(WidgetInstanceSettings.Parse("""{"schemaVersion":2,"widthOverride":9999}""").WidthOverride == WidgetLimits.MaxWidth &&
        WidgetInstanceSettings.Parse("""{"schemaVersion":2,"widthOverride":3}""").WidthOverride == WidgetLimits.MinWidth &&
        WidgetInstanceSettings.Parse("""{"schemaVersion":2,"showNames":"x"}""").ShowNamesOverride is null, "schema 2 width clamps to the NexoBar limits and bad names inherit");
    // Names: the instance wins, then the slot, then shown.
    var show = WidgetInstanceSettings.Parse("""{"schemaVersion":2,"showNames":true}"""); var hide = WidgetInstanceSettings.Parse("""{"schemaVersion":2,"showNames":false}""");
    var inherit = WidgetInstanceSettings.Parse("""{"schemaVersion":2,"showNames":null}""");
    Check(show.ShowNamesFor(false) && !hide.ShowNamesFor(true) && !inherit.ShowNamesFor(false) && inherit.ShowNamesFor(true) && inherit.ShowNamesFor(null), "names are tri-state: instance, then slot, then shown");
    // Slot: automatic follows the catalog item (the plugin id read from the host pipe name); an explicit choice wins.
    var auto = WidgetInstanceSettings.Parse(null);
    WidgetGroup Item(string id) => WidgetGroups.FromCommandLine(["--widbar-pipe=widbar." + id + ".abc"]);
    Check(auto.ResolvedSlot(Item("com.nexobar.indicators")) == "1" && auto.ResolvedSlot(Item("com.nexobar.hardware")) == "2" && auto.ResolvedSlot(Item("com.nexobar.ai")) == "3" &&
        auto.ResolvedSlot(WidgetGroups.FromCommandLine(null)) == "1" && v2.ResolvedSlot(Item("com.nexobar.hardware")) == "3" && v2.With("1", null, null).ResolvedSlot(Item("com.nexobar.ai")) == "1",
        "slot auto resolves by catalog item id; an instance choice overrides it");
    // Width: inherited from the slot, or the instance's own.
    Check(auto.EffectiveWidth(450) == 450 && v1.EffectiveWidth(450) == 240 && auto.EffectiveWidth(null) == WidgetLimits.MaxWidth && auto.With(null, 5000, null).EffectiveWidth(450) == WidgetLimits.MaxWidth &&
        auto.With(null, null, null).EffectiveWidth(9999) == WidgetLimits.MaxWidth, "width inherits from the slot or uses the instance override, always inside the limits");
}
// Quadros: escolha por slot, app antigo, destaque e slot vazio.
{
    var now = DateTimeOffset.UtcNow;
    DisplayIndicator Ind(string id) => new(id, id, new(id, id, now, Percent: 10), true);
    DisplaySlotSummary[] summaries = [new("1", "Principal", true, 3), new("2", "Hardware", true, 2), new("3", "IA", false, 0)];
    DisplaySnapshot Slot(string id, bool enabled = true, string[]? items = null, DateTimeOffset? until = null) => new(1, now, enabled,
        new(2, "customRows", Width: 450, SlotId: id, SlotName: "Hardware", HighlightUntil: until, Placements: (items ?? ["cpu", "memory"]).Select((x, n) => new WidgetPlacement(x, 0, n)).ToArray()),
        enabled ? (items ?? ["cpu", "memory"]).Select(Ind).ToArray() : [], true, false, false, Slots: summaries);
    var two = Slot("2");
    Check(WidgetFrames.Accepts(two, "2") && !WidgetFrames.Accepts(two, "3") && !WidgetFrames.Accepts(null, "2") && !WidgetFrames.Accepts(Slot("2") with { WidgetOptions = two.WidgetOptions with { SlotId = null } }, "2"),
        "a frame is accepted only for the slot id it carries; a frame without id is never a slot frame");
    Check(WidgetFrames.SlotLabel(two, "2") == "Slot 2 · Hardware" && WidgetFrames.SlotLabel(two, "3") == "Slot 3 · IA" && WidgetFrames.SlotLabel(null, "1") == "Slot 1 · Principal" && WidgetFrames.SlotLabel(null, "2") == "Slot 2 · Hardware",
        "slot labels use the frame summaries and fall back to the factory names offline");
    // An app that predates slots answers only on the legacy channel, with every item and possibly rotating.
    string[] ids = ["cpu", "gpu:x", "memory", "disk:0", "claude", "claude:abcd1234", "antigravity", "kiro", "codex"];
    var legacy = new DisplaySnapshot(1, now, true, new DisplayWidgetOptions(ItemsPerPage: 8, Layout: "customRows", Rotate: true, Width: 600,
        Placements: ids.Select((x, n) => new WidgetPlacement(x, n < 4 ? 0 : 1, n < 4 ? n : n - 4)).ToArray()), ids.Select(Ind).ToArray(), true, false, false);
    var oldHardware = WidgetFrames.FromLegacy(legacy, WidgetGroup.Hardware)!; var oldAi = WidgetFrames.FromLegacy(legacy, WidgetGroup.Ai)!;
    Check(oldHardware.Indicators.Select(i => i.Id).SequenceEqual(["cpu", "gpu:x", "memory", "disk:0"]) && oldAi.Indicators.Select(i => i.Id).SequenceEqual(["claude", "claude:abcd1234", "antigravity", "kiro", "codex"]) &&
        !oldHardware.WidgetOptions.Rotate && !oldAi.WidgetOptions.Rotate && oldHardware.WidgetOptions.Width == 600 && WidgetFrames.FromLegacy(legacy, WidgetGroup.All)!.Indicators.Count == 9,
        "an app without slots is shown by catalog item group, first page only and never rotating");
    Check(WidgetFrames.FromLegacy(two, WidgetGroup.Ai) is null && WidgetFrames.FromLegacy(legacy with { WidgetOptions = legacy.WidgetOptions with { SlotId = "1" } }, WidgetGroup.Hardware) is null && WidgetFrames.FromLegacy(null, WidgetGroup.All) is null,
        "a legacy channel frame that carries a slot id (a newer app) is not used as the fallback");
    Check(WidgetFrames.HighlightLabel(Slot("2", until: now.AddSeconds(5)), now) == "Slot 2 · Hardware" && WidgetFrames.HighlightLabel(Slot("2", until: now.AddSeconds(-1)), now) is null &&
        WidgetFrames.HighlightLabel(Slot("2"), now) is null && WidgetFrames.HighlightLabel(Slot("2", false, until: now.AddSeconds(5)), now) is null && WidgetFrames.HighlightLabel(null, now) is null,
        "identify highlight shows only while its deadline is in the future and the slot is on");
    Check(WidgetFrames.EmptyText(Slot("2", items: [])) == "Slot 2 vazio · configure no NexoBar" && WidgetFrames.EmptyText(two) is null && WidgetFrames.EmptyText(Slot("2", false)) is null &&
        WidgetFrames.EmptyText(legacy with { Indicators = [] }) is null, "an enabled slot without indicators explains itself; a disabled slot or an old frame does not");
    // The highlight and slot name travel through the real pipe.
    string slotKey = "instance-" + Guid.NewGuid();
    var served = Slot("2", until: now.AddSeconds(5));
    using (var server = new DisplayBridgeServer(() => served, slotKey, "2"))
    {
        var got = await DisplayBridge.ReadAsync(isolationKey: slotKey, slotId: "2");
        Check(WidgetFrames.Accepts(got, "2") && WidgetFrames.HighlightLabel(got, now) == "Slot 2 · Hardware" && got!.Slots!.Count == 3, "slot frame with highlight and summaries crosses the real pipe");
        Check(!WidgetFrames.Accepts(await DisplayBridge.ReadAsync(isolationKey: slotKey, slotId: "3"), "3") && await DisplayBridge.ReadAsync(isolationKey: slotKey) is null, "other channels of the same app stay empty");
    }
}
// Catalogo: nomes genericos "NexoBar · Slot N" com ids e pastas publicas inalterados.
{
    string? dir = new[] { Path.Combine(AppContext.BaseDirectory, "..", "..", "..", "..", "..", "..", "windows", "widbar") }.Concat(Enumerable.Range(0, 8).Select(n => Path.Combine(Enumerable.Repeat("..", n).Prepend(AppContext.BaseDirectory).ToArray()) + "/windows/widbar"))
        .FirstOrDefault(d => File.Exists(Path.Combine(d, "Package.appxmanifest")));
    if (dir is not null)
    {
        var ext = System.Xml.Linq.XDocument.Load(Path.Combine(dir, "Package.appxmanifest")).Descendants().Where(e => e.Name.LocalName == "AppExtension").ToArray();
        (string Id, string Folder, string Plugin, string Name)[] expected = [("nexobar", "Public", "com.nexobar.indicators", "NexoBar · Slot 1"), ("nexobar-hardware", "PublicHardware", "com.nexobar.hardware", "NexoBar · Slot 2"), ("nexobar-ia", "PublicAi", "com.nexobar.ai", "NexoBar · Slot 3")];
        Check(ext.Length == 3 && expected.All(x => ext.Any(e => (string?)e.Attribute("Id") == x.Id && (string?)e.Attribute("PublicFolder") == x.Folder && (string?)e.Attribute("DisplayName") == x.Name &&
            ((string?)e.Attribute("Description"))!.StartsWith("Mostra o " + x.Name[^6..] + " configurado no NexoBar") && e.Descendants().Any(p => p.Name.LocalName == "WidBarPluginId" && p.Value == x.Plugin))),
            "package manifest names the catalog items Slot 1, Slot 2 and Slot 3 and keeps their ids, folders and plugin ids");
        string build = File.ReadAllText(Path.Combine(dir, "build.ps1")); string plugin = File.ReadAllText(Path.Combine(dir, "MainPlugin.cs"));
        Check(expected.All(x => build.Contains("'" + x.Folder + "','" + x.Plugin + "','" + x.Name + "'")) && plugin.Contains("\"NexoBar · Slot \" + WidgetGroups.DefaultSlot(group)"),
            "build script and plugin name agree with the manifest catalog names");
        Check(!new[] { "Rotat", "PauseOnHover", "lastRotation", "hover" }.Any(word => plugin.Contains(word, StringComparison.OrdinalIgnoreCase)), "the widget plugin no longer rotates pages or pauses on hover");
    }
    else Check(true, "widbar sources not reachable from this run (checked by build.ps1 and setup/build.ps1)");
}
// Entrega do clique: pipe, partida do executável instalado ou flyout de reserva.
{
    var settings = new AppCommand(AppCommand.Settings, "widgets", "2", "cpu");
    string activationKey = "fixture-" + Guid.NewGuid();
    var received = new TaskCompletionSource<AppCommand>(TaskCreationOptions.RunContinuationsAsynchronously);
    using (var commandServer = new AppCommandServer(command => received.TrySetResult(command), activationKey))
    {
        int launches = 0;
        var route = await AppActivation.DeliverAsync(settings, command => AppCommandClient.SendAsync(command, activationKey, TimeSpan.FromSeconds(2)),
            _ => { launches++; return Task.FromResult(LaunchOutcome.Started); });
        var delivered = await received.Task.WaitAsync(TimeSpan.FromSeconds(3));
        Check(route == ActivationRoute.Pipe && launches == 0 && delivered.Slot == "2" && delivered.Indicator == "cpu" && delivered.Page == "widgets",
            "activation: running app receives slot and indicator through the pipe");
    }
    Uri? launched = null; int launchCount = 0;
    var log = new List<string>();
    var started = await AppActivation.DeliverAsync(settings, _ => Task.FromResult(AppCommandSendResult.NoServer),
        uri => { launched = uri; launchCount++; return Task.FromResult(LaunchOutcome.Started); }, log.Add);
    Check(started == ActivationRoute.Launch && launchCount == 1 && launched?.OriginalString == settings.ToUri() && launched.OriginalString.Contains("slot=2"),
        "activation: no server starts the installed app with page and slot");
    Check(log.Contains("pipe: NoServer") && log.Contains("partida: Started"), "activation: log separates the pipe result from the start result");
    log.Clear();
    var notFound = await AppActivation.DeliverAsync(settings, _ => Task.FromResult(AppCommandSendResult.Failed), _ => Task.FromResult(LaunchOutcome.NotFound), log.Add);
    Check(notFound == ActivationRoute.Fallback && log.Contains("partida: NotFound"), "activation: missing executable falls back and logs not found");
    log.Clear();
    var failed = await AppActivation.DeliverAsync(settings, _ => Task.FromResult(AppCommandSendResult.NoServer), _ => Task.FromResult(LaunchOutcome.Failed), log.Add);
    Check(failed == ActivationRoute.Fallback && log.Contains("partida: Failed"), "activation: failed start falls back and logs the failure");
    launchCount = 0;
    var rejected = await AppActivation.DeliverAsync(settings, _ => Task.FromResult(AppCommandSendResult.Rejected),
        _ => { launchCount++; return Task.FromResult(LaunchOutcome.Started); });
    Check(rejected == ActivationRoute.Fallback && launchCount == 0, "activation: rejected command falls back");
    var ignored = await AppActivation.DeliverAsync(settings, _ => Task.FromResult(AppCommandSendResult.Ignored), _ => Task.FromResult(LaunchOutcome.Started));
    Check(ignored == ActivationRoute.Pipe, "activation: debounced command still counts as delivered");
    var thrown = await AppActivation.DeliverAsync(settings, _ => throw new InvalidOperationException(), _ => throw new InvalidOperationException());
    Check(thrown == ActivationRoute.Fallback, "activation: a throwing route falls back");
    Check(AppActivation.CellName("2", "CPU") == "Personalizar Slot 2: CPU", "activation: cell automation name");

    // Resolução do executável sem o registro de classes: install-state.json, depois a maior versão em versions\.
    string root = Path.Combine(Path.GetTempPath(), "NexoBar", "activation-" + Guid.NewGuid().ToString("N"), "Programs", "NexoBar");
    string Exe(string version) { string dir = Path.Combine(root, "versions", version); Directory.CreateDirectory(dir); string exe = Path.Combine(dir, "NexoBar.exe"); File.WriteAllText(exe, ""); return exe; }
    void State(string? executable) => File.WriteAllText(Path.Combine(root, "install-state.json"),
        JsonSerializer.Serialize(new { Product = "NexoBar", Version = "0.7.3", Executable = executable }));
    try
    {
        Directory.CreateDirectory(root);
        Check(AppActivation.ResolveExecutable(root) == new InstalledExecutable(null, ExecutableSource.None), "activation: empty install root resolves nothing");
        string v9 = Exe("0.7.9"), v10 = Exe("0.7.10"); Exe("rascunho");
        Check(AppActivation.ResolveExecutable(root) == new InstalledExecutable(v10, ExecutableSource.Versions), "activation: versions fallback picks the highest numeric version");
        State(v9);
        Check(AppActivation.ResolveExecutable(root) == new InstalledExecutable(v9, ExecutableSource.InstallState), "activation: install-state.json Executable wins");
        string outside = Path.Combine(Path.GetDirectoryName(root)!, "NexoBarOutro", "NexoBar.exe");
        Directory.CreateDirectory(Path.GetDirectoryName(outside)!); File.WriteAllText(outside, "");
        State(outside);
        Check(AppActivation.ResolveExecutable(root).Source == ExecutableSource.Versions, "activation: executable outside the install root is refused");
        State(Path.Combine(root, "versions", "0.7.9", "..", "..", "..", "NexoBarOutro", "NexoBar.exe"));
        Check(AppActivation.ResolveExecutable(root).Source == ExecutableSource.Versions, "activation: dot-dot escape is refused");
        string other = Path.Combine(root, "versions", "0.7.9", "outro.exe"); File.WriteAllText(other, "");
        State(other);
        Check(AppActivation.ResolveExecutable(root).Source == ExecutableSource.Versions, "activation: only NexoBar.exe is accepted");
        State(Path.Combine(root, "versions", "0.8.0", "NexoBar.exe"));
        Check(AppActivation.ResolveExecutable(root).Source == ExecutableSource.Versions, "activation: missing state executable falls back to versions");
        File.WriteAllText(Path.Combine(root, "install-state.json"), "{ quebrado");
        Check(AppActivation.ResolveExecutable(root) == new InstalledExecutable(v10, ExecutableSource.Versions), "activation: corrupt install-state falls back to versions");
        Check(AppActivation.Redact(v10, root) == @"%LOCALAPPDATA%\Programs\NexoBar" + v10[root.Length..] && !AppActivation.Redact(v10, root).Contains(Path.GetTempPath().TrimEnd('\\', '/')),
            "activation: logged path hides the user profile");
    }
    finally { try { Directory.Delete(Path.GetDirectoryName(Path.GetDirectoryName(root)!)!, true); } catch (Exception) { } }
}
Console.WriteLine($"{passed} bridge checks passed; same-user roundtrip only, cross-user ACL needs Windows native validation.");

// Forma anterior do quadro (sem os campos de slot): o cliente antigo ignora o que nao conhece.
sealed record OldOptions(int ItemsPerPage, string Layout, int RotationSeconds, bool Rotate, int Width, bool PauseOnHover, IReadOnlyList<WidgetPlacement>? Placements, int RowGap, string Alignment);
sealed record OldSnapshot(int SchemaVersion, DateTimeOffset CapturedAt, bool WidgetEnabled, OldOptions WidgetOptions, IReadOnlyList<DisplayIndicator> Indicators,
    bool MemoryNominal, bool StackedQuotas, bool DetailedCountdown, bool ShowQuotaReset, string GpuMemory);
