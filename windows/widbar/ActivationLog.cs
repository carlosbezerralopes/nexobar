using System.Diagnostics;

namespace NexoBar.Widget;

// Short diagnostic log of the click route, in the package LocalState\Logs (beside the WidBar SDK logs).
// Entries carry no account data and no user profile path (AppActivation.Redact).
internal static class ActivationLog
{
    // Two generations of 4 MiB: with 256 KiB and one generation, 20 min of a host test round were lost (15/12/2026,
    // two companions and many clicks; 01:52 to 02:12 had no copy). Each file holds hours of that load.
    private const long MaxBytes = 4 * 1024 * 1024;
    private static readonly object Gate = new();
    private static string? path;

    internal static void Write(string message)
    {
        string line = DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss.fff") + " [" + Environment.ProcessId + "] " + message;
        Trace.WriteLine("NexoBar: " + message);
        // Each slot runs its own companion process on the same file; a write that collides with the other process is retried,
        // so a missing line still means the event did not happen (host, 15/12/2026: the first lines of one companion were missing
        // while the other wrote at the same moment).
        for (int attempt = 0; attempt < 4; attempt++)
        {
            try
            {
                lock (Gate)
                {
                    path ??= Resolve();
                    var info = new FileInfo(path);
                    if (info.Exists && info.Length > MaxBytes)
                    {
                        if (File.Exists(path + ".1")) File.Move(path + ".1", path + ".2", overwrite: true);
                        File.Move(path, path + ".1", overwrite: true);
                    }
                    File.AppendAllText(path, line + Environment.NewLine);
                }
                return;
            }
            catch (IOException) { Thread.Sleep(5); }
            catch (Exception) { return; }
        }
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
