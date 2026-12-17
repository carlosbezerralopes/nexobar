using System.Diagnostics;
using System.Text;
using NexoBar.Core;

namespace NexoBar.Windows;

// `claude auth status` on the owned native claude.exe, with the account's CLAUDE_CONFIG_DIR. Prints login state only; no credential is read here.
internal sealed class ClaudeAuthProbe : IClaudeAuthProbe
{
    public async Task<ClaudeAuthStatus?> Probe(string? configDir, CancellationToken cancellation)
    {
        string? binary = OwnedCommand.Locate("claude");
        if (binary is null) return null;
        var info = new ProcessStartInfo(binary) { UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true, RedirectStandardError = true, StandardOutputEncoding = Encoding.UTF8 };
        info.ArgumentList.Add("auth"); info.ArgumentList.Add("status");
        if (configDir is null) info.Environment.Remove("CLAUDE_CONFIG_DIR"); else info.Environment["CLAUDE_CONFIG_DIR"] = configDir;
        info.Environment["DISABLE_AUTOUPDATER"] = "1";
        try
        {
            using var process = Process.Start(info);
            if (process is null) return null;
            using var timeout = CancellationTokenSource.CreateLinkedTokenSource(cancellation); timeout.CancelAfter(TimeSpan.FromSeconds(20));
            var error = process.StandardError.ReadToEndAsync(timeout.Token);
            string output = await process.StandardOutput.ReadToEndAsync(timeout.Token);
            await process.WaitForExitAsync(timeout.Token);
            return ClaudeAccountHelper.ParseAuthStatus(output);
        }
        catch (Exception e) when (e is OperationCanceledException or System.ComponentModel.Win32Exception or IOException) { return null; }
    }
}

// Visible terminal for the person to log in: Windows Terminal when present, else pwsh, else Windows PowerShell.
internal sealed class ClaudeTerminal : IClaudeTerminal
{
    public bool Open(string? configDir, string workingDirectory, string script)
    {
        try
        {
            string shell = Find("pwsh.exe") ?? Find("powershell.exe") ?? "powershell.exe";
            string encoded = Convert.ToBase64String(Encoding.Unicode.GetBytes(script));
            string[] shellArgs = ["-NoExit", "-NoProfile", "-EncodedCommand", encoded];
            string? wt = Find("wt.exe");
            var info = wt is null ? new ProcessStartInfo(shell) { UseShellExecute = true } : new ProcessStartInfo(wt) { UseShellExecute = true };
            if (wt is not null) { info.ArgumentList.Add("new-tab"); info.ArgumentList.Add("--title"); info.ArgumentList.Add("NexoBar · login Claude"); info.ArgumentList.Add(shell); }
            foreach (string argument in shellArgs) info.ArgumentList.Add(argument);
            Process.Start(info)?.Dispose();
            return true;
        }
        catch (Exception e) when (e is System.ComponentModel.Win32Exception or IOException or InvalidOperationException) { return false; }
    }
    static string? Find(string name)
    {
        foreach (string directory in (Environment.GetEnvironmentVariable("PATH") ?? "").Split(Path.PathSeparator, StringSplitOptions.RemoveEmptyEntries))
        {
            try { string path = Path.Combine(directory.Trim('"'), name); if (File.Exists(path)) return path; } catch (ArgumentException) { }
        }
        string windowsApps = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Microsoft", "WindowsApps", name);
        return File.Exists(windowsApps) ? windowsApps : null;
    }
}
