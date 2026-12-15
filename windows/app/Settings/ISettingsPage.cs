using System.Windows;
using System.Windows.Controls;
using NexoBar.Core;

namespace NexoBar.Windows;

// Everything a page may use from the window. Pages never reach into SettingsWindow itself.
internal sealed record SettingsContext(
    Preferences Preferences,
    Func<string?> Apply,
    Func<bool> WidgetConnected,
    Func<string, string?> OfficialName,
    Func<string, DateTimeOffset?> SlotLastRead,
    Action PublishFrames,
    Window Owner,
    Action<string> Navigate,
    ServiceBinding Service);

internal interface ISettingsPage
{
    // Built once, on first visit and after the window has loaded, and kept: switching pages only swaps what the host shows.
    // Do first-time work in the constructor or OnShown; tie timers and events to context.Owner (Activated, Closed).
    FrameworkElement Content { get; }
    void OnShown() { }
    // After OnShown, when a command names a slot or an indicator. Pages without such targets ignore it.
    void Focus(string? slot, string? indicator) { }
    // A message blocks Aplicar, Fechar and the X save; null means the page is valid.
    string? Validate() => null;
}

// Entry of the side navigation. Adding a page is one line in SettingsWindow.Pages.
internal sealed record SettingsPageInfo(string Key, string Title, string Glyph, string Keywords, Func<SettingsContext, ISettingsPage> Create);

// Folder rules shared by the shell and the accounts page. The shell calls it on every save, so it does not depend on a page having been opened.
internal static class SettingsValidation
{
    public static string? Folders(Preferences preferences) => CLIWorkingDirectories.Validate(preferences.ClaudeWorkingDirectory,
        preferences.Indicators.Any(p => ClaudeSources.IsClaudeId(p.Id) && p.Enabled), "Claude") ?? CLIWorkingDirectories.Validate(preferences.CodexWorkingDirectory, false, "Codex");
}
