using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Security.Principal;
using System.Xml.Linq;

namespace NexoBar.Setup.Core;

// What the scheduled task runs. The installer builds it from the installed version folder; the user id comes from the controller.
public sealed record TaskDefinition(string Command, string Arguments, string WorkingDirectory);
// OtherUser: the task of that name belongs to another Windows user (access denied, or a principal that is not this user). The installer neither reads nor changes it.
public sealed record TaskInfo(bool Exists, bool Enabled, bool Running, TaskDefinition? Definition, bool OtherUser = false)
{
    public static readonly TaskInfo Missing = new(false, false, false, null);
    public static readonly TaskInfo OfAnotherUser = new(true, false, false, null, true);
}

public interface IServiceController
{
    string TaskName { get; }
    // The task an older NexoBar registered ("NexoBar Serviço", running nucleo\nexobar-servico.exe). The install replaces it by TaskName and removes it.
    string LegacyTaskName { get; }
    TaskInfo ReadTask();
    TaskInfo ReadLegacyTask();
    // Ends both tasks and any service process of this install root (versions\*\nucleo\, old and new names), and waits until the files are free.
    void StopService(string installRoot);
    // Creates or updates the per-user task (no elevation). enabled=false keeps (or registers) it disabled.
    void RegisterTask(TaskDefinition definition, bool enabled = true);
    void StartTask();
    void StartLegacyTask();
    void DeleteTask();
    void DeleteLegacyTask();
}

public static class ServiceLayout
{
    // Decision D1 (plan of the NAS telemetry): the per-machine service is "NexoBar Telemetria". The names below the line are what 0.7.4 installed before it.
    public const string TaskName = "NexoBar Telemetria";
    public const string ServiceExecutable = "nexobar-telemetria.exe", CliExecutable = "nexobar.exe", ServiceArguments = "servico";
    public const string LegacyTaskName = "NexoBar Serviço", LegacyServiceExecutable = "nexobar-servico.exe";
    public const string NucleoFolder = "nucleo";
    // Descriptor of the task file (RegisterTask sddl): SYSTEM, Administrators and the user have full control, so the owner does not decide who may delete it.
    public static string TaskSddl(string userSid) => "D:(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;" + userSid + ")";
    public static string NucleoDirectory(string versionFolder) => Path.Combine(versionFolder, NucleoFolder);
    public static TaskDefinition Definition(string versionFolder) =>
        new(Path.Combine(NucleoDirectory(versionFolder), ServiceExecutable), ServiceArguments, NucleoDirectory(versionFolder));
    // True for a process image inside <root>\versions\<v>\nucleo\.
    public static bool IsNucleoImage(string? path, string installRoot)
    {
        if (string.IsNullOrEmpty(path) || string.IsNullOrEmpty(installRoot)) return false;
        string versions = Path.GetFullPath(Path.Combine(installRoot, "versions")).TrimEnd(Path.DirectorySeparatorChar) + Path.DirectorySeparatorChar;
        string full = Path.GetFullPath(path);
        if (!full.StartsWith(versions, StringComparison.OrdinalIgnoreCase)) return false;
        string[] parts = full[versions.Length..].Split(Path.DirectorySeparatorChar);
        return parts.Length == 3 && parts[1].Equals(NucleoFolder, StringComparison.OrdinalIgnoreCase) &&
            (parts[2].Equals(ServiceExecutable, StringComparison.OrdinalIgnoreCase) || parts[2].Equals(LegacyServiceExecutable, StringComparison.OrdinalIgnoreCase) || parts[2].Equals(CliExecutable, StringComparison.OrdinalIgnoreCase));
    }
}

public static class ServiceTaskXml
{
    static readonly XNamespace Ns = "http://schemas.microsoft.com/windows/2004/02/mit/task";
    public static string Build(TaskDefinition definition, string userId, bool enabled = true)
    {
        XElement E(string name, object? content = null) => new(Ns + name, content);
        var doc = new XDocument(new XDeclaration("1.0", "UTF-16", null),
            new XElement(Ns + "Task", new XAttribute("version", "1.4"),
                E("RegistrationInfo", new object[] { E("Author", "NexoBar"), E("Description", "Mantém o serviço de telemetria do NexoBar (um por usuário). Sem elevação, sem janela.") }),
                E("Triggers", E("LogonTrigger", new object[] { E("Enabled", "true"), E("UserId", userId) })),
                E("Principals", new XElement(Ns + "Principal", new XAttribute("id", "Author"),
                    E("UserId", userId), E("LogonType", "InteractiveToken"), E("RunLevel", "LeastPrivilege"))),
                E("Settings", new object[] {
                    E("MultipleInstancesPolicy", "IgnoreNew"), E("DisallowStartIfOnBatteries", "false"), E("StopIfGoingOnBatteries", "false"),
                    E("AllowHardTerminate", "true"), E("StartWhenAvailable", "true"), E("RunOnlyIfNetworkAvailable", "false"),
                    E("IdleSettings", new object[] { E("StopOnIdleEnd", "false"), E("RestartOnIdle", "false") }),
                    E("AllowStartOnDemand", "true"), E("Enabled", enabled ? "true" : "false"), E("Hidden", "true"), E("RunOnlyIfIdle", "false"), E("WakeToRun", "false"),
                    E("ExecutionTimeLimit", "PT0S"), E("Priority", "7"),
                    E("RestartOnFailure", new object[] { E("Interval", "PT1M"), E("Count", "999") }) }),
                new XElement(Ns + "Actions", new XAttribute("Context", "Author"),
                    E("Exec", new object[] { E("Command", definition.Command), E("Arguments", definition.Arguments), E("WorkingDirectory", definition.WorkingDirectory) }))));
        return doc.Declaration + Environment.NewLine + doc.Root;
    }
    // The principal of the task; null when the XML has none.
    public static string? ReadUserId(string xml)
    {
        try { return XDocument.Parse(xml).Descendants(Ns + "Principal").FirstOrDefault()?.Element(Ns + "UserId")?.Value is { Length: > 0 } id ? id : null; }
        catch (System.Xml.XmlException) { return null; }
    }
    // True when the principal is this user by name, by SID or by the bare account name (the Scheduler stores "work" for tasks other tools made, "PC\work" for ours);
    // a task without a principal is treated as this user's.
    public static bool IsUser(string? taskUserId, string name, string sid)
    {
        if (taskUserId is null || string.Equals(taskUserId, name, StringComparison.OrdinalIgnoreCase) || string.Equals(taskUserId, sid, StringComparison.OrdinalIgnoreCase)) return true;
        return !taskUserId.Contains('\\') && !taskUserId.Contains('@') && string.Equals(taskUserId, name[(name.LastIndexOf('\\') + 1)..], StringComparison.OrdinalIgnoreCase);
    }
    // The action of a task written by this installer or by hand; null when it has no Exec action.
    public static TaskDefinition? ReadDefinition(string xml)
    {
        try
        {
            var exec = XDocument.Parse(xml).Descendants(Ns + "Exec").FirstOrDefault();
            if (exec?.Element(Ns + "Command")?.Value is not { Length: > 0 } command) return null;
            return new(command.Trim('"'), exec.Element(Ns + "Arguments")?.Value ?? "", exec.Element(Ns + "WorkingDirectory")?.Value ?? "");
        }
        catch (System.Xml.XmlException) { return null; }
    }
}

public sealed class OtherUserTaskException(string name) : IOException("A tarefa \"" + name + "\" pertence a outro usuário do Windows; o NexoBar não a altera.");
// The task is this user's (principal and readable), but the Task Scheduler refuses to change or delete it for this token. A task registered by an elevated process has
// BUILTIN\Administrators as owner and gives the user only read, run and stop (measured, issue 61); only an administrator changes or removes it.
public sealed class TaskAccessDeniedException(string name) : IOException("A tarefa \"" + name + "\" foi recusada pelo Agendador de Tarefas; em geral ela foi registrada por um processo elevado (administrador), e só um administrador a altera ou remove.");

// Task Scheduler through COM: no schtasks.exe, no UTF-16 files, and the accented task name is passed as a string.
[System.Runtime.Versioning.SupportedOSPlatform("windows")]
public sealed class WindowsServiceController(string taskName = ServiceLayout.TaskName, string legacyTaskName = ServiceLayout.LegacyTaskName) : IServiceController
{
    const int CreateOrUpdate = 6, InteractiveToken = 3, StateRunning = 4;
    const int FileNotFound = unchecked((int)0x80070002);
    public string TaskName => taskName;
    public string LegacyTaskName => legacyTaskName;
    static string UserId => WindowsIdentity.GetCurrent().Name;
    // The Scheduler gives the owner of a task full control and the principal only read. A task registered elevated is owned by Administrators, so the same user
    // with a standard token could neither update nor delete it. This descriptor names the user explicitly, so the owner no longer decides.
    static string UserSddl() { using var identity = WindowsIdentity.GetCurrent(); return ServiceLayout.TaskSddl(identity.User!.Value); }
    static bool IsMine(string xml) { using var identity = WindowsIdentity.GetCurrent(); return ServiceTaskXml.IsUser(ServiceTaskXml.ReadUserId(xml), identity.Name, identity.User?.Value ?? ""); }
    const int AccessDenied = unchecked((int)0x80070005);
    static bool IsDenied(Exception e) => e is UnauthorizedAccessException || (e is COMException c && c.HResult == AccessDenied);
    static OtherUserTaskException OtherUserTask(string name) => new(name);
    static T WithFolder<T>(Func<dynamic, T> action)
    {
        object? service = null, folder = null;
        try
        {
            service = Activator.CreateInstance(Type.GetTypeFromProgID("Schedule.Service") ?? throw new IOException("Agendador de Tarefas indisponível."));
            ((dynamic)service!).Connect(); folder = ((dynamic)service).GetFolder("\\"); return action(folder);
        }
        finally { if (folder is not null) Marshal.FinalReleaseComObject(folder); if (service is not null) Marshal.FinalReleaseComObject(service); }
    }
    // The dynamic COM binder maps 0x80070002 to FileNotFoundException; a raw COMException keeps the HRESULT.
    static bool IsNotFound(Exception e) => e is FileNotFoundException || (e is COMException c && c.HResult == FileNotFound);
    // Not found is null; a task this user cannot open (another user's) or whose principal is another user is refused with OtherUserTask.
    static dynamic? Find(dynamic folder, string name)
    {
        object? task;
        try { task = folder.GetTask(name); }
        catch (Exception e) when (IsNotFound(e)) { return null; }
        catch (Exception e) when (IsDenied(e)) { throw OtherUserTask(name); }
        bool mine;
        try { mine = IsMine((string)((dynamic)task!).Xml); }
        catch (Exception e) when (IsDenied(e)) { Marshal.FinalReleaseComObject(task!); throw OtherUserTask(name); }
        if (!mine) { Marshal.FinalReleaseComObject(task!); throw OtherUserTask(name); }
        return task;
    }
    public TaskInfo ReadTask() => Read(taskName);
    public TaskInfo ReadLegacyTask() => Read(legacyTaskName);
    static TaskInfo Read(string name)
    {
        try
        {
            return WithFolder(folder =>
            {
                object? task = Find(folder, name);
                if (task is null) return TaskInfo.Missing;
                try { dynamic t = task; return new TaskInfo(true, (bool)t.Enabled, (int)t.State == StateRunning, ServiceTaskXml.ReadDefinition((string)t.Xml)); }
                finally { Marshal.FinalReleaseComObject(task); }
            });
        }
        catch (OtherUserTaskException) { return TaskInfo.OfAnotherUser; }
    }
    public void RegisterTask(TaskDefinition definition, bool enabled = true) => WithFolder(folder =>
    {
        // CreateOrUpdate would overwrite another user's task of the same name: look first (Find refuses it).
        object? existing = Find(folder, taskName); if (existing is not null) Marshal.FinalReleaseComObject(existing);
        object? registered;
        try { registered = folder.RegisterTask(taskName, ServiceTaskXml.Build(definition, UserId, enabled), CreateOrUpdate, null, null, InteractiveToken, UserSddl()); }
        catch (Exception e) when (IsDenied(e) && existing is not null) { throw new TaskAccessDeniedException(taskName); }
        if (registered is not null) Marshal.FinalReleaseComObject(registered);
        return true;
    });
    public void StartTask() => Start(taskName);
    public void StartLegacyTask() => Start(legacyTaskName);
    static void Start(string name) => WithFolder(folder =>
    {
        object? task = Find(folder, name) ?? throw new IOException("Tarefa " + name + " ausente.");
        try { object? running = ((dynamic)task).Run(null); if (running is not null) Marshal.FinalReleaseComObject(running); return true; }
        finally { Marshal.FinalReleaseComObject(task); }
    });
    public void DeleteTask() => Delete(taskName);
    public void DeleteLegacyTask() => Delete(legacyTaskName);
    static void Delete(string name) => WithFolder(folder =>
    {
        object? existing = Find(folder, name); if (existing is not null) Marshal.FinalReleaseComObject(existing);
        try { folder.DeleteTask(name, 0); }
        catch (Exception e) when (IsNotFound(e)) { }
        catch (Exception e) when (IsDenied(e)) { throw new TaskAccessDeniedException(name); }
        return true;
    });
    // The administrator helper of the setup (runs elevated, accepts nothing from the caller): removes the legacy task only when it is this user's and runs a NexoBar
    // core image under this install root, so an elevated token never deletes another user's task or an unrelated task of the same name.
    public const int Removed = 0, NotThisUser = 2, NotNexoBar = 3, RemovalFailed = 4;
    public int RemoveLegacyTaskIfNexoBar(string installRoot)
    {
        try
        {
            return WithFolder(folder =>
            {
                object? task;
                try { task = Find(folder, legacyTaskName); } catch (OtherUserTaskException) { return NotThisUser; }
                if (task is null) return Removed;
                string xml;
                try { xml = (string)((dynamic)task).Xml; } finally { Marshal.FinalReleaseComObject(task); }
                if (ServiceTaskXml.ReadDefinition(xml) is not { } definition || !ServiceLayout.IsNucleoImage(definition.Command, installRoot)) return NotNexoBar;
                try { folder.DeleteTask(legacyTaskName, 0); } catch (Exception e) when (IsNotFound(e)) { }
                return Removed;
            });
        }
        catch (Exception e) when (e is COMException or UnauthorizedAccessException or IOException) { return RemovalFailed; }
    }
    public void StopService(string installRoot)
    {
        foreach (string name in new[] { taskName, legacyTaskName })
            WithFolder(folder =>
            {
                // The legacy task of another Windows user is neither read nor stopped: Find refuses it.
                object? task;
                try { task = Find(folder, name); } catch (OtherUserTaskException) { return true; }
                if (task is null) return true;
                try { if ((int)((dynamic)task).State == StateRunning) ((dynamic)task).Stop(0); }
                finally { Marshal.FinalReleaseComObject(task); }
                return true;
            });
        // The task may have been stopped already (or started by hand): the process image decides.
        var deadline = DateTime.UtcNow.AddSeconds(15);
        while (true)
        {
            var alive = new List<Process>();
            foreach (string name in new[] { "nexobar-telemetria", "nexobar-servico", "nexobar" })
                foreach (var process in Process.GetProcessesByName(name))
                {
                    string? path = null;
                    try { path = process.MainModule?.FileName; } catch (Exception e) when (e is System.ComponentModel.Win32Exception or InvalidOperationException) { }
                    if (ServiceLayout.IsNucleoImage(path, installRoot)) { alive.Add(process); try { process.Kill(true); } catch (Exception e) when (e is InvalidOperationException or System.ComponentModel.Win32Exception) { } }
                    else process.Dispose();
                }
            foreach (var process in alive) { process.WaitForExit(3000); }
            bool still = alive.Any(p => !p.HasExited);
            foreach (var process in alive) process.Dispose();
            if (!still) return;
            if (DateTime.UtcNow > deadline) throw new IOException("O serviço do NexoBar não encerrou: feche nexobar-telemetria.exe (ou nexobar-servico.exe, da versão anterior) e tente de novo.");
        }
    }
}
