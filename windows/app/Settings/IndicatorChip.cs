using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using NexoBar.Core;
using ContextMenu = System.Windows.Controls.ContextMenu;
using DataObject = System.Windows.DataObject;
using DragDrop = System.Windows.DragDrop;
using DragDropEffects = System.Windows.DragDropEffects;
using KeyEventArgs = System.Windows.Input.KeyEventArgs;
using MouseEventArgs = System.Windows.Input.MouseEventArgs;
using Orientation = System.Windows.Controls.Orientation;

namespace NexoBar.Windows;

// What a chip stands for: an indicator, in a slot (SlotId) or in the palette (SlotId = null).
internal sealed record ChipKey(string Id, string? SlotId);

// What the chips ask the page to do. Chips never touch the model themselves.
internal sealed record ChipActions(Action<ChipKey> Remove, Func<ChipKey, ContextMenu?> Menu);

// Look shared by the palette, the slot rows and the preview: a colour and a two-letter mark per indicator.
internal static class IndicatorVisuals
{
    public static Color ColorOf(string id) => id switch
    {
        "cpu" => Color.FromRgb(0x7F, 0xD1, 0xFF),
        "memory" => Color.FromRgb(0xFF, 0xC6, 0x6D),
        "codex" => Color.FromRgb(0xE8, 0xE8, 0xE8),
        "kiro" => Color.FromRgb(0x9D, 0x8C, 0xFF),
        "antigravity" => Color.FromRgb(0x6F, 0xB3, 0xFF),
        _ when id.StartsWith("gpu:", StringComparison.Ordinal) => Color.FromRgb(0x86, 0xE0, 0x7A),
        _ when id.StartsWith("disk:", StringComparison.Ordinal) => Color.FromRgb(0xC7, 0xA6, 0xFF),
        _ when ClaudeSources.IsClaudeId(id) => Color.FromRgb(0xE3, 0xA2, 0x7A),
        _ => Color.FromRgb(0xC0, 0xC0, 0xC0)
    };
    public static string Mark(string label)
    {
        string letters = new string(label.Where(char.IsLetterOrDigit).Take(2).ToArray()).ToUpperInvariant();
        return letters.Length == 0 ? "?" : letters;
    }
}

internal static class IndicatorChip
{
    internal const string DragFormat = "NexoBar.Indicator";
    private sealed class DragState { public Point Start; public bool Armed; }

    // "slot|id" in a plain string, so nothing but text crosses the drag.
    public static string Encode(ChipKey key) => (key.SlotId ?? "") + "|" + key.Id;
    public static ChipKey? Decode(IDataObject? data)
    {
        if (data is null || !data.GetDataPresent(DragFormat) || data.GetData(DragFormat) is not string text) return null;
        int bar = text.IndexOf('|');
        if (bar < 0 || bar == text.Length - 1) return null;
        string slot = text[..bar];
        return new ChipKey(text[(bar + 1)..], slot.Length == 0 ? null : slot);
    }

    // automation: the screen reader text ("CPU, Slot 2, linha 1, posição 1 de 4"). count: only the palette passes one.
    public static Border Create(ChipKey key, string label, bool dimmed, string? count, string automation, ChipActions actions)
    {
        // Chips inside a slot are compact: a row of the slot must stay on one line.
        var chip = SettingsControls.Chip(label, IndicatorVisuals.Mark(label), IndicatorVisuals.ColorOf(key.Id), count, dimmed, compact: key.SlotId is not null);
        chip.Tag = key;
        chip.ToolTip = dimmed ? label + " · desligado em Indicadores" : label;
        AutomationProperties.SetName(chip, automation);
        if (key.SlotId is not null && chip.Child is StackPanel row)
        {
            // The ✕ takes the indicator out of the slot; marking the press as handled keeps it from starting a drag.
            var remove = new TextBlock { Text = "✕", FontSize = 10, Foreground = SettingsTheme.Muted, Margin = new Thickness(5, 0, 0, 0),
                VerticalAlignment = VerticalAlignment.Center, Cursor = Cursors.Hand, ToolTip = "Tirar do slot", Padding = new Thickness(1, 0, 1, 0) };
            AutomationProperties.SetName(remove, "Tirar " + label + " do slot");
            remove.MouseEnter += (_, _) => remove.Foreground = SettingsTheme.Danger;
            remove.MouseLeave += (_, _) => remove.Foreground = SettingsTheme.Muted;
            remove.MouseLeftButtonDown += (_, e) => e.Handled = true;
            remove.MouseLeftButtonUp += (_, e) => { e.Handled = true; actions.Remove(key); };
            row.Children.Add(remove);
        }
        var state = new DragState();
        chip.MouseLeftButtonDown += (_, e) => { state.Start = e.GetPosition(chip); state.Armed = true; };
        chip.MouseLeftButtonUp += (_, _) => state.Armed = false;
        chip.MouseMove += (_, e) => Drag(chip, key, state, e);
        chip.MouseRightButtonUp += (_, e) => { e.Handled = true; Open(chip, key, actions); };
        chip.KeyDown += (_, e) => OnKey(chip, key, actions, e);
        return chip;
    }

    private static void Drag(Border chip, ChipKey key, DragState state, MouseEventArgs e)
    {
        if (!state.Armed || e.LeftButton != MouseButtonState.Pressed) { state.Armed = false; return; }
        var now = e.GetPosition(chip);
        if (Math.Abs(now.X - state.Start.X) < SystemParameters.MinimumHorizontalDragDistance &&
            Math.Abs(now.Y - state.Start.Y) < SystemParameters.MinimumVerticalDragDistance) return;
        state.Armed = false;
        double opacity = chip.Opacity;
        chip.Opacity = .3;
        try { DragDrop.DoDragDrop(chip, new DataObject(DragFormat, Encode(key)), DragDropEffects.Move); }
        finally { chip.Opacity = opacity; }
    }

    private static void OnKey(Border chip, ChipKey key, ChipActions actions, KeyEventArgs e)
    {
        if (e.Key is Key.Enter or Key.Space or Key.Apps) { e.Handled = true; Open(chip, key, actions); }
        else if (e.Key == Key.Delete && key.SlotId is not null) { e.Handled = true; actions.Remove(key); }
    }

    private static void Open(Border chip, ChipKey key, ChipActions actions)
    {
        if (actions.Menu(key) is not { } menu) return;
        chip.Focus();
        menu.PlacementTarget = chip; menu.Placement = System.Windows.Controls.Primitives.PlacementMode.Bottom; menu.IsOpen = true;
    }

    // Where a drop at p (relative to the row panel) lands: the number of chips that sit before the pointer.
    // The dragged chip is skipped, so the index already counts the row without it, as WidgetSlotOps.Move expects.
    public static int IndexAt(Panel panel, Point p, string? draggedId)
    {
        int index = 0;
        foreach (UIElement child in panel.Children)
        {
            if (child is not FrameworkElement { Tag: ChipKey key } element) continue;
            if (key.Id == draggedId) continue;
            var origin = element.TranslatePoint(new Point(0, 0), panel);
            bool before = panel is WrapPanel ? p.Y > origin.Y + element.ActualHeight || (p.Y >= origin.Y && p.X > origin.X + element.ActualWidth / 2) : p.X > origin.X + element.ActualWidth / 2;
            if (!before) break;
            index++;
        }
        return index;
    }
}
