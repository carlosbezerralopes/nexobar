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
        // A nexobar: link only navigates. Refuse it, before any other branch, when anything else rides along (an unescaped %1 could inject flags).
        if (AppCommand.MixesUriWithOtherArguments(args)) return 2;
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
            // The service holds ia.claude.lock while it queries; wait for it so this manual check never doubles the query.
            // The effective folder of the profile in use (--data-directory, NEXOBAR_CONFIG, TELEMETRIA_DIR, "publicar"); created so the lock exists before a first service does.
            string lockFolder = ServicePaths.Resolve(Path.Combine(directory, "indicators.json")).EffectiveDirectory();
            try { Directory.CreateDirectory(lockFolder); } catch (Exception e) when (e is IOException or UnauthorizedAccessException) { }
            using var gate = QueryLock.Acquire(lockFolder, "claude", TimeSpan.FromSeconds(60));
            if (gate is null)
            {
                File.WriteAllText(args[output + 1], JsonSerializer.Serialize(new { claudeId, result = "O serviço NexoBar está consultando o Claude; tente de novo", durationSeconds = watch.Elapsed.TotalSeconds }, new JsonSerializerOptions { WriteIndented = true }));
                return 1;
            }
            var reading = Task.Run(() => reader.Read(claudeId, CancellationToken.None)).GetAwaiter().GetResult();
            File.WriteAllText(args[output + 1], JsonSerializer.Serialize(new { claudeId, account = identity?.Masked, state = accountState.Kind + ": " + accountState.Text, accounts = diagnosed.ClaudeAccounts.Select(a => new { a.Id, a.Label, a.ConfigDir, a.Detected }), result = reading.Unavailable ?? "ok", duplicateOf = reading.DuplicateOf, durationSeconds = watch.Elapsed.TotalSeconds,
                ownedJobsAfterCompletion = reader.ActiveClaudeJobs, windows = reading.Windows?.Select(w => new { w.Id, w.UsedPercent, w.ResetsAt }),
                transport = "ConPTY; execução opt-in" }, new JsonSerializerOptions { WriteIndented = true }));
            return reading.Unavailable is null && reader.ActiveClaudeJobs == 0 ? 0 : 1;
        }
        if (args.Contains("--diagnose-ai"))
        {
            int output = Array.IndexOf(args, "--output");
            if (output < 0 || output + 1 >= args.Length || !Path.IsPathFullyQualified(args[output + 1])) return 2;
            try
            {
                var clients = AIReader.DiscoverClients().Select(client => new { id = client.Id, executableAvailable = client.Available }).ToArray();
                File.WriteAllText(args[output + 1], JsonSerializer.Serialize(new { scope = "descoberta de executáveis", clients },
                    new JsonSerializerOptions { WriteIndented = true }));
                return clients.All(client => client.executableAvailable) ? 0 : 1;
            }
            catch (Exception e) when (e is IOException or UnauthorizedAccessException or System.Security.SecurityException) { return 1; }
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
        string? exportPath = null;
        int exportIndex = Array.IndexOf(args, "--export-telemetry");
        if (exportIndex >= 0)
        {
            if (exportIndex + 1 >= args.Length || !Path.IsPathFullyQualified(args[exportIndex + 1])) return 2;
            exportPath = args[exportIndex + 1];
        }
        var parsed = AppCommand.FromArgs(args);
        if (parsed.Kind == AppCommandParseKind.Invalid) return 2;
        string? isolation = dataIndex >= 0 ? AppCommandChannel.IsolationKey(directory) : null;
        // One GUI instance per data directory: a second launch (installer reopen, shortcut, nexobar: link) hands its command to the first and exits.
        using var instance = new Mutex(true, "Local\\NexoBar-" + Convert.ToHexString(System.Security.Cryptography.SHA256.HashData(System.Text.Encoding.UTF8.GetBytes(AppCommandChannel.IsolationKey(directory))))[..16], out bool firstInstance);
        if (!firstInstance) return Forward(parsed.Command ?? new AppCommand(AppCommand.Settings), isolation);
        var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
        app.DispatcherUnhandledException += (_, e) =>
        {
            MessageBox.Show("O NexoBar encontrou um erro. Encerre e reabra o aplicativo; as preferências já salvas foram preservadas.", "NexoBar", MessageBoxButton.OK, MessageBoxImage.Error);
            e.Handled = true;
            app.Shutdown(1);
        };
        // The server listens before the bar is built (a cold start can take seconds); queued commands run once app.Run() pumps the dispatcher, after bar exists.
        BarWindow? bar = null;
        using var server = new AppCommandServer(command => app.Dispatcher.BeginInvoke(() => bar?.Execute(command)), isolation);
        using var window = new BarWindow(directory, dataIndex >= 0, exportPath);
        bar = window;
        app.Exit += (_, _) => window.Dispose();
        window.Start();
        if (parsed.Command is { } own) window.Execute(own);
        return app.Run();
    }

    // Exit 0: the running instance got the command (or ignored a repeat); 4: the mutex exists but nothing answered in time.
    private static int Forward(AppCommand command, string? isolation)
    {
        var deadline = System.Diagnostics.Stopwatch.StartNew();
        TimeSpan budget = TimeSpan.FromSeconds(3);
        while (deadline.Elapsed < budget)
        {
            var remaining = budget - deadline.Elapsed;
            var result = AppCommandClient.SendAsync(command, isolation, remaining < TimeSpan.FromMilliseconds(50) ? TimeSpan.FromMilliseconds(50) : remaining,
                pid => AllowSetForegroundWindow(pid)).GetAwaiter().GetResult();
            if (result is AppCommandSendResult.Delivered or AppCommandSendResult.Ignored) return 0;
            if (result is AppCommandSendResult.NoServer or AppCommandSendResult.Rejected) return 4;
            Thread.Sleep(100);
        }
        return 4;
    }

    [System.Runtime.InteropServices.DllImport("user32.dll")] [return: System.Runtime.InteropServices.MarshalAs(System.Runtime.InteropServices.UnmanagedType.Bool)]
    private static extern bool AllowSetForegroundWindow(int processId);
}
