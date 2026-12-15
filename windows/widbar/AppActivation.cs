using System.Diagnostics;
using System.Text.Json;
using NexoBar.Core;

namespace NexoBar.Widget;

internal enum ActivationRoute { Pipe, Launch, Fallback }
internal enum LaunchOutcome { Started, NotFound, Failed }
internal enum ExecutableSource { None, InstallState, Versions }
internal sealed record InstalledExecutable(string? Path, ExecutableSource Source);

// Chooses how a click reaches the NexoBar app; no WinUI, so the choice is testable on its own.
internal static class AppActivation
{
    internal const string FallbackText = "Abra o NexoBar e tente de novo.";

    internal static async Task<ActivationRoute> DeliverAsync(AppCommand command, Func<AppCommand, Task<AppCommandSendResult>> sendPipe,
        Func<Uri, Task<LaunchOutcome>> launch, Action<string>? log = null)
    {
        AppCommandSendResult result;
        try { result = await sendPipe(command); }
        catch (Exception error) { result = AppCommandSendResult.Failed; log?.Invoke("pipe: exceção " + Describe(error)); }
        log?.Invoke("pipe: " + result);
        switch (result)
        {
            case AppCommandSendResult.Delivered or AppCommandSendResult.Ignored: return ActivationRoute.Pipe;
            case AppCommandSendResult.NoServer or AppCommandSendResult.Failed:
                LaunchOutcome outcome;
                try { outcome = await launch(new Uri(command.ToUri())); }
                catch (Exception error) { outcome = LaunchOutcome.Failed; log?.Invoke("partida: exceção " + Describe(error)); }
                log?.Invoke("partida: " + outcome);
                return outcome == LaunchOutcome.Started ? ActivationRoute.Launch : ActivationRoute.Fallback;
            default: return ActivationRoute.Fallback;
        }
    }

    internal static string Describe(Exception error) => error.GetType().Name + " 0x" + error.HResult.ToString("X8");

    // Per-user install root written by the setup. The package view of HKCU\Software\Classes has no nexobar key
    // (measured in the host, A5b), but the install files are readable from the package.
    internal static string InstallRoot() =>
        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs", "NexoBar");

    // install-state.json (field Executable) first, then the highest versions\<x.y.z>\NexoBar.exe.
    // Only an existing NexoBar.exe below the install root is accepted.
    internal static InstalledExecutable ResolveExecutable(string root)
    {
        try
        {
            root = Path.GetFullPath(root);
            string state = Path.Combine(root, "install-state.json");
            if (File.Exists(state))
            {
                try
                {
                    using var document = JsonDocument.Parse(File.ReadAllText(state));
                    if (document.RootElement.ValueKind == JsonValueKind.Object &&
                        document.RootElement.TryGetProperty("Executable", out var value) && value.ValueKind == JsonValueKind.String &&
                        Accept(root, value.GetString()) is { } path)
                        return new(path, ExecutableSource.InstallState);
                }
                catch (Exception) { }
            }
            string versions = Path.Combine(root, "versions");
            if (Directory.Exists(versions))
            {
                var best = Directory.EnumerateDirectories(versions)
                    .Select(dir => (Dir: dir, Ok: Version.TryParse(Path.GetFileName(dir), out var v), Version: v))
                    .Where(entry => entry.Ok)
                    .OrderByDescending(entry => entry.Version)
                    .Select(entry => Accept(root, Path.Combine(entry.Dir, "NexoBar.exe")))
                    .FirstOrDefault(path => path is not null);
                if (best is not null) return new(best, ExecutableSource.Versions);
            }
        }
        catch (Exception) { }
        return new(null, ExecutableSource.None);
    }

    internal static string? Accept(string root, string? candidate)
    {
        if (string.IsNullOrWhiteSpace(candidate) || !Path.IsPathFullyQualified(candidate)) return null;
        string full = Path.GetFullPath(candidate);
        string relative = Path.GetRelativePath(root, full);
        if (relative == "." || Path.IsPathRooted(relative) || relative == ".." ||
            relative.StartsWith(".." + Path.DirectorySeparatorChar, StringComparison.Ordinal) ||
            relative.StartsWith("../", StringComparison.Ordinal)) return null;
        if (!string.Equals(Path.GetFileName(full), "NexoBar.exe", StringComparison.OrdinalIgnoreCase)) return null;
        return File.Exists(full) ? full : null;
    }

    // Log text never carries the user profile: the install root becomes %LOCALAPPDATA%\Programs\NexoBar.
    internal static string Redact(string? path, string root) => path is null ? "(nenhum)" :
        path.StartsWith(root, StringComparison.OrdinalIgnoreCase) ? @"%LOCALAPPDATA%\Programs\NexoBar" + path[root.Length..] : Path.GetFileName(path);

    // The companion runs with package identity, and a child created with Process.Start inherits it (A5: GetPackageFullName rc=122).
    // The desktop shell starts the app instead, so it runs as the plain desktop app (no package identity, no virtualized registry).
    // Process.Start is only the reserve when the shell route fails.
    internal static Task<LaunchOutcome> LaunchInstalled(Uri uri, Action<string>? log = null)
    {
        if (!OperatingSystem.IsWindows()) return Task.FromResult(LaunchOutcome.NotFound);
        string root = InstallRoot();
        var found = ResolveExecutable(root);
        log?.Invoke("executável: " + found.Source + " " + Redact(found.Path, root));
        if (found.Path is null) return Task.FromResult(LaunchOutcome.NotFound);
        // This process received the click; the app is started by explorer, so its pid is unknown here. Without this
        // the new Personalizar window opened behind the active window (host test, 14/12/2026).
        try { AllowSetForegroundWindow(-1); } catch (Exception) { }
        try
        {
            ShellExecuteFromDesktop(found.Path, Quote(uri.OriginalString), Path.GetDirectoryName(found.Path)!);
            log?.Invoke("rota: shell do desktop, iniciado");
            return Task.FromResult(LaunchOutcome.Started);
        }
        catch (Exception error) { log?.Invoke("rota: shell do desktop falhou " + Describe(error)); }
        try
        {
            var info = new ProcessStartInfo(found.Path) { UseShellExecute = false, WorkingDirectory = Path.GetDirectoryName(found.Path)! };
            info.ArgumentList.Add(uri.OriginalString);
            using var started = Process.Start(info);
            log?.Invoke("rota: Process.Start " + (started is null ? "sem processo" : "iniciado"));
            return Task.FromResult(started is null ? LaunchOutcome.Failed : LaunchOutcome.Started);
        }
        catch (Exception error) { log?.Invoke("rota: Process.Start falhou " + Describe(error)); return Task.FromResult(LaunchOutcome.Failed); }
    }

    [System.Runtime.InteropServices.DllImport("user32.dll")]
    [return: System.Runtime.InteropServices.MarshalAs(System.Runtime.InteropServices.UnmanagedType.Bool)]
    private static extern bool AllowSetForegroundWindow(int processId);

    private static string Quote(string value) => "\"" + value.Replace("\"", "") + "\"";

    // Documented pattern: ask the desktop's shell view (explorer) for its IShellDispatch2 and call ShellExecute there,
    // so the new process is a child of explorer. A local Shell.Application would run inside this package process.
    [System.Runtime.Versioning.SupportedOSPlatform("windows")]
    private static void ShellExecuteFromDesktop(string file, string arguments, string directory)
    {
        const int SWC_DESKTOP = 8, SWFO_NEEDDISPATCH = 1, SW_SHOWNORMAL = 1;
        var type = Type.GetTypeFromCLSID(new Guid("9BA05972-F6A8-11CF-A442-00A0C90A8F39"), throwOnError: true)!;
        object windows = Activator.CreateInstance(type)!, desktop = null!, view = null!, shell = null!;
        try
        {
            var modifier = new System.Reflection.ParameterModifier(5); modifier[3] = true;
            desktop = type.InvokeMember("FindWindowSW", System.Reflection.BindingFlags.InvokeMethod, null, windows,
                [0, 0, SWC_DESKTOP, 0, SWFO_NEEDDISPATCH], [modifier], null, null) ?? throw new InvalidOperationException("desktop");
            view = desktop.GetType().InvokeMember("Document", System.Reflection.BindingFlags.GetProperty, null, desktop, null) ?? throw new InvalidOperationException("view");
            shell = view.GetType().InvokeMember("Application", System.Reflection.BindingFlags.GetProperty, null, view, null) ?? throw new InvalidOperationException("shell");
            shell.GetType().InvokeMember("ShellExecute", System.Reflection.BindingFlags.InvokeMethod, null, shell,
                [file, arguments, directory, "open", SW_SHOWNORMAL]);
        }
        finally
        {
            foreach (var item in new[] { shell, view, desktop, windows })
                if (item is not null && System.Runtime.InteropServices.Marshal.IsComObject(item)) System.Runtime.InteropServices.Marshal.ReleaseComObject(item);
        }
    }

    internal static string CellName(string slotId, string label) => "Personalizar Slot " + slotId + ": " + label;
}
