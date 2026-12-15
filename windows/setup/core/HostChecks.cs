namespace NexoBar.Setup.Core;

// Pure decisions over facts the Windows layer reads, so the fixtures test them without real processes or services.
public static class HostChecks
{
    // The process name alone also matches other programs called nexobar.exe (host test 15/12/2026: the setup blocked on and
    // killed an unrelated nexobar.exe). Only the .NET app carries this version resource, installed or portable.
    public static bool IsNexoBarApp(string? originalFilename, string? productName) =>
        string.Equals(originalFilename, "NexoBar.dll", StringComparison.OrdinalIgnoreCase) && productName == "NexoBar";

    // Without elevation the setup reads the service image path and state, the PawnIO driver key and the installed files. When all match
    // the payload, there is nothing to install and the UAC prompt is skipped. A different file still needs the elevated
    // helper: the service runs as LocalSystem from Program Files.
    public static bool SensorsCurrent(string? imagePath, string expectedBinary, bool serviceRunning, bool driverPresent,
        IEnumerable<(string Path, string Sha256)> expected, Func<string, string?> installedHash)
    {
        if (!serviceRunning || !driverPresent || imagePath is null) return false;
        if (!string.Equals(imagePath.Trim().Trim('"'), expectedBinary, StringComparison.OrdinalIgnoreCase)) return false;
        bool any = false;
        foreach (var (path, sha) in expected)
        {
            any = true;
            if (!string.Equals(installedHash(path), sha, StringComparison.OrdinalIgnoreCase)) return false;
        }
        return any;
    }
}
