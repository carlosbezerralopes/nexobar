#nullable enable
using System;
using System.IO;

namespace NexoBar.Core;

/// <summary>The nexobar: URL protocol in HKCU. BCL only: the installer links this file.</summary>
public static class AppProtocol
{
    public const string Scheme = "nexobar";
    public const string KeyPath = @"Software\Classes\nexobar";
    public const string FriendlyName = "URL:NexoBar";
    private const string ExecutableName = "NexoBar.exe";

    public static string CommandFor(string executable) => "\"" + executable + "\" \"%1\"";
    public static string IconFor(string executable) => "\"" + executable + "\",0";

    /// <summary>Reads the quoted executable that starts the command.</summary>
    public static bool TryExecutable(string? command, out string executable)
    {
        executable = "";
        if (command is null || command.Length < 3 || command[0] != '"') return false;
        int end = command.IndexOf('"', 1);
        if (end <= 1) return false;
        executable = command.Substring(1, end - 1);
        return true;
    }

    /// <summary>True only when the command starts <installRoot>\versions\&lt;version&gt;\NexoBar.exe.</summary>
    public static bool IsOwned(string? command, string installRoot) =>
        TryExecutable(command, out string exe) && IsVersionedExecutable(exe, installRoot);

    /// <summary>True when we own the command and the running executable is another installed version.</summary>
    public static bool NeedsRepair(string? command, string runningExecutable, string installRoot) =>
        TryExecutable(command, out string exe) && IsVersionedExecutable(exe, installRoot) &&
        IsVersionedExecutable(runningExecutable, installRoot) &&
        !string.Equals(exe, runningExecutable, StringComparison.OrdinalIgnoreCase);

    private static bool IsVersionedExecutable(string? path, string? installRoot)
    {
        if (string.IsNullOrEmpty(path) || string.IsNullOrEmpty(installRoot) || path.Length > 1024 || installRoot.Length > 1024) return false;
        if (!IsPlainAbsolute(path) || !IsPlainAbsolute(installRoot)) return false;
        string root = installRoot.TrimEnd('\\');
        string prefix = root + "\\versions\\";
        if (!path.StartsWith(prefix, StringComparison.OrdinalIgnoreCase)) return false;
        string rest = path.Substring(prefix.Length);
        int slash = rest.IndexOf('\\');
        if (slash <= 0) return false;
        string version = rest.Substring(0, slash);
        foreach (char c in version) if (c != '.' && (c < '0' || c > '9')) return false;
        return Version.TryParse(version, out _) && string.Equals(rest.Substring(slash + 1), ExecutableName, StringComparison.OrdinalIgnoreCase);
    }

    private static bool IsPlainAbsolute(string path)
    {
        if (path.Length < 4 || !char.IsAsciiLetter(path[0]) || path[1] != ':' || path[2] != '\\') return false;
        foreach (string part in path.Split('\\', '/'))
            if (part == ".." || part == ".") return false;
        return true;
    }
}
