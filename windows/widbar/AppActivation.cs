using NexoBar.Core;

namespace NexoBar.Widget;

internal enum ActivationRoute { Pipe, Protocol, Fallback }

// Chooses how a click reaches the NexoBar app; no WinUI, so the choice is testable on its own.
internal static class AppActivation
{
    internal const string FallbackText = "Abra o NexoBar e tente de novo.";

    internal static async Task<ActivationRoute> DeliverAsync(AppCommand command, Func<AppCommand, Task<AppCommandSendResult>> sendPipe,
        Func<Task<bool>> protocolAvailable, Func<Uri, Task<bool>> launchUri)
    {
        AppCommandSendResult result;
        try { result = await sendPipe(command); }
        catch (Exception) { result = AppCommandSendResult.Failed; }
        switch (result)
        {
            case AppCommandSendResult.Delivered or AppCommandSendResult.Ignored: return ActivationRoute.Pipe;
            case AppCommandSendResult.NoServer or AppCommandSendResult.Failed:
                try
                {
                    if (await protocolAvailable() && await launchUri(new Uri(command.ToUri()))) return ActivationRoute.Protocol;
                }
                catch (Exception) { }
                return ActivationRoute.Fallback;
            default: return ActivationRoute.Fallback;
        }
    }

    // Package context: QueryUriSupport reports NotSupported and LaunchUri opens the store dialog, so the app starts from its registered command.
    internal static string? ParseExecutable(string? command)
    {
        if (string.IsNullOrWhiteSpace(command)) return null;
        command = command.Trim();
        string path = command.StartsWith('"') ? command[1..(command.IndexOf('"', 1) < 0 ? command.Length : command.IndexOf('"', 1))] : command.Split(' ')[0];
        return path.EndsWith(".exe", StringComparison.OrdinalIgnoreCase) ? path : null;
    }

    [System.Runtime.Versioning.SupportedOSPlatform("windows")]
    internal static string? RegisteredExecutable()
    {
        try
        {
            using var key = Microsoft.Win32.Registry.CurrentUser.OpenSubKey(@"Software\Classes\nexobar\shell\open\command");
            string? path = ParseExecutable(key?.GetValue(null) as string);
            return path is not null && File.Exists(path) ? path : null;
        }
        catch (Exception) { return null; }
    }

    internal static Task<bool> LaunchRegistered(Uri uri)
    {
        try
        {
            string? path = OperatingSystem.IsWindows() ? RegisteredExecutable() : null;
            if (path is null) return Task.FromResult(false);
            var info = new System.Diagnostics.ProcessStartInfo(path) { UseShellExecute = false };
            info.ArgumentList.Add(uri.OriginalString);
            using var started = System.Diagnostics.Process.Start(info);
            return Task.FromResult(started is not null);
        }
        catch (Exception) { return Task.FromResult(false); }
    }

    internal static string CellName(string slotId, string label) => "Personalizar Slot " + slotId + ": " + label;
}
