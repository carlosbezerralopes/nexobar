using System.Windows.Threading;

namespace NexoBar.Windows;

// Wakes the UI when the service replaces atual.json, ia.json or estado.json, so a reading shows at once. The 3 s timer stays as the fallback:
// a watcher can miss events (buffer overflow, a folder that did not exist yet) and the folders may appear after the app started.
internal sealed class ServiceWatcher : IDisposable
{
    private readonly Dispatcher dispatcher;
    private readonly Action changed;
    private readonly Dictionary<string, FileSystemWatcher> watchers = new(StringComparer.OrdinalIgnoreCase);
    private int queued, disposed;
    private long lastTicks;
    internal ServiceWatcher(Dispatcher dispatcher, Action changed) { this.dispatcher = dispatcher; this.changed = changed; }

    // Watches every folder that exists now and has no watcher yet; cheap enough to call on every tick.
    internal void Ensure(IReadOnlyList<string> folders)
    {
        if (Volatile.Read(ref disposed) != 0) return;
        foreach (string folder in folders)
        {
            if (watchers.ContainsKey(folder) || !Directory.Exists(folder)) continue;
            try
            {
                var watcher = new FileSystemWatcher(folder, "*.json") { NotifyFilter = NotifyFilters.LastWrite | NotifyFilters.FileName | NotifyFilters.Size, IncludeSubdirectories = false };
                watcher.Changed += (_, _) => Raise(); watcher.Created += (_, _) => Raise(); watcher.Renamed += (_, _) => Raise();
                watcher.EnableRaisingEvents = true;
                watchers[folder] = watcher;
            }
            catch (Exception e) when (e is ArgumentException or IOException or UnauthorizedAccessException or PlatformNotSupportedException) { }
        }
    }

    // Events arrive in bursts (temporary file, rename, attribute change): one UI refresh per burst, never closer than 400 ms to the last.
    private void Raise()
    {
        if (Volatile.Read(ref disposed) != 0 || Interlocked.Exchange(ref queued, 1) != 0) return;
        _ = dispatcher.BeginInvoke(DispatcherPriority.Background, () =>
        {
            Volatile.Write(ref queued, 0);
            if (Volatile.Read(ref disposed) != 0) return;
            long now = Environment.TickCount64;
            if (now - Interlocked.Exchange(ref lastTicks, now) < 400) return;
            changed();
        });
    }

    public void Dispose()
    {
        if (Interlocked.Exchange(ref disposed, 1) != 0) return;
        foreach (var watcher in watchers.Values) { watcher.EnableRaisingEvents = false; watcher.Dispose(); }
        watchers.Clear();
    }
}
