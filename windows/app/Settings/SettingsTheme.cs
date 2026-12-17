using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;

namespace NexoBar.Windows;

// Theme of the options window only. The strip, tray and detail window keep DesktopIntegration.Theme.
internal static class SettingsTheme
{
    private const int DwmUseImmersiveDarkMode = 20, DwmSystemBackdropType = 38, BackdropMainWindow = 2;
    private static readonly Color Solid = Color.FromRgb(0x20, 0x20, 0x20);
    [DllImport("dwmapi.dll")] private static extern int DwmSetWindowAttribute(IntPtr window, int attribute, ref int value, int size);

    // Resolved by Apply; pages created afterwards read these brushes.
    public static bool IsDark { get; private set; } = true;
    public static Brush Card => Frozen(IsDark ? Color.FromArgb(0x14, 255, 255, 255) : Color.FromArgb(0xB0, 255, 255, 255));
    public static Brush CardBorder => Frozen(IsDark ? Color.FromRgb(0x38, 0x38, 0x38) : Color.FromRgb(0xDD, 0xDD, 0xDD));
    public static Brush Muted => Frozen(IsDark ? Color.FromRgb(0xA8, 0xA8, 0xA8) : Color.FromRgb(0x5F, 0x5F, 0x5F));
    public static Brush Accent => Frozen(Color.FromRgb(0x4C, 0xC9, 0xD6));
    public static Brush OnAccent => Frozen(Color.FromRgb(0x04, 0x26, 0x2A));
    public static Brush Warn => Frozen(Color.FromRgb(0xF0, 0xB3, 0x5A));
    public static Brush Danger => Frozen(Color.FromRgb(0xF0, 0x7A, 0x6E));
    // The widget preview stands for the taskbar, not for the window: fixed colours.
    public static Brush TaskbarBackground => Frozen(Color.FromRgb(0x1B, 0x1B, 0x1B));
    public static Brush TaskbarText => Frozen(Color.FromRgb(0xF3, 0xF3, 0xF3));

    // Call in the constructor, before any content exists. theme: "dark" (default) or "system".
    // ThemeMode is experimental (WPF0001); the window falls back to a solid dark background when the build or Windows lacks it.
    public static void Apply(Window window, string? theme)
    {
        bool system = theme == "system";
        IsDark = !system || !AppsUseLightTheme();
        window.FontFamily = new FontFamily("Segoe UI Variable Text, Segoe UI");
        window.FontSize = 13;
#pragma warning disable WPF0001
        try { window.ThemeMode = system ? ThemeMode.System : ThemeMode.Dark; }
        catch (Exception e) when (e is InvalidOperationException or NotSupportedException or PlatformNotSupportedException) { Fallback(window); }
#pragma warning restore WPF0001
        OneAccent(window);
        window.SourceInitialized += (_, _) => Backdrop(window);
    }

    // One accent for the whole window: the Fluent controls (button, checkbox, slider, focus) read these brushes, so they follow the switches instead of the Windows accent.
    private static void OneAccent(Window window)
    {
        var accent = Color.FromRgb(0x4C, 0xC9, 0xD6);
        foreach (var (key, color) in new[] { ("AccentFillColorDefaultBrush", accent), ("AccentFillColorSecondaryBrush", Color.FromArgb(0xE6, accent.R, accent.G, accent.B)),
            ("AccentFillColorTertiaryBrush", Color.FromArgb(0xCC, accent.R, accent.G, accent.B)), ("TextOnAccentFillColorPrimaryBrush", Color.FromRgb(0x04, 0x26, 0x2A)),
            ("TextOnAccentFillColorSecondaryBrush", Color.FromRgb(0x04, 0x26, 0x2A)), ("SystemAccentColorBrush", accent) })
            window.Resources[key] = Frozen(color);
        window.Resources["SystemAccentColor"] = accent;
        // The slider and the focus visuals read the generated accent shades; one value for all of them.
        foreach (string shade in new[] { "Primary", "Secondary", "Tertiary", "Light1", "Light2", "Light3", "Dark1", "Dark2", "Dark3" })
        {
            window.Resources["SystemAccentColor" + shade] = accent;
            window.Resources["SystemAccentColor" + shade + "Brush"] = Frozen(accent);
        }
    }

    // ThemeMode.System follows the apps theme (AppsUseLightTheme), not the taskbar one (SystemUsesLightTheme).
    private static bool AppsUseLightTheme()
    {
        try
        {
            using var key = Microsoft.Win32.Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", false);
            return key?.GetValue("AppsUseLightTheme") is int value && value != 0;
        }
        catch (Exception e) when (e is UnauthorizedAccessException or System.Security.SecurityException) { return false; }
    }

    // Dark caption and Mica through DWM; without support (Windows 10, old builds) the window stays solid.
    private static void Backdrop(Window window)
    {
        IntPtr handle = new WindowInteropHelper(window).Handle;
        if (handle == IntPtr.Zero) { Fallback(window); return; }
        int dark = IsDark ? 1 : 0;
        DwmSetWindowAttribute(handle, DwmUseImmersiveDarkMode, ref dark, sizeof(int));
        int mica = BackdropMainWindow;
        if (DwmSetWindowAttribute(handle, DwmSystemBackdropType, ref mica, sizeof(int)) != 0) { if (IsDark) Fallback(window); return; }
        // Mica needs the client area to be see-through; the frame is extended over the whole window.
        if (HwndSource.FromHwnd(handle) is { } source && source.CompositionTarget is { } target)
        {
            target.BackgroundColor = Colors.Transparent;
            var margins = new Margins { Left = -1, Right = -1, Top = -1, Bottom = -1 };
            DwmExtendFrameIntoClientArea(handle, ref margins);
            window.Background = Brushes.Transparent;
        }
    }
    [StructLayout(LayoutKind.Sequential)] private struct Margins { public int Left, Right, Top, Bottom; }
    [DllImport("dwmapi.dll")] private static extern int DwmExtendFrameIntoClientArea(IntPtr window, ref Margins margins);

    private static void Fallback(Window window)
    {
        window.Background = Frozen(IsDark ? Solid : Color.FromRgb(0xF3, 0xF3, 0xF3));
        if (IsDark) window.Foreground = Frozen(Color.FromRgb(0xF3, 0xF3, 0xF3));
    }
    private static Brush Frozen(Color color) { var brush = new SolidColorBrush(color); brush.Freeze(); return brush; }
}
