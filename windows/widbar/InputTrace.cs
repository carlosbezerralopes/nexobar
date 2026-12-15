using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Input;

namespace NexoBar.Widget;

// Click diagnostics in the activation log. Pointer events are logged with handledEventsToo, so a press that a control consumes
// still shows. A press without Click means the control saw the input; no press means it never arrived (host test 15/12/2026:
// it separated the reused-menu defect from a harness that clicked the flyout button too early: about 300 ms after the flyout
// appeared, no pointer event in 4 of 4; about 450 ms or more, 6 of 6).
// PointerEntered and moves are not logged: the host flyout raised PointerEntered every 0.5 s while idle.
internal static class InputTrace
{
    // detail appends the element state to each line. The cells use it for the lost click (press, then PointerCaptureLost 45 to
    // 51 ms later, then release, no Click; 3 of 29 just after the app closed, host 15/12/2026): pressed state, pointer inside,
    // element still in the tree and time since the press separate input timing from a preview change under the pointer.
    internal static void Attach(UIElement element, string name, bool leftOnly = false, Func<PointerRoutedEventArgs, string>? detail = null)
    {
        void Log(string what, PointerRoutedEventArgs e)
        {
            var point = e.GetCurrentPoint(element);
            if (leftOnly && what is "PointerPressed" or "PointerReleased" && !point.Properties.IsLeftButtonPressed &&
                point.Properties.PointerUpdateKind != Microsoft.UI.Input.PointerUpdateKind.LeftButtonReleased) return;
            string extra = "";
            try { if (detail is not null) extra = ", " + detail(e); } catch (Exception) { }
            ActivationLog.Write(name + ": " + what + " (" + point.PointerDeviceType + ", " + point.Properties.PointerUpdateKind +
                (e.Handled ? ", tratado" : "") + extra + ")");
        }
        element.AddHandler(UIElement.PointerPressedEvent, new PointerEventHandler((_, e) => Log("PointerPressed", e)), true);
        element.AddHandler(UIElement.PointerReleasedEvent, new PointerEventHandler((_, e) => Log("PointerReleased", e)), true);
        element.AddHandler(UIElement.PointerCaptureLostEvent, new PointerEventHandler((_, e) => Log("PointerCaptureLost", e)), true);
        element.AddHandler(UIElement.PointerCanceledEvent, new PointerEventHandler((_, e) => Log("PointerCanceled", e)), true);
    }
}
