using System.Diagnostics;

namespace NexoBar.Widget;

// Short diagnostic log of the click route, in the package LocalState\Logs (beside the WidBar SDK logs).
// Entries carry no account data and no user profile path (AppActivation.Redact).
internal static class ActivationLog
{
    private const long MaxBytes = 256 * 1024;
    private static readonly object Gate = new();
    private static string? path;

    internal static void Write(string message)
    {
        string line = DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss.fff") + " [" + Environment.ProcessId + "] " + message;
        Trace.WriteLine("NexoBar: " + message);
        try
        {
            lock (Gate)
            {
                path ??= Resolve();
                var info = new FileInfo(path);
                if (info.Exists && info.Length > MaxBytes) File.Move(path, path + ".1", overwrite: true);
                File.AppendAllText(path, line + Environment.NewLine);
            }
        }
        catch (Exception) { }
    }

    private static string Resolve()
    {
        string folder;
        try { folder = Path.Combine(Windows.Storage.ApplicationData.Current.LocalFolder.Path, "Logs"); }
        catch (Exception) { folder = Path.Combine(Path.GetTempPath(), "NexoBar"); }
        Directory.CreateDirectory(folder);
        return Path.Combine(folder, "nexobar-activation.log");
    }
}
