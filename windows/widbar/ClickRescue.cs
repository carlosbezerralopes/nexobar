using System.Runtime.InteropServices;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Input;

namespace NexoBar.Widget;

// Runs the action of a left press and release on the same element when the control itself dropped the Click.
// Host test 15/12/2026 (injected mouse): "Personalizar este slot…" got the press (handled) and then an unhandled release with
// no Click in 9 of 51 menus; the flyout button got press and release with no Click in 1 of 20 (PointerCaptureLost also shows in
// every success, so only the missing Click marks the failure). The cause is not proven; this
// workaround does not depend on it, and the log lines below (rescue, pointer exit and foreground window) are there to find it.
// The Click and the rescue share one gesture, so a press and release run the action once.
internal sealed class ClickRescue
{
    private const long PressWindowMs = 1500;
    private readonly FrameworkElement element;
    private readonly string name;
    private readonly Action invoke;
    private long pressedAt, rescuedAt;
    private bool clicked;

    internal ClickRescue(FrameworkElement element, string name, Action invoke)
    {
        this.element = element; this.name = name; this.invoke = invoke;
        element.AddHandler(UIElement.PointerPressedEvent, new PointerEventHandler(Pressed), true);
        element.AddHandler(UIElement.PointerReleasedEvent, new PointerEventHandler(Released), true);
        element.AddHandler(UIElement.PointerExitedEvent, new PointerEventHandler((_, e) => Note("PointerExited", e)), true);
    }

    // Call first in the Click handler. False when the rescue already ran the action for this gesture.
    internal bool TakeClick()
    {
        if (rescuedAt != 0 && Environment.TickCount64 - rescuedAt < PressWindowMs) { rescuedAt = 0; ActivationLog.Write(name + ": Click tardio ignorado"); return false; }
        clicked = true;
        return true;
    }

    private bool Active => pressedAt != 0 && Environment.TickCount64 - pressedAt < PressWindowMs;

    private void Pressed(object sender, PointerRoutedEventArgs e)
    {
        if (!e.GetCurrentPoint(element).Properties.IsLeftButtonPressed) return;
        pressedAt = Environment.TickCount64; clicked = false; rescuedAt = 0;
    }

    // Logged only during a press, so the idle PointerEntered/Exited noise of the host flyout stays out of the log.
    private void Note(string what, PointerRoutedEventArgs e)
    {
        if (Active) ActivationLog.Write(name + ": " + what + " durante o press (" + (Environment.TickCount64 - pressedAt) + " ms, primeiro plano " + Foreground() + ")");
    }

    private void Released(object sender, PointerRoutedEventArgs e)
    {
        var point = e.GetCurrentPoint(element);
        if (point.Properties.PointerUpdateKind != Microsoft.UI.Input.PointerUpdateKind.LeftButtonReleased || !Active) return;
        long pressed = pressedAt;
        pressedAt = 0;
        if (clicked) return;
        bool inside = point.Position.X >= 0 && point.Position.Y >= 0 && point.Position.X <= element.ActualWidth && point.Position.Y <= element.ActualHeight;
        if (!inside) return;
        // After the current input event: a Click raised by the control in this same release wins.
        var queue = Microsoft.UI.Dispatching.DispatcherQueue.GetForCurrentThread();
        queue?.TryEnqueue(() =>
        {
            if (clicked || element.XamlRoot is null) return;
            clicked = true; rescuedAt = Environment.TickCount64;
            ActivationLog.Write(name + ": Click de reserva (soltura sem Click, " + (rescuedAt - pressed) + " ms do press, primeiro plano " + Foreground() + ")");
            invoke();
        });
    }

    [DllImport("user32.dll")] private static extern nint GetForegroundWindow();
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(nint hwnd, out uint processId);

    // Process of the foreground window: an inactive island on the first click is one of the open hypotheses.
    internal static string Foreground()
    {
        try
        {
            nint hwnd = GetForegroundWindow();
            if (hwnd == 0) return "nenhum";
            GetWindowThreadProcessId(hwnd, out uint pid);
            using var process = System.Diagnostics.Process.GetProcessById((int)pid);
            return pid + " " + process.ProcessName + (pid == Environment.ProcessId ? " (este)" : "");
        }
        catch (Exception) { return "desconhecido"; }
    }
}
