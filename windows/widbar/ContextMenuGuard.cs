using System.Runtime.InteropServices;

namespace NexoBar.Widget;

// The preview window is a WS_CHILD of the WidBar host window inside the taskbar. A right click that XAML leaves unhandled
// becomes WM_CONTEXTMENU, which DefWindowProc forwards to the parent chain: the host flyout or the taskbar menu opened
// instead of the NexoBar menu (A5b). The guard ends that chain at the preview window; the NexoBar menu is pure XAML.
internal static class ContextMenuGuard
{
    private const uint WM_CONTEXTMENU = 0x007B, WM_NCDESTROY = 0x0082;
    private static readonly nuint Id = 0x4E584247; // "NXBG"
    private delegate nint SubclassProc(nint hwnd, uint message, nint wParam, nint lParam, nuint id, nuint data);
    private static readonly SubclassProc Proc = Handle;
    private static readonly HashSet<nint> Attached = [];

    [DllImport("comctl32.dll")] private static extern bool SetWindowSubclass(nint hwnd, SubclassProc proc, nuint id, nuint data);
    [DllImport("comctl32.dll")] private static extern bool RemoveWindowSubclass(nint hwnd, SubclassProc proc, nuint id);
    [DllImport("comctl32.dll")] private static extern nint DefSubclassProc(nint hwnd, uint message, nint wParam, nint lParam);

    internal static event Action? Swallowed;

    internal static bool Attach(nint hwnd)
    {
        if (hwnd == 0) return false;
        lock (Attached)
        {
            if (Attached.Contains(hwnd)) return true;
            if (!SetWindowSubclass(hwnd, Proc, Id, 0)) return false;
            Attached.Add(hwnd);
            return true;
        }
    }

    internal static void Detach(nint hwnd)
    {
        lock (Attached) { if (!Attached.Remove(hwnd)) return; }
        RemoveWindowSubclass(hwnd, Proc, Id);
    }

    private static nint Handle(nint hwnd, uint message, nint wParam, nint lParam, nuint id, nuint data)
    {
        if (message == WM_CONTEXTMENU) { Swallowed?.Invoke(); return 0; }
        if (message == WM_NCDESTROY) { lock (Attached) Attached.Remove(hwnd); RemoveWindowSubclass(hwnd, Proc, Id); }
        return DefSubclassProc(hwnd, message, wParam, lParam);
    }
}
