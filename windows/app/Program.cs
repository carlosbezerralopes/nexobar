using System.Text.Json;
using System.Windows;
using NexoBar.Core;
using Application = System.Windows.Application;
using MessageBox = System.Windows.MessageBox;

namespace NexoBar.Windows;

internal static class Program
{
    [STAThread]
    public static int Main(string[] args)
    {
        string directory = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "NexoBar");
        int dataIndex = Array.IndexOf(args, "--data-directory");
        if (dataIndex >= 0)
        {
            if (dataIndex + 1 >= args.Length || !Path.IsPathFullyQualified(args[dataIndex + 1])) return 2;
            directory = args[dataIndex + 1];
        }
        if (args.Contains("--diagnose-claude"))
        {
            int output = Array.IndexOf(args, "--output");
            if (output < 0 || output + 1 >= args.Length || !Path.IsPathFullyQualified(args[output + 1])) return 2;
            var watch = System.Diagnostics.Stopwatch.StartNew();
            var diagnosed = Preferences.Load(Path.Combine(directory, "indicators.json"));
            diagnosed.DetectClaudeAccounts();
            int accountIndex = Array.IndexOf(args, "--claude-id");
            string claudeId = accountIndex >= 0 && accountIndex + 1 < args.Length && ClaudeSources.IsClaudeId(args[accountIndex + 1]) ? args[accountIndex + 1] : ClaudeSources.MainId;
            string home = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
            var identity = ClaudeSources.Identity(diagnosed.ClaudeAccounts.FirstOrDefault(a => a.Id == claudeId)?.ConfigDir, home);
            var accountState = ClaudeAccountHelper.Verify(diagnosed, claudeId, new ClaudeAuthProbe(), home, ClaudeSources.DesktopIdentity(), CancellationToken.None).GetAwaiter().GetResult();
            using var reader = new AIReader(diagnosed);
            var reading = Task.Run(() => reader.Read(claudeId, CancellationToken.None)).GetAwaiter().GetResult();
            File.WriteAllText(args[output + 1], JsonSerializer.Serialize(new { claudeId, account = identity?.Masked, state = accountState.Kind + ": " + accountState.Text, accounts = diagnosed.ClaudeAccounts.Select(a => new { a.Id, a.Label, a.ConfigDir, a.Detected }), result = reading.Unavailable ?? "ok", duplicateOf = reading.DuplicateOf, durationSeconds = watch.Elapsed.TotalSeconds,
                ownedJobsAfterCompletion = reader.ActiveClaudeJobs, windows = reading.Windows?.Select(w => new { w.Id, w.UsedPercent, w.ResetsAt }),
                transport = "ConPTY; execução opt-in" }, new JsonSerializerOptions { WriteIndented = true }));
            return reading.Unavailable is null && reader.ActiveClaudeJobs == 0 ? 0 : 1;
        }
        if (args.Contains("--diagnose"))
        {
            int output = Array.IndexOf(args, "--output");
            if (output < 0 || output + 1 >= args.Length || !Path.IsPathFullyQualified(args[output + 1])) return 2;
            try
            {
                using var hardware = new HardwareReader();
                hardware.Read(); Thread.Sleep(1200);
                var readings = hardware.Read();
                File.WriteAllText(args[output + 1], JsonSerializer.Serialize(new { platform = "Windows", architecture = System.Runtime.InteropServices.RuntimeInformation.ProcessArchitecture.ToString(), sampledAt = DateTimeOffset.UtcNow, readings }, new JsonSerializerOptions { WriteIndented = true }));
                return 0;
            }
            catch (Exception) { return 1; }
        }
        // One GUI instance per data directory: a second launch (installer reopen plus a shortcut) exits instead of doubling sensors and CLI queries.
        using var instance = new Mutex(true, "Local\\NexoBar-" + Convert.ToHexString(System.Security.Cryptography.SHA256.HashData(System.Text.Encoding.UTF8.GetBytes(Path.GetFullPath(directory).TrimEnd('\\').ToLowerInvariant())))[..16], out bool firstInstance);
        if (!firstInstance) return 0;
        var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
        app.DispatcherUnhandledException += (_, e) =>
        {
            MessageBox.Show("O NexoBar encontrou um erro. Encerre e reabra o aplicativo; as preferências já salvas foram preservadas.", "NexoBar", MessageBoxButton.OK, MessageBoxImage.Error);
            e.Handled = true;
            app.Shutdown(1);
        };
        using var bar = new BarWindow(directory, dataIndex >= 0);
        app.Exit += (_, _) => bar.Dispose();
        bar.Start();
        if (args.Contains("--settings")) bar.OpenSettings();
        return app.Run();
    }
}
