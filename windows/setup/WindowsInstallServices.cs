using System.Diagnostics;
using System.Runtime.InteropServices;
using NexoBar.Setup.Core;

namespace NexoBar.Setup;

public sealed class WindowsInstallServices(PackageDeployment deployment) : IInstallServices
{
    public bool CompanionTrusted { get; set; }
    // NEXOBAR_SETUP_DIR moves every install location into a test folder: app root, preferences, Start menu and Startup shortcuts,
    // and the nexobar: key (a file instead of HKCU). The setup also forces the companion, the sensor service and the scheduled task off,
    // so a test never touches the Store, the certificate store, Program Files, the PawnIO driver or the real service.
    public static bool IsSandbox => Sandbox is not null;
    static readonly string? Sandbox = Environment.GetEnvironmentVariable("NEXOBAR_SETUP_DIR") is { Length: > 0 } dir ? Path.GetFullPath(dir) : null;
    public static InstallEnvironment EnvironmentForUser(WindowsInstallServices services)
    {
        if (Sandbox is not null)
        {
            services.root = Path.Combine(Sandbox, "programs");
            return new(services.root, Path.Combine(Sandbox, "prefs", "indicators.json"), Path.Combine(Sandbox, "menu", "NexoBar.lnk"), Path.Combine(Sandbox, "startup", "NexoBar.lnk"), services);
        }
        string local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        services.root = DefaultRoot;
        return new(services.root, Path.Combine(local, "NexoBar", "indicators.json"),
            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs), "NexoBar.lnk"),
            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Startup), "NexoBar.lnk"), services);
    }
    // The per-user install root; the elevated helper of the legacy task reads the same one.
    public static string DefaultRoot => Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs", "NexoBar");
    public Task<bool?> DeleteLegacyTaskElevatedAsync(CancellationToken cancellationToken) => LegacyTaskRemoval.RequestAsync();
    public IServiceController? Service { get; } = Sandbox is null ? new WindowsServiceController() : null;
    string root = "";
    // The app is NexoBar.exe under this install root. The core's nucleo\nexobar.exe has the same name apart from case and is not the app.
    IEnumerable<Process> AppProcesses()
    {
        using var current = Process.GetCurrentProcess();
        foreach (var p in Process.GetProcessesByName("NexoBar"))
        {
            bool mine = false;
            try
            {
                string? path = p.MainModule?.FileName;
                mine = p.SessionId == current.SessionId && path is not null && !ServiceLayout.IsNucleoImage(path, root) &&
                    (root.Length == 0 || NexoBar.Core.AppProtocol.IsOwned("\"" + path + "\" \"%1\"", root));
            }
            catch (Exception e) when (e is InvalidOperationException or System.ComponentModel.Win32Exception) { }
            if (mine) yield return p; else p.Dispose();
        }
    }
    public bool IsAppRunning() { foreach (var p in AppProcesses()) { p.Dispose(); return true; } return false; }
    // NexoBar keeps no unsaved state (preferences are written on change), so a running copy in this session is closed for the update.
    public bool CloseApp()
    {
        bool closed = false;
        foreach (var p in AppProcesses()) using (p)
            try { p.Kill(entireProcessTree: true); p.WaitForExit(5000); closed = true; }
            catch (Exception e) when (e is InvalidOperationException or System.ComponentModel.Win32Exception) { }
        return closed;
    }
    public byte[] CreateShortcut(string executable) => WithShortcut(null, link => {
        link.TargetPath = executable; link.WorkingDirectory = Path.GetDirectoryName(executable); link.Arguments = "";
        link.Description = "NexoBar — indicadores de hardware e cotas"; link.IconLocation = executable + ",0";
        link.Save(); return File.ReadAllBytes((string)link.FullName);
    });
    public bool OwnsShortcut(byte[] content, string root) => WithShortcut(content, link => {
        string target = Path.GetFullPath((string)link.TargetPath);
        string versions = Path.GetFullPath(Path.Combine(root, "versions")) + Path.DirectorySeparatorChar;
        return target.StartsWith(versions, StringComparison.OrdinalIgnoreCase) && Path.GetFileName(target).Equals("NexoBar.exe", StringComparison.OrdinalIgnoreCase) &&
            string.IsNullOrWhiteSpace((string)link.Arguments) && (string)link.Description == "NexoBar — indicadores de hardware e cotas";
    });
    static T WithShortcut<T>(byte[]? content, Func<dynamic, T> action)
    {
        string dir = Path.Combine(Path.GetTempPath(), "NexoBar", "shortcut", Guid.NewGuid().ToString("N"));
        SafePaths.NoReparseParents(dir); Directory.CreateDirectory(dir);
        string path = Path.Combine(dir, "NexoBar.lnk"); object? shell = null, link = null;
        try
        {
            if (content is not null) File.WriteAllBytes(path, content);
            shell = Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell") ?? throw new IOException("Shell COM indisponível."));
            link = ((dynamic)shell!).CreateShortcut(path); return action(link);
        }
        finally
        {
            if (link is not null) Marshal.FinalReleaseComObject(link); if (shell is not null) Marshal.FinalReleaseComObject(shell);
            if (File.Exists(path)) File.Delete(path); Directory.Delete(dir);
        }
    }
    static string SandboxProtocol => Path.Combine(Sandbox!, "protocol.txt");
    public string? ReadProtocolCommand()
    {
        if (Sandbox is not null) return File.Exists(SandboxProtocol) ? File.ReadAllText(SandboxProtocol) : null;
        using var key = Microsoft.Win32.Registry.CurrentUser.OpenSubKey(NexoBar.Core.AppProtocol.KeyPath + @"\shell\open\command");
        return key?.GetValue(null) as string;
    }
    public void WriteProtocol(string executable)
    {
        if (Sandbox is not null) { Directory.CreateDirectory(Sandbox); File.WriteAllText(SandboxProtocol, NexoBar.Core.AppProtocol.CommandFor(executable)); return; }
        using var root = Microsoft.Win32.Registry.CurrentUser.CreateSubKey(NexoBar.Core.AppProtocol.KeyPath);
        root.SetValue(null, NexoBar.Core.AppProtocol.FriendlyName); root.SetValue("URL Protocol", "");
        using (var icon = root.CreateSubKey("DefaultIcon")) icon.SetValue(null, NexoBar.Core.AppProtocol.IconFor(executable));
        using var command = root.CreateSubKey(@"shell\open\command"); command.SetValue(null, NexoBar.Core.AppProtocol.CommandFor(executable));
    }
    public void RemoveProtocol()
    {
        if (Sandbox is not null) { File.Delete(SandboxProtocol); return; }
        Microsoft.Win32.Registry.CurrentUser.DeleteSubKeyTree(NexoBar.Core.AppProtocol.KeyPath, throwOnMissingSubKey: false);
    }
    public async Task<ComponentResult> EnsureWidgetAsync(string package, CancellationToken cancellationToken, IProgress<string>? progress)
    {
        return await WidgetCoordinator.Ensure(deployment, package, CompanionTrusted, cancellationToken, progress);
    }
}
