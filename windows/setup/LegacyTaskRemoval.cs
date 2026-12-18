using NexoBar.Setup.Core;

namespace NexoBar.Setup;

// Elevated helper. Accepts no caller-controlled value: it removes only the 0.7.4 task "NexoBar Serviço" of this user, and only when it runs a NexoBar core image under this install root.
public static class LegacyTaskRemoval
{
    public const string Argument = "--remove-legacy-task";
    public static int Run()
    {
        try { return new WindowsServiceController().RemoveLegacyTaskIfNexoBar(WindowsInstallServices.DefaultRoot); }
        catch (Exception) { return WindowsServiceController.RemovalFailed; }
    }
    // One UAC approval for this step. Null when the administrator is unavailable; false when the helper ran and did not remove the task.
    public static async Task<bool?> RequestAsync() => await SilentRunner.Elevated(Argument, Run) is { } code ? code == WindowsServiceController.Removed : null;
}
