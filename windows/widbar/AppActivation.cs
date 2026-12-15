using NexoBar.Core;

namespace NexoBar.Widget;

internal enum ActivationRoute { Pipe, Protocol, Fallback }

// Chooses how a click reaches the NexoBar app; no WinUI, so the choice is testable on its own.
internal static class AppActivation
{
    internal const string FallbackText = "Abra o NexoBar e tente de novo.";

    internal static async Task<ActivationRoute> DeliverAsync(AppCommand command, Func<AppCommand, Task<AppCommandSendResult>> sendPipe,
        Func<Task<bool>> protocolAvailable, Func<Uri, Task<bool>> launchUri)
    {
        AppCommandSendResult result;
        try { result = await sendPipe(command); }
        catch (Exception) { result = AppCommandSendResult.Failed; }
        switch (result)
        {
            case AppCommandSendResult.Delivered or AppCommandSendResult.Ignored: return ActivationRoute.Pipe;
            case AppCommandSendResult.NoServer or AppCommandSendResult.Failed:
                try
                {
                    if (await protocolAvailable() && await launchUri(new Uri(command.ToUri()))) return ActivationRoute.Protocol;
                }
                catch (Exception) { }
                return ActivationRoute.Fallback;
            default: return ActivationRoute.Fallback;
        }
    }

    internal static string CellName(string slotId, string label) => "Personalizar Slot " + slotId + ": " + label;
}
