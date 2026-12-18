using System.IO.Compression;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using NexoBar.Setup.Core;

string baseDir = Path.GetFullPath(args[0]);
bool realTask = args.Contains("--tarefa-real"); string? nucleoDir = args.SkipWhile(a => a != "--nucleo").Skip(1).FirstOrDefault();
Directory.CreateDirectory(baseDir);
int checks = 0;
void Check(bool pass, string name) { if (!pass) throw new Exception(name); checks++; Console.WriteLine("PASS " + name); }
void Throws(Action action, string name) { try { action(); } catch (Exception e) when (e is IOException or InvalidDataException or OperationCanceledException) { Check(true, name); return; } throw new Exception("Expected rejection: " + name); }
async Task Reject(Func<Task> action, string name) { try { await action(); } catch (Exception e) when (e is IOException or InvalidDataException or OperationCanceledException) { Check(true, name); return; } throw new Exception("Expected rejection: " + name); }
byte[] bytes = Encoding.UTF8.GetBytes("isolated synthetic app"), msix = Encoding.UTF8.GetBytes("synthetic MSIX: never deployed");
byte[] cliBytes = Encoding.UTF8.GetBytes("synthetic nexobar.exe"), serviceBytes = Encoding.UTF8.GetBytes("synthetic nexobar-telemetria.exe");
var manifest = new InstallManifest(1, "0.7.5", "x64", "NexoBar.Widget", "CN=NexoBar", "0.7.5.0",
    [new("app/NexoBar.exe", bytes.Length, InstallManifest.Hash(bytes)), new("app/nucleo/nexobar.exe", cliBytes.Length, InstallManifest.Hash(cliBytes)),
     new("app/nucleo/nexobar-telemetria.exe", serviceBytes.Length, InstallManifest.Hash(serviceBytes)), new("companion/NexoBar.Widget.msix", msix.Length, InstallManifest.Hash(msix))]);
byte[] Archive(IEnumerable<(string, byte[], int)>? entries = null)
{
    using var stream = new MemoryStream();
    using (var zip = new ZipArchive(stream, ZipArchiveMode.Create, true))
        foreach (var (name, data, attributes) in entries ?? new[] { ("app/NexoBar.exe", bytes, 0), ("app/nucleo/nexobar.exe", cliBytes, 0), ("app/nucleo/nexobar-telemetria.exe", serviceBytes, 0), ("companion/NexoBar.Widget.msix", msix, 0) })
        { var entry = zip.CreateEntry(name); entry.ExternalAttributes = attributes; using var target = entry.Open(); target.Write(data); }
    return stream.ToArray();
}
byte[] archive = Archive();
string manifestHash = InstallManifest.Hash(JsonSerializer.SerializeToUtf8Bytes(manifest));
var scenarios = new List<(string Name, FakeServices Fake)>();
(InstallTransaction, InstallEnvironment, FakeServices) Scenario(string name)
{
    string dir = Path.Combine(baseDir, name + "-" + Guid.NewGuid().ToString("N"));
    var fake = new FakeServices(); scenarios.Add((name, fake)); var environment = new InstallEnvironment(Path.Combine(dir, "programs"), Path.Combine(dir, "prefs", "indicators.json"),
        Path.Combine(dir, "menu", "NexoBar.lnk"), Path.Combine(dir, "startup", "NexoBar.lnk"), fake);
    return (new(environment, manifest, manifestHash), environment, fake);
}
Task<InstallResult> Run(InstallTransaction t, InstallOptions? options = null, byte[]? observed = null, CancellationToken token = default) =>
    t.ExecuteAsync(() => new MemoryStream(archive), options ?? new(), observed, token);

manifest.Validate(); Check(true, "valid manifest");
Throws(() => (manifest with { Files = manifest.Files.Where(f => f.Path != "app/nucleo/nexobar-telemetria.exe").ToList() }).Validate(), "manifest requires the service executable");
Throws(() => (manifest with { Files = manifest.Files.Where(f => f.Path != "app/nucleo/nexobar.exe").ToList() }).Validate(), "manifest requires the CLI executable");
foreach (string path in new[] { "../evil", "/absolute", "C:/evil", "app/foo:stream", "app/../evil", "app\\evil", "app/NUL.txt", "app/foo.", "app/a//b" })
    Throws(() => SafePaths.ValidateRelative(path), "unsafe path " + path);
Throws(() => (manifest with { Files = [.. manifest.Files, manifest.Files[0] with { Path = "app/nexobar.exe" }] }).Validate(), "manifest duplicate case");
Throws(() => (manifest with { SchemaVersion = 9 }).Validate(), "future manifest");
Throws(() => (manifest with { Version = "0.5.0", CompanionVersion = "0.5.0.0" }).Validate(), "previous release payload rejected");
Throws(() => (manifest with { CompanionVersion = "0.5.0.0" }).Validate(), "previous companion payload rejected");
foreach (var (label, entries) in new[] {
    ("hash", new[] { ("app/NexoBar.exe", new byte[bytes.Length], 0), ("app/nucleo/nexobar.exe", cliBytes, 0), ("app/nucleo/nexobar-telemetria.exe", serviceBytes, 0), ("companion/NexoBar.Widget.msix", msix, 0) }),
    ("zip slip", new[] { ("../evil", bytes, 0) }),
    ("ADS", new[] { ("app/a:ads", bytes, 0) }),
    ("symlink", new[] { ("app/NexoBar.exe", bytes, 0xA000 << 16) }),
    ("reparse", new[] { ("app/NexoBar.exe", bytes, (int)FileAttributes.ReparsePoint) }),
    ("duplicate", new[] { ("app/NexoBar.exe", bytes, 0), ("app/nexobar.exe", bytes, 0) }),
    ("missing", new[] { ("app/NexoBar.exe", bytes, 0) }),
    ("unlisted", new[] { ("other", bytes, 0) }) })
    Throws(() => { string dir = Path.Combine(baseDir, "extract-" + Guid.NewGuid().ToString("N")); Directory.CreateDirectory(dir); using var input = new MemoryStream(Archive(entries)); manifest.ExtractVerified(input, dir, default); }, "ZIP " + label);

var (fresh, env, fake) = Scenario("fresh");
Check(fresh.Plan().Kind == InstallKind.New, "new plan");
var first = await Run(fresh);
Check(first.AppInstalled && first.Complete && File.Exists(first.Executable), "fresh transaction");
Check(!Directory.Exists(Path.GetDirectoryName(env.StartupShortcut)), "autostart untouched zero writes");
var prefs = JsonNode.Parse(File.ReadAllBytes(env.Preferences))!;
Check(prefs["Indicators"]!.AsArray().Where(i => i!["Id"]!.GetValue<string>() is not ("cpu" or "memory" or "claude" or "codex" or "kiro" or "antigravity")).All(i => !i!["Enabled"]!.GetValue<bool>()) &&
    prefs["Indicators"]!.AsArray().Where(i => i!["Id"]!.GetValue<string>() is "claude" or "codex" or "kiro" or "antigravity").All(i => i!["Enabled"]!.GetValue<bool>()), "fresh install enables the factory indicator set");
Check(prefs["Displays"]!["BarEnabled"]!.GetValue<bool>() && !prefs["Displays"]!["TrayEnabled"]!.GetValue<bool>() && !prefs["Displays"]!["WidgetEnabled"]!.GetValue<bool>(), "fresh hardware presentation defaults");
Check(fresh.Plan().Kind == InstallKind.Reuse, "same version reuse");
byte[] stateBefore = File.ReadAllBytes(env.StatePath), menuBefore = File.ReadAllBytes(env.StartMenuShortcut);
string hashBefore = InstallManifest.HashFile(first.Executable); DateTime modified = File.GetLastWriteTimeUtc(first.Executable);
await Run(fresh, observed: File.ReadAllBytes(env.Preferences));
Check(InstallManifest.HashFile(first.Executable) == hashBefore && File.GetLastWriteTimeUtc(first.Executable) == modified, "idempotent no app copy");
Check(File.ReadAllBytes(env.StatePath).SequenceEqual(stateBefore) && File.ReadAllBytes(env.StartMenuShortcut).SequenceEqual(menuBefore), "idempotent shortcut and receipt bytes");
File.WriteAllBytes(first.Executable, "corrupt"u8.ToArray());
Check(fresh.Plan().Kind == InstallKind.Replace, "modified same version is replaced");
await Run(fresh, observed: File.ReadAllBytes(env.Preferences));
Check(InstallManifest.HashFile(first.Executable) == hashBefore && fresh.Plan().Kind == InstallKind.Reuse && !Directory.EnumerateDirectories(env.Root, ".replaced-*").Any(), "corrupt same version overwritten without leftovers");

string lockedFile = Path.Combine(baseDir, "locked.bin"); File.WriteAllText(lockedFile, "x");
using (var holder = new FileStream(lockedFile, FileMode.Open, FileAccess.Read, FileShare.None))
{
    var holders = FileLocks.Holders([lockedFile]);
    Check(holders.Any(h => h.ProcessId == Environment.ProcessId), "restart manager identifies the holding process");
    try { AtomicFiles.Retry(() => File.Delete(lockedFile), lockedFile); Check(false, "third-party holder is not killed"); }
    catch (IOException e) { Check(e.Message.Contains("Arquivo em uso por") && e.Message.Contains("PID " + Environment.ProcessId) && File.Exists(lockedFile), "third-party holder named in the error, not killed"); }
}
var (newer, newerEnv, _) = Scenario("newer"); Directory.CreateDirectory(newerEnv.Root);
File.WriteAllText(newerEnv.StatePath, JsonSerializer.Serialize(new InstallState("NexoBar", "0.8.0", "unused", "unused")));
Check(newer.Plan().Kind == InstallKind.RefuseDowngrade, "newer installed no downgrade");
await Reject(() => Run(newer), "downgrade transaction rejected");
var (upgrade, upgradeEnv, _) = Scenario("upgrade"); Directory.CreateDirectory(Path.Combine(upgradeEnv.Root, "versions", "0.6.0"));
File.WriteAllText(Path.Combine(upgradeEnv.Root, "versions", "0.6.0", "previous.txt"), "keep");
File.WriteAllText(upgradeEnv.StatePath, JsonSerializer.Serialize(new InstallState("NexoBar", "0.6.0", "unused", "unused")));
Check(upgrade.Plan().Kind == InstallKind.Upgrade, "upgrade plan"); await Run(upgrade);
Check(Directory.Exists(Path.Combine(upgradeEnv.Root, "versions", "0.6.0")), "previous version kept after commit (plan 5.3: 14 days)");
Check(File.Exists(Path.Combine(upgradeEnv.Root, "versions", "0.7.5", "NexoBar.exe")) &&
    JsonSerializer.Deserialize<InstallState>(File.ReadAllBytes(upgradeEnv.StatePath))!.Version == "0.7.5", "upgrade 0.6.0 to 0.7.5 writes new receipt and target");
var (collision, collisionEnv, _) = Scenario("collision"); Directory.CreateDirectory(Path.Combine(collisionEnv.Root, "versions", "0.7.5"));
Check(collision.Plan().Kind == InstallKind.Replace, "leftover target folder is replaced");
File.WriteAllText(collisionEnv.StatePath, JsonSerializer.Serialize(new InstallState("NexoBar", "0.6.0", "unused", "old-manifest")));
Check(collision.Plan().Kind == InstallKind.Replace, "existing 0.7.5 folder from another build is replaced");
await Run(collision); Check(File.Exists(Path.Combine(collisionEnv.Root, "versions", "0.7.5", "NexoBar.exe")), "replace installs fresh payload");
File.WriteAllText(collisionEnv.StatePath, JsonSerializer.Serialize(new InstallState("Other", "1.0", "unused", "x")));
Check(collision.Plan().Kind == InstallKind.UnknownCollision, "foreign receipt still refused");
var (active, _, activeFake) = Scenario("active"); activeFake.Running = true; await Reject(() => Run(active), "running app no kill");
var (cancel, cancelEnv, _) = Scenario("cancel"); using var cts = new CancellationTokenSource(); cts.Cancel();
await Reject(() => Run(cancel, token: cts.Token), "cancel before commit"); Check(!File.Exists(cancelEnv.StatePath), "cancel leaves no receipt");

byte[] original = Encoding.UTF8.GetBytes("{\"SchemaVersion\":1,\"Indicators\":[{\"Id\":\"claude\",\"Label\":\"Mine\",\"Enabled\":true}],\"ClaudeWorkingDirectory\":\"C:/kept\",\"Unknown\":{\"keep\":42},\"Displays\":{\"WidgetWidth\":579,\"Unknown\":\"keep\",\"WidgetPlacements\":[{\"Id\":\"cpu\",\"Row\":1,\"Order\":2}]}}");
var patched = PreferencesPatch.Prepare(original, new(TrayEnabled: true)); var node = JsonNode.Parse(patched.After!)!;
Check(node["Unknown"]!["keep"]!.GetValue<int>() == 42 && node["Displays"]!["WidgetWidth"]!.GetValue<int>() == 579 && node["ClaudeWorkingDirectory"]!.GetValue<string>() == "C:/kept" && node["Indicators"]![0]!["Label"]!.GetValue<string>() == "Mine", "unknown prefs and folders preserved");
Check(node["Displays"]!["WidgetPlacements"]!.ToJsonString() == JsonNode.Parse(original)!["Displays"]!["WidgetPlacements"]!.ToJsonString(), "placements preserved");
foreach (var invalid in new[] { "{oops", "{\"SchemaVersion\":2,\"Indicators\":[]}", "{\"SchemaVersion\":1,\"Indicators\":[],\"Displays\":9}" })
{ var input = Encoding.UTF8.GetBytes(invalid); var p = PreferencesPatch.Prepare(input, new(true)); Check(p.After is null && p.Before!.SequenceEqual(input) && p.Warning is not null, "corrupt/future preferences untouched"); }
var (race, raceEnv, _) = Scenario("race"); Directory.CreateDirectory(Path.GetDirectoryName(raceEnv.Preferences)!); File.WriteAllBytes(raceEnv.Preferences, original);
File.AppendAllText(raceEnv.Preferences, " "); await Reject(() => Run(race, new(true), original), "preferences race rejected");
Check(!File.Exists(raceEnv.StatePath), "race before app commit");
Throws(() => PreferencesPatch.Write(raceEnv.Preferences, patched), "atomic preference patch race rejected");
Check(File.ReadAllBytes(raceEnv.Preferences).SequenceEqual([.. original, (byte)' ']), "concurrent preferences bytes preserved");

foreach (var (name, outcome) in new[] { ("Store missing", new ComponentResult(false, "Store absent")), ("Store failed", new ComponentResult(false, "Store error")),
    ("certificate no consent", new ComponentResult(false, "trust declined")), ("certificate untrusted", new ComponentResult(false, "untrusted")),
    ("companion in use", new ComponentResult(false, "close host")), ("Store present companion equal", new ComponentResult(true, "reuse")),
    ("companion upgrade", new ComponentResult(true, "updated")), ("certificate trusted", new ComponentResult(true, "trusted")) })
{
    var (t, e, f) = Scenario(name); f.Result = outcome; var result = await Run(t, new(WidgetEnabled: true));
    Check(result.AppInstalled && result.Complete == outcome.Success && f.WidgetCalls == 1 && File.Exists(e.StatePath), "simulated " + name);
    Check(File.Exists(result.Executable), "partial preserves app " + name);
}
var (partial, partialEnv, partialFake) = Scenario("cancel-component"); partialFake.ThrowWidget = true;
var partialResult = await Run(partial, new(WidgetEnabled: true)); Check(partialResult.AppInstalled && !partialResult.Complete, "cancel after app commit partial");
partialFake.ThrowWidget = false; await Run(partial, new(WidgetEnabled: true), File.ReadAllBytes(partialEnv.Preferences));
Check(partial.Plan().Kind == InstallKind.Reuse, "partial resume reuses app");

var (badShortcut, badShortcutEnv, _) = Scenario("shortcut-collision"); Directory.CreateDirectory(Path.GetDirectoryName(badShortcutEnv.StartMenuShortcut)!);
File.WriteAllText(badShortcutEnv.StartMenuShortcut, "foreign shortcut"); await Reject(() => Run(badShortcut), "foreign shortcut preserved");
Check(File.ReadAllText(badShortcutEnv.StartMenuShortcut) == "foreign shortcut" && !File.Exists(badShortcutEnv.StatePath), "collision no overwrite or receipt");
var (rollback, rollbackEnv, _) = Scenario("rollback"); Directory.CreateDirectory(rollbackEnv.StatePath);
await Reject(() => Run(rollback), "receipt write failure rollback");
Check(!File.Exists(rollbackEnv.StartMenuShortcut) && !Directory.Exists(Path.Combine(rollbackEnv.Root, "versions", "0.7.5")), "shortcut rollback and owned target cleanup");
var (rollbackOld, rollbackOldEnv, rollbackOldFake) = Scenario("rollback-old");
string oldExe = Path.Combine(rollbackOldEnv.Root, "versions", "0.6.0", "NexoBar.exe"); Directory.CreateDirectory(Path.GetDirectoryName(oldExe)!); File.WriteAllText(oldExe, "old version intact");
File.WriteAllText(rollbackOldEnv.StatePath, JsonSerializer.Serialize(new InstallState("NexoBar", "0.6.0", oldExe, "old")));
Directory.CreateDirectory(Path.GetDirectoryName(rollbackOldEnv.StartMenuShortcut)!); byte[] oldLink = Encoding.UTF8.GetBytes("NEXOBAR:" + oldExe); File.WriteAllBytes(rollbackOldEnv.StartMenuShortcut, oldLink);
rollbackOldFake.OnShortcut = () => { File.Delete(rollbackOldEnv.StatePath); Directory.CreateDirectory(rollbackOldEnv.StatePath); };
await Reject(() => Run(rollbackOld), "receipt failure during upgrade");
Check(File.ReadAllBytes(rollbackOldEnv.StartMenuShortcut).SequenceEqual(oldLink) && File.ReadAllText(oldExe) == "old version intact", "upgrade rollback keeps previous shortcut and version");
var (untouchedAuto, untouchedAutoEnv, _) = Scenario("startup-preserve"); Directory.CreateDirectory(Path.GetDirectoryName(untouchedAutoEnv.StartupShortcut)!);
File.WriteAllText(untouchedAutoEnv.StartupShortcut, "foreign startup remains"); var autoModified = File.GetLastWriteTimeUtc(untouchedAutoEnv.StartupShortcut);
await Run(untouchedAuto);
Check(File.ReadAllText(untouchedAutoEnv.StartupShortcut) == "foreign startup remains" && File.GetLastWriteTimeUtc(untouchedAutoEnv.StartupShortcut) == autoModified, "unchanged autostart preserves foreign shortcut zero writes");
var (auto, autoEnv, _) = Scenario("autostart"); await Run(auto, new(AutoStart: true)); Check(File.Exists(autoEnv.StartupShortcut), "autostart explicit optin");
await Run(auto, new(AutoStart: false), File.ReadAllBytes(autoEnv.Preferences)); Check(!File.Exists(autoEnv.StartupShortcut), "autostart explicit optout own shortcut");
foreach (var version in new[] { InstallManifest.CompanionTarget, new Version(0, 8, 0, 0) })
{
    var platform = new FakeWidgetPlatform { Host = new(1, 2, 8, 0), Companion = version };
    Check((await WidgetCoordinator.Ensure(platform, "synthetic", true, default, null)).Success && platform.HostCalls == 0 && platform.CompanionCalls == 0, "platform equal/newer companion no deployment " + version);
}
var olderCompanion = new FakeWidgetPlatform { Host = new(1, 2, 8, 0), Companion = new(0, 6, 1, 0), ConfirmCompanion = true };
Check((await WidgetCoordinator.Ensure(olderCompanion, "synthetic", true, default, null)).Success && olderCompanion.CompanionCalls == 1, "older companion is upgraded to the manifest version");
var previousTarget = InstallManifest.CompanionTarget; InstallManifest.CompanionTarget = new(0, 7, 0, 412);
var sameAppOlderBuild = new FakeWidgetPlatform { Host = new(1, 2, 8, 0), Companion = new(0, 7, 0, 0), ConfirmCompanion = true };
Check((await WidgetCoordinator.Ensure(sameAppOlderBuild, "synthetic", true, default, null)).Success && sameAppOlderBuild.CompanionCalls == 1, "rebuilt companion of the same app version replaces the installed build");
InstallManifest.CompanionTarget = previousTarget;
(manifest with { CompanionVersion = "0.7.5.412" }).Validate();
Throws(() => (manifest with { CompanionVersion = "0.6.9.999" }).Validate(), "manifest accepts any revision of this app version only");
var declined = new FakeWidgetPlatform();
Check(!(await WidgetCoordinator.Ensure(declined, "synthetic", false, default, null)).Success && declined.HostCalls == 0 && declined.CompanionCalls == 0, "declined trust no Store or MSIX writes");
var liar = new FakeWidgetPlatform { ConfirmHost = false };
Check(!(await WidgetCoordinator.Ensure(liar, "synthetic", true, default, null)).Success && liar.HostCalls == 1 && liar.CompanionCalls == 0, "Store exit success not package proof");
var missingCompanion = new FakeWidgetPlatform { Host = new(1, 2, 8, 0), ConfirmCompanion = false };
Check(!(await WidgetCoordinator.Ensure(missingCompanion, "synthetic", true, default, null)).Success, "MSIX result success not package proof");
var oldCompanion = new FakeWidgetPlatform { Host = new(1, 2, 8, 0), Companion = new(0, 6, 0, 0) };
Check((await WidgetCoordinator.Ensure(oldCompanion, "synthetic", true, default, null)).Success && oldCompanion.HostCalls == 0 && oldCompanion.CompanionCalls == 1, "platform upgrades old companion only");
var freshPlatform = new FakeWidgetPlatform();
Check((await WidgetCoordinator.Ensure(freshPlatform, "synthetic", true, default, null)).Success && freshPlatform.HostCalls == 1 && freshPlatform.CompanionCalls == 1, "platform fresh verified after each request");
Check(WidgetChoice.Initial(null) && WidgetChoice.Initial(true) && !WidgetChoice.Initial(false), "widget companion is on by default; only an explicit false turns it off");
Check(WidgetChoice.CompanionPending(null) && WidgetChoice.CompanionPending(new Version(0, 7, 0, 5)) && !WidgetChoice.CompanionPending(InstallManifest.CompanionTarget), "missing or older companion is pending; the current one is not");
var (resume, resumeEnv, resumeServices) = Scenario("resume-companion"); resumeServices.Result = new(false, "Companion pendente: simulated");
var firstRun = await Run(resume, new(WidgetEnabled: true));
Check(firstRun.AppInstalled && !firstRun.Complete && resumeServices.WidgetCalls == 1, "pending companion keeps the run incomplete");
resumeServices.Result = new(true, "simulated"); var secondRun = await Run(resume, new(WidgetEnabled: true), File.ReadAllBytes(resumeEnv.Preferences));
Check(secondRun.Complete && resumeServices.WidgetCalls == 2 && resume.Plan().Kind == InstallKind.Reuse, "re-run on an installed app resumes the pending companion");
// nexobar: protocol (simulated HKCU registry)
string Cmd(InstallEnvironment e, string version) => NexoBar.Core.AppProtocol.CommandFor(Path.Combine(e.Root, "versions", version, "NexoBar.exe"));
var (pNew, pNewEnv, pNewFake) = Scenario("proto-new"); await Run(pNew);
Check(pNewFake.Protocol == Cmd(pNewEnv, "0.7.5"), "protocol: new install writes the command of versions/0.7.5");
await Run(pNew, observed: File.ReadAllBytes(pNewEnv.Preferences));
Check(pNewFake.Protocol == Cmd(pNewEnv, "0.7.5") && pNewFake.ProtocolWrites == 1, "protocol: reuse keeps the key without rewriting");
var (pUp, pUpEnv, pUpFake) = Scenario("proto-upgrade"); Directory.CreateDirectory(Path.Combine(pUpEnv.Root, "versions", "0.7.2"));
File.WriteAllText(pUpEnv.StatePath, JsonSerializer.Serialize(new InstallState("NexoBar", "0.7.2", "unused", "unused")));
pUpFake.Protocol = Cmd(pUpEnv, "0.7.2"); await Run(pUp);
Check(pUpFake.Protocol == Cmd(pUpEnv, "0.7.5"), "protocol: update from 0.7.2 rewrites own key to 0.7.5");
var (pForeign, pForeignEnv, pForeignFake) = Scenario("proto-foreign"); pForeignFake.Protocol = "\"C:\\Other\\app.exe\" \"%1\"";
var foreignResult = await Run(pForeign);
Check(pForeignFake.Protocol == "\"C:\\Other\\app.exe\" \"%1\"" && pForeignFake.ProtocolWrites == 0 && foreignResult.Complete &&
    foreignResult.Messages.Contains("Protocolo nexobar: de outro aplicativo foi preservado; o clique no widget só abre o NexoBar quando ele está aberto."), "protocol: foreign key preserved with message, not an error");
var (pFail, pFailEnv, pFailFake) = Scenario("proto-rollback-none"); Directory.CreateDirectory(pFailEnv.StartupShortcut);
await Reject(() => Run(pFail, new(AutoStart: true)), "protocol: failure after the write aborts");
Check(pFailFake.Protocol is null && !File.Exists(pFailEnv.StatePath), "protocol: rollback without previous key leaves it absent");
var (pFail2, pFail2Env, pFail2Fake) = Scenario("proto-rollback-prev"); Directory.CreateDirectory(Path.Combine(pFail2Env.Root, "versions", "0.7.2"));
File.WriteAllText(pFail2Env.StatePath, JsonSerializer.Serialize(new InstallState("NexoBar", "0.7.2", "unused", "unused")));
pFail2Fake.Protocol = Cmd(pFail2Env, "0.7.2"); Directory.CreateDirectory(pFail2Env.StartupShortcut);
await Reject(() => Run(pFail2, new(AutoStart: true)), "protocol: failure after the write aborts on update");
Check(pFail2Fake.Protocol == Cmd(pFail2Env, "0.7.2"), "protocol: rollback restores the previous own key");
var (pErr, pErrEnv, pErrFake) = Scenario("proto-write-error"); pErrFake.ThrowProtocol = true;
var errResult = await Run(pErr);
Check(errResult.AppInstalled && !errResult.Complete && File.Exists(pErrEnv.StatePath) && errResult.Messages.Any(m => m.StartsWith("Protocolo nexobar pendente")), "protocol: write failure keeps the install valid with a pending message");
Check(InstallTransaction.RemoveProtocolIfOwned(pNewEnv) && pNewFake.Protocol is null, "protocol: remove deletes the NexoBar key");
Check(!InstallTransaction.RemoveProtocolIfOwned(pForeignEnv) && pForeignFake.Protocol is not null, "protocol: remove preserves a foreign key");
Check(!InstallTransaction.RemoveProtocolIfOwned(pNewEnv), "protocol: remove with no key does nothing");
// ---- W5: serviço (seção 5.4), argumentos, escolhas do /silent, config e /check ----
string NucleoExe(InstallEnvironment e, string v) => Path.Combine(e.Root, "versions", v, "nucleo", "nexobar-telemetria.exe");
TaskDefinition DefOf(InstallEnvironment e, string v) => ServiceLayout.Definition(Path.Combine(e.Root, "versions", v));
// installedDaysAgo: when the folder was installed; replacedDaysAgo: the marker written when a newer version replaced it (null = no marker yet).
void SeedOld(InstallEnvironment e, string version, int installedDaysAgo, int? replacedDaysAgo = null)
{
    string folder = Path.Combine(e.Root, "versions", version); Directory.CreateDirectory(Path.Combine(folder, "nucleo"));
    File.WriteAllText(Path.Combine(folder, "nucleo", "nexobar-telemetria.exe"), "old " + version); Directory.SetCreationTimeUtc(folder, DateTime.UtcNow.AddDays(-installedDaysAgo));
    if (replacedDaysAgo is { } days) File.WriteAllText(Path.Combine(folder, InstallTransaction.ReplacedMarker), DateTime.UtcNow.AddDays(-days).ToString("o"));
}
void SeedReceipt(InstallEnvironment e, string version, string mode = InstallMode.Complete) => File.WriteAllText(e.StatePath, JsonSerializer.Serialize(new InstallState("NexoBar", version,
    mode == InstallMode.ServiceOnly ? NucleoExe(e, version) : Path.Combine(e.Root, "versions", version, "NexoBar.exe"), "unused", mode)));
// The task 0.7.4 registered: the old name, running the old image of the old version.
// The image is written to disk: a task that names it can run as long as the file exists, which is what the no-dangling checks look at.
TaskInfo LegacyOf(InstallEnvironment e, string v, bool enabled = true, bool running = true)
{
    string folder = Path.Combine(e.Root, "versions", v, "nucleo"); Directory.CreateDirectory(folder);
    string image = Path.Combine(folder, "nexobar-servico.exe"); File.WriteAllText(image, "legacy image " + v);
    return new(true, enabled, running, new(image, "servico", folder));
}

var (sNew, sNewEnv, sNewFake) = Scenario("svc-new"); var sNewCtl = sNewFake.Controller = new();
bool targetAtStop = true, nucleoAtRegister = false, receiptAtRegister = false;
sNewCtl.OnEvent = e => { if (e == "stop") targetAtStop = Directory.Exists(Path.Combine(sNewEnv.Root, "versions", "0.7.5")); if (e.StartsWith("register")) { nucleoAtRegister = File.Exists(NucleoExe(sNewEnv, "0.7.5")); receiptAtRegister = File.Exists(sNewEnv.StatePath); } };
var sNewResult = await Run(sNew, new(Service: true));
Check(sNewCtl.Events.SequenceEqual(new[] { "stop", "register:" + NucleoExe(sNewEnv, "0.7.5"), "start" }), "service: new install stops, registers the nucleo of the new version and starts it");
Check(!targetAtStop && nucleoAtRegister && receiptAtRegister, "service: stop comes before any folder move; the task is retargeted after the commit");
Check(sNewCtl.Info.Definition == DefOf(sNewEnv, "0.7.5") && sNewCtl.Info.Definition!.Arguments == "servico" && sNewResult.Complete && sNewCtl.Info.Running, "service: the task runs nucleo\\nexobar-telemetria.exe servico");
Check(File.Exists(Path.Combine(sNewEnv.Root, "versions", "0.7.5", "nucleo", "nexobar.exe")) && File.Exists(NucleoExe(sNewEnv, "0.7.5")), "service: both nucleo executables are installed under versions/<v>/nucleo");
int before = sNewCtl.Events.Count;
await Run(sNew, new(Service: true), File.ReadAllBytes(sNewEnv.Preferences));
Check(sNewCtl.Events.Count == before, "service: reuse with the task current and running does not stop, register or start");
sNewCtl.Info = sNewCtl.Info with { Running = false }; await Run(sNew, new(Service: true), File.ReadAllBytes(sNewEnv.Preferences));
Check(sNewCtl.Events.Skip(before).SequenceEqual(new[] { "start" }), "service: reuse with a stopped task only starts it");

var (sUp, sUpEnv, sUpFake) = Scenario("svc-upgrade"); var sUpCtl = sUpFake.Controller = new();
SeedOld(sUpEnv, "0.6.0", 90); SeedOld(sUpEnv, "0.5.0", 200, 70); SeedReceipt(sUpEnv, "0.6.0"); sUpCtl.Info = new(true, true, true, DefOf(sUpEnv, "0.6.0"));
await Run(sUp, new(Service: true));
Check(sUpCtl.Events.SequenceEqual(new[] { "stop", "register:" + NucleoExe(sUpEnv, "0.7.5"), "start" }) && sUpCtl.Info.Definition == DefOf(sUpEnv, "0.7.5"), "service: upgrade with the service running stops it and points the task at the new folder");
Check(Directory.Exists(Path.Combine(sUpEnv.Root, "versions", "0.6.0")) && !Directory.Exists(Path.Combine(sUpEnv.Root, "versions", "0.5.0")), "retention: a release installed 90 days ago that was just replaced stays; the one before it is removed");
Check(File.Exists(Path.Combine(sUpEnv.Root, "versions", "0.6.0", InstallTransaction.ReplacedMarker)), "retention: the replaced version gets a marker with the replacement time");
var (sAged, sAgedEnv, sAgedFake) = Scenario("svc-aged"); sAgedFake.Controller = new(); SeedOld(sAgedEnv, "0.6.0", 90, 20); SeedReceipt(sAgedEnv, "0.6.0");
await Run(sAged, new(Service: true));
Check(!Directory.Exists(Path.Combine(sAgedEnv.Root, "versions", "0.6.0")), "retention: a version replaced more than 14 days ago is removed");
var (sRecent, sRecentEnv, sRecentFake) = Scenario("svc-recent"); sRecentFake.Controller = new(); SeedOld(sRecentEnv, "0.6.0", 90, 3); SeedReceipt(sRecentEnv, "0.6.0");
await Run(sRecent, new(Service: true));
Check(Directory.Exists(Path.Combine(sRecentEnv.Root, "versions", "0.6.0")), "retention: a version replaced 3 days ago stays");
await Run(sRecent, new(Service: true), File.ReadAllBytes(sRecentEnv.Preferences));
Check(Directory.Exists(Path.Combine(sRecentEnv.Root, "versions", "0.6.0")), "retention: a rerun inside the window keeps it");
File.WriteAllText(Path.Combine(sRecentEnv.Root, "versions", "0.6.0", InstallTransaction.ReplacedMarker), DateTime.UtcNow.AddDays(-15).ToString("o"));
await Run(sRecent, new(Service: true), File.ReadAllBytes(sRecentEnv.Preferences));
Check(!Directory.Exists(Path.Combine(sRecentEnv.Root, "versions", "0.6.0")), "retention: a rerun after the 14 days removes it");

var (sRb, sRbEnv, sRbFake) = Scenario("svc-rollback"); var sRbCtl = sRbFake.Controller = new();
SeedOld(sRbEnv, "0.6.0", 1); SeedReceipt(sRbEnv, "0.6.0"); sRbCtl.Info = new(true, true, true, DefOf(sRbEnv, "0.6.0"));
sRbFake.OnShortcut = () => { File.Delete(sRbEnv.StatePath); Directory.CreateDirectory(sRbEnv.StatePath); };
await Reject(() => Run(sRb, new(Service: true)), "service: failure before the commit aborts the upgrade");
Check(sRbCtl.Events.SequenceEqual(new[] { "stop", "register:" + NucleoExe(sRbEnv, "0.6.0"), "start" }) && sRbCtl.Info.Definition == DefOf(sRbEnv, "0.6.0") && sRbCtl.Info.Running, "service: rollback points the task back at the old version and restarts it");
Check(!Directory.Exists(Path.Combine(sRbEnv.Root, "versions", "0.7.5")) && File.Exists(NucleoExe(sRbEnv, "0.6.0")), "service: rollback leaves the old version in place");
var (sNewRb, sNewRbEnv, sNewRbFake) = Scenario("svc-rollback-new"); var sNewRbCtl = sNewRbFake.Controller = new(); Directory.CreateDirectory(sNewRbEnv.StatePath);
await Reject(() => Run(sNewRb, new(Service: true)), "service: failure on a new install aborts");
Check(!sNewRbCtl.Info.Exists && sNewRbCtl.Events.Last() == "delete", "service: rollback of a new install deletes the task it never had");
var (sStop, sStopEnv, sStopFake) = Scenario("svc-stop-fails"); var sStopCtl = sStopFake.Controller = new() { ThrowStop = true };
SeedOld(sStopEnv, "0.6.0", 1); SeedReceipt(sStopEnv, "0.6.0"); sStopCtl.Info = new(true, true, true, DefOf(sStopEnv, "0.6.0"));
await Reject(() => Run(sStop, new(Service: true)), "service: a service that does not stop aborts before any change");
Check(!Directory.Exists(Path.Combine(sStopEnv.Root, "versions", "0.7.5")) && sStopCtl.Info.Definition == DefOf(sStopEnv, "0.6.0"), "service: nothing moved and the task is untouched");

var (sFail, sFailEnv, sFailFake) = Scenario("svc-register-fails"); var sFailCtl = sFailFake.Controller = new() { ThrowRegister = true };
SeedOld(sFailEnv, "0.6.0", 90, 20); SeedReceipt(sFailEnv, "0.6.0"); sFailCtl.Info = new(true, true, true, DefOf(sFailEnv, "0.6.0"));
var sFailResult = await Run(sFail, new(Service: true));
Check(sFailResult.AppInstalled && !sFailResult.Complete && sFailResult.Messages.Any(m => m.StartsWith("Serviço de telemetria pendente")), "service: a task that cannot be retargeted leaves the app installed and the run incomplete");
Check(Directory.Exists(Path.Combine(sFailEnv.Root, "versions", "0.6.0")) && sFailCtl.Info.Definition == DefOf(sFailEnv, "0.6.0") && sFailCtl.Info.Running, "service: the previous version stays (even past 14 days) and the old task is restored and restarted");

var (sStart, sStartEnv, sStartFake) = Scenario("svc-start-fails"); var sStartCtl = sStartFake.Controller = new() { ThrowStart = true };
var sStartResult = await Run(sStart, new(Service: true));
Check(sStartResult.AppInstalled && !sStartResult.Complete && sStartResult.Messages.Any(m => m.Contains("start recusado")) && File.Exists(sStartEnv.StatePath), "service: a task that cannot start keeps the app installed and reports the run incomplete");
Check(sStartCtl.Info is { Exists: true, Enabled: true } && sStartCtl.Info.Definition == DefOf(sStartEnv, "0.7.5") && !sStartCtl.Events.Contains("delete"), "service: a Run that fails on a new install keeps the registered task (it starts at the next logon)");
Check(sStartResult.Messages.Any(m => m.Contains("próximo logon")) && !sStartResult.Messages.Any(m => m.StartsWith("Serviço de telemetria ativo")), "service: the start failure is a pending item, not an 'active' message");
var (sStartUp, sStartUpEnv, sStartUpFake) = Scenario("svc-start-fails-upgrade"); var sStartUpCtl = sStartUpFake.Controller = new() { ThrowStart = true };
SeedOld(sStartUpEnv, "0.6.0", 1); SeedReceipt(sStartUpEnv, "0.6.0"); sStartUpCtl.Info = new(true, true, true, DefOf(sStartUpEnv, "0.6.0"));
var sStartUpResult = await Run(sStartUp, new(Service: true));
Check(sStartUpResult.AppInstalled && !sStartUpResult.Complete && sStartUpCtl.Info.Definition == DefOf(sStartUpEnv, "0.7.5") && sStartUpCtl.Events.Count(e => e == "start") == 1, "service: a failed Run on an upgrade keeps the new definition and does not run the task again");
var (sComp, sCompEnv, sCompFake) = Scenario("svc-fails-companion"); var sCompCtl = sCompFake.Controller = new() { ThrowRegister = true };
var sCompResult = await Run(sComp, new(WidgetEnabled: true, Service: true));
Check(sCompResult.AppInstalled && !sCompResult.Complete && sCompFake.WidgetCalls == 1 && sCompResult.Messages.Any(m => m.StartsWith("Serviço de telemetria pendente")), "service: a task failure does not skip the WidBar companion");
var (sOther, sOtherEnv, sOtherFake) = Scenario("svc-other-user"); var sOtherCtl = sOtherFake.Controller = new() { Info = TaskInfo.OfAnotherUser };
var sOtherResult = await Run(sOther, new(Service: true));
Check(sOtherResult.AppInstalled && !sOtherResult.Complete && sOtherCtl.Events.Count == 0 && sOtherCtl.Info == TaskInfo.OfAnotherUser && sOtherResult.Messages.Any(m => m.Contains("outro usuário")), "service: another user's task is neither stopped, overwritten nor deleted; the run reports it pending");
var (sOther2, _, sOther2Fake) = Scenario("svc-other-user-off"); var sOther2Ctl = sOther2Fake.Controller = new() { Info = TaskInfo.OfAnotherUser };
var sOther2Result = await Run(sOther2, new(Service: false));
Check(sOther2Result.Complete && sOther2Ctl.Events.Count == 0, "service: /sem-servico with another user's task is complete and touches nothing");
var (sDis, sDisEnv, sDisFake) = Scenario("svc-disabled"); var sDisCtl = sDisFake.Controller = new(); SeedOld(sDisEnv, "0.6.0", 1); SeedReceipt(sDisEnv, "0.6.0");
sDisCtl.Info = new(true, false, false, DefOf(sDisEnv, "0.6.0")); await Run(sDis, new(Service: false));
Check(sDisCtl.Info.Definition == DefOf(sDisEnv, "0.7.5") && !sDisCtl.Info.Enabled && !sDisCtl.Events.Contains("start"), "service: /sem-servico retargets a disabled task, keeps it disabled and does not start it");
var (sDis2, sDis2Env, sDis2Fake) = Scenario("svc-disabled-rollback"); var sDis2Ctl = sDis2Fake.Controller = new(); SeedOld(sDis2Env, "0.6.0", 1); SeedReceipt(sDis2Env, "0.6.0");
sDis2Ctl.Info = new(true, false, false, DefOf(sDis2Env, "0.6.0")); sDis2Fake.OnShortcut = () => { File.Delete(sDis2Env.StatePath); Directory.CreateDirectory(sDis2Env.StatePath); };
await Reject(() => Run(sDis2, new(Service: false)), "service: a failing upgrade with a disabled task aborts");
Check(sDis2Ctl.Info.Definition == DefOf(sDis2Env, "0.6.0") && !sDis2Ctl.Info.Enabled && !sDis2Ctl.Events.Contains("start"), "service: rollback restores a disabled task as disabled and does not start it");
var (sDisRun, sDisRunEnv, sDisRunFake) = Scenario("svc-disabled-running"); var sDisRunCtl = sDisRunFake.Controller = new(); SeedOld(sDisRunEnv, "0.6.0", 1); SeedReceipt(sDisRunEnv, "0.6.0");
sDisRunCtl.Info = new(true, false, true, DefOf(sDisRunEnv, "0.6.0")); var sDisRunResult = await Run(sDisRun, new(Service: false));
Check(!sDisRunCtl.Events.Contains("start") && sDisRunResult.Complete && sDisRunResult.Messages.Any(m => m.Contains("desabilitada e parada")) && !sDisRunResult.Messages.Any(m => m.Contains("ativo")), "service: a disabled task is never started (Run would fail) and the message says it stays disabled and stopped");
var (sStopped, sStoppedEnv, sStoppedFake) = Scenario("svc-off-stopped"); var sStoppedCtl = sStoppedFake.Controller = new(); SeedOld(sStoppedEnv, "0.6.0", 1); SeedReceipt(sStoppedEnv, "0.6.0");
sStoppedCtl.Info = new(true, true, false, DefOf(sStoppedEnv, "0.6.0")); var sStoppedResult = await Run(sStopped, new(Service: false));
Check(!sStoppedCtl.Events.Contains("start") && sStoppedResult.Messages.Any(m => m.Contains("continua parada")) && !sStoppedResult.Messages.Any(m => m.Contains("ativo")), "service: an enabled but stopped task updated by /sem-servico is not reported as active");
var (sDis3, sDis3Env, sDis3Fake) = Scenario("svc-disabled-enable"); var sDis3Ctl = sDis3Fake.Controller = new(); SeedOld(sDis3Env, "0.6.0", 1); SeedReceipt(sDis3Env, "0.6.0");
sDis3Ctl.Info = new(true, false, false, DefOf(sDis3Env, "0.6.0")); await Run(sDis3, new(Service: true));
Check(sDis3Ctl.Info.Enabled && sDis3Ctl.Info.Running, "service: an explicit service request enables and starts the task");
var (sNull, _, sNullFake) = Scenario("svc-null"); var sNullCtl = sNullFake.Controller = new(); await Run(sNull);
Check(sNullCtl.Events.Count == 0, "service: no option, no task calls");
var (sOff, _, sOffFake) = Scenario("svc-off"); var sOffCtl = sOffFake.Controller = new(); await Run(sOff, new(Service: false));
Check(sOffCtl.Events.Count == 0, "service: /sem-servico without a task creates nothing");
var (sOffUp, sOffUpEnv, sOffUpFake) = Scenario("svc-off-existing"); var sOffUpCtl = sOffUpFake.Controller = new(); SeedOld(sOffUpEnv, "0.6.0", 1); SeedReceipt(sOffUpEnv, "0.6.0");
sOffUpCtl.Info = new(true, true, true, DefOf(sOffUpEnv, "0.6.0")); await Run(sOffUp, new(Service: false));
Check(sOffUpCtl.Info.Definition == DefOf(sOffUpEnv, "0.7.5") && sOffUpCtl.Info.Running, "service: /sem-servico still moves an existing task, so it never points at a removed folder");

// Task Scheduler XML
string xmlUser = @"PC\usuario", xmlRoot = @"C:\Apps\a&b\NexoBar\versions\0.7.5\nucleo";
var xmlDef = new TaskDefinition(xmlRoot + @"\nexobar-telemetria.exe", "servico", xmlRoot);
var xd = System.Xml.Linq.XDocument.Parse(ServiceTaskXml.Build(xmlDef, xmlUser)); System.Xml.Linq.XNamespace tns = "http://schemas.microsoft.com/windows/2004/02/mit/task";
string X(string name) => xd.Descendants(tns + name).Single().Value;
Check(X("ExecutionTimeLimit") == "PT0S" && X("DisallowStartIfOnBatteries") == "false" && X("StopIfGoingOnBatteries") == "false" && X("MultipleInstancesPolicy") == "IgnoreNew", "task xml: no time limit, no battery stop, one instance");
Check(X("Interval") == "PT1M" && X("Count") == "999" && xd.Descendants(tns + "RestartOnFailure").Count() == 1, "task xml: restart on failure every minute");
Check(xd.Descendants(tns + "LogonTrigger").Single().Element(tns + "UserId")!.Value == xmlUser && X("LogonType") == "InteractiveToken" && X("RunLevel") == "LeastPrivilege" && X("Hidden") == "true" && xd.Descendants(tns + "Settings").Single().Element(tns + "Enabled")!.Value == "true", "task xml: logon trigger of this user, interactive token, least privilege, hidden");
Check(ServiceTaskXml.Build(xmlDef, xmlUser, false).Contains("<Enabled>false</Enabled>") && X("Command") == xmlDef.Command && X("Arguments") == "servico" && X("WorkingDirectory") == xmlRoot, "task xml: action with an ampersand in the path is escaped and survives");
Check(ServiceTaskXml.ReadUserId(ServiceTaskXml.Build(xmlDef, xmlUser)) == xmlUser && ServiceTaskXml.ReadUserId("<oops") is null && ServiceTaskXml.ReadUserId("<Task xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\"/>") is null, "task xml: the principal is read back; garbage and a missing principal are null");
Check(ServiceTaskXml.IsUser(xmlUser, @"PC\usuario", "S-1-5-21-1") && ServiceTaskXml.IsUser("S-1-5-21-1", @"PC\usuario", "S-1-5-21-1") && ServiceTaskXml.IsUser(null, "a", "b") && ServiceTaskXml.IsUser("usuario", @"PC\usuario", "S-1-5-21-1") && !ServiceTaskXml.IsUser("outro", @"PC\usuario", "S-1-5-21-1") && !ServiceTaskXml.IsUser(@"PC\outro", @"PC\usuario", "S-1-5-21-1") && !ServiceTaskXml.IsUser(@"OUTRO\usuario", @"PC\usuario", "S-1-5-21-1"), "task xml: the task belongs to this user by name or SID; another principal is another user's");
Check(ServiceTaskXml.ReadDefinition(ServiceTaskXml.Build(xmlDef, xmlUser)) == xmlDef && ServiceTaskXml.ReadDefinition("<oops") is null, "task xml: the definition is read back; garbage is null");
string imgRoot = @"C:\r";
Check(ServiceLayout.IsNucleoImage(@"C:\r\versions\0.7.5\nucleo\nexobar-telemetria.exe", imgRoot) && ServiceLayout.IsNucleoImage(@"c:\R\versions\0.7.5\NUCLEO\NexoBar.exe", imgRoot), "service image: nucleo executables of this root, any case");
Check(!ServiceLayout.IsNucleoImage(@"C:\r\versions\0.7.5\NexoBar.exe", imgRoot) && !ServiceLayout.IsNucleoImage(@"C:\other\versions\0.7.5\nucleo\nexobar.exe", imgRoot) &&
    !ServiceLayout.IsNucleoImage(@"C:\r\versions\0.7.5\nucleo\other.exe", imgRoot) && !ServiceLayout.IsNucleoImage(null, imgRoot), "service image: the app, other roots and other files are not matched");

// Arguments
SilentArguments P(params string[] a) => SilentArguments.Parse(a);
Check(!P().IsCommandLine && P().Error is null, "args: no arguments opens the window");
var all = P("/SILENT", "/config", "c.json", "/sem-widbar", "/sem-autostart", "/sem-servico", "/sem-sensores", "/log", "l.txt");
Check(all.Error is null && all.Silent && !all.Check && all.ConfigPath == "c.json" && all.NoWidget && all.NoAutoStart && all.NoService && all.NoSensors && all.LogPath == "l.txt", "args: every /silent option, any case");
Check(P("/check", "/log", "x").Check && P("--check").Check && P("--silent").Silent, "args: /check and the -- spelling");
foreach (var bad in new[] { new[] { "/silent", "/check" }, new[] { "/check", "/sem-widbar" }, new[] { "/check", "/config", "a" }, new[] { "/silent", "/config" }, new[] { "/silent", "/log", "/config", "a" }, new[] { "/oops" }, new[] { "/sem-widbar" }, new[] { "--trust-embedded-certificate-x" } })
    Check(P(bad).Error is not null, "args: rejected " + string.Join(' ', bad));
Check(ExitCodes.Ok == 0 && ExitCodes.Failed == 1 && ExitCodes.Usage == 2 && ExitCodes.Pending == 4, "exit codes: 0 ok, 1 failure, 2 usage, 4 installed with pending items");

// What /silent installs
var freshChoices = SetupChoices.Resolve(null, false, false);
Check(freshChoices is { Bar: true, Tray: false, Widget: true, AutoStart: true, PreferencesStored: false }, "choices: new install = bar, widget, autostart; no tray");
var storedChoices = SetupChoices.Resolve("{\"SchemaVersion\":1,\"Indicators\":[],\"Displays\":{\"BarEnabled\":false,\"TrayEnabled\":true,\"WidgetEnabled\":false}}"u8.ToArray(), true, false);
Check(storedChoices is { Bar: false, Tray: true, Widget: false, AutoStart: false, PreferencesStored: true }, "choices: stored display preferences win; an install without the startup shortcut keeps it off");
Check(SetupChoices.Resolve(null, true, true).AutoStart && !SetupChoices.Resolve("{oops"u8.ToArray(), true, false).PreferencesStored, "choices: an existing shortcut stays on; corrupt preferences are not 'stored'");
Check(SetupChoices.ServiceDefault(null) && SetupChoices.ServiceDefault(TaskInfo.Missing) && SetupChoices.ServiceDefault(new(true, true, false, null)) && !SetupChoices.ServiceDefault(new(true, false, false, null)), "choices: a task the user disabled is not turned back on by default");
var disabledChoices = SetupChoices.Resolve(null, true, true, new TaskInfo(true, false, false, null));
Check(!disabledChoices.Service && disabledChoices.ToOptions(SilentArguments.Parse(["/silent"])).Service == false && freshChoices.ToOptions(SilentArguments.Parse(["/silent"])).Service == true, "silent options: a disabled task gives Service=false (retargeted, still disabled), no task gives true");
Check(SetupChoices.ServiceDefault(TaskInfo.OfAnotherUser) && SetupChoices.Resolve(null, true, true, TaskInfo.OfAnotherUser).ToOptions(SilentArguments.Parse(["/silent"])).Service == true, "choices: another user's task keeps the service choice on, so a plain /silent reports it pending");
var plain = SilentArguments.Parse(["/silent"]);
var plainOptions = freshChoices.ToOptions(plain);
Check(plainOptions == new InstallOptions(true, false, true, true, true), "silent options: defaults install the service and the companion");
var offOptions = freshChoices.ToOptions(SilentArguments.Parse(["/silent", "/sem-widbar", "/sem-autostart", "/sem-servico"]));
Check(offOptions == new InstallOptions(true, false, false, false, false), "silent options: /sem-widbar, /sem-autostart and /sem-servico");
Check(storedChoices.ToOptions(plain) == new InstallOptions(false, true, false, null, true), "silent options: stored choices pass through; no startup shortcut is created for an existing install");
var (sPrefs, sPrefsEnv, sPrefsFake) = Scenario("silent-prefs"); Directory.CreateDirectory(Path.GetDirectoryName(sPrefsEnv.Preferences)!);
byte[] storedBytes = "{\"SchemaVersion\":1,\"Indicators\":[],\"Displays\":{\"BarEnabled\":false,\"TrayEnabled\":true,\"WidgetEnabled\":false},\"Extra\":1}"u8.ToArray(); File.WriteAllBytes(sPrefsEnv.Preferences, storedBytes);
var sPrefsResult = await Run(sPrefs, storedChoices.ToOptions(plain), storedBytes);
Check(sPrefsResult.Complete && File.ReadAllBytes(sPrefsEnv.Preferences).SequenceEqual(storedBytes) && sPrefsFake.WidgetCalls == 0, "silent: existing display preferences are not rewritten and no companion is installed when it is off");
await Run(sPrefs, storedChoices.ToOptions(SilentArguments.Parse(["/silent", "/sem-widbar"])) with { BarEnabled = true }, storedBytes);
var changedPrefs = JsonNode.Parse(File.ReadAllBytes(sPrefsEnv.Preferences))!;
Check(changedPrefs["Displays"]!["BarEnabled"]!.GetValue<bool>() && changedPrefs["Extra"]!.GetValue<int>() == 1, "silent: a value that differs is written and the rest is preserved");

// /config
string cfgDir = Path.Combine(baseDir, "cfg-" + Guid.NewGuid().ToString("N")); Directory.CreateDirectory(cfgDir);
string cfgSource = Path.Combine(cfgDir, "in.json"), cfgDest = Path.Combine(cfgDir, "out", "servico.json"); File.WriteAllText(cfgSource, "{\"v\":1,\"ia_s\":600}");
Check(ServiceConfig.Install(cfgSource, cfgDest).Contains("gravado") && File.ReadAllText(cfgDest) == "{\"v\":1,\"ia_s\":600}", "config: written when absent");
File.WriteAllText(cfgSource, "{\"v\":1,\"ia_s\":120}");
Check(ServiceConfig.Install(cfgSource, cfgDest).Contains("preservado") && File.ReadAllText(cfgDest) == "{\"v\":1,\"ia_s\":600}", "config: an existing servico.json is never overwritten");
foreach (string badConfig in new[] { "{\"v\":2}", "[1]", "{oops", "" })
{ File.WriteAllText(cfgSource, badConfig); Throws(() => ServiceConfig.Install(cfgSource, Path.Combine(cfgDir, "other.json")), "config: rejected " + badConfig); }
Check(!File.Exists(Path.Combine(cfgDir, "other.json")), "config: a rejected file writes nothing");

// /check
var checkNow = DateTime.UtcNow; string ckRoot = @"C:\t\NexoBar", ckFolder = Path.Combine(ckRoot, "versions", "0.7.5");
byte[] Estado(string producer, long ageSeconds, long pid = 4242) => Encoding.UTF8.GetBytes($"{{\"v\":1,\"pid\":{pid},\"produtor\":\"{producer}\",\"ultimo_tique\":{new DateTimeOffset(checkNow).ToUnixTimeSeconds() - ageSeconds}}}");
CheckInput Good() => new("0.7.5", ckRoot, "H", new InstallState("NexoBar", "0.7.5", Path.Combine(ckFolder, "NexoBar.exe"), "H"), true, true,
    NexoBar.Core.AppProtocol.CommandFor(Path.Combine(ckFolder, "NexoBar.exe")), new TaskInfo(true, true, true, ServiceLayout.Definition(ckFolder)),
    Estado("nexobar/0.7.5 (windows)", 4), Path.Combine(ckFolder, "nucleo", "nexobar-telemetria.exe"), checkNow.AddSeconds(-3), 5, checkNow);
Check(SetupCheck.ExitCode(SetupCheck.Evaluate(Good())) == 0 && SetupCheck.Evaluate(Good()).Count == 7, "check: everything installed and the service writing exits 0");
bool Fails(CheckInput input, string item) => SetupCheck.Evaluate(input).Any(i => i.Name == item && !i.Ok) && SetupCheck.ExitCode(SetupCheck.Evaluate(input)) == 1;
Check(Fails(Good() with { Receipt = null }, "recibo") && Fails(Good() with { Receipt = Good().Receipt! with { Version = "0.7.2" } }, "recibo") && Fails(Good() with { Receipt = Good().Receipt! with { ManifestHash = "other" } }, "recibo"), "check: no receipt, old version or another build fails");
Check(Fails(Good() with { FilesIntact = false }, "arquivos") && Fails(Good() with { NucleoSigned = false }, "assinatura"), "check: altered files or unsigned nucleo fail");
Check(Fails(Good() with { ProtocolCommand = null }, "protocolo") && Fails(Good() with { ProtocolCommand = "\"C:\\Other\\app.exe\" \"%1\"" }, "protocolo") &&
    Fails(Good() with { ProtocolCommand = NexoBar.Core.AppProtocol.CommandFor(Path.Combine(ckRoot, "versions", "0.7.2", "NexoBar.exe")) }, "protocolo"), "check: missing, foreign or old-version protocol fails");
Check(Fails(Good() with { Task = TaskInfo.Missing }, "tarefa") && Fails(Good() with { Task = Good().Task with { Enabled = false } }, "tarefa") &&
    Fails(Good() with { Task = Good().Task with { Definition = ServiceLayout.Definition(Path.Combine(ckRoot, "versions", "0.7.2")) } }, "tarefa") &&
    Fails(Good() with { Task = Good().Task with { Definition = Good().Task.Definition! with { Arguments = "" } } }, "tarefa"), "check: missing, disabled or mis-pointed task fails");
Check(Fails(Good() with { EstadoJson = null }, "serviço") && Fails(Good() with { EstadoJson = Estado("nexobar/0.7.5 (windows)", 90) }, "serviço") && Fails(Good() with { EstadoJson = Estado("nexobar/0.0.0 (windows)", 4) }, "serviço") &&
    Fails(Good() with { EstadoJson = Estado("nexobar-windows/0.8.0", 4) }, "serviço") && Fails(Good() with { ServiceImage = null }, "serviço") &&
    Fails(Good() with { ServiceImage = Path.Combine(ckRoot, "versions", "0.7.2", "nucleo", "nexobar-telemetria.exe") }, "serviço") && Fails(Good() with { EstadoJson = Encoding.UTF8.GetBytes("{oops") }, "serviço"), "check: stale tick, wrong producer, dead pid, wrong image and bad estado.json fail");
Check(SetupCheck.FreshSeconds(5) == 15 && SetupCheck.FreshSeconds(15) == 45 && SetupCheck.FreshSeconds(2) == 10 && SetupCheck.FreshSeconds(900) == 45, "check: freshness is 3 x maquina_s inside the 2..15 range, at least 10 s");
Check(Fails(Good() with { AtualWrittenUtc = null }, "telemetria") && Fails(Good() with { AtualWrittenUtc = checkNow.AddSeconds(-60) }, "telemetria") && SetupCheck.ExitCode(SetupCheck.Evaluate(Good() with { MachineSeconds = 15, AtualWrittenUtc = checkNow.AddSeconds(-40) })) == 0, "check: a stale atual.json fails; the window follows maquina_s");

// ---- N1: o serviço passa a se chamar "NexoBar Telemetria"; a tarefa "NexoBar Serviço" da 0.7.4 é migrada ----
Check(ServiceLayout.TaskName == "NexoBar Telemetria" && ServiceLayout.ServiceExecutable == "nexobar-telemetria.exe" && ServiceLayout.LegacyTaskName == "NexoBar Serviço" && ServiceLayout.LegacyServiceExecutable == "nexobar-servico.exe", "rename: task and image have the telemetry name; the legacy names are kept only to migrate");
Check(ServiceLayout.Definition(@"C:\r\versions\0.7.5").Command.EndsWith(@"nucleo\nexobar-telemetria.exe") && ServiceLayout.IsNucleoImage(@"C:\r\versions\0.7.2\nucleo\nexobar-servico.exe", @"C:\r"), "rename: the task runs the new image; a process of the old image is still recognized so it can be stopped");
Throws(() => (manifest with { Files = manifest.Files.Select(f => f.Path == "app/nucleo/nexobar-telemetria.exe" ? f with { Path = "app/nucleo/nexobar-servico.exe" } : f).ToList() }).Validate(), "rename: a payload that carries only the old image name is rejected");

var (mNew, mNewEnv, mNewFake) = Scenario("mig-running"); var mNewCtl = mNewFake.Controller = new();
SeedOld(mNewEnv, "0.6.0", 1); SeedReceipt(mNewEnv, "0.6.0"); mNewCtl.Legacy = LegacyOf(mNewEnv, "0.6.0");
var mNewResult = await Run(mNew, new(Service: true));
Check(mNewCtl.Events.SequenceEqual(new[] { "stop", "register:" + NucleoExe(mNewEnv, "0.7.5"), "start", "delete-legacy" }), "migration: the legacy task is stopped, the new one registered and started, and only then the legacy is removed");
Check(!mNewCtl.Legacy.Exists && mNewCtl.Info.Definition == DefOf(mNewEnv, "0.7.5") && mNewCtl.Info is { Enabled: true, Running: true } && mNewResult.Complete && mNewResult.Messages.Any(m => m.Contains("Tarefa antiga")), "migration: one task is left, enabled and running, under the new name");
var (mDis, mDisEnv, mDisFake) = Scenario("mig-disabled"); var mDisCtl = mDisFake.Controller = new();
SeedOld(mDisEnv, "0.6.0", 1); SeedReceipt(mDisEnv, "0.6.0"); mDisCtl.Legacy = LegacyOf(mDisEnv, "0.6.0", enabled: false, running: false);
await Run(mDis, new(Service: false));
Check(!mDisCtl.Legacy.Exists && mDisCtl.Info is { Exists: true, Enabled: false, Running: false } && !mDisCtl.Events.Contains("start"), "migration: a legacy task the user disabled becomes a disabled task under the new name and is not started");
var (mSem, mSemEnv, mSemFake) = Scenario("mig-sem-servico"); var mSemCtl = mSemFake.Controller = new();
SeedOld(mSemEnv, "0.6.0", 1); SeedReceipt(mSemEnv, "0.6.0"); mSemCtl.Legacy = LegacyOf(mSemEnv, "0.6.0");
await Run(mSem, new(Service: false));
Check(!mSemCtl.Legacy.Exists && mSemCtl.Info.Definition == DefOf(mSemEnv, "0.7.5") && mSemCtl.Info.Running, "migration: /sem-servico with only the legacy task still moves it to the new name, as it does with an existing task");
var (mBoth, mBothEnv, mBothFake) = Scenario("mig-both"); var mBothCtl = mBothFake.Controller = new();
await Run(mBoth, new(Service: true)); mBothCtl.Legacy = LegacyOf(mBothEnv, "0.7.5"); mBothCtl.Events.Clear();
var mBothResult = await Run(mBoth, new(Service: true), File.Exists(mBothEnv.Preferences) ? File.ReadAllBytes(mBothEnv.Preferences) : null);
Check(!mBothCtl.Legacy.Exists && mBothCtl.Events.Contains("delete-legacy") && mBothCtl.Info.Running && mBothResult.Complete, "migration: a legacy task next to a current new one is removed, never left to start a second service at the next logon");
await Run(mBoth, new(Service: true), File.Exists(mBothEnv.Preferences) ? File.ReadAllBytes(mBothEnv.Preferences) : null); mBothCtl.Events.Clear();
await Run(mBoth, new(Service: true), File.Exists(mBothEnv.Preferences) ? File.ReadAllBytes(mBothEnv.Preferences) : null);
Check(mBothCtl.Events.Count == 0, "migration: once migrated, a rerun touches no task (idempotent)");
var (mOther, mOtherEnv, mOtherFake) = Scenario("mig-other-user"); var mOtherCtl = mOtherFake.Controller = new(); mOtherCtl.Legacy = TaskInfo.OfAnotherUser;
var mOtherResult = await Run(mOther, new(Service: true));
Check(mOtherCtl.Legacy == TaskInfo.OfAnotherUser && !mOtherCtl.Events.Contains("delete-legacy") && !mOtherCtl.Events.Contains("start-legacy") && mOtherCtl.Info.Running && mOtherResult.Complete, "migration: the legacy task of another user is neither read, stopped nor deleted; this user's service is installed");
var (mFail, mFailEnv, mFailFake) = Scenario("mig-register-fails"); var mFailCtl = mFailFake.Controller = new() { ThrowRegister = true };
SeedOld(mFailEnv, "0.6.0", 90, 20); SeedReceipt(mFailEnv, "0.6.0"); mFailCtl.Legacy = LegacyOf(mFailEnv, "0.6.0");
var mFailResult = await Run(mFail, new(Service: true));
Check(mFailResult.AppInstalled && !mFailResult.Complete && mFailCtl.Legacy is { Exists: true, Running: true } && !mFailCtl.Events.Contains("delete-legacy") && Directory.Exists(Path.Combine(mFailEnv.Root, "versions", "0.6.0")), "migration: a new task that cannot be registered keeps the legacy task running and the previous version in place");
var (mRb, mRbEnv, mRbFake) = Scenario("mig-rollback"); var mRbCtl = mRbFake.Controller = new();
SeedOld(mRbEnv, "0.6.0", 1); SeedReceipt(mRbEnv, "0.6.0"); mRbCtl.Legacy = LegacyOf(mRbEnv, "0.6.0");
mRbFake.OnShortcut = () => { File.Delete(mRbEnv.StatePath); Directory.CreateDirectory(mRbEnv.StatePath); };
await Reject(() => Run(mRb, new(Service: true)), "migration: a failure before the commit aborts the install");
Check(mRbCtl.Legacy is { Exists: true, Running: true } && !mRbCtl.Events.Contains("delete-legacy") && !Directory.Exists(Path.Combine(mRbEnv.Root, "versions", "0.7.5")), "migration: rollback before the commit restarts the legacy task and leaves the old version");
var (mDel, mDelEnv, mDelFake) = Scenario("mig-delete-fails"); var mDelCtl = mDelFake.Controller = new() { ThrowDeleteLegacy = true };
SeedOld(mDelEnv, "0.6.0", 90, 20); SeedReceipt(mDelEnv, "0.6.0"); mDelCtl.Legacy = LegacyOf(mDelEnv, "0.6.0");
var mDelResult = await Run(mDel, new(Service: true));
Check(mDelResult.AppInstalled && !mDelResult.Complete && mDelResult.Messages.Any(m => m.Contains("não foi removida") && m.Contains("schtasks")) && mDelCtl.Info.Running, "migration: a legacy task that cannot be removed is a pending item with the command to remove it; the new service runs");
// A legacy task registered by an elevated process (owner Administrators): this user's token reads, runs and stops it but cannot delete it (E_ACCESSDENIED, issue 61).
// Deleting it is the one step that asks for an administrator; the rest of the upgrade runs without elevation.
var (mDen, mDenEnv, mDenFake) = Scenario("mig-delete-denied-approved"); var mDenCtl = mDenFake.Controller = new() { DenyDeleteLegacy = true }; mDenFake.Elevation = true;
SeedOld(mDenEnv, "0.6.0", 90, 20); SeedReceipt(mDenEnv, "0.6.0"); mDenCtl.Legacy = LegacyOf(mDenEnv, "0.6.0");
var mDenResult = await Run(mDen, new(Service: true));
Check(mDenCtl.Events.SequenceEqual(new[] { "stop", "register:" + NucleoExe(mDenEnv, "0.7.5"), "start", "delete-legacy", "elevated-delete-legacy" }), "migration (denied): the plain delete runs first and only its denial asks for an administrator, after the new task is registered and started");
Check(mDenResult.Complete && !mDenCtl.Legacy.Exists && mDenFake.ElevationCalls == 1 && mDenCtl.Info is { Running: true } && mDenResult.Messages.Any(m => m.Contains("removida com administrador")), "migration (denied): with the administrator approved the legacy task goes away, the run is complete and one service is left");
var (mDenNo, mDenNoEnv, mDenNoFake) = Scenario("mig-delete-denied-refused"); var mDenNoCtl = mDenNoFake.Controller = new() { DenyDeleteLegacy = true }; mDenNoFake.Elevation = null;
SeedOld(mDenNoEnv, "0.6.0", 90, 20); SeedReceipt(mDenNoEnv, "0.6.0"); mDenNoCtl.Legacy = LegacyOf(mDenNoEnv, "0.6.0");
var mDenNoResult = await Run(mDenNo, new(Service: true));
Check(mDenNoResult.AppInstalled && !mDenNoResult.Complete && mDenNoCtl.Legacy.Exists && mDenNoFake.ElevationCalls == 1 && mDenNoCtl.Info is { Running: true } && Directory.Exists(Path.Combine(mDenNoEnv.Root, "versions", "0.6.0")), "migration (denied): no administrator leaves the item pending, the new service running and the previous version in place");
Check(mDenNoResult.Messages.Any(m => m.Contains("não foi removida") && m.Contains("processo elevado") && m.Contains("acesso negado") && m.Contains("não o obteve") && m.Contains("como administrador") && m.Contains("schtasks /delete /tn \"NexoBar Serviço\" /f")), "migration (denied): the message says why, that the setup asked for an administrator, and the command to run as administrator");
var mDenNoRerun = await Run(mDenNo, new(Service: true), Obs(mDenNoEnv)); mDenNoFake.Elevation = true;
Check(!mDenNoRerun.Complete && mDenNoFake.ElevationCalls == 2, "migration (denied): running again without an administrator is pending again");
var mDenAgain = await Run(mDenNo, new(Service: true), Obs(mDenNoEnv));
Check(mDenAgain.Complete && !mDenNoCtl.Legacy.Exists && mDenNoFake.ElevationCalls == 3, "migration (denied): running again and approving the UAC completes the migration");
var (mDenFail, mDenFailEnv, mDenFailFake) = Scenario("mig-delete-denied-helper-fails"); var mDenFailCtl = mDenFailFake.Controller = new() { DenyDeleteLegacy = true }; mDenFailFake.Elevation = false;
SeedOld(mDenFailEnv, "0.6.0", 90, 20); SeedReceipt(mDenFailEnv, "0.6.0"); mDenFailCtl.Legacy = LegacyOf(mDenFailEnv, "0.6.0");
var mDenFailResult = await Run(mDenFail, new(Service: true));
Check(!mDenFailResult.Complete && mDenFailCtl.Legacy.Exists && mDenFailResult.Messages.Any(m => m.Contains("A remoção como administrador falhou") && m.Contains("schtasks /delete")), "migration (denied): a helper that ran and failed says so and keeps the command");
Check(mDelFake.ElevationCalls == 0 && mNewFake.ElevationCalls == 0 && mSemFake.ElevationCalls == 0, "migration: a delete that fails for another reason, and a plain migration, never ask for an administrator");
Check(ServiceLayout.TaskSddl("S-1-5-21-1-2-3-1000") == "D:(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;S-1-5-21-1-2-3-1000)", "task descriptor: system, administrators and the user have full control, so the owner does not decide who may delete");
Check(SetupCheck.Evaluate(Good() with { LegacyTaskPresent = true }).Any(i => i.Name == "tarefa antiga" && !i.Ok) && SetupCheck.ExitCode(SetupCheck.Evaluate(Good() with { LegacyTaskPresent = true })) == 1 && !SetupCheck.Evaluate(Good()).Any(i => i.Name == "tarefa antiga"), "check: a leftover legacy task fails /check; no legacy task adds no item");

// O padrão do serviço olha a tarefa nova e, sem ela, a antiga deste usuário: quem desabilitou "NexoBar Serviço" não a vê religada pelo upgrade.
var legacyOff = new TaskInfo(true, false, false, null); var legacyOn = new TaskInfo(true, true, true, null);
Check(SetupChoices.TaskForDefault(TaskInfo.Missing, legacyOff) == legacyOff && SetupChoices.TaskForDefault(legacyOn, legacyOff) == legacyOn && SetupChoices.TaskForDefault(TaskInfo.Missing, TaskInfo.OfAnotherUser) == TaskInfo.Missing &&
    SetupChoices.TaskForDefault(TaskInfo.OfAnotherUser, legacyOff) == TaskInfo.OfAnotherUser && SetupChoices.TaskForDefault(null, null) is null && SetupChoices.TaskForDefault(TaskInfo.Missing, null) == TaskInfo.Missing, "migration: the default looks at the new task, then at this user's legacy task, never at another user's");
var legacyDisabledChoices = SetupChoices.Resolve(null, true, true, SetupChoices.TaskForDefault(TaskInfo.Missing, legacyOff));
Check(!legacyDisabledChoices.Service && legacyDisabledChoices.ToOptions(P("/silent")).Service == false && SetupChoices.Resolve(null, true, true, SetupChoices.TaskForDefault(TaskInfo.Missing, legacyOn)).ToOptions(P("/silent")).Service == true, "migration: a plain /silent over a disabled legacy task asks for Service=false; over an enabled one, true");
var (mDef, mDefEnv, mDefFake) = Scenario("mig-default-disabled"); var mDefCtl = mDefFake.Controller = new();
SeedOld(mDefEnv, "0.6.0", 1); SeedReceipt(mDefEnv, "0.6.0"); mDefCtl.Legacy = LegacyOf(mDefEnv, "0.6.0", enabled: false, running: false);
var mDefResult = await Run(mDef, legacyDisabledChoices.ToOptions(P("/silent")));
Check(!mDefCtl.Legacy.Exists && mDefCtl.Info is { Exists: true, Enabled: false, Running: false } && !mDefCtl.Events.Contains("start") && mDefResult.Complete, "migration: a plain /silent upgrade keeps a disabled legacy service disabled under the new name");

// ---- N2: instalação só do serviço (/so-servico) ----
InstallState? ReceiptOf(InstallEnvironment e) => JsonSerializer.Deserialize<InstallState>(File.ReadAllBytes(e.StatePath));
Check(JsonSerializer.Deserialize<InstallState>("{\"Product\":\"NexoBar\",\"Version\":\"0.7.5\",\"Executable\":\"x\",\"ManifestHash\":\"h\"}")!.Mode == InstallMode.Complete, "service only: a receipt written before the mode existed is a complete install");
var (oNew, oNewEnv, oNewFake) = Scenario("only-new"); var oNewCtl = oNewFake.Controller = new(); oNewFake.Running = true;
Directory.CreateDirectory(Path.GetDirectoryName(oNewEnv.Preferences)!); byte[] oPrefs = "{\"SchemaVersion\":1,\"Indicators\":[],\"Displays\":{\"BarEnabled\":true}}"u8.ToArray(); File.WriteAllBytes(oNewEnv.Preferences, oPrefs);
var oNewResult = await Run(oNew, new(ServiceOnly: true), oPrefs);
string oTarget = Path.Combine(oNewEnv.Root, "versions", "0.7.5");
Check(oNewResult.Complete && oNewResult.AppInstalled && oNewResult.Executable == NucleoExe(oNewEnv, "0.7.5"), "service only: installs with the app open (it does not touch it) and the receipt names the service image");
Check(File.Exists(NucleoExe(oNewEnv, "0.7.5")) && File.Exists(Path.Combine(oTarget, "nucleo", "nexobar.exe")) && !File.Exists(Path.Combine(oTarget, "NexoBar.exe")), "service only: only nucleo/ is installed; there is no NexoBar.exe");
Check(!File.Exists(oNewEnv.StartMenuShortcut) && !File.Exists(oNewEnv.StartupShortcut) && oNewFake.Protocol is null && oNewFake.ProtocolWrites == 0 && oNewFake.WidgetCalls == 0 && File.ReadAllBytes(oNewEnv.Preferences).SequenceEqual(oPrefs), "service only: no shortcuts, no protocol key, no companion, preferences untouched");
Check(ReceiptOf(oNewEnv)!.Mode == InstallMode.ServiceOnly && ReceiptOf(oNewEnv)!.IsServiceOnly, "service only: the receipt records the mode");
Check(oNewCtl.Events.SequenceEqual(new[] { "stop", "register:" + NucleoExe(oNewEnv, "0.7.5"), "start" }) && oNewCtl.Info is { Enabled: true, Running: true }, "service only: the task is registered under the new name and started");
Check(oNew.Plan(true).Kind == InstallKind.Reuse && oNew.Plan(false).Kind == InstallKind.Replace, "service only: the same install is reused for the same mode; the other mode is a replacement");
int oEvents = oNewCtl.Events.Count; await Run(oNew, new(ServiceOnly: true), oPrefs);
Check(oNewCtl.Events.Count == oEvents && ReceiptOf(oNewEnv)!.IsServiceOnly, "service only: reinstalling touches no task (idempotent)");
Check(InstallManifest.IsNucleoFile(manifest.Files.Single(f => f.Path == "app/nucleo/nexobar.exe")) && !InstallManifest.IsNucleoFile(manifest.Files.Single(f => f.Path == "app/NexoBar.exe")) && manifest.VerifyInstalled(oTarget, true) && !manifest.VerifyInstalled(oTarget), "service only: the folder passes the service-only check and fails the complete one");
// Switching the mode, both directions.
oNewFake.Running = false;
var oUp = await Run(oNew, new(BarEnabled: true, Service: true), oPrefs);
Check(oUp.Complete && File.Exists(Path.Combine(oTarget, "NexoBar.exe")) && File.Exists(NucleoExe(oNewEnv, "0.7.5")) && ReceiptOf(oNewEnv)!.Mode == InstallMode.Complete && File.Exists(oNewEnv.StartMenuShortcut) && oNewFake.Protocol is not null, "service only to complete: the same version is replaced by the complete install, with shortcut and protocol key");
var oDown = oNew.Plan(true);
Check(oDown.Kind == InstallKind.RefuseServiceOnly && oDown.Refused && oDown.Message.Contains("instalação completa"), "complete to service only: refused, so shortcuts, protocol key and preferences are not left behind");
var oBefore = File.ReadAllBytes(oNewEnv.StatePath); int oCalls = oNewCtl.Events.Count;
await Reject(() => Run(oNew, new(ServiceOnly: true), oPrefs), "complete to service only: the install is rejected");
Check(File.ReadAllBytes(oNewEnv.StatePath).SequenceEqual(oBefore) && oNewCtl.Events.Count == oCalls && File.Exists(Path.Combine(oTarget, "NexoBar.exe")), "complete to service only: nothing changes");
var (oOld, oOldEnv, oOldFake) = Scenario("only-over-old-complete"); oOldFake.Controller = new(); SeedOld(oOldEnv, "0.6.0", 5); SeedReceipt(oOldEnv, "0.6.0");
Check(oOld.Plan(true).Kind == InstallKind.RefuseServiceOnly, "complete to service only: an older complete install is refused too");
var (oUpg, oUpgEnv, oUpgFake) = Scenario("only-upgrade"); var oUpgCtl = oUpgFake.Controller = new(); SeedOld(oUpgEnv, "0.6.0", 5); SeedReceipt(oUpgEnv, "0.6.0", InstallMode.ServiceOnly);
oUpgCtl.Info = new(true, true, true, DefOf(oUpgEnv, "0.6.0")); oUpgCtl.Legacy = LegacyOf(oUpgEnv, "0.6.0");
var oUpgResult = await Run(oUpg, new(ServiceOnly: true));
Check(oUpg.Plan(true).Kind == InstallKind.Reuse && oUpgResult.Complete && !oUpgCtl.Legacy.Exists && oUpgCtl.Info.Definition == DefOf(oUpgEnv, "0.7.5") && ReceiptOf(oUpgEnv)!.Version == "0.7.5" && !File.Exists(Path.Combine(oUpgEnv.Root, "versions", "0.7.5", "NexoBar.exe")), "service only: an older service-only install is upgraded and its legacy task removed");
var (oRb, oRbEnv, oRbFake) = Scenario("only-rollback"); var oRbCtl = oRbFake.Controller = new(); Directory.CreateDirectory(oRbEnv.StatePath);
await Reject(() => Run(oRb, new(ServiceOnly: true)), "service only: a failure before the commit aborts");
Check(!oRbCtl.Info.Exists && !Directory.Exists(Path.Combine(oRbEnv.Root, "versions", "0.7.5")), "service only: rollback removes what it created");
var (oNoSvc, _, oNoSvcFake) = Scenario("only-no-controller"); var oNoSvcResult = await Run(oNoSvc, new(ServiceOnly: true));
Check(oNoSvcResult.Complete && oNoSvcFake.Controller is null, "service only: without a task controller (sandbox) only the files are installed");
// Extraction: the excluded files are still checked by name and size.
foreach (var (label, entries) in new[] {
    ("size of an excluded file", new[] { ("app/NexoBar.exe", new byte[bytes.Length + 1], 0), ("app/nucleo/nexobar.exe", cliBytes, 0), ("app/nucleo/nexobar-telemetria.exe", serviceBytes, 0), ("companion/NexoBar.Widget.msix", msix, 0) }),
    ("hash of an included file", new[] { ("app/NexoBar.exe", bytes, 0), ("app/nucleo/nexobar.exe", new byte[cliBytes.Length], 0), ("app/nucleo/nexobar-telemetria.exe", serviceBytes, 0), ("companion/NexoBar.Widget.msix", msix, 0) }),
    ("missing file", new[] { ("app/nucleo/nexobar.exe", cliBytes, 0), ("app/nucleo/nexobar-telemetria.exe", serviceBytes, 0) }),
    ("unlisted file", new[] { ("app/NexoBar.exe", bytes, 0), ("app/nucleo/nexobar.exe", cliBytes, 0), ("app/nucleo/nexobar-telemetria.exe", serviceBytes, 0), ("companion/NexoBar.Widget.msix", msix, 0), ("other", bytes, 0) }) })
    Throws(() => { string dir = Path.Combine(baseDir, "extract-only-" + Guid.NewGuid().ToString("N")); Directory.CreateDirectory(dir); using var input = new MemoryStream(Archive(entries)); manifest.ExtractVerified(input, dir, default, InstallManifest.IsNucleoFile); }, "service only: ZIP with a bad " + label + " is rejected");
// Arguments and options.
Check(P("/silent", "/so-servico").ServiceOnly && P("/silent", "/so-servico", "/sem-sensores", "/config", "c.json").Error is null && !P("/silent").ServiceOnly && P("--silent", "--so-servico").ServiceOnly, "args: /so-servico and its -- spelling");
foreach (var bad in new[] { new[] { "/silent", "/so-servico", "/sem-servico" }, new[] { "/silent", "/so-servico", "/sem-widbar" }, new[] { "/silent", "/so-servico", "/sem-autostart" }, new[] { "/check", "/so-servico" }, new[] { "/so-servico" } })
    Check(P(bad).Error is not null, "args: rejected " + string.Join(' ', bad));
var onlyOptions = freshChoices.ToOptions(P("/silent", "/so-servico"));
Check(onlyOptions.ServiceOnly && onlyOptions.Service == true && disabledChoices.ToOptions(P("/silent", "/so-servico")) is { ServiceOnly: true, Service: true } && !plainOptions.ServiceOnly, "silent options: /so-servico asks for the service even when the old task was disabled; a plain /silent is not service only");
// /check in the service-only mode: there is no protocol key to look for.
CheckInput GoodOnly() => Good() with { Receipt = new InstallState("NexoBar", "0.7.5", Path.Combine(ckFolder, "nucleo", "nexobar-telemetria.exe"), "H", InstallMode.ServiceOnly), ProtocolCommand = null };
Check(SetupCheck.ExitCode(SetupCheck.Evaluate(GoodOnly())) == 0 && SetupCheck.Evaluate(GoodOnly()).Single(i => i.Name == "protocolo").Detail.Contains("só do serviço") && SetupCheck.Evaluate(GoodOnly()).Single(i => i.Name == "recibo").Detail.Contains("só o serviço"), "check: a service-only install needs no protocol key and says so");
Check(Fails(Good() with { ProtocolCommand = null }, "protocolo") && Fails(GoodOnly() with { Task = TaskInfo.Missing }, "tarefa") && Fails(GoodOnly() with { EstadoJson = null }, "serviço"), "check: a complete install still needs the key; a service-only install still needs the task and the service");

// /check and the wait of /silent read the active folder by the same rule as the app and the Rust service (servico.json "publicar", then the service's estado.json).
{
    string activeRoot = Path.Combine(baseDir, "ativa-" + Guid.NewGuid().ToString("N")[..8]), tel = Path.Combine(activeRoot, "tel"), vivo = tel + "-vivo", cfg = Path.Combine(activeRoot, "cfg");
    Directory.CreateDirectory(tel); Directory.CreateDirectory(vivo); Directory.CreateDirectory(cfg);
    var folders = NexoBar.Core.ServicePaths.Resolve(null, n => n == "TELEMETRIA_DIR" ? tel : n == "NEXOBAR_CONFIG" ? cfg : null, @"C:\u");
    Check(folders.ConfigDirectory == cfg && folders.StateDirectory == tel && folders.PrivateDirectory == vivo, "check folders: the variables name the folders and the private one sits beside TELEMETRIA_DIR");
    var home = NexoBar.Core.ServicePaths.Resolve(null, n => n == "USERPROFILE" ? @"C:\u" : null, null);
    Check(home.StateDirectory == @"C:\u\.local\state\telemetria" && home.ConfigDirectory == @"C:\u\.config\nexobar" && home.PrivateDirectory == @"C:\u\AppData\Local\NexoBar\vivo", "check folders: without variables the canonical folders under the home and the default private folder");
    string servico = Path.Combine(cfg, "servico.json");
    Check(folders.EffectiveDirectory() == tel, "check folders: no servico.json and no estado.json is the canonical folder");
    File.WriteAllText(servico, "{\"v\":1,\"publicar\":false}");
    Check(folders.EffectiveDirectory() == vivo, "check folders: publicar false in servico.json is the private folder");
    File.WriteAllText(servico, "{\"v\":1,");
    File.WriteAllText(Path.Combine(vivo, "estado.json"), "{\"v\":1,\"pid\":7,\"produtor\":\"nexobar/0.7.5 (windows)\",\"ultimo_tique\":100,\"publicar\":false}");
    Check(folders.EffectiveDirectory() == vivo, "check folders: an unreadable servico.json follows the estado.json the service wrote in the private folder");
    File.Delete(servico);
    Check(folders.EffectiveDirectory() == vivo, "check folders: a missing servico.json follows the estado.json too");
    File.WriteAllText(Path.Combine(tel, "estado.json"), "{\"v\":1,\"pid\":7,\"produtor\":\"nexobar/0.7.5 (windows)\",\"ultimo_tique\":101,\"publicar\":true}");
    Check(folders.EffectiveDirectory() == tel, "check folders: with both estado.json files the newer ultimo_tique wins");
    File.WriteAllText(servico, "{\"v\":1,\"publicar\":false}");
    Check(folders.EffectiveDirectory() == vivo, "check folders: a readable servico.json wins over the estado.json files");
    // A servico.json the Rust service refuses whole (ler::<Servico>): it runs on the defaults and keeps its estado.json in the canonical folder,
    // so "publicar" false in that file must not win. Same list as crates/nexobar-armazem/tests/armazem.rs (SERVICO_RECUSADO, SERVICO_ACEITO).
    File.Delete(Path.Combine(vivo, "estado.json"));
    string[] refused =
    [
        "{\"v\":1,\"publicar\":false,\"maquina_s\":\"5\"}",
        "{\"v\":1,\"publicar\":false,\"maquina_s\":5.0}",
        "{\"v\":1,\"publicar\":false,\"ia_s\":9223372036854775808}",
        "{\"v\":1,\"publicar\":false,\"provedores\":{\"claude\":\"sim\"}}",
        "{\"v\":1,\"publicar\":false,\"provedores\":[]}",
        "{\"v\":1,\"publicar\":false,\"claude\":{\"contas\":[{}]}}",
        "{\"v\":1,\"publicar\":false,\"claude\":{\"contas\":[{\"id\":\"claude\",\"principal\":1}]}}",
        "{\"v\":1,\"publicar\":false,\"claude\":{\"ignoradas\":[null]}}",
        "{\"v\":1,\"publicar\":false,\"claude\":{\"pasta_trabalho\":7}}",
        "{\"v\":1,\"publicar\":false,\"codex\":{\"pasta_trabalho\":false}}",
        "{\"v\":1,\"publicar\":false,\"remotos\":[{\"nome\":\"x\"}]}",
        "{\"v\":1,\"publicar\":false,\"remotos\":[{\"nome\":\"x\",\"sistema\":\"linux\",\"tentativas\":[[\"a\",1]]}]}",
        "{\"v\":1,\"publicar\":false,\"remotos\":[{\"nome\":\"x\",\"sistema\":\"linux\",\"tentativas\":[],\"acordar\":\"wol\"}]}",
        "\uFEFF{\"v\":1,\"publicar\":false}",
    ];
    string[] accepted =
    [
        "{\"v\":1,\"publicar\":false,\"maquina_s\":null,\"provedores\":null,\"desconhecida\":[1,\"x\"]}",
        "{\"v\":1,\"publicar\":false,\"maquina_s\":-3,\"provedores\":{\"claude\":true,\"novo\":\"x\"}}",
        "{\"v\":1,\"publicar\":false,\"claude\":{\"pasta_trabalho\":null,\"contas\":[{\"id\":\"claude\",\"pasta\":null}],\"ignoradas\":[]}}",
        "{\"v\":1,\"publicar\":false,\"remotos\":[{\"nome\":\"x\",\"sistema\":\"linux\",\"tentativas\":[[\"-p\",\"22\"]],\"acordar\":null}]}",
        "{\n  \"v\": 1,\n  \"publicar\": false\n}\n",
    ];
    var wrong = new List<string>();
    foreach (string text in refused) { File.WriteAllBytes(servico, new UTF8Encoding(false).GetBytes(text)); if (folders.EffectiveDirectory() != tel) wrong.Add("recusado " + text); }
    foreach (string text in accepted) { File.WriteAllBytes(servico, new UTF8Encoding(false).GetBytes(text)); if (folders.EffectiveDirectory() != vivo) wrong.Add("aceito " + text); }
    Check(wrong.Count == 0, "check folders: a servico.json the service refuses (a known key of the wrong type, a BOM) follows the estado.json, not its publicar" + (wrong.Count > 0 ? ": " + string.Join(" | ", wrong) : ""));
    Check(SetupCheck.Evaluate(Good() with { Folder = vivo }).Where(i => i.Name is "serviço" or "telemetria").All(i => i.Detail.EndsWith("(pasta " + vivo + ")")) && SetupCheck.Evaluate(Good()).All(i => !i.Detail.Contains("(pasta ")), "check: the detail says which folder was read");
}

// ---- Replace: no task is left pointing to a file the replacement removed ----
string LegacyImage(InstallEnvironment e, string v) => Path.Combine(e.Root, "versions", v, "nucleo", "nexobar-servico.exe");
bool Runnable(TaskInfo t) => !t.Exists || t.OtherUser || t.Definition is null || File.Exists(t.Definition.Command);
byte[]? Obs(InstallEnvironment e) => File.Exists(e.Preferences) ? File.ReadAllBytes(e.Preferences) : null;
// A folder of this very version that holds only the legacy image, under a legacy task running it: the plan is a Replace and the image goes with the old folder.
var (rLeg, rLegEnv, rLegFake) = Scenario("replace-legacy-register-fails"); var rLegCtl = rLegFake.Controller = new() { ThrowRegister = true };
rLegCtl.Legacy = LegacyOf(rLegEnv, "0.7.5"); SeedReceipt(rLegEnv, "0.7.5");
Check(rLeg.Plan().Kind == InstallKind.Replace && File.Exists(LegacyImage(rLegEnv, "0.7.5")) && !File.Exists(NucleoExe(rLegEnv, "0.7.5")), "replace: a folder of this version with only the legacy image is a Replace");
var rLegResult = await Run(rLeg, new(Service: true));
Check(rLegResult.AppInstalled && !rLegResult.Complete && File.Exists(NucleoExe(rLegEnv, "0.7.5")) && !File.Exists(LegacyImage(rLegEnv, "0.7.5")), "replace: the app is installed, the run is incomplete and the legacy image is gone with the old folder");
Check(!rLegCtl.Legacy.Exists && !rLegCtl.Info.Exists && !rLegCtl.Events.Contains("start-legacy"), "replace: a task registration that fails deletes the legacy task whose image is gone instead of restarting it; no task is left");
Check(rLegResult.Messages.Any(m => m.Contains("Rode o instalador de novo") && m.Contains(LegacyImage(rLegEnv, "0.7.5"))) && rLegResult.Messages.Any(m => m.StartsWith("Serviço de telemetria pendente")), "replace: the message names the removed image and says to run the installer again");
Check(!Directory.EnumerateDirectories(rLegEnv.Root, ".replaced-*").Any(), "replace: the replaced copy is gone, no task refers to it");
rLegCtl.ThrowRegister = false; var rLegRerun = await Run(rLeg, new(Service: true), Obs(rLegEnv));
Check(rLegRerun.Complete && rLegCtl.Info is { Exists: true, Enabled: true, Running: true } && Runnable(rLegCtl.Info) && rLeg.Plan().Kind == InstallKind.Reuse, "replace: running the installer again registers and starts the new task");
// The same folder, the new task name: its file is in the new payload, so the old task is put back and keeps working.
var (rSame, rSameEnv, rSameFake) = Scenario("replace-same-name-register-fails"); var rSameCtl = rSameFake.Controller = new() { ThrowRegisterTimes = 1 };
SeedOld(rSameEnv, "0.7.5", 1); SeedReceipt(rSameEnv, "0.7.5"); rSameCtl.Info = new(true, true, true, DefOf(rSameEnv, "0.7.5"));
Check(rSame.Plan().Kind == InstallKind.Replace, "replace: an old build of this version is a Replace");
var rSameResult = await Run(rSame, new(Service: true));
Check(rSameResult.AppInstalled && !rSameResult.Complete && rSameCtl.Info is { Exists: true, Running: true } && Runnable(rSameCtl.Info) && !rSameResult.Messages.Any(m => m.Contains("Rode o instalador de novo")),
    "replace: a task whose file is in the new payload is restored and restarted after a failed registration");
// The 0.7.4 machine itself: a different folder, so the legacy task keeps running its image.
var (rUp, rUpEnv, rUpFake) = Scenario("upgrade-from-074-register-fails"); var rUpCtl = rUpFake.Controller = new() { ThrowRegister = true };
rUpCtl.Legacy = LegacyOf(rUpEnv, "0.7.4"); SeedReceipt(rUpEnv, "0.7.4");
Check(rUp.Plan().Kind == InstallKind.Upgrade, "upgrade: the 0.7.4 install is an Upgrade to 0.7.5, not a Replace");
var rUpResult = await Run(rUp, new(Service: true));
Check(rUpResult.AppInstalled && !rUpResult.Complete && rUpCtl.Legacy is { Exists: true, Running: true } && Runnable(rUpCtl.Legacy) && File.Exists(LegacyImage(rUpEnv, "0.7.4")), "upgrade: a failed registration keeps the legacy task running its image in the 0.7.4 folder, which stays");
rUpCtl.ThrowRegister = false; var rUpRerun = await Run(rUp, new(Service: true), Obs(rUpEnv));
Check(rUpRerun.Complete && !rUpCtl.Legacy.Exists && rUpCtl.Info is { Running: true } && rUpCtl.Info.Definition == DefOf(rUpEnv, "0.7.5"), "upgrade: running the installer again moves the service to the new name");
// The legacy task cannot be removed after a Replace: the one case left pointing to a missing file. It is reported with the command that fixes it.
var (rDel, rDelEnv, rDelFake) = Scenario("replace-legacy-delete-fails"); var rDelCtl = rDelFake.Controller = new() { ThrowDeleteLegacy = true };
rDelCtl.Legacy = LegacyOf(rDelEnv, "0.7.5"); SeedReceipt(rDelEnv, "0.7.5");
var rDelResult = await Run(rDel, new(Service: true));
Check(rDelResult.AppInstalled && !rDelResult.Complete && rDelCtl.Info is { Running: true } && rDelCtl.Legacy.Exists && rDelResult.Messages.Any(m => m.Contains("schtasks /delete")), "replace: a legacy task that cannot be removed is reported with the schtasks command; the new task runs");
// A failure before the commit: the old folder comes back first, then the legacy task restarts.
var (rRb, rRbEnv, rRbFake) = Scenario("replace-legacy-rollback"); var rRbCtl = rRbFake.Controller = new();
rRbCtl.Legacy = LegacyOf(rRbEnv, "0.7.5"); SeedReceipt(rRbEnv, "0.7.5"); bool imageBackAtRestart = false;
rRbCtl.OnEvent = e => { if (e == "start-legacy") imageBackAtRestart = File.Exists(LegacyImage(rRbEnv, "0.7.5")); };
rRbFake.OnShortcut = () => { File.Delete(rRbEnv.StatePath); Directory.CreateDirectory(rRbEnv.StatePath); };
await Reject(() => Run(rRb, new(Service: true)), "replace: a failure before the commit aborts the install");
Check(rRbCtl.Legacy is { Exists: true, Running: true } && imageBackAtRestart && File.Exists(LegacyImage(rRbEnv, "0.7.5")) && !File.Exists(NucleoExe(rRbEnv, "0.7.5")) && !Directory.EnumerateDirectories(rRbEnv.Root, ".replaced-*").Any(), "replace: the rollback puts the old folder back before it restarts the legacy task");
// An unreadable definition is not judged: only a readable command that is missing counts.
var (rBlind, rBlindEnv, rBlindFake) = Scenario("replace-unreadable-legacy"); var rBlindCtl = rBlindFake.Controller = new() { ThrowRegister = true };
rBlindCtl.Legacy = new TaskInfo(true, true, true, null); Directory.CreateDirectory(Path.Combine(rBlindEnv.Root, "versions", "0.7.5")); SeedReceipt(rBlindEnv, "0.7.5");
await Run(rBlind, new(Service: true));
Check(rBlindCtl.Legacy is { Exists: true, Running: true } && !rBlindCtl.Events.Contains("delete-legacy"), "replace: a legacy task whose definition cannot be read is neither deleted nor judged missing");

// ---- The mode of the receipt is the default (/silent and the window) ----
var onlyReceipt = new InstallState("NexoBar", "0.7.4", "x", "h", InstallMode.ServiceOnly); var fullReceipt = new InstallState("NexoBar", "0.7.4", "x", "h");
Check(InstallMode.ServiceOnlyFor(false, false, onlyReceipt) && !InstallMode.ServiceOnlyFor(false, false, fullReceipt) && !InstallMode.ServiceOnlyFor(false, false, null), "mode: with no flag the receipt decides; no receipt is a complete install");
Check(InstallMode.ServiceOnlyFor(true, false, fullReceipt) && InstallMode.ServiceOnlyFor(true, false, null) && !InstallMode.ServiceOnlyFor(false, true, onlyReceipt) && !InstallMode.ServiceOnlyFor(false, true, fullReceipt), "mode: /so-servico and /completo each win over the receipt");
Check(InstallMode.WindowDefault(onlyReceipt) && !InstallMode.WindowDefault(fullReceipt) && !InstallMode.WindowDefault(null), "mode: the window starts with the box ticked only on a service-only machine");
Check(P("/silent", "/completo").Complete && !P("/silent").Complete && P("--silent", "--completo").Complete && P("/silent", "/completo", "/sem-servico").Error is null, "args: /completo and its -- spelling; it combines with the app flags");
foreach (var bad in new[] { new[] { "/silent", "/completo", "/so-servico" }, new[] { "/check", "/completo" }, new[] { "/completo" } })
    Check(P(bad).Error is not null, "args: rejected " + string.Join(' ', bad));
Check(freshChoices.ToOptions(P("/silent"), onlyReceipt) is { ServiceOnly: true, Service: true } && freshChoices.ToOptions(P("/silent", "/sem-widbar", "/sem-autostart"), onlyReceipt) is { ServiceOnly: true, Service: true },
    "silent options: a plain /silent over a service-only receipt stays service-only; the app flags do not turn the app on");
Check(freshChoices.ToOptions(P("/silent", "/completo"), onlyReceipt) is { ServiceOnly: false } && freshChoices.ToOptions(P("/silent"), fullReceipt) is { ServiceOnly: false } && freshChoices.ToOptions(P("/silent", "/so-servico"), fullReceipt) is { ServiceOnly: true }, "silent options: /completo is the explicit change to complete; /so-servico over a complete receipt is still requested (and refused by the plan)");
Check(P("/silent", "/sem-servico").ConflictWith(onlyReceipt) is { } && P("/silent", "/sem-servico", "/completo").ConflictWith(onlyReceipt) is null && P("/silent", "/sem-servico").ConflictWith(fullReceipt) is null && P("/silent", "/sem-servico").ConflictWith(null) is null && P("/silent").ConflictWith(onlyReceipt) is null,
    "silent options: /sem-servico on a service-only machine is a conflict (it would install nothing) unless /completo says to install the app");
var (mo, moEnv, moFake) = Scenario("mode-kept"); var moCtl = moFake.Controller = new();
await Run(mo, new(ServiceOnly: true));
string moApp = Path.Combine(moEnv.Root, "versions", "0.7.5", "NexoBar.exe"); int moEvents = moCtl.Events.Count;
var moPlain = await Run(mo, freshChoices.ToOptions(P("/silent"), ReceiptOf(moEnv)), Obs(moEnv));
Check(moPlain.Complete && ReceiptOf(moEnv)!.IsServiceOnly && !File.Exists(moApp) && !File.Exists(moEnv.StartMenuShortcut) && moFake.Protocol is null && moCtl.Events.Count == moEvents, "mode: a plain /silent on a service-only machine keeps it service-only, with no app, shortcut, key or task call");
var moFull = await Run(mo, freshChoices.ToOptions(P("/silent", "/completo"), ReceiptOf(moEnv)), Obs(moEnv));
Check(moFull.Complete && ReceiptOf(moEnv)!.Mode == InstallMode.Complete && File.Exists(moApp) && File.Exists(moEnv.StartMenuShortcut), "mode: /completo installs the app over the service-only machine");
var moAgain = await Run(mo, freshChoices.ToOptions(P("/silent"), ReceiptOf(moEnv)), Obs(moEnv));
Check(moAgain.Complete && ReceiptOf(moEnv)!.Mode == InstallMode.Complete && File.Exists(moApp), "mode: after /completo a plain /silent keeps the complete install");

// ---- No scenario above ends with a task that points to a file that is not there ----
var knownDangling = new HashSet<string> { "replace-legacy-delete-fails" };
var dangling = scenarios.Where(x => x.Fake.Controller is { } c && !(Runnable(c.Info) && Runnable(c.Legacy))).Select(x => x.Name).ToList();
Check(dangling.Except(knownDangling).Count() == 0 && dangling.Contains("replace-legacy-delete-fails"), "no dangling: every scenario ends with its tasks pointing to files that exist" + (dangling.Except(knownDangling).Any() ? ": " + string.Join(", ", dangling.Except(knownDangling)) : ""));

// A task registered by an elevated process, read with a standard token (opt-in: --tarefa-negada <nome da tarefa>, run from a task with RunLevel Limited).
// The task must exist, registered as 0.7.4 did (see the README of the setup): owner Administrators, no explicit descriptor.
string? deniedName = args.SkipWhile(a => a != "--tarefa-negada").Skip(1).FirstOrDefault();
if (deniedName is not null && OperatingSystem.IsWindows())
{
    using (var me = System.Security.Principal.WindowsIdentity.GetCurrent())
        Check(!new System.Security.Principal.WindowsPrincipal(me).IsInRole(System.Security.Principal.WindowsBuiltInRole.Administrator), "denied task: this run has a standard (not elevated) token");
    string deniedRoot = Path.Combine(baseDir, "denied-root");
    var denied = new WindowsServiceController("NexoBar Telemetria Teste negada", deniedName);
    Check(denied.ReadLegacyTask() is { Exists: true, OtherUser: false }, "denied task: the task of an elevated registration is read as this user's (principal and XML readable)");
    bool mapped = false; try { denied.DeleteLegacyTask(); } catch (TaskAccessDeniedException) { mapped = true; }
    Check(mapped && denied.ReadLegacyTask().Exists, "denied task: the Scheduler refusal (E_ACCESSDENIED) becomes TaskAccessDeniedException and the task stays");
    Check(denied.RemoveLegacyTaskIfNexoBar(deniedRoot) is WindowsServiceController.RemovalFailed or WindowsServiceController.NotNexoBar && denied.ReadLegacyTask().Exists, "denied task: the administrator helper without administrator removes nothing");
    denied.StopService(deniedRoot); Check(true, "denied task: stopping it is allowed (read, run and stop)");
    var asNew = new WindowsServiceController(deniedName); bool mappedRegister = false;
    try { asNew.RegisterTask(new TaskDefinition(Path.Combine(Environment.SystemDirectory, "cmd.exe"), "/c exit 0", Environment.SystemDirectory)); } catch (TaskAccessDeniedException) { mappedRegister = true; }
    Check(mappedRegister, "denied task: updating it is refused with TaskAccessDeniedException too (the new task, if it was registered elevated)");
}

// Real Task Scheduler (opt-in: --tarefa-real) and real process matching (--nucleo <pasta com nexobar-telemetria.exe>)
if (realTask && OperatingSystem.IsWindows())
{
    string testTask = "NexoBar Telemetria Teste " + Guid.NewGuid().ToString("N")[..8]; var real = new WindowsServiceController(testTask, testTask + " antiga");
    string cmd = Path.Combine(Environment.SystemDirectory, "cmd.exe");
    try
    {
        Check(!real.ReadTask().Exists, "real task: absent before");
        var pingDef = new TaskDefinition(cmd, "/c ping -n 60 127.0.0.1 >nul", Environment.SystemDirectory);
        real.RegisterTask(pingDef); var registered = real.ReadTask();
        Check(registered.Exists && registered.Enabled && !registered.Running && registered.Definition == pingDef, "real task: created without elevation, enabled, with the requested action");
        real.RegisterTask(pingDef with { Arguments = "/c ping -n 61 127.0.0.1 >nul" });
        Check(real.ReadTask().Definition!.Arguments == "/c ping -n 61 127.0.0.1 >nul", "real task: register again updates in place");
        real.StartTask(); for (int i = 0; i < 40 && !real.ReadTask().Running; i++) Thread.Sleep(250);
        Check(real.ReadTask().Running, "real task: started");
        real.StopService(Path.Combine(baseDir, "no-such-root")); for (int i = 0; i < 40 && real.ReadTask().Running; i++) Thread.Sleep(250);
        Check(!real.ReadTask().Running, "real task: StopService ends the running task");
    }
    finally { real.DeleteTask(); }
    Check(!real.ReadTask().Exists, "real task: deleted");
    // The descriptor of a task this setup registers: the user has an explicit ACE of full control, so the owner (Administrators when the setup ran elevated) does not decide.
    string legacyTest = "NexoBar Serviço Teste " + Guid.NewGuid().ToString("N")[..8]; var legacyReal = new WindowsServiceController(legacyTest); var helperReal = new WindowsServiceController(testTask, legacyTest);
    string helperRoot = Path.Combine(baseDir, "helper-root-" + Guid.NewGuid().ToString("N")), legacyImage = Path.Combine(helperRoot, "versions", "0.7.4", "nucleo", "nexobar-servico.exe");
    try
    {
        legacyReal.RegisterTask(new TaskDefinition(legacyImage, "servico", Path.GetDirectoryName(legacyImage)!));
        bool explicitFull = false;
        using (var me = System.Security.Principal.WindowsIdentity.GetCurrent())
            foreach (System.Security.AccessControl.FileSystemAccessRule rule in new FileInfo(Path.Combine(Environment.SystemDirectory, "Tasks", legacyTest)).GetAccessControl().GetAccessRules(true, false, typeof(System.Security.Principal.SecurityIdentifier)))
                if (rule.IdentityReference.Value == me.User!.Value && rule.AccessControlType == System.Security.AccessControl.AccessControlType.Allow && (rule.FileSystemRights & System.Security.AccessControl.FileSystemRights.FullControl) == System.Security.AccessControl.FileSystemRights.FullControl) explicitFull = true;
        Check(explicitFull, "real task: the descriptor has an explicit full-control ACE for this user");
        Check(helperReal.RemoveLegacyTaskIfNexoBar(Path.Combine(baseDir, "other-root")) == WindowsServiceController.NotNexoBar && helperReal.ReadLegacyTask().Exists, "real helper: a legacy-named task that does not run a NexoBar image of this root is left alone");
        Check(helperReal.RemoveLegacyTaskIfNexoBar(helperRoot) == WindowsServiceController.Removed && !helperReal.ReadLegacyTask().Exists, "real helper: the legacy task of this user and root is removed");
        Check(helperReal.RemoveLegacyTaskIfNexoBar(helperRoot) == WindowsServiceController.Removed, "real helper: a task that is already gone is not an error");
        legacyReal.RegisterTask(new TaskDefinition(cmd, "/c exit 0", Environment.SystemDirectory));
        Check(helperReal.RemoveLegacyTaskIfNexoBar(helperRoot) == WindowsServiceController.NotNexoBar && helperReal.ReadLegacyTask().Exists, "real helper: a task of that name running something else is not removed");
    }
    finally { legacyReal.DeleteTask(); }
    if (nucleoDir is not null)
    {
        string source = Path.Combine(Path.GetFullPath(nucleoDir), "nexobar-telemetria.exe");
        string realRoot = Path.Combine(baseDir, "real-root-" + Guid.NewGuid().ToString("N")), decoyDir = Path.Combine(baseDir, "decoy-" + Guid.NewGuid().ToString("N"));
        string inRoot = Path.Combine(realRoot, "versions", "0.7.5", "nucleo"); Directory.CreateDirectory(inRoot); Directory.CreateDirectory(decoyDir);
        File.Copy(source, Path.Combine(inRoot, "nexobar-telemetria.exe")); File.Copy(source, Path.Combine(decoyDir, "nexobar-telemetria.exe"));
        System.Diagnostics.Process Launch(string exe, string name)
        {
            var info = new System.Diagnostics.ProcessStartInfo(exe, "servico --sintetico") { UseShellExecute = false, CreateNoWindow = true };
            info.Environment["TELEMETRIA_DIR"] = Path.Combine(baseDir, name, "tel"); info.Environment["NEXOBAR_CONFIG"] = Path.Combine(baseDir, name, "cfg");
            return System.Diagnostics.Process.Start(info)!;
        }
        using var mine = Launch(Path.Combine(inRoot, "nexobar-telemetria.exe"), "svc-mine"); using var decoy = Launch(Path.Combine(decoyDir, "nexobar-telemetria.exe"), "svc-decoy");
        for (int i = 0; i < 40 && !(File.Exists(Path.Combine(baseDir, "svc-mine", "tel", "estado.json")) && File.Exists(Path.Combine(baseDir, "svc-decoy", "tel", "estado.json"))); i++) Thread.Sleep(250);
        Check(!mine.HasExited && !decoy.HasExited, "real process: both synthetic services are running");
        try
        {
            new WindowsServiceController(testTask).StopService(realRoot);
            Check(mine.HasExited && !decoy.HasExited, "real process: StopService ends the service of this root and leaves another one alone");
        }
        finally { if (!decoy.HasExited) decoy.Kill(true); if (!mine.HasExited) mine.Kill(true); }
    }
}
Console.WriteLine($"PASS {checks} checks. File transactions isolated; Store/MSIX/certificate services SIMULATED, no real deployment/trust/shortcuts." + (realTask ? " Real Task Scheduler exercised with a throwaway task." : ""));

sealed class FakeController : IServiceController
{
    public string TaskName => "NexoBar Telemetria";
    public string LegacyTaskName => "NexoBar Serviço";
    public TaskInfo Info = TaskInfo.Missing, Legacy = TaskInfo.Missing; public List<string> Events = []; public Action<string>? OnEvent; public bool ThrowRegister, ThrowStop, ThrowStart, ThrowDeleteLegacy, DenyDeleteLegacy; public int RegisterCalls, ThrowRegisterTimes;
    public TaskInfo ReadTask() => Info;
    public TaskInfo ReadLegacyTask() => Legacy;
    // Like the real controller: the legacy task of another user is not touched.
    public void StopService(string installRoot)
    {
        Record("stop"); if (ThrowStop) throw new IOException("stop recusado");
        Info = Info with { Running = false }; if (!Legacy.OtherUser) Legacy = Legacy with { Running = false };
    }
    public void RegisterTask(TaskDefinition definition, bool enabled = true)
    {
        Record("register:" + definition.Command); if (ThrowRegister && !definition.Command.Contains("0.6.0")) throw new IOException("registro recusado");
        if (ThrowRegisterTimes > 0) { ThrowRegisterTimes--; throw new IOException("registro recusado"); }
        RegisterCalls++; Info = new(true, enabled, Info.Running, definition);
    }
    public void StartTask() { Record("start"); if (ThrowStart) throw new IOException("start recusado"); Info = Info with { Running = true }; }
    public void StartLegacyTask() { Record("start-legacy"); Legacy = Legacy with { Running = true }; }
    public void DeleteTask() { Record("delete"); Info = TaskInfo.Missing; }
    public void DeleteLegacyTask() { Record("delete-legacy"); if (DenyDeleteLegacy) throw new TaskAccessDeniedException(LegacyTaskName); if (ThrowDeleteLegacy) throw new IOException("remoção recusada"); Legacy = TaskInfo.Missing; }
    void Record(string e) { Events.Add(e); OnEvent?.Invoke(e); }
}

sealed class FakeServices : IInstallServices
{
    public FakeController? Controller; public IServiceController? Service => Controller;
    // The administrator helper of the legacy task: true removes it (the elevated token is allowed), false is a helper that failed, null is no administrator (UAC refused).
    public bool? Elevation; public int ElevationCalls;
    public Task<bool?> DeleteLegacyTaskElevatedAsync(CancellationToken cancellationToken)
    { ElevationCalls++; Controller!.Events.Add("elevated-delete-legacy"); if (Elevation == true) { Controller.DenyDeleteLegacy = false; Controller.Legacy = TaskInfo.Missing; } return Task.FromResult(Elevation); }
    public bool Running, ThrowWidget; public int WidgetCalls; public Action? OnShortcut; public ComponentResult Result = new(true, "simulated");
    public bool IsAppRunning() => Running;
    public byte[] CreateShortcut(string executable) { OnShortcut?.Invoke(); return Encoding.UTF8.GetBytes("NEXOBAR:" + executable); }
    public bool OwnsShortcut(byte[] content, string root) => Encoding.UTF8.GetString(content).StartsWith("NEXOBAR:" + root, StringComparison.Ordinal);
    public string? Protocol; public bool ThrowProtocol; public int ProtocolWrites;
    public string? ReadProtocolCommand() => Protocol;
    public void WriteProtocol(string executable) { if (ThrowProtocol) throw new IOException("registro simulado recusou"); ProtocolWrites++; Protocol = NexoBar.Core.AppProtocol.CommandFor(executable); }
    public void RemoveProtocol() => Protocol = null;
    public Task<ComponentResult> EnsureWidgetAsync(string package, CancellationToken cancellationToken, IProgress<string>? progress)
    { WidgetCalls++; if (ThrowWidget) throw new OperationCanceledException(); return Task.FromResult(Result); }
}

sealed class FakeWidgetPlatform : IWidgetPlatform
{
    public Version? Host, Companion; public int HostCalls, CompanionCalls; public bool ConfirmHost = true, ConfirmCompanion = true;
    public Version? HostVersion() => Host;
    public Version? CompanionVersion() => Companion;
    public Task<ComponentResult> EnsureHost(CancellationToken token, IProgress<string>? progress)
    { HostCalls++; if (ConfirmHost) Host = new(1, 2, 8, 0); return Task.FromResult(new ComponentResult(true, "simulated request exit0")); }
    public Task<ComponentResult> EnsureCompanion(string package, CancellationToken token, IProgress<string>? progress)
    { CompanionCalls++; if (ConfirmCompanion) Companion = InstallManifest.CompanionTarget; return Task.FromResult(new ComponentResult(true, "simulated request exit0")); }
}
