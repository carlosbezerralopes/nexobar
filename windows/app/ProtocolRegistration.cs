using Microsoft.Win32;
using NexoBar.Core;

namespace NexoBar.Windows;

// The installer owns the nexobar: protocol in HKCU. The installed app only repoints it to the version that is running;
// it never creates the key, so the portable build writes nothing to the registry.
internal static class ProtocolRegistration
{
    internal static void RepairIfOwned()
    {
        try
        {
            string? running = Environment.ProcessPath;
            if (running is null) return;
            string root = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs", "NexoBar");
            using var protocol = Registry.CurrentUser.OpenSubKey(AppProtocol.KeyPath, false);
            if (protocol is null) return;
            using var command = protocol.OpenSubKey(@"shell\open\command", false);
            if (!AppProtocol.NeedsRepair(command?.GetValue(null) as string, running, root)) return;
            using var writable = Registry.CurrentUser.OpenSubKey(AppProtocol.KeyPath, true);
            if (writable is null) return;
            using (var open = writable.CreateSubKey(@"shell\open\command", true)) open.SetValue(null, AppProtocol.CommandFor(running));
            using (var icon = writable.CreateSubKey("DefaultIcon", true)) icon.SetValue(null, AppProtocol.IconFor(running));
        }
        catch (Exception) { }
    }
}
