using System.Text.Json;
using System.Text.Json.Nodes;
using NexoBar.Core;

// W3 and R4c: the UI reads the service's files and migrates the GPU ids once. Everything runs on isolated folders and on the contract's
// fixtures (docs/SERVICO-TELEMETRIA.md, section 8); no CLI, no sensor and no real telemetry folder is touched.
static class ServiceTests
{
    const long Ts = 1797274800;
    static readonly DateTimeOffset Now = DateTimeOffset.FromUnixTimeSeconds(Ts + 3);

    static string FixturesFolder()
    {
        foreach (string start in new[] { Environment.CurrentDirectory, AppContext.BaseDirectory })
            for (var dir = new DirectoryInfo(start); dir is not null; dir = dir.Parent)
                if (Directory.Exists(Path.Combine(dir.FullName, "fixtures", "telemetria"))) return Path.Combine(dir.FullName, "fixtures", "telemetria");
        throw new Exception("FAIL fixtures/telemetria not found from " + Environment.CurrentDirectory);
    }
    static JsonNode Fixture(string name) => JsonNode.Parse(File.ReadAllText(Path.Combine(FixturesFolder(), name)))!;
    static string Write(string folder, string file, JsonNode node) { Directory.CreateDirectory(folder); File.WriteAllText(Path.Combine(folder, file), node.ToJsonString() + "\n"); return Path.Combine(folder, file); }
    static TelemetryEnvironment Env(string folder, bool defaults = true) => new(name => name == "TELEMETRIA_DIR" ? folder : null, @"C:\Users\fixture", @"C:\Users\fixture\AppData\Local", defaults);
    static TelemetryEnvironment NoOverride(string home, string local) => new(_ => null, home, local);
    // The Rust producer's atual.json: the contract's fixture with two GPUs (iGPU and NVIDIA), as the service writes it.
    static JsonNode Atual(Action<JsonNode>? edit = null) { var node = Fixture("atual-rev2-gpu-pci.json"); edit?.Invoke(node); return node; }
    static ServiceView Active(string folder, DateTimeOffset? at = null) { var probe = ServiceFiles.Probe(Env(folder), at ?? Now); if (probe.View is null || probe.State != ServiceState.Active) throw new Exception("FAIL service view not active: " + probe.State + " " + probe.Detail); return probe.View; }

    public static void Run(string directory, Action<bool, string> check)
    {
        string root = Path.Combine(directory, "service-" + Guid.NewGuid().ToString("N")[..8]);
        Directory.CreateDirectory(root);
        string F(string name) { string path = Path.Combine(root, name); Directory.CreateDirectory(path); return path; }
        Modes(F, check);
        Hardware(F, check);
        Quotas(F, check);
        Requests(F, check);
        Folders(F, check);
        Migration(F, check);
        Devices(check);
    }

    // ---- the mode: which source the UI uses ---------------------------------------------------------------------------------------
    static void Modes(Func<string, string> folder, Action<bool, string> check)
    {
        string rust = folder("m-rust"); Write(rust, "atual.json", Atual());
        var probe = ServiceFiles.Probe(Env(rust), Now);
        check(probe.State == ServiceState.Active && probe.View is { Producer: "nexobar/0.8.0 (windows)", CadenceSeconds: 5 }, "service: a fresh atual.json from a nexobar/ producer turns the file mode on");
        string old = folder("m-old"); Write(old, "atual.json", Fixture("atual-rev2-windows.json"));
        check(ServiceFiles.Probe(Env(old), Now).State == ServiceState.Absent, "service: the earlier producer name (nexobar-windows/) does not turn the file mode on");
        foreach (string name in new[] { "xnexobar/1", "Nexobar/1.0", "nexobar-linux/1", "" })
        {
            string other = folder("m-" + name.Replace('/', '_').Replace('-', '_') + "x"); Write(other, "atual.json", Atual(n => n["produtor"] = name));
            check(ServiceFiles.Probe(Env(other), Now).State == ServiceState.Absent, "service: producer '" + name + "' keeps the app collecting");
        }
        string v2 = folder("m-v2"); Write(v2, "atual.json", Atual(n => n["v"] = 2));
        check(ServiceFiles.Probe(Env(v2), Now).State == ServiceState.Absent, "service: v != 1 is ignored");
        // Fresh = ts within max(3 x cadencia_s, 15) s.
        check(ServiceFiles.Probe(Env(rust), DateTimeOffset.FromUnixTimeSeconds(Ts + 15)).State == ServiceState.Active, "service: 15 s old is still fresh (cadence 5)");
        check(ServiceFiles.Probe(Env(rust), DateTimeOffset.FromUnixTimeSeconds(Ts + 16)).State == ServiceState.Absent, "service: 16 s old is stale (cadence 5), no heartbeat: the app collects again");
        string slow = folder("m-slow"); Write(slow, "atual.json", Atual(n => n["cadencia_s"] = 15));
        check(ServiceFiles.Probe(Env(slow), DateTimeOffset.FromUnixTimeSeconds(Ts + 45)).State == ServiceState.Active && ServiceFiles.Probe(Env(slow), DateTimeOffset.FromUnixTimeSeconds(Ts + 46)).State == ServiceState.Absent, "service: cadence 15 allows 45 s");
        check(ServiceFiles.Probe(Env(rust), DateTimeOffset.FromUnixTimeSeconds(Ts - 11)).State == ServiceState.Absent, "service: a timestamp more than 10 s in the future is not fresh");
        // Heartbeat: estado.json alive while atual.json is late holds the collectors off.
        string beat = folder("m-beat"); Write(beat, "atual.json", Atual());
        Write(beat, "estado.json", new JsonObject { ["v"] = 1, ["pid"] = 4242, ["produtor"] = "nexobar/0.8.0 (windows)", ["inicio"] = Ts - 100, ["ultimo_tique"] = Ts + 28 });
        var late = ServiceFiles.Probe(Env(beat), DateTimeOffset.FromUnixTimeSeconds(Ts + 30));
        check(late.State == ServiceState.Waiting && late.ServiceExpected, "service: alive heartbeat with a late atual.json is Waiting, never a reason to collect");
        var dead = ServiceFiles.Probe(Env(beat), DateTimeOffset.FromUnixTimeSeconds(Ts + 200));
        check(dead.State == ServiceState.Absent && dead.ServiceExpected, "service: a heartbeat that stopped means Absent, and a service is expected");
        check(!ServiceFallback.ShouldCollect(dead.State, dead.ServiceExpected) && !ServiceFallback.ShouldCollect(late.State, late.ServiceExpected) && !ServiceFallback.ShouldCollect(ServiceState.Active, true), "service: a stale or late service never makes the app start its own CLI or sensor readers");
        check(ServiceFallback.ShouldCollect(ServiceState.Absent, false), "service: the old collectors run only when no service was ever seen here");
        string repoRoot = Path.GetFullPath(Path.Combine(FixturesFolder(), "..", ".."));
        string bar = File.ReadAllText(Path.Combine(repoRoot, "windows", "app", "BarWindow.cs"));
        check(bar.Contains("ServiceBinding.MigrateIfNeeded(") && bar.Contains("ServiceFallback.ShouldCollect(serviceState, serviceExpected)) Collect(now)") && bar.Contains("ServiceFallback.GuardedQuery(") && !bar.Contains("QueryLock.Acquire("), "app: the bar migrates the profile to servico.json at startup, collects only through ServiceFallback and takes the query lock before every fallback query");
        string onlyState = folder("m-state"); Write(onlyState, "estado.json", new JsonObject { ["v"] = 1, ["pid"] = 1, ["produtor"] = "nexobar/0.8.0 (windows)", ["ultimo_tique"] = Ts });
        check(ServiceFiles.Probe(Env(onlyState), Now).State == ServiceState.Waiting, "service: a heartbeat without atual.json yet (starting) is Waiting");
        string foreign = folder("m-foreign"); Write(foreign, "estado.json", new JsonObject { ["v"] = 1, ["pid"] = 1, ["produtor"] = "outro/1", ["ultimo_tique"] = Ts });
        check(ServiceFiles.Probe(Env(foreign), Now) is { State: ServiceState.Absent, ServiceExpected: false }, "service: a foreign estado.json is no service");
        check(ServiceFiles.Probe(Env(folder("m-empty")), Now) is { State: ServiceState.Absent, ServiceExpected: false }, "service: an empty folder is Absent");
        check(ServiceFiles.Probe(Env(Path.Combine(folder("m-nope"), "missing")), Now).State == ServiceState.Absent, "service: a folder that does not exist is Absent");
        // Size limit (64 KiB) and invalid JSON.
        string big = folder("m-big"); File.WriteAllText(Path.Combine(big, "atual.json"), Atual().ToJsonString().TrimEnd('}') + ",\"x\":\"" + new string('a', 70000) + "\"}");
        check(ServiceFiles.Probe(Env(big), Now).State == ServiceState.Absent, "service: an atual.json over 64 KiB is refused");
        string broken = folder("m-broken"); File.WriteAllText(Path.Combine(broken, "atual.json"), "{\"v\":1,");
        check(ServiceFiles.Probe(Env(broken), Now).State == ServiceState.Absent, "service: invalid JSON is Absent, not an exception");
        // Default folders: canonical, then the private one used when publishing is off; TELEMETRIA_DIR replaces both; isolated runs read none.
        var env = NoOverride(@"C:\Users\fixture", @"C:\Users\fixture\AppData\Local");
        check(env.Folders.SequenceEqual([Path.Combine(@"C:\Users\fixture", ".local", "state", "telemetria"), Path.Combine(@"C:\Users\fixture\AppData\Local", "NexoBar", "vivo")]), "service: default folders are the canonical one and the private 'vivo' one");
        check(Env("D:\\x").Folders.SequenceEqual(["D:\\x", "D:\\x-vivo"]) && Env("D:\\x", false).Folders.SequenceEqual(["D:\\x", "D:\\x-vivo"]) && new TelemetryEnvironment(_ => null, "C:\\h", "C:\\l", false).Folders.Count == 0, "service: TELEMETRIA_DIR replaces the canonical folder and brings its private one beside it; the variable-based environment with no defaults reads nothing (the app uses ServicePaths instead)");
        string home = folder("m-home"), local = folder("m-local");
        Write(Path.Combine(local, "NexoBar", "vivo"), "atual.json", Atual());
        check(ServiceFiles.Probe(NoOverride(home, local), Now) is { State: ServiceState.Active } p && p.View!.Folder == Path.Combine(local, "NexoBar", "vivo"), "service: with publishing off the file mode reads the private folder");
        // An unchanged set of files is not parsed again; a rewritten one is.
        var first = Active(rust); var again = ServiceFiles.Probe(Env(rust), Now, first);
        check(ReferenceEquals(first, again.View), "service: unchanged files reuse the parsed view");
        Write(rust, "atual.json", Atual(n => n["ts"] = Ts + 5));
        check(!ReferenceEquals(first, ServiceFiles.Probe(Env(rust), Now, first).View), "service: a rewritten atual.json is parsed again");
        // The writer replaces atual.json by rename while the UI reads it: no exception, and the view never disappears.
        string race = folder("m-race"); Write(race, "atual.json", Atual());
        var view = Active(race); int bad = 0; var stop = new CancellationTokenSource();
        var writer = Task.Run(() => { for (int i = 0; i < 150 && !stop.IsCancellationRequested; i++) { string tmp = Path.Combine(race, ".atual.tmp"); File.WriteAllText(tmp, Atual(n => n["ts"] = Ts + i % 3).ToJsonString()); try { File.Move(tmp, Path.Combine(race, "atual.json"), true); } catch (Exception e) when (e is IOException or UnauthorizedAccessException) { } } });
        for (int i = 0; i < 150; i++) { try { var p2 = ServiceFiles.Probe(Env(race), Now, view); if (p2.State != ServiceState.Active) bad++; else view = p2.View!; } catch (Exception) { bad++; } }
        stop.Cancel(); writer.Wait();
        check(bad == 0, "service: reading while the service replaces the file never fails or drops the view");
    }

    // ---- hardware readings ---------------------------------------------------------------------------------------------------------
    static void Hardware(Func<string, string> folder, Action<bool, string> check)
    {
        string path = folder("h-pci"); Write(path, "atual.json", Atual());
        var view = Active(path);
        var cpu = view.Hardware("cpu", Now)!; var memory = view.Hardware("memory", Now)!;
        check(cpu is { Percent: 12, Temperature: 54, Unavailable: null } && cpu.Source.StartsWith("Serviço NexoBar"), "reading: CPU use and temperature come from the file");
        check(memory is { Percent: > 33.3 and < 33.5, TotalBytes: 68719476736 } && memory.UsedBytes == (ulong)(21.4 * 1073741824d) && Presentation.Metric(memory, new IndicatorPreference("memory", "RAM"), new Preferences()) == 21.4.ToString("0.#") + "/64 GB", "reading: RAM is used/total in bytes, nominal text 21.4/64 GB");
        var igpu = view.Hardware("gpu:0", Now)!; var nvidia = view.Hardware("gpu:1", Now)!;
        check(igpu is { Vendor: GpuVendor.Intel, Integrated: true, Temperature: null, UsedBytes: 325058560, TotalBytes: 2147483648 } && igpu.Source.Contains("sensor de temperatura indisponivel") && igpu.Unavailable is null, "reading: iGPU is Intel and integrated; missing temperature is a note, not an unavailable indicator");
        check(nvidia is { Vendor: GpuVendor.Nvidia, Integrated: false, Percent: 7, Temperature: 48, HardwareName: "GPU Exemplo" } && nvidia.UsedBytes == 2100UL << 20 && nvidia.TotalBytes == 24564UL << 20 && nvidia.SharedUsedBytes is null, "reading: NVIDIA GPU use, VRAM and vendor from the PCI id; shared memory stays absent");
        var disk = view.Hardware("disk:0", Now)!;
        check(disk is { Percent: 3, ReadRate: 120000, WriteRate: 800000, Name: "Disco", UsedBytes: null, TotalBytes: null } && disk.FreeBytes == 140UL << 30, "reading: disk active time, rates and free space (no capacity in the file)");
        check(Presentation.Metric(disk, new IndicatorPreference("disk:0", "SSD", ShowRates: true), new Preferences()).EndsWith("140 GB livre") && Presentation.Metric(disk, new IndicatorPreference("disk:0", "SSD", ShowFreeSpace: false), new Preferences()) == "3%", "reading: the disk text shows free space only while it is on");
        check(view.Gpus.Select(g => g.Id).SequenceEqual(["gpu:0", "gpu:1"]) && view.DeviceIds.OrderBy(x => x).SequenceEqual(["disk:0", "gpu:0", "gpu:1"]), "reading: devices are the file's gpus[] and discos[]");
        var stale = view.Hardware("cpu", DateTimeOffset.FromUnixTimeSeconds(Ts + 40))!;
        check(stale is { Percent: null, Temperature: null } && stale.Unavailable!.Contains("15s"), "reading: past the contract's age a reading is unavailable, never current");
        check(view.Hardware("gpu:7", Now) is null && !view.Has("gpu:7"), "reading: a device missing from the file is not invented");
        // Variants built on the fixture.
        string variants = folder("h-var");
        Write(variants, "atual.json", Atual(n =>
        {
            n["cpu"]!["nome"] = "CPU Exemplo"; n["cpu"]!["temp"] = 999; n["cpu"]!["motivo"] = "exige o serviço NexoBar Sensores";
            n["gpus"]![1]!["uso"] = null; n["gpus"]![1]!["temp"] = null; n["gpus"]![1]!["vram_mb"] = null; n["gpus"]![1]!["motivo"] = "sem sensores";
            n["discos"] = new JsonArray(new JsonObject { ["id"] = "disk:0", ["nome"] = "C:", ["tipo"] = "nvme", ["ativo"] = null, ["livre_gb"] = 100.5 }, new JsonObject { ["id"] = "disk:2", ["nome"] = "D:", ["tipo"] = "hdd", ["ativo"] = 4, ["temp"] = 38 }, new JsonObject { ["id"] = "disk:x" }, new JsonObject { ["id"] = "disk:0" });
        }));
        var v = Active(variants);
        check(v.Hardware("cpu", Now) is { HardwareName: "CPU Exemplo", Temperature: null } c && c.Source.Contains("exige o serviço NexoBar Sensores"), "reading: CPU name from cpu.nome; an out-of-range temperature is dropped and its reason kept");
        check(v.Hardware("gpu:1", Now) is { Unavailable: { } why } && why.Contains("sem sensores"), "reading: a GPU with no use, temperature or VRAM is unavailable with the service's reason");
        check(v.Hardware("disk:0", Now) is { Name: "SSD 0", Percent: null, Unavailable: null } && v.Hardware("disk:2", Now) is { Name: "HD 2", Temperature: 38 } && !v.Has("disk:x") && v.DeviceIds.Count(x => x.StartsWith("disk:")) == 2, "reading: two disks are 'SSD 0' (nvme) and 'HD 2'; an invalid or repeated id is ignored; a first sample is no zero");
        // Rev 2 with volumes (Windows): the reader ignores the key, and the disks keep their values.
        string withVolumes = folder("h-volumes");
        Write(withVolumes, "atual.json", Fixture("atual-rev2-windows-volumes.json"));
        var wv = Active(withVolumes);
        check(wv.Hardware("disk:0", Now) is { Percent: 3d, FreeBytes: { } free0 } && free0 == (ulong)(815.4d * 1073741824d) && wv.DeviceIds.Count(x => x.StartsWith("disk:")) == 3, "reading: volumes is ignored; disks keep their values (disk:0 free 815.4 GB, three disks)");
        string none = folder("h-none"); Write(none, "atual.json", Atual(n => { n.AsObject().Remove("gpus"); n.AsObject().Remove("discos"); n["gpu"] = null; }));
        check(Active(none).Gpus.Count == 0 && !Active(none).Has("gpu:0"), "reading: a machine without GPU has none");
        check(DeviceId.PciKey("10de:2684@01:00.0") is not null && DeviceId.PciKey("10DE:2684@01:00.0") is null && DeviceId.PciKey("10de:2684@01:00.8") is null && DeviceId.PciKey("x") is null, "reading: the PCI key follows the contract's format");
        check(DeviceId.IsCanonical("gpu:0", "gpu") && DeviceId.IsCanonical("disk:12", "disk") && !DeviceId.IsCanonical("gpu:", "gpu") && !DeviceId.IsCanonical("gpu:/gpu-nvidia/0", "gpu") && !DeviceId.IsCanonical("disk:0", "gpu"), "reading: gpu:<n> and disk:<n> are the canonical ids");
        // Integrated by manufacturer and memory (R4c): the LibreHardwareMonitor word is no longer needed.
        check(DeviceId.IsIntegrated(GpuVendor.Intel, "Intel(R) Graphics", 2048) && !DeviceId.IsIntegrated(GpuVendor.Intel, "Intel(R) Arc(TM) A770 Graphics", 16384) && !DeviceId.IsIntegrated(GpuVendor.Nvidia, "NVIDIA GeForce RTX", 1024) &&
            DeviceId.IsIntegrated(GpuVendor.Amd, "AMD Radeon(TM) Graphics", 512) && DeviceId.IsIntegrated(GpuVendor.Amd, "AMD Radeon 780M", null) && !DeviceId.IsIntegrated(GpuVendor.Amd, "AMD Radeon RX 7900 XTX", 24576) && !DeviceId.IsIntegrated(GpuVendor.Unknown, null, null), "reading: integrated GPU by manufacturer and memory");
        check(DeviceId.VendorOf("1002:744c@03:00.0", null) == GpuVendor.Amd && DeviceId.VendorOf(null, "NVIDIA GeForce RTX 4090") == GpuVendor.Nvidia && DeviceId.VendorOf(null, "Intel(R) UHD") == GpuVendor.Intel && DeviceId.VendorOf("1234:0001@01:00.0", null) == GpuVendor.Unknown, "reading: vendor from the PCI id, else from the name");
        // A new profile: the service's iGPU is "GPU integrada" and stays off while a dedicated GPU exists; labels and order as before.
        var fresh = new Preferences();
        bool added = fresh.Discover(view.HardwareReadings.Where(r => Preferences.IsDevice(r.Id)));
        var labels = fresh.Indicators.Where(p => Preferences.IsDevice(p.Id)).Select(p => (p.Id, p.Label, p.Enabled)).ToArray();
        check(added && labels.SequenceEqual([("gpu:0", "GPU integrada", false), ("gpu:1", "GPU", true), ("disk:0", "Disco", true)]), "reading: Discover names the service's devices (iGPU off when a dedicated GPU exists)");
    }

    // ---- quota readings ------------------------------------------------------------------------------------------------------------
    static JsonNode Ia(string fixture, Action<JsonNode>? edit = null) { var node = Fixture(fixture); node["produtor"] = "nexobar/0.8.0 (windows)"; edit?.Invoke(node); return node; }
    static ServiceView WithIa(string folder, JsonNode ia, JsonNode? estado = null)
    {
        Write(folder, "atual.json", Atual()); Write(folder, "ia.json", ia);
        if (estado is not null) Write(folder, "estado.json", estado);
        return Active(folder, DateTimeOffset.FromUnixTimeSeconds(Ts + 3));
    }
    static void Quotas(Func<string, string> folder, Action<bool, string> check)
    {
        var at = DateTimeOffset.FromUnixTimeSeconds(Ts);
        var view = WithIa(folder("q-multi"), Ia("ia-rev2-multiconta.json"));
        var claude = view.Quota("claude", "Claude", at);
        check(claude is { Plan: "Max", Unavailable: null, Percent: 42 } && claude.Windows!.Select(w => (w.Id, w.Label, w.UsedPercent)).SequenceEqual([("session", "Sessão", 42.0), ("weekly", "Semana", 61.0)]) &&
            claude.Windows![0].ResetsAt == DateTimeOffset.FromUnixTimeSeconds(1797283800) && claude.CapturedAt == DateTimeOffset.FromUnixTimeSeconds(1797274700), "quota: Claude windows, plan, reset and read time come from ia.json");
        check(Presentation.QuotaLines(claude, new Preferences { StackedQuotas = true }, at).Count == 2 && Presentation.Name("Claude", claude) == "Claude Max", "quota: the strip shows two real windows and the plan as the client reported it");
        check(view.Quota("claude:1226f8b3", "Claude 2", at) is { Plan: "Pro", Unavailable: null } && view.Quota("codex", "Codex", at).Windows!.Count == 2, "quota: a second Claude account and Codex are read by id");
        check(view.Quota("kiro", "Kiro", at).Unavailable == "Conta não informada pelo serviço NexoBar" && view.Quota("claude:00000000", "x", at).Unavailable is not null, "quota: an account the service does not list is unavailable, never zero and never queried");
        check(ClaudeSources.IdFor(@"D:\dados\claude-trabalho") == "claude:1226f8b3" && ClaudeSources.IdFor(@"d:/DADOS/claude-trabalho/") == "claude:1226f8b3", "quota: the C# account id matches the contract's idConta vector");
        // Age: lido within cadencia_s + 120 (300 + 120).
        check(view.Quota("claude", "Claude", DateTimeOffset.FromUnixTimeSeconds(1797274700 + 420)).Unavailable is null && view.Quota("claude", "Claude", DateTimeOffset.FromUnixTimeSeconds(1797274700 + 421)).Unavailable == "O serviço NexoBar não entregou uma leitura recente", "quota: a reading is fresh for cadencia_s + 120 s, not for the old 2 or 6 minutes");
        // Error: the contract keeps the last good windows; the UI shows the indicator as unavailable.
        var failing = WithIa(folder("q-erro"), Ia("ia-rev2-erro.json"));
        check(failing.Quota("claude", "Claude", at) is { Unavailable: "consulta indisponível", Windows: null, Percent: null }, "quota: an account with erro is unavailable with the service's text");
        var activity = WithIa(folder("q-ativ"), Ia("ia-rev2-atividade.json"));
        check(activity.Quota("claude", "Claude", at).Activity == "Atividade: sessão em uso" && activity.Quota("claude:1226f8b3", "x", at).Activity == "Atividade: aguardando" && activity.Quota("codex", "Codex", at).Activity == "Atividade não informada pela fonte", "quota: activity from the file; absent means 'not reported', never 'inactive'");
        check(activity.Quota("codex", "Codex", at).Windows!.Select(w => w.Label).SequenceEqual(["5h", "Semana"]), "quota: Codex primary and secondary windows keep the service's names");
        var model = WithIa(folder("q-model"), Ia("ia-rev2-janela-modelo.json"));
        var claudeModel = model.Quota("claude", "Claude", at);
        check(claudeModel.Windows!.Count(w => !w.AccountWindow) == 1 && claudeModel.Windows!.Single(w => !w.AccountWindow).Id == "weekly_sonnet" && Presentation.QuotaLines(claudeModel, new Preferences { StackedQuotas = true }, at).Count == 2, "quota: a model window stays in the detail and off the strip");
        var copilot = WithIa(folder("q-copilot"), Ia("ia-rev2-copilot.json"));
        check(copilot.Quota("copilot", "Copilot", at) is { Unavailable: null, Windows: { Count: > 0 } }, "quota: Copilot windows (premium, chat, completions) are read");
        // Claude windows that passed their reset are dropped; none left means unavailable (as the app did before the service).
        var late = WithIa(folder("q-late"), Ia("ia-rev2-multiconta.json", n => { foreach (var account in n["contas"]!.AsArray()) account!["lido"] = 1797283700; }));
        check(late.Quota("claude", "Claude", DateTimeOffset.FromUnixTimeSeconds(1797283801)).Windows!.Select(w => w.Id).SequenceEqual(["weekly"]), "quota: a Claude window past its reset is dropped");
        var later = WithIa(folder("q-later"), Ia("ia-rev2-multiconta.json", n => { foreach (var account in n["contas"]!.AsArray()) account!["lido"] = 1797524700; }));
        check(later.Quota("claude", "Claude", DateTimeOffset.FromUnixTimeSeconds(1797524801)).Unavailable == "As janelas Claude venceram; aguardando nova consulta" && later.Quota("codex", "Codex", DateTimeOffset.FromUnixTimeSeconds(1797524801)).Windows!.Count == 2, "quota: no Claude window left is unavailable; other clients keep theirs");
        // Query in flight (estado.json consultando).
        var consulting = WithIa(folder("q-cons"), Ia("ia-rev2-multiconta.json", n => n["contas"]!.AsArray().RemoveAt(2)), Fixture("estado-consultando.json"));
        check(consulting.Consulting("claude") && consulting.Consulting("codex") && !consulting.Consulting("kiro") && consulting.Quota("codex", "Codex", at).Unavailable == "Consultando…" && consulting.Quota("claude", "Claude", at).Unavailable is null, "quota: 'Consultando…' only for an account without a reading; one with a reading keeps showing it");
        // Same account twice (same chave): the later one is a duplicate of the first.
        var dup = WithIa(folder("q-dup"), Ia("ia-rev2-multiconta.json", n => n["contas"]![1]!["chave"] = n["contas"]![0]!["chave"]!.GetValue<string>()));
        check(dup.Quota("claude:1226f8b3", "Claude 2", at) is { DuplicateOf: "claude", Unavailable: "Mesma conta do indicador Claude" } && dup.Quota("claude", "Claude", at).DuplicateOf is null, "quota: two accounts with the same chave are one account");
        // ia.json missing or invalid: unavailable, no exception.
        string noIa = folder("q-none"); Write(noIa, "atual.json", Atual());
        check(Active(noIa).Quota("claude", "Claude", at).Unavailable == "Aguardando a primeira leitura do serviço NexoBar", "quota: no ia.json yet is unavailable");
        File.WriteAllText(Path.Combine(noIa, "ia.json"), "{broken");
        check(Active(noIa).Quota("claude", "Claude", at).Unavailable is not null, "quota: a broken ia.json is unavailable");
        var rev1 = WithIa(folder("q-rev1"), Ia("ia-rev1.json"));
        check(rev1.Quota("claude", "Claude", at) is { } r1 && r1.Source.Contains("ia.json") && !r1.Source.Contains('@') && r1.Name is not null, "quota: rev 1 (no id) is read by client and never carries an e-mail");
        // The UI never sees more than the contract masks: no field of any reading holds an e-mail.
        var json = JsonSerializer.Serialize(view.Quota("claude", "Claude", at)) + JsonSerializer.Serialize(view.Quota("claude:1226f8b3", "x", at));
        check(!json.Contains("@example.com") && !json.Contains("c***"), "quota: the masked account text is not carried into the readings");
    }

    // ---- requests ------------------------------------------------------------------------------------------------------------------
    static void Requests(Func<string, string> folder, Action<bool, string> check)
    {
        string path = folder("r-req");
        check(ServiceFiles.Request(path, "claude") && ServiceFiles.Request(path, null) && File.Exists(Path.Combine(path, "pedidos", "ia-claude.pedido")) && File.Exists(Path.Combine(path, "pedidos", "ia-todos.pedido")) && new FileInfo(Path.Combine(path, "pedidos", "ia-claude.pedido")).Length == 0, "request: 'Atualizar agora' is an empty pedidos/ia-<cliente>.pedido");
        check(ServiceFiles.Request(path, "claude") && !ServiceFiles.Request(path, "cursor") && !ServiceFiles.Request(path, "../x") && !ServiceFiles.Request("relative", "claude") && !Directory.Exists("relative"), "request: an unknown client or a relative folder writes nothing; repeating a request is harmless");
        check(Directory.GetFiles(Path.Combine(path, "pedidos")).Select(Path.GetFileName).Order().SequenceEqual(["ia-claude.pedido", "ia-todos.pedido"]) && !File.Exists(Path.Combine(path, "atual.json")), "request: nothing else is written in the folder");
        check(ServiceFiles.ClientOf("claude") == "claude" && ServiceFiles.ClientOf("claude:1226f8b3") == "claude" && ServiceFiles.ClientOf("codex") == "codex" && ServiceFiles.ClientOf("cpu") is null && ServiceFiles.ClientOf("cursor") is null, "request: an indicator id names the client to ask");
        // ia.claude.lock: a held lock makes the manual diagnostic wait, then give up.
        using (var held = new FileStream(Path.Combine(path, "ia.claude.lock"), FileMode.OpenOrCreate, FileAccess.ReadWrite, FileShare.None))
            check(QueryLock.Acquire(path, "claude", TimeSpan.FromMilliseconds(150)) is null, "lock: the diagnostic does not query while the service holds ia.claude.lock");
        using (var free = QueryLock.Acquire(path, "claude", TimeSpan.FromMilliseconds(150)))
            check(free is not null && QueryLock.Acquire(path, "claude", TimeSpan.Zero) is null, "lock: it takes the lock when free and holds it while it queries");
        using (var none = QueryLock.Acquire(null, "claude", TimeSpan.Zero)) check(none is not null, "lock: no service folder means nothing to wait for");
    }

    // ---- one resolution of the folders (D4, W3) ------------------------------------------------------------------------------------
    static void Folders(Func<string, string> folder, Action<bool, string> check)
    {
        string home = @"D:\fx", local = @"D:\fx\AppData\Local", canonical = Path.Combine(home, ".local", "state", "telemetria"), vivo = Path.Combine(local, "NexoBar", "vivo");
        var std = ServicePaths.Resolve(Path.Combine(local, "NexoBar", "indicators.json"), _ => null, home, local);
        check(std.TelemetryFolders.SequenceEqual([canonical, vivo]) && std.EffectiveDirectory(true) == canonical && std.EffectiveDirectory(false) == vivo, "paths: the default profile has the canonical folder and the private 'vivo' one; publishing off selects the private one");
        string cfg = folder("p-cfg"), tel = folder("p-tel");
        var env = ServicePaths.Resolve(Path.Combine(local, "NexoBar", "indicators.json"), n => n == "NEXOBAR_CONFIG" ? cfg : n == "TELEMETRIA_DIR" ? tel : null, home, local);
        check(env.TelemetryFolders.SequenceEqual([tel, tel + "-vivo"]) && env.EffectiveDirectory(false) == tel + "-vivo" && env.EffectiveDirectory(true) == tel && TelemetryEnvironment.For(env).Folders.SequenceEqual([tel, tel + "-vivo"]), "paths: TELEMETRIA_DIR brings its private folder beside it ('<TELEMETRIA_DIR>-vivo'), never the root of the disk");
        string data = folder("p-data");
        var beside = ServicePaths.Resolve(Path.Combine(data, "indicators.json"), _ => null, home, local);
        string besideTel = Path.Combine(data, "telemetria");
        check(beside.StateDirectory == besideTel && beside.ConfigDirectory == Path.Combine(data, "servico") && beside.PrivateDirectory == besideTel + "-vivo" &&
            beside.TelemetryFolders.All(f => f.StartsWith(data, StringComparison.OrdinalIgnoreCase)), "paths: --data-directory keeps config, telemetry and the private folder beside the profile, never in the real home (the same rule as TELEMETRIA_DIR=<profile>\\telemetria)");
        var besideEnv = ServicePaths.Resolve(Path.Combine(data, "indicators.json"), n => n == "TELEMETRIA_DIR" ? tel : null, home, local);
        check(besideEnv.StateDirectory == tel && besideEnv.PrivateDirectory == tel + "-vivo" && besideEnv.ConfigDirectory == Path.Combine(data, "servico"), "paths: TELEMETRIA_DIR wins over the isolated profile for the state folder, and the private folder follows it");
        // The one rule for the private folder, with the same cases as the Rust test pasta_privada_com_telemetria_dir_fica_ao_lado (crates/nexobar-armazem/src/pastas.rs).
        string Vivo(params (string, string)[] pairs) => ServicePaths.Resolve(null, n => pairs.FirstOrDefault(p => p.Item1 == n).Item2, @"C:\u", null).PrivateDirectory!;
        check(Vivo(("LOCALAPPDATA", @"C:\u\L")) == @"C:\u\L\NexoBar\vivo" && Vivo() == @"C:\u\AppData\Local\NexoBar\vivo", "paths: the default private folder is %LOCALAPPDATA%\\NexoBar\\vivo, or the same under the home without the variable");
        check(Vivo(("TELEMETRIA_DIR", @"D:\t")) == @"D:\t-vivo" && Vivo(("TELEMETRIA_DIR", @"D:\t\")) == @"D:\t-vivo" && Vivo(("TELEMETRIA_DIR", @"D:\a\b\tel")) == @"D:\a\b\tel-vivo", "paths: TELEMETRIA_DIR=<x> gives <x>-vivo beside it, with or without a trailing separator");
        check(Vivo(("TELEMETRIA_DIR", @"D:\t"), ("NEXOBAR_VIVO", @"E:\v")) == @"E:\v" && Vivo(("NEXOBAR_VIVO", @"E:\v")) == @"E:\v", "paths: NEXOBAR_VIVO wins over TELEMETRIA_DIR and over the default");
        check(Vivo(("TELEMETRIA_DIR", ""), ("NEXOBAR_VIVO", ""), ("LOCALAPPDATA", @"C:\u\L")) == @"C:\u\L\NexoBar\vivo", "paths: an empty variable counts as missing");
        check(Vivo(("TELEMETRIA_DIR", @"D:\")) == @"D:\vivo" && Vivo(("TELEMETRIA_DIR", @"\\srv\share")) == @"\\srv\share\vivo", "paths: a folder without a name (a disk or share root) keeps the private one inside it");
        // The strip, the Options page and the lock read the same folder: the one servico.json says (publicar).
        Directory.CreateDirectory(beside.ConfigDirectory);
        check(beside.EffectiveDirectory() == beside.StateDirectory, "paths: without servico.json the service publishes");
        File.WriteAllText(beside.ConfigFile, "{\"v\":1,\"publicar\":false}");
        check(beside.EffectiveDirectory() == beside.PrivateDirectory && beside.EffectiveStateFile == Path.Combine(beside.PrivateDirectory!, "estado.json"), "paths: publishing off in servico.json makes the private folder the effective one");
        File.WriteAllText(beside.ConfigFile, "{\"v\":1,");
        check(beside.EffectiveDirectory() == beside.StateDirectory, "paths: a servico.json that does not parse, with no estado.json anywhere, counts as publishing");
        // An unreadable (or missing) servico.json: the service keeps its old setting, and the estado.json it writes in the active folder says which one it is.
        string State(long tick, bool? publish = null, string producer = "nexobar/0.8.0 (windows)")
        {
            var state = new JsonObject { ["v"] = 1, ["pid"] = 7, ["produtor"] = producer, ["ultimo_tique"] = tick };
            if (publish is { } flag) state["publicar"] = flag;
            return state.ToJsonString() + "\n";
        }
        Directory.CreateDirectory(beside.PrivateDirectory!); Directory.CreateDirectory(beside.StateDirectory);
        string vivoState = Path.Combine(beside.PrivateDirectory!, "estado.json"), canonicalState = Path.Combine(beside.StateDirectory, "estado.json");
        File.WriteAllText(vivoState, State(100, false));
        foreach (string unreadable in new[] { "{\"v\":1,", "[]", "{\"v\":2,\"publicar\":true}", "{\"publicar\":true}", "{\"v\":1,\"publicar\":\"nao\"}", "" })
        {
            File.WriteAllText(beside.ConfigFile, unreadable);
            check(beside.EffectiveDirectory() == beside.PrivateDirectory, "paths: servico.json unreadable (" + unreadable + ") follows the estado.json of the private folder");
        }
        File.Delete(beside.ConfigFile);
        check(beside.EffectiveDirectory() == beside.PrivateDirectory && beside.EffectiveRequestsDirectory == Path.Combine(beside.PrivateDirectory!, "pedidos"), "paths: a missing servico.json follows the estado.json too (the service keeps its old setting)");
        File.WriteAllText(beside.ConfigFile, "{\"v\":1,");
        File.WriteAllText(canonicalState, State(101, true));
        check(beside.EffectiveDirectory() == beside.StateDirectory, "paths: with both estado.json files the newer ultimo_tique wins");
        File.WriteAllText(canonicalState, State(100, true));
        check(beside.EffectiveDirectory() == beside.PrivateDirectory, "paths: a tie goes to the private folder");
        File.WriteAllText(vivoState, State(500, true));
        check(beside.EffectiveDirectory() == beside.StateDirectory, "paths: an estado.json whose 'publicar' does not fit its folder is not a marker");
        File.WriteAllText(vivoState, State(500, false, ""));
        check(beside.EffectiveDirectory() == beside.StateDirectory, "paths: an estado.json without a producer is not a marker");
        File.WriteAllText(canonicalState, State(5, null, "nexobar-windows/0.7.0"));
        File.WriteAllText(vivoState, "{\"v\":1,");
        check(beside.EffectiveDirectory() == beside.StateDirectory, "paths: an older producer in the canonical folder (no 'publicar') is a marker");
        File.Delete(canonicalState); File.Delete(vivoState);
        File.WriteAllText(beside.ConfigFile, "{\"v\":1,\"publicar\":false}");
        // One writer for pedidos/: the Options page and the strip both end in ServiceFiles.Request on the effective folder.
        check(ServiceRequests.Ask(beside) is null && File.Exists(Path.Combine(beside.PrivateDirectory!, "pedidos", "ia-todos.pedido")) && !Directory.Exists(Path.Combine(data, "telemetria", "pedidos")), "paths: the Options request goes to the effective folder");
        Write(beside.PrivateDirectory!, "atual.json", Atual());
        check(ServiceFiles.Probe(TelemetryEnvironment.For(beside), Now) is { State: ServiceState.Active } pr && pr.View!.Folder == beside.PrivateDirectory, "paths: the strip probes the same private folder");
        // The fallback takes ia.<client>.lock in the effective folder before every query.
        string lockFolder = Path.Combine(folder("p-lock"), "novo");
        int calls = 0;
        var ran = ServiceFallback.GuardedQuery(lockFolder, "claude", () => { calls++; return Task.FromResult(File.Exists(Path.Combine(lockFolder, "ia.claude.lock")) ? "query" : "no lock"); }, () => "busy").GetAwaiter().GetResult();
        check(ran == "query" && calls == 1 && Directory.Exists(lockFolder), "fallback: the query runs under the lock, and the folder is created so the lock exists before a first service");
        using (new FileStream(Path.Combine(lockFolder, "ia.claude.lock"), FileMode.OpenOrCreate, FileAccess.ReadWrite, FileShare.None))
        {
            var busy = ServiceFallback.GuardedQuery(lockFolder, "claude", () => { calls++; return Task.FromResult("query"); }, () => "busy").GetAwaiter().GetResult();
            var other = ServiceFallback.GuardedQuery(lockFolder, "codex", () => { calls++; return Task.FromResult("query"); }, () => "busy").GetAwaiter().GetResult();
            check(busy == "busy" && calls == 2 && other == "query", "fallback: a query the service holds is not doubled; another client is not blocked");
        }
        check(ServiceFallback.GuardedQuery(lockFolder, "claude", () => Task.FromResult("query"), () => "busy").GetAwaiter().GetResult() == "query", "fallback: the lock is released after the query");
        // Source checks: every caller uses the one resolution.
        string repoRoot = Path.GetFullPath(Path.Combine(FixturesFolder(), "..", ".."));
        string App(string file) => File.ReadAllText(Path.Combine(repoRoot, "windows", "app", file));
        string program = App("Program.cs"), barSource = App("BarWindow.cs"), settingsSource = App("SettingsWindow.cs");
        check(!program.Contains("TelemetryEnvironment.Current(") && !barSource.Contains("TelemetryEnvironment.Current(") && program.Contains("EffectiveDirectory()") && !program.Contains("Directory.Exists), \"claude\""), "app: --diagnose-claude locks the effective folder of its profile");
        check(!settingsSource.Contains("ServicePaths.Resolve(") && !barSource.Replace("servicePaths = ServicePaths.Resolve(preferencesPath);", "").Contains("ServicePaths.Resolve(") && barSource.Contains("new SettingsWindow(preferences, servicePaths,"), "app: the bar and the Options share one ServicePaths");
        check(!barSource.Contains(".pedido") && !settingsSource.Contains(".pedido") && !App("Settings\\ServicePage.cs").Contains(".pedido") && barSource.Contains("ServiceFiles.Request(servicePaths.EffectiveDirectory()") && File.ReadAllText(Path.Combine(repoRoot, "windows", "core", "ServiceStatus.cs")).Contains("ServiceFiles.Request(paths.EffectiveDirectory()"), "app: ServiceFiles.Request is the only writer of pedidos/");
        int migrate = barSource.IndexOf("ServiceBinding.MigrateIfNeeded(", StringComparison.Ordinal), show = barSource.IndexOf("if (preferences.Displays.BarEnabled) Show(); else Tick();", StringComparison.Ordinal);
        check(migrate > 0 && show > migrate, "app: the profile is handed to servico.json at startup, before the bar first reads anything");
        // Startup migration is idempotent and never overwrites a servico.json it cannot read.
        var mig = new ServicePaths(folder("p-mcfg"), folder("p-mtel")); File.WriteAllText(mig.ConfigFile, "{\"v\":1,");
        var prefs = new Preferences();
        check(ServiceBinding.MigrateIfNeeded(prefs, mig, home) is { Length: > 0 } && !prefs.ServiceMigrated && File.ReadAllText(mig.ConfigFile) == "{\"v\":1,", "migration: an unreadable servico.json is reported, kept, and the profile stays unmigrated for the next start");
        File.WriteAllText(mig.ConfigFile, "{\"v\":1,\"maquina_s\":7}");
        check(ServiceBinding.MigrateIfNeeded(prefs, mig, home) is null && prefs.ServiceMigrated && JsonNode.Parse(File.ReadAllText(mig.ConfigFile))!["maquina_s"]!.ToString() == "7", "migration: it succeeds once the file is fixed and keeps the service's keys");
        string migrated = File.ReadAllText(mig.ConfigFile);
        check(ServiceBinding.MigrateIfNeeded(prefs, mig, home) is null && File.ReadAllText(mig.ConfigFile) == migrated, "migration: a second start changes nothing");
        // Integrated GPU: the dedicated memory decides when reported; the name is the reserve (Arc is not dedicated by its name alone).
        check(DeviceId.IsIntegrated(GpuVendor.Intel, "Intel(R) Arc(TM) Graphics", 128) && DeviceId.IsIntegrated(GpuVendor.Intel, "Intel(R) Arc(TM) Graphics", null) && DeviceId.IsIntegrated(GpuVendor.Intel, "Intel(R) Arc(TM) 140V GPU (16GB)", null),
            "integrated: the Core Ultra iGPU named 'Arc' is integrated");
        check(!DeviceId.IsIntegrated(GpuVendor.Intel, "Intel(R) Arc(TM) A770 Graphics", 16384) && !DeviceId.IsIntegrated(GpuVendor.Intel, "Intel(R) Arc(TM) A770 Graphics", null) && !DeviceId.IsIntegrated(GpuVendor.Intel, "Intel(R) Arc(TM) A310 Graphics", 4096) &&
            !DeviceId.IsIntegrated(GpuVendor.Intel, "Intel(R) Arc(TM) Graphics", 8192) && !DeviceId.IsIntegrated(GpuVendor.Amd, "AMD Radeon(TM) Graphics", 8192), "integrated: more than 4 GiB of dedicated memory is a discrete card, and an Arc model name is the reserve");
    }

    // ---- R4c: the one-time migration of the GPU ids ---------------------------------------------------------------------------------
    const string LhmNvidia = "gpu:/gpu-nvidia/0";
    const string LhmIntel = "gpu:/gpu-intel-integrated/%5C%5C%3F%5CPCI%23VEN_8086%26DEV_7D67%26SUBSYS_0CE11028%26REV_06%233%2611583659%260%2610%23%7B1ca05180-a699-450a-9a0c-de4fbe3ddd89%7D";
    static ServiceGpu Gpu(string id, string name, string pci, double vramMb) { var vendor = DeviceId.VendorOf(pci, name); return new(id, name, pci, vendor, DeviceId.IsIntegrated(vendor, name, vramMb), vramMb); }
    static readonly ServiceGpu IntelGpu = Gpu("gpu:0", "Intel(R) Graphics", "8086:7d67@00:02.0", 2048), NvidiaGpu = Gpu("gpu:1", "NVIDIA GeForce RTX 5090", "10de:2b85@01:00.0", 32768);

    // A profile shaped like a real one saved before the service: LibreHardwareMonitor ids for an NVIDIA GPU and a disabled Intel iGPU,
    // a disk, labels the person changed, a custom layout and three slots that hold them. Synthetic: no account, path or e-mail of a machine.
    static Preferences LegacyProfile()
    {
        var p = new Preferences();
        p.Indicators = [new("cpu", "CPU"), new(LhmNvidia, "Minha GPU", true, false), new(LhmIntel, "GPU integrada", false), new("disk:0", "SSD"), new("memory", "RAM"),
            new("claude", "Claude"), new("codex", "Codex"), new("kiro", "Kiro"), new("copilot", "Copilot", false), new("antigravity", "Antigravity"),
            new("cursor", "Cursor", false), new("grok", "Grok", false), new("opencode", "OpenCode Go", false), new("glm", "GLM", false)];
        p.Displays.WidgetPlacements = [new("cpu", 0, 0), new(LhmNvidia, 0, 1), new("memory", 0, 2), new("disk:0", 0, 3), new("claude", 1, 0), new("codex", 1, 1)];
        p.Displays.WidgetSlots =
        [
            new() { Id = "1", Name = "Principal", Rows = 2, AutoAdd = "all", Items = [new("cpu", 0, 0), new(LhmNvidia, 0, 1), new("memory", 0, 2), new("disk:0", 0, 3), new("claude", 1, 0), new("codex", 1, 1)] },
            new() { Id = "2", Name = "Hardware", Rows = 1, AutoAdd = "hardware", Items = [new("cpu", 0, 0), new(LhmNvidia, 0, 1), new(LhmIntel, 0, 2), new("memory", 0, 3)] },
            new() { Id = "3", Name = "IA", Rows = 1, AutoAdd = "ai", Items = [new("claude", 0, 0), new("codex", 0, 1)] }
        ];
        p.Displays.WidgetKnownIds = [.. p.Indicators.Select(x => x.Id)];
        p.Displays.Normalize();
        return p;
    }
    static string Snapshot(Preferences p) => JsonSerializer.Serialize(p);
    static string[] Ids(WidgetSlot slot) => slot.Items.OrderBy(x => x.Row).ThenBy(x => x.Order).Select(x => x.Id).ToArray();
    static IEnumerable<Reading> ServiceReadings(params ServiceGpu[] gpus) => gpus.Select(g => new Reading(g.Id, g.Name ?? "GPU", Now, 5, Vendor: g.Vendor, Integrated: g.Integrated)).Append(new Reading("disk:0", "SSD", Now, 3, FreeBytes: 140UL << 30));

    static void Migration(Func<string, string> folder, Action<bool, string> check)
    {
        var p = LegacyProfile();
        bool changed = DeviceIdMigration.Apply(p, [IntelGpu, NvidiaGpu]);
        var ids = p.Indicators.Select(x => x.Id).ToArray();
        check(changed && ids.SequenceEqual(["cpu", "gpu:1", "gpu:0", "disk:0", "memory", "claude", "codex", "kiro", "copilot", "antigravity", "cursor", "grok", "opencode", "glm"]), "migration: each GPU indicator takes its gpu:<n> and keeps its place in the list (iGPU by device 7d67, NVIDIA by vendor)");
        check(p.Indicators[1] is { Label: "Minha GPU", Enabled: true, ShowTemperature: false } && p.Indicators[2] is { Label: "GPU integrada", Enabled: false }, "migration: label, visibility and flags of each indicator are kept");
        check(Ids(p.Displays.WidgetSlots![0]).SequenceEqual(["cpu", "gpu:1", "memory", "disk:0", "claude", "codex"]) && Ids(p.Displays.WidgetSlots![1]).SequenceEqual(["cpu", "gpu:1", "gpu:0", "memory"]) &&
            p.Displays.WidgetSlots![0].Items.Single(x => x.Id == "gpu:1") is { Row: 0, Order: 1 } && p.Displays.WidgetSlots![1].Items.Single(x => x.Id == "gpu:0") is { Row: 0, Order: 2 }, "migration: every slot keeps the GPU at the same row and position");
        check(p.Displays.WidgetPlacements.Any(x => x.Id == "gpu:1" && x.Row == 0 && x.Order == 1) && p.Displays.WidgetKnownIds.Contains("gpu:0") && p.Displays.WidgetKnownIds.Contains("gpu:1") && !p.Displays.WidgetKnownIds.Any(x => x.Contains('/')) && !p.Displays.WidgetPlacements.Any(x => x.Id.Contains('/')), "migration: the legacy placements and the known ids follow, so AutoAdd never sees a new GPU");
        check(p.DevicePci["gpu:0"] == "8086:7d67@00:02.0" && p.DevicePci["gpu:1"] == "10de:2b85@01:00.0" && p.GpuAliases[LhmNvidia] == "gpu:1" && p.GpuAliases[LhmIntel] == "gpu:0", "migration: the PCI address and the old id are stored for a later reorder and for the old collector");
        string before = Snapshot(p);
        check(!DeviceIdMigration.Apply(p, [IntelGpu, NvidiaGpu]) && Snapshot(p) == before, "migration: it is idempotent");
        check(!p.Discover(ServiceReadings(IntelGpu, NvidiaGpu)) && Snapshot(p) == before, "migration: the service's devices are not new after it (no duplicate indicator, no AutoAdd)");
        // Save and load: the stored identity survives the file, and an older profile without the new fields still loads.
        string dir = folder("mig-file"); string file = Path.Combine(dir, "indicators.json");
        p.Save(file);
        var loaded = Preferences.Load(file);
        check(Snapshot(loaded) == Snapshot(p) && loaded.DevicePci.Count == 2 && loaded.GpuAliases.Count == 2, "migration: the migrated profile round-trips through indicators.json");
        var oldJson = JsonNode.Parse(File.ReadAllText(file))!; oldJson.AsObject().Remove("DevicePci"); oldJson.AsObject().Remove("GpuAliases"); File.WriteAllText(file, oldJson.ToJsonString());
        check(Preferences.Load(file) is { DevicePci.Count: 0, GpuAliases.Count: 0 }, "migration: a profile saved without the new fields loads with empty maps");
        // The old collector, when the service stops: its LibreHardwareMonitor ids go through the aliases, so the profile does not change.
        var fallback = new[] { new Reading(LhmNvidia, "NVIDIA GeForce RTX 5090", Now, 5, Vendor: GpuVendor.Nvidia), new Reading(LhmIntel, "Intel(R) Graphics", Now, 2, Vendor: GpuVendor.Intel), new Reading("disk:0", "SSD", Now, 3) }
            .Select(r => Preferences.IsDevice(r.Id) ? r with { Id = p.CanonicalId(r.Id) } : r).ToArray();
        check(fallback.Select(r => r.Id).SequenceEqual(["gpu:1", "gpu:0", "disk:0"]) && !p.Discover(fallback) && Snapshot(p) == before, "migration: migrate, fall back to the old collector, the profile stays equal (no duplicate GPU)");
        // Without the alias (never migrated), the old collector still names a GPU as before and the profile loses nothing.
        var unmigrated = LegacyProfile(); string untouched = Snapshot(unmigrated);
        check(!unmigrated.Discover([new Reading(LhmNvidia, "NVIDIA GeForce RTX 5090", Now, 5), new Reading("disk:0", "SSD", Now, 3)]) && Snapshot(unmigrated) == untouched && unmigrated.CanonicalId(LhmNvidia) == LhmNvidia, "migration: before the migration the old collector keeps the profile as it was");
        // The new Discover decides 'integrada' by what the service says, and by the id text only for the old collector.
        var fresh = new Preferences { Indicators = Preferences.Defaults() };
        fresh.EnsureWidgetSlots();
        check(fresh.Discover([new Reading("gpu:/gpu-intel-integrated/x", "Intel(R) Graphics", Now, 1)]) && fresh.Indicators.Single(x => x.Id.StartsWith("gpu:")) is { Label: "GPU integrada" }, "migration: the old collector's integrated GPU is still named by the identifier");

        // Reorder: a third GPU appears with the lowest address, so gpu:0 is taken by it and both known GPUs move up; each is found by its stored address.
        ServiceGpu[] added3 = [Gpu("gpu:0", "AMD Radeon RX 7900 XTX", "1002:744c@00:01.0", 24576), Gpu("gpu:1", IntelGpu.Name!, IntelGpu.Pci!, 2048), Gpu("gpu:2", NvidiaGpu.Name!, NvidiaGpu.Pci!, 32768)];
        var reorder = LegacyProfile(); DeviceIdMigration.Apply(reorder, [IntelGpu, NvidiaGpu]);
        check(DeviceIdMigration.Apply(reorder, added3), "migration: a reorder is detected by the stored PCI address");
        check(reorder.Indicators.Select(x => x.Id).Take(4).SequenceEqual(["cpu", "gpu:2", "gpu:1", "disk:0"]) && reorder.Indicators[1] is { Label: "Minha GPU", Enabled: true } && reorder.Indicators[2] is { Label: "GPU integrada", Enabled: false } &&
            Ids(reorder.Displays.WidgetSlots![1]).SequenceEqual(["cpu", "gpu:2", "gpu:1", "memory"]) && reorder.GpuAliases[LhmNvidia] == "gpu:2" && reorder.GpuAliases[LhmIntel] == "gpu:1" && reorder.DevicePci["gpu:2"] == "10de:2b85@01:00.0" && reorder.DevicePci["gpu:0"] == "1002:744c@00:01.0",
            "migration: ids that shift (gpu:1 to gpu:2, gpu:0 to gpu:1) keep each GPU's label, visibility, slot place and alias");
        check(reorder.Discover(ServiceReadings(added3)) && reorder.Indicators.Count(x => x.Id.StartsWith("gpu:")) == 3 && reorder.Indicators.Single(x => x.Id == "gpu:0") is { Label: "GPU" }, "migration: only the new GPU is a new indicator");
        // The same addresses read in the other order (a driver that numbers differently) swap the ids in one pass.
        var swapProfile = LegacyProfile(); DeviceIdMigration.Apply(swapProfile, [IntelGpu, NvidiaGpu]);
        ServiceGpu[] flipped = [Gpu("gpu:0", NvidiaGpu.Name!, NvidiaGpu.Pci!, 32768), Gpu("gpu:1", IntelGpu.Name!, IntelGpu.Pci!, 2048)];
        DeviceIdMigration.Apply(swapProfile, flipped);
        check(swapProfile.Indicators.Select(x => x.Id).Take(4).SequenceEqual(["cpu", "gpu:0", "gpu:1", "disk:0"]) && swapProfile.Indicators[1].Label == "Minha GPU" && Ids(swapProfile.Displays.WidgetSlots![1]).SequenceEqual(["cpu", "gpu:0", "gpu:1", "memory"]), "migration: two ids that trade places are renamed together, not one over the other");
        // The iGPU disappears (BIOS): the NVIDIA GPU becomes gpu:0, the absent iGPU is parked under its address and comes back with it.
        var gone = LegacyProfile(); DeviceIdMigration.Apply(gone, [IntelGpu, NvidiaGpu]);
        var alone = Gpu("gpu:0", "NVIDIA GeForce RTX 5090", "10de:2b85@01:00.0", 32768);
        DeviceIdMigration.Apply(gone, [alone]);
        check(gone.Indicators.Select(x => x.Id).Take(4).SequenceEqual(["cpu", "gpu:0", "gpu:8086-7d67-00-02-0", "disk:0"]) && gone.Indicators[1].Label == "Minha GPU" && gone.Indicators[2] is { Label: "GPU integrada", Enabled: false } && Ids(gone.Displays.WidgetSlots![1]).SequenceEqual(["cpu", "gpu:0", "gpu:8086-7d67-00-02-0", "memory"]), "migration: a GPU that left is parked under its address; the other keeps its label and slots");
        check(!gone.Discover(ServiceReadings(alone)) && gone.Indicators.Count(x => x.Id.StartsWith("gpu:")) == 2, "migration: the absent GPU stays in the profile and no duplicate is added");
        DeviceIdMigration.Apply(gone, [IntelGpu, NvidiaGpu]);
        check(gone.Indicators.Select(x => x.Id).Take(4).SequenceEqual(["cpu", "gpu:1", "gpu:0", "disk:0"]) && gone.Indicators[1].Label == "Minha GPU" && gone.Indicators[2].Label == "GPU integrada" && Ids(gone.Displays.WidgetSlots![1]).SequenceEqual(["cpu", "gpu:1", "gpu:0", "memory"]), "migration: the GPU that returns is matched back by its address");

        // A gpu:1 created by the service before any migration ran (a profile that met the service first): the legacy indicator wins and the duplicate goes.
        var both = LegacyProfile();
        both.Indicators.Insert(3, new("gpu:1", "GPU 2")); both.Displays.WidgetSlots![2].Items.Add(new("gpu:1", 0, 2)); both.Displays.WidgetKnownIds.Add("gpu:1"); both.Displays.Normalize();
        DeviceIdMigration.Apply(both, [IntelGpu, NvidiaGpu]);
        check(both.Indicators.Count(x => x.Id.StartsWith("gpu:")) == 2 && both.Indicators.Any(x => x.Id == "gpu:1" && x.Label == "Minha GPU") && !both.Indicators.Any(x => x.Label == "GPU 2") && Ids(both.Displays.WidgetSlots![2]).SequenceEqual(["claude", "codex"]), "migration: a duplicate gpu:<n> made by the service earlier is dropped, with its slot entries");
        // Two NVIDIA GPUs, matched by order inside the manufacturer.
        var two = new Preferences { Indicators = [new("cpu", "CPU"), new("gpu:/gpu-nvidia/1", "GPU B"), new("gpu:/gpu-nvidia/0", "GPU A"), new("memory", "RAM")] };
        two.EnsureWidgetSlots();
        DeviceIdMigration.Apply(two, [Gpu("gpu:0", "NVIDIA A", "10de:2204@01:00.0", 24576), Gpu("gpu:1", "NVIDIA B", "10de:2204@02:00.0", 24576)]);
        check(two.Indicators.Single(x => x.Label == "GPU A").Id == "gpu:0" && two.Indicators.Single(x => x.Label == "GPU B").Id == "gpu:1", "migration: two GPUs of one manufacturer are matched by their old ordinal");
        // Nothing to match: no GPU in the file, or a legacy GPU of a manufacturer the file does not have, changes nothing.
        var kept = LegacyProfile(); string keptBefore = Snapshot(kept);
        check(!DeviceIdMigration.Apply(kept, []) && Snapshot(kept) == keptBefore, "migration: a file without GPUs changes nothing");
        var amd = new Preferences { Indicators = [new("cpu", "CPU"), new("gpu:/gpu-amd/0", "GPU AMD", true), new("memory", "RAM")] };
        amd.EnsureWidgetSlots();
        DeviceIdMigration.Apply(amd, [NvidiaGpu]);
        check(amd.Indicators.Any(x => x.Id == "gpu:/gpu-amd/0" && x.Label == "GPU AMD") && amd.Indicators.Count(x => x.Id.StartsWith("gpu:")) == 1 && amd.DevicePci["gpu:1"] == "10de:2b85@01:00.0", "migration: an unmatched legacy GPU stays, never lost (it can match when its hardware appears)");
        // Disks: the id is the physical drive number in both producers, so a profile with disk:0 keeps it.
        var disks = LegacyProfile(); DeviceIdMigration.Apply(disks, [IntelGpu, NvidiaGpu]);
        check(disks.Indicators.Any(x => x.Id == "disk:0" && x.Label == "SSD") && Ids(disks.Displays.WidgetSlots![0]).Contains("disk:0"), "migration: the disk id disk:<n> is the same in both producers and is kept");
        // The old collector ran while the service was away: gpu:/gpu-nvidia/0 became a second, enabled indicator next to the migrated gpu:0.
        var dup = LegacyProfile(); DeviceIdMigration.Apply(dup, [IntelGpu, NvidiaGpu]); dup.GpuAliases.Clear();
        dup.Indicators.Add(new(LhmNvidia, "GPU 2")); dup.Displays.WidgetSlots![0].Items.Add(new(LhmNvidia, 2, 0)); dup.Displays.WidgetKnownIds.Add(LhmNvidia); dup.Displays.Normalize();
        bool dupChanged = DeviceIdMigration.Apply(dup, [IntelGpu, NvidiaGpu]);
        check(dupChanged && dup.Indicators.Count(x => x.Id.StartsWith("gpu:")) == 2 && !dup.Indicators.Any(x => x.Id == LhmNvidia) && dup.GpuAliases[LhmNvidia] == "gpu:1" && !dup.Displays.WidgetSlots![0].Items.Any(x => x.Id == LhmNvidia) && !dup.Displays.WidgetKnownIds.Contains(LhmNvidia),
            "migration: an old id the collector re-created while the service was away is the same GPU: the alias is learned and the duplicate leaves the profile and the slots");
        check(!DeviceIdMigration.Apply(dup, [IntelGpu, NvidiaGpu]) && !dup.Discover(fallbackReadings(dup)), "migration: after that the old collector's reading maps to one indicator");
        // Two old NVIDIA ids and one NVIDIA GPU in the file: only the first pairs; the other stays (its hardware may return).
        var oneOfTwo = LegacyProfile(); DeviceIdMigration.Apply(oneOfTwo, [IntelGpu, NvidiaGpu]); oneOfTwo.GpuAliases.Clear();
        oneOfTwo.Indicators.Add(new("gpu:/gpu-nvidia/0", "GPU velha")); oneOfTwo.Indicators.Add(new("gpu:/gpu-nvidia/1", "GPU outra"));
        DeviceIdMigration.Apply(oneOfTwo, [IntelGpu, NvidiaGpu]);
        check(!oneOfTwo.Indicators.Any(x => x.Id == "gpu:/gpu-nvidia/0") && oneOfTwo.Indicators.Any(x => x.Id == "gpu:/gpu-nvidia/1" && x.Label == "GPU outra"), "migration: with two old ids for one GPU only one is a duplicate; the other is kept");
        // Two old NVIDIA ids, one NVIDIA GPU in the file and no stored address: Phase B pairs the first; the second is not a duplicate of it and waits for its hardware.
        var noAddress = LegacyProfile(); noAddress.Indicators.Add(new("gpu:/gpu-nvidia/1", "Segunda"));
        DeviceIdMigration.Apply(noAddress, [IntelGpu, NvidiaGpu]);
        check(noAddress.Indicators.Any(x => x.Id == "gpu:/gpu-nvidia/1" && x.Label == "Segunda") && noAddress.Indicators.Any(x => x.Id == "gpu:1" && x.Label == "Minha GPU"), "migration: an old id that waits for its hardware is never merged into a GPU that Phase B just paired");
        // A profile with a hostile or oversized identity map loads clean.
        var hostile = new Preferences(); hostile.DevicePci = new() { ["gpu:0"] = "not a pci", ["gpu:1"] = "10de:2b85@01:00.0" }; hostile.GpuAliases = new() { ["x"] = "cpu", ["gpu:/y"] = "gpu:0" };
        string hostileFile = Path.Combine(folder("mig-bad"), "indicators.json"); hostile.Save(hostileFile);
        check(Preferences.Load(hostileFile) is { } h && h.DevicePci.Count == 1 && h.GpuAliases.Count == 1, "migration: an invalid address or alias in the profile is dropped on load");
    }

    static Reading[] fallbackReadings(Preferences p) => [new Reading(p.CanonicalId(LhmNvidia), "NVIDIA GeForce RTX 5090", Now, 5, Vendor: GpuVendor.Nvidia)];

    static void Devices(Action<bool, string> check)
    {
        byte[] Extents(uint count, uint disk, long length)
        {
            var b = new byte[8 + 24 * (int)Math.Max(count, 1)];
            BitConverter.GetBytes(count).CopyTo(b, 0); BitConverter.GetBytes(disk).CopyTo(b, 8); BitConverter.GetBytes(length).CopyTo(b, 24);
            return b;
        }
        check(VolumeExtents.Disk(Extents(1, 2, 1_000_187_363_328), 32) == 2, "extents: one extent with length is a disk volume");
        check(VolumeExtents.Disk(Extents(1, 0, 0), 32) is null, "extents: zero length (virtual drive) is refused");
        check(VolumeExtents.Disk(Extents(1, 0, -1), 32) is null, "extents: negative length is refused");
        check(VolumeExtents.Disk(Extents(2, 0, 100), 56) is null, "extents: two extents are ambiguous");
        check(VolumeExtents.Disk(Extents(1, 0, 100), 31) is null && VolumeExtents.Disk(new byte[8], 32) is null, "extents: short answer is refused");
        var p = new Preferences();
        var disk = new Reading("disk:0", "SSD", Now, 3, FreeBytes: 500UL << 30);
        check(Presentation.FreeSpace(disk) == 500UL << 30 && Presentation.FreeSpace(new Reading("disk:0", "SSD", Now, UsedBytes: 100, TotalBytes: 150)) == 50 && Presentation.FreeSpace(new Reading("disk:0", "SSD", Now)) is null, "devices: free space from the file, or capacity minus use, or absent");
        check(Presentation.Metric(disk, new IndicatorPreference("disk:0", "SSD"), p).Contains("500 GB livre"), "devices: the strip text shows a disk's free space");
    }
}
