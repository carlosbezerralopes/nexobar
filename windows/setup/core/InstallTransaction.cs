using System.Text.Json;

namespace NexoBar.Setup.Core;

public sealed class InstallTransaction(InstallEnvironment environment, InstallManifest manifest, string manifestHash)
{
    public InstallState? ReadState()
    {
        SafePaths.NoReparseParents(environment.StatePath);
        if (!File.Exists(environment.StatePath)) return null;
        try { return JsonSerializer.Deserialize<InstallState>(File.ReadAllBytes(environment.StatePath)) ?? throw new JsonException(); }
        catch (JsonException e) { throw new IOException("Recibo desconhecido; instalação interrompida para preservar o estado.", e); }
    }
    public InstallPlan Plan(bool serviceOnly = false) => InstallPlan.Create(manifest, environment.Root, ReadState(), manifestHash, serviceOnly);
    public async Task<InstallResult> ExecuteAsync(Func<Stream> openPayload, InstallOptions options,
        byte[]? observedPreferences, CancellationToken cancellationToken, IProgress<string>? progress = null)
    {
        // Service only: the app, its shortcuts, protocol key, preferences and companion are never read or written; the service is always requested.
        bool only = options.ServiceOnly;
        if (only) options = options with { BarEnabled = null, TrayEnabled = null, WidgetEnabled = null, AutoStart = null, Service = true };
        var messages = new List<string>(); var plan = Plan(only);
        if (plan.Refused) throw new IOException(plan.Message);
        if (!only && environment.Services.IsAppRunning()) throw new IOException("NexoBar está em execução. Use Sair no aplicativo e depois Verificar novamente.");
        if (!only && !PreferencesPatch.Matches(environment.Preferences, observedPreferences)) throw new IOException("As preferências mudaram. Verifique novamente.");
        var prefs = only ? new PreparedPreferences(observedPreferences, null, null) : PreferencesPatch.Prepare(observedPreferences, options);
        if (prefs.Warning is not null) messages.Add(prefs.Warning);
        SafePaths.NoReparseParents(environment.Root);
        Directory.CreateDirectory(environment.Root);
        FileStream? held = null;
        string lockPath = Path.Combine(environment.Root, ".install.lock");
        try { AtomicFiles.Retry(() => held = new FileStream(lockPath, FileMode.OpenOrCreate, FileAccess.ReadWrite, FileShare.None), lockPath); }
        catch (IOException e) { throw new IOException("Outra instalação do NexoBar está em andamento. " + e.Message, e); }
        using var installLock = held!;
        // Recompute after the single-writer lock; a competing installer may have just committed.
        plan = Plan(only);
        if (plan.Refused) throw new IOException(plan.Message);
        string staging = Path.Combine(environment.Root, ".staging-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(staging);
        var rollback = new Stack<Action>(); bool appCommitted = false; bool createdTarget = false; string? replaced = null;
        try
        {
            progress?.Report("Conferindo todos os arquivos do pacote…");
            using (var stream = openPayload()) manifest.ExtractVerified(stream, staging, cancellationToken, only ? InstallManifest.IsNucleoFile : null);
            cancellationToken.ThrowIfCancellationRequested();
            if (!only && environment.Services.IsAppRunning()) throw new IOException("Use Sair no NexoBar e Verificar novamente.");
            var stateBefore = ReadOptional(environment.StatePath);
            byte[]? shortcutBefore = null, startupBefore = null, shortcut = null;
            string exe = InstallPlan.ExecutableOf(plan.Target, only);
            if (!only)
            {
                shortcutBefore = ReadOptional(environment.StartMenuShortcut);
                startupBefore = options.AutoStart is null ? null : ReadOptional(environment.StartupShortcut);
                CheckShortcut(shortcutBefore); if (options.AutoStart is not null) CheckShortcut(startupBefore);
                shortcut = environment.Services.CreateShortcut(exe);
            }
            cancellationToken.ThrowIfCancellationRequested();
            progress?.Report(plan.Message);
            // 5.4: the service stops after the payload is verified and before any folder moves; the task is retargeted after the commit.
            var service = environment.Services.Service; var taskBefore = service?.ReadTask() ?? TaskInfo.Missing;
            // The task of 0.7.4 ("NexoBar Serviço"): it is replaced by the new name and removed after the commit. Another user's is neither read nor stopped nor deleted.
            var legacyBefore = service?.ReadLegacyTask() ?? TaskInfo.Missing;
            bool legacyMine = legacyBefore.Exists && !legacyBefore.OtherUser;
            if (!legacyMine) legacyBefore = TaskInfo.Missing;
            // A task of that name that belongs to another Windows user is neither read nor stopped nor overwritten: this user's service stays pending.
            bool otherUserTask = taskBefore.OtherUser;
            if (otherUserTask) { taskBefore = TaskInfo.Missing; if (options.Service is true) messages.Add("Serviço de telemetria pendente: a tarefa \"" + service!.TaskName + "\" pertence a outro usuário do Windows e não foi alterada."); }
            // With no task under the new name, the legacy task is the service the user already has: its enabled and running state decides the new one.
            var existing = !taskBefore.Exists && legacyMine ? legacyBefore : taskBefore;
            bool manageService = service is not null && !otherUserTask && (options.Service is true || (options.Service is false && existing.Exists));
            // Only an explicit request turns a task on: a task the user disabled stays disabled, and is started only if it was running.
            bool enableTask = options.Service is true || !existing.Exists || existing.Enabled;
            bool serviceCurrent = manageService && plan.Kind == InstallKind.Reuse && taskBefore.Exists && taskBefore.Enabled == enableTask &&
                taskBefore.Definition == ServiceLayout.Definition(plan.Target) && !legacyMine;
            bool wasRunning = taskBefore.Running || legacyBefore.Running;
            // Run on a disabled task fails, so a disabled task is never started.
            bool startTask = enableTask && (options.Service is true ? !serviceCurrent || !wasRunning : wasRunning);
            // Puts the new-name task back as it was and restarts the legacy one when it was running; it stays registered until the commit.
            void RestoreServices()
            {
                RestoreTask(service!, taskBefore);
                if (legacyBefore.Running) service!.StartLegacyTask();
            }
            // After the commit: the same, except for a task that names a file the replaced folder took with it. In a Replace the folder an old task points into
            // IS the new one, and it carries only the new payload (a same-version folder from 0.7.4 held nexobar-servico.exe, the new one holds nexobar-telemetria.exe).
            // Putting that task back, or leaving it registered, would point it at nothing and restart it every minute. It is removed instead, the service stays
            // stopped and the message tells to run the installer again. A task whose definition cannot be read is not judged: only a readable command that is missing counts.
            void RestoreServicesAfterCommit()
            {
                bool Gone(TaskInfo t) => plan.Kind == InstallKind.Replace && t.Definition is { } d && !File.Exists(d.Command);
                try
                {
                    if (taskBefore.Exists && Gone(taskBefore))
                    {
                        service!.DeleteTask();
                        messages.Add("Serviço de telemetria parado: a tarefa \"" + service.TaskName + "\" apontava para " + taskBefore.Definition!.Command + ", que a substituição da pasta removeu; ela foi removida. Rode o instalador de novo para registrá-la.");
                    }
                    else RestoreTask(service!, taskBefore);
                }
                catch (Exception e) when (e is not OperationCanceledException) { messages.Add("Serviço de telemetria pendente: a tarefa \"" + service!.TaskName + "\" não voltou ao estado anterior (" + e.Message + ")."); }
                try
                {
                    if (legacyBefore.Exists && Gone(legacyBefore))
                    {
                        service!.DeleteLegacyTask();
                        messages.Add("Serviço de telemetria parado: a tarefa antiga \"" + service.LegacyTaskName + "\" apontava para " + legacyBefore.Definition!.Command + ", que a substituição da pasta removeu; ela foi removida. Rode o instalador de novo para registrar a tarefa \"" + service.TaskName + "\".");
                    }
                    else if (legacyBefore.Running) service!.StartLegacyTask();
                }
                catch (Exception e) when (e is not OperationCanceledException)
                {
                    messages.Add("Serviço de telemetria pendente: a tarefa antiga \"" + service!.LegacyTaskName + "\" não pôde ser tratada (" + e.Message + "). Se ela ainda aponta para um arquivo removido, remova-a com: schtasks /delete /tn \"" + service.LegacyTaskName + "\" /f");
                }
            }
            if (manageService && !serviceCurrent)
            {
                progress?.Report("Parando o serviço de telemetria…");
                try { service!.StopService(environment.Root); }
                catch { try { RestoreServices(); } catch (Exception) { /* the stop error below is the one that matters */ } throw; }
                rollback.Push(RestoreServices);
            }
            if (plan.Kind == InstallKind.Replace)
            {
                // Moved aside, not deleted, until the new version commits; rollback moves it back.
                string aside = Path.Combine(environment.Root, ".replaced-" + Guid.NewGuid().ToString("N"));
                SafePaths.NoReparseParents(plan.Target);
                AtomicFiles.Retry(() => Directory.Move(plan.Target, aside), plan.Target); replaced = aside;
                rollback.Push(() => { DeleteOwnedTree(plan.Target); AtomicFiles.Retry(() => Directory.Move(aside, plan.Target), aside); replaced = null; });
            }
            if (plan.Kind != InstallKind.Reuse)
            {
                Directory.CreateDirectory(Path.GetDirectoryName(plan.Target)!);
                AtomicFiles.Retry(() => Directory.Move(Path.Combine(staging, "app"), plan.Target), Path.Combine(staging, "app")); createdTarget = plan.Kind != InstallKind.Replace;
            }
            if (!only) WriteTracked(environment.StartMenuShortcut, shortcut!, shortcutBefore, rollback);
            byte[] stateAfter = JsonSerializer.SerializeToUtf8Bytes(new InstallState("NexoBar", manifest.Version, exe, manifestHash, InstallMode.Of(only)));
            WriteTracked(environment.StatePath, stateAfter, stateBefore, rollback);
            bool protocolPending = !only && WriteProtocolTracked(exe, rollback, messages);
            if (options.AutoStart is true) WriteTracked(environment.StartupShortcut, shortcut!, startupBefore, rollback);
            else if (options.AutoStart is false && startupBefore is not null)
            {
                if (!PreferencesPatch.Matches(environment.StartupShortcut, startupBefore)) throw new IOException("Inicialização automática mudou.");
                File.Delete(environment.StartupShortcut); rollback.Push(() => AtomicFiles.Write(environment.StartupShortcut, startupBefore, null));
            }
            if (PreferencesPatch.Write(environment.Preferences, prefs)) rollback.Push(() => RestoreIfUnchanged(environment.Preferences, prefs.After!, prefs.Before));
            appCommitted = true; rollback.Clear();
            progress?.Report("Aplicativo instalado.");
            bool serviceFailed = false, startFailed = otherUserTask && options.Service is true;
            if (manageService)
            {
                bool registered = serviceCurrent, started = false;
                if (!serviceCurrent)
                {
                    try { progress?.Report("Apontando a tarefa do serviço para a versão nova…"); service!.RegisterTask(ServiceLayout.Definition(plan.Target), enableTask); registered = true; }
                    catch (Exception e) when (e is not OperationCanceledException)
                    {
                        serviceFailed = true; messages.Add("Serviço de telemetria pendente: " + e.Message);
                        RestoreServicesAfterCommit();
                    }
                }
                if (registered && startTask)
                {
                    // The new definition stays even when Run fails: the task still starts the service at the next logon.
                    try { service!.StartTask(); started = true; }
                    catch (Exception e) when (e is not OperationCanceledException)
                    { startFailed = true; messages.Add("Serviço de telemetria pendente: a tarefa foi registrada, mas não iniciou (" + e.Message + "). Ela sobe o serviço no próximo logon."); }
                }
                // The new task is in place: the 0.7.4 task goes away, or both would start at the next logon and the second service would exit with code 3.
                if (registered && legacyMine)
                {
                    try { service!.DeleteLegacyTask(); messages.Add("Tarefa antiga \"" + service.LegacyTaskName + "\" substituída por \"" + service.TaskName + "\"."); }
                    catch (TaskAccessDeniedException)
                    {
                        var legacyService = service!;
                        // Registered by an elevated process (0.7.4 installed from an administrator session): the standard token reads, runs and stops it, but cannot delete it.
                        // This one step asks for an administrator; everything else already ran without elevation.
                        progress?.Report("Removendo a tarefa antiga \"" + legacyService.LegacyTaskName + "\": o Windows pedirá administrador.");
                        bool? removed = null;
                        try { removed = await environment.Services.DeleteLegacyTaskElevatedAsync(cancellationToken); }
                        catch (Exception e) when (e is not OperationCanceledException) { removed = false; }
                        if (removed == true && !legacyService.ReadLegacyTask().Exists) messages.Add("Tarefa antiga \"" + legacyService.LegacyTaskName + "\" substituída por \"" + legacyService.TaskName + "\" (removida com administrador).");
                        else
                        {
                            serviceFailed = true;
                            messages.Add("Serviço de telemetria pendente: a tarefa antiga \"" + legacyService.LegacyTaskName + "\" não foi removida: o Agendador de Tarefas recusou (acesso negado). Em geral a tarefa foi registrada por um processo elevado, e só um administrador a remove. " +
                                (removed is null ? "O setup pediu administrador e não o obteve (UAC recusado ou sem área de trabalho interativa). " : "A remoção como administrador falhou. ") +
                                "Num terminal aberto como administrador, rode: schtasks /delete /tn \"" + legacyService.LegacyTaskName + "\" /f — ou rode o instalador de novo e aprove o UAC.");
                        }
                    }
                    catch (Exception e) when (e is not OperationCanceledException)
                    { serviceFailed = true; messages.Add("Serviço de telemetria pendente: a tarefa antiga \"" + service!.LegacyTaskName + "\" não foi removida (" + e.Message + "). Remova-a com: schtasks /delete /tn \"" + service.LegacyTaskName + "\" /f"); }
                }
                if (registered && !startFailed)
                {
                    bool active = enableTask && (started || serviceCurrent && taskBefore.Running);
                    messages.Add(active ? "Serviço de telemetria ativo pela tarefa \"" + service!.TaskName + "\"."
                        : "Tarefa \"" + service!.TaskName + "\" atualizada para a versão nova; continua " + (enableTask ? "parada." : "desabilitada e parada."));
                }
            }
            // A task that could not be moved still points at the previous version: that folder stays.
            if (RemovePrevious(plan.Target, replaced, keepPrevious: serviceFailed) is { } leftover) messages.Add(leftover);
            // A failed service step does not skip the companion: each pending item is reported and the run is incomplete.
            bool complete = !serviceFailed && !startFailed;
            if (options.WidgetEnabled is true)
            {
                try
                {
                    var result = await environment.Services.EnsureWidgetAsync(Path.Combine(staging, "companion", "NexoBar.Widget.msix"), cancellationToken, progress);
                    messages.Add(result.Message);
                    complete &= result.Success;
                }
                catch (Exception e) { messages.Add("WidBar/companion pendente: " + e.Message); complete = false; }
            }
            return new(true, complete && prefs.Warning is null && !protocolPending, exe, messages);
        }
        catch (Exception failure)
        {
            if (!appCommitted)
            {
                var errors = new List<Exception>();
                foreach (var undo in rollback) { try { undo(); } catch (Exception e) { errors.Add(e); } }
                if (createdTarget && errors.Count == 0) DeleteOwnedTree(plan.Target);
                if (errors.Count != 0)
                    throw new IOException("Instalação interrompida; rollback incompleto. A versão preparada foi preservada para revisão. " + string.Join("; ", errors.Select(e => e.Message)), new AggregateException([failure, .. errors]));
            }
            throw;
        }
        finally { DeleteOwnedTree(staging); }
    }
    // After commit the replaced copy goes away. The newest older version stays for RetentionDays (rollback and a task that
    // still points at it); everything else is deleted. A locked leftover is reported, not fatal.
    public const int RetentionDays = 14;
    string? RemovePrevious(string target, string? replaced, bool keepPrevious = false)
    {
        var failed = new List<string>();
        var others = Directory.EnumerateDirectories(Path.Combine(environment.Root, "versions"))
            .Where(d => !string.Equals(Path.GetFullPath(d), Path.GetFullPath(target), StringComparison.OrdinalIgnoreCase)).ToList();
        string? keep = others.Where(d => Version.TryParse(Path.GetFileName(d), out _)).OrderByDescending(d => Version.Parse(Path.GetFileName(d))).FirstOrDefault();
        // The 14 days count from when the version was replaced, not from when it was installed: the first run that finds it
        // as the previous version writes the marker; only a later run past the deadline removes it.
        if (keep is not null && !keepPrevious && ReplacedLongAgo(keep)) keep = null;
        var folders = others.Where(d => keepPrevious ? false : !string.Equals(d, keep, StringComparison.OrdinalIgnoreCase)).ToList();
        // Safe even with keepPrevious: no task points into the replaced copy. A task that named a file in that folder was removed after the commit
        // (RestoreServicesAfterCommit), and the others point to the new folder or to a previous version, which keepPrevious keeps.
        if (replaced is not null) folders.Add(replaced);
        foreach (string folder in folders)
        {
            try { AtomicFiles.Retry(() => DeleteOwnedTree(folder), folder); }
            catch (Exception e) when (e is IOException or UnauthorizedAccessException) { failed.Add(Path.GetFileName(folder)); }
        }
        return failed.Count == 0 ? null : "Versões anteriores não removidas (em uso): " + string.Join(", ", failed);
    }
    public const string ReplacedMarker = ".substituida-em";
    static bool ReplacedLongAgo(string folder)
    {
        string marker = Path.Combine(folder, ReplacedMarker);
        try
        {
            if (File.Exists(marker) && DateTime.TryParse(File.ReadAllText(marker).Trim(), System.Globalization.CultureInfo.InvariantCulture, System.Globalization.DateTimeStyles.RoundtripKind, out var when))
                return DateTime.UtcNow - when.ToUniversalTime() > TimeSpan.FromDays(RetentionDays);
            File.WriteAllText(marker, DateTime.UtcNow.ToString("o", System.Globalization.CultureInfo.InvariantCulture));
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { }
        return false;
    }
    // Puts the task back as it was and restarts it when it was running.
    static void RestoreTask(IServiceController service, TaskInfo before)
    {
        if (!before.Exists) { service.DeleteTask(); return; }
        if (before.Definition is not null) service.RegisterTask(before.Definition, before.Enabled);
        if (before.Running) service.StartTask();
    }
    // nexobar: in HKCU. A key of another application is kept; a write failure is a pending item, not a failed install.
    bool WriteProtocolTracked(string exe, Stack<Action> rollback, List<string> messages)
    {
        var services = environment.Services;
        try
        {
            string? current = services.ReadProtocolCommand();
            if (current is not null && !NexoBar.Core.AppProtocol.IsOwned(current, environment.Root))
            {
                messages.Add("Protocolo nexobar: de outro aplicativo foi preservado; o clique no widget só abre o NexoBar quando ele está aberto.");
                return false;
            }
            if (current == NexoBar.Core.AppProtocol.CommandFor(exe)) return false;
            services.WriteProtocol(exe);
            string? previous = current is not null && NexoBar.Core.AppProtocol.TryExecutable(current, out string old) ? old : null;
            rollback.Push(() => { if (previous is null) services.RemoveProtocol(); else services.WriteProtocol(previous); });
            return false;
        }
        catch (Exception e) when (e is not OperationCanceledException)
        {
            messages.Add("Protocolo nexobar pendente: " + e.Message);
            return true;
        }
    }
    // For the future uninstall flow: removes the key only when it belongs to NexoBar under this root.
    public static bool RemoveProtocolIfOwned(InstallEnvironment environment)
    {
        if (!NexoBar.Core.AppProtocol.IsOwned(environment.Services.ReadProtocolCommand(), environment.Root)) return false;
        environment.Services.RemoveProtocol(); return true;
    }
    void CheckShortcut(byte[]? before)
    { if (before is not null && !environment.Services.OwnsShortcut(before, environment.Root)) throw new IOException("Atalho existente desconhecido foi preservado."); }
    static byte[]? ReadOptional(string path) { SafePaths.NoReparseParents(path); return File.Exists(path) ? File.ReadAllBytes(path) : null; }
    static void WriteTracked(string path, byte[] after, byte[]? before, Stack<Action> rollback)
    {
        if (before is not null && before.AsSpan().SequenceEqual(after)) return;
        AtomicFiles.Write(path, after, before); rollback.Push(() => RestoreIfUnchanged(path, after, before));
    }
    static void RestoreIfUnchanged(string path, byte[] after, byte[]? before)
    {
        if (!PreferencesPatch.Matches(path, after)) return;
        if (before is null) File.Delete(path); else AtomicFiles.Write(path, before, after);
    }
    static void DeleteOwnedTree(string path)
    {
        SafePaths.NoReparseParents(path);
        if (!Directory.Exists(path)) return;
        foreach (var entry in Directory.EnumerateFileSystemEntries(path))
        {
            if ((File.GetAttributes(entry) & FileAttributes.ReparsePoint) != 0) throw new IOException("Limpeza suspensa: link inesperado.");
            if (Directory.Exists(entry)) DeleteOwnedTree(entry); else File.Delete(entry);
        }
        Directory.Delete(path);
    }
}
