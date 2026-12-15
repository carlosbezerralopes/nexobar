using System.Diagnostics;
using System.Runtime.InteropServices;
using NexoBar.Setup.Core;

namespace NexoBar.Setup;

public sealed class WindowsInstallServices(PackageDeployment deployment) : IInstallServices
{
    public bool CompanionTrusted { get; set; }
    public static InstallEnvironment EnvironmentForUser(WindowsInstallServices services)
    {
        string local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        return new(Path.Combine(local, "Programs", "NexoBar"), Path.Combine(local, "NexoBar", "indicators.json"),
            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs), "NexoBar.lnk"),
            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Startup), "NexoBar.lnk"), services);
    }
    public bool IsAppRunning()
    {
        using var current = Process.GetCurrentProcess();
        foreach (var p in Process.GetProcessesByName("NexoBar")) using (p)
            try { if (p.SessionId == current.SessionId && IsApp(p)) return true; } catch (InvalidOperationException) { }
        return false;
    }
    // GetProcessesByName ignores case, so the version resource decides. An unreadable process is not ours to close.
    static bool IsApp(Process p)
    {
        try
        {
            var info = p.MainModule?.FileVersionInfo;
            return HostChecks.IsNexoBarApp(info?.OriginalFilename, info?.ProductName);
        }
        catch (Exception e) when (e is InvalidOperationException or System.ComponentModel.Win32Exception or NotSupportedException) { return false; }
    }
    // NexoBar keeps no unsaved state (preferences are written on change), so a running copy in this session is closed for the update.
    public bool CloseApp()
    {
        bool closed = false;
        using var current = Process.GetCurrentProcess();
        foreach (var p in Process.GetProcessesByName("NexoBar")) using (p)
            try { if (p.SessionId == current.SessionId && IsApp(p)) { p.Kill(entireProcessTree: true); p.WaitForExit(5000); closed = true; } }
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
    public string? ReadProtocolCommand()
    {
        using var key = Microsoft.Win32.Registry.CurrentUser.OpenSubKey(NexoBar.Core.AppProtocol.KeyPath + @"\shell\open\command");
        return key?.GetValue(null) as string;
    }
    public void WriteProtocol(string executable)
    {
        using var root = Microsoft.Win32.Registry.CurrentUser.CreateSubKey(NexoBar.Core.AppProtocol.KeyPath);
        root.SetValue(null, NexoBar.Core.AppProtocol.FriendlyName); root.SetValue("URL Protocol", "");
        using (var icon = root.CreateSubKey("DefaultIcon")) icon.SetValue(null, NexoBar.Core.AppProtocol.IconFor(executable));
        using var command = root.CreateSubKey(@"shell\open\command"); command.SetValue(null, NexoBar.Core.AppProtocol.CommandFor(executable));
    }
    public void RemoveProtocol() => Microsoft.Win32.Registry.CurrentUser.DeleteSubKeyTree(NexoBar.Core.AppProtocol.KeyPath, throwOnMissingSubKey: false);
    public async Task<ComponentResult> EnsureWidgetAsync(string package, CancellationToken cancellationToken, IProgress<string>? progress)
    {
        return await WidgetCoordinator.Ensure(deployment, package, CompanionTrusted, cancellationToken, progress);
    }
}
