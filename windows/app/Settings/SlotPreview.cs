using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Media;
using NexoBar.Core;
using Orientation = System.Windows.Controls.Orientation;

namespace NexoBar.Windows;

// 1:1 preview of one slot with the demonstration values. The metrics follow the widget (WidgetPreviewRenderer):
// Segoe UI 11, line 12, icon 16, 4 px before the values, 7 px after each cell.
internal static class SlotPreviewContent
{
    private const double FontSize = 11, LineHeight = 12, IconSize = 16;
    private static readonly FontFamily Font = new("Segoe UI");

    // Items of the slot that can show: enabled indicators that exist. Rows are compacted, so an empty row leaves no gap.
    public static List<List<IndicatorPreference>> Rows(Preferences preferences, WidgetSlot slot)
    {
        var byId = preferences.Indicators.Where(p => p.Enabled).GroupBy(p => p.Id).ToDictionary(g => g.Key, g => g.First(), StringComparer.Ordinal);
        return slot.Items.OrderBy(x => x.Row).ThenBy(x => x.Order).Where(x => byId.ContainsKey(x.Id))
            .GroupBy(x => x.Row).Select(g => g.Select(x => byId[x.Id]).ToList()).ToList();
    }

    // The rows as the widget draws them. alignment is applied to each row inside the width the parent gives.
    public static FrameworkElement Build(Preferences preferences, WidgetSlot slot, bool measuring = false)
    {
        var rows = Rows(preferences, slot);
        var grid = new Grid { VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(4, 0, 4, 0) };
        var alignment = measuring ? HorizontalAlignment.Left : slot.Alignment switch
            { "center" => HorizontalAlignment.Center, "right" => HorizontalAlignment.Right, _ => HorizontalAlignment.Left };
        foreach (var items in rows)
        {
            if (grid.RowDefinitions.Count > 0) grid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(Math.Clamp(slot.RowGap, 0, WidgetLimits.MaxRowGap)) });
            grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            var line = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = alignment };
            foreach (var item in items) line.Children.Add(Cell(preferences, slot, item));
            Grid.SetRow(line, grid.RowDefinitions.Count - 1); grid.Children.Add(line);
        }
        return grid;
    }

    // Width the content needs with no limit: measured on the content itself, never on the fixed-width bar (its size is clamped).
    public static int EstimateWidth(Preferences preferences, WidgetSlot slot)
    {
        if (Rows(preferences, slot).Count == 0) return 0;
        var content = Build(preferences, slot, measuring: true);
        content.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
        return (int)Math.Ceiling(content.DesiredSize.Width);
    }

    private static FrameworkElement Cell(Preferences preferences, WidgetSlot slot, IndicatorPreference item)
    {
        var lines = PresentationDemo.Lines(item, preferences);
        bool stacked = lines.Count > 1 && slot.ShowNames;
        var values = new StackPanel { Orientation = Orientation.Vertical, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(4, 0, 0, 0) };
        for (int i = 0; i < lines.Count; i++)
            values.Children.Add(Text((i == 0 && slot.ShowNames && !stacked ? item.Label + Presentation.Separator : "") + lines[i]));
        var cell = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 7, 0),
            ToolTip = item.Label + " · " + string.Join(" | ", lines) + " · demonstrativo" };
        cell.Children.Add(Icon(item));
        if (stacked)
        {
            var name = Text(item.Label); name.Margin = new Thickness(4, 0, 2, 0); name.VerticalAlignment = VerticalAlignment.Center;
            cell.Children.Add(name);
        }
        cell.Children.Add(values);
        return cell;
    }

    private static TextBlock Text(string text) => new()
    {
        Text = text, FontFamily = Font, FontSize = FontSize, LineHeight = LineHeight, LineStackingStrategy = LineStackingStrategy.BlockLineHeight,
        Foreground = SettingsTheme.TaskbarText, TextTrimming = TextTrimming.CharacterEllipsis
    };

    private static FrameworkElement Icon(IndicatorPreference item) => new Border
    {
        Width = IconSize, Height = IconSize, CornerRadius = new CornerRadius(3), VerticalAlignment = VerticalAlignment.Center,
        Background = new SolidColorBrush(IndicatorVisuals.ColorOf(item.Id)),
        Child = new TextBlock { Text = IndicatorVisuals.Mark(item.Label), FontFamily = Font, FontSize = 8, FontWeight = FontWeights.Bold, Foreground = Brushes.Black,
            HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center }
    };
}

// One line of the preview card: "1 · Principal", the bar at the real width and the width in px.
// Update() rebuilds only the bar, so the rest of the page keeps its focus and scroll.
internal sealed class SlotPreviewLine : Grid
{
    private readonly Preferences preferences;
    private readonly string slotId;
    private readonly TextBlock caption = new() { VerticalAlignment = VerticalAlignment.Center, TextTrimming = TextTrimming.CharacterEllipsis, Foreground = SettingsTheme.Muted };
    private readonly Border bar = new() { Height = 50, Background = SettingsTheme.TaskbarBackground, BorderBrush = SettingsTheme.CardBorder, BorderThickness = new Thickness(1),
        CornerRadius = new CornerRadius(4), ClipToBounds = true, HorizontalAlignment = HorizontalAlignment.Left, VerticalAlignment = VerticalAlignment.Center };
    private readonly TextBlock width = new() { VerticalAlignment = VerticalAlignment.Center, Foreground = SettingsTheme.Muted, FontSize = 11, Margin = new Thickness(10, 0, 0, 0) };
    private readonly Border overflow = new() { Width = 3, Background = SettingsTheme.Warn, HorizontalAlignment = HorizontalAlignment.Right, Visibility = Visibility.Collapsed };
    private readonly Grid inner = new();
    private bool highlighted;

    public SlotPreviewLine(Preferences preferences, string slotId)
    {
        this.preferences = preferences; this.slotId = slotId;
        Margin = new Thickness(0, 0, 0, 6);
        ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(132) });
        ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        SetColumn(bar, 1); SetColumn(width, 2);
        inner.Children.Add(overflow);
        bar.Child = inner;
        Children.Add(caption); Children.Add(bar); Children.Add(width);
        AutomationProperties.SetName(this, "Prévia do slot " + slotId);
        Update();
    }

    public void Highlight(bool on)
    {
        highlighted = on;
        bar.BorderBrush = on ? SettingsTheme.Accent : SettingsTheme.CardBorder;
        bar.BorderThickness = new Thickness(on ? 2 : 1);
    }

    public void Update()
    {
        var slot = WidgetSlotOps.Find(preferences.Displays.WidgetSlots, slotId);
        if (slot is null) return;
        caption.Text = $"{slot.Id} · {slot.Name}";
        caption.ToolTip = caption.Text;
        int effective = WidgetSlotOps.EffectiveWidth(slot, preferences.EnabledIds());
        bar.Width = effective;
        width.Text = effective + " px";
        var rows = SlotPreviewContent.Rows(preferences, slot);
        inner.Children.Clear();
        if (!slot.Enabled) inner.Children.Add(Message($"Slot {slot.Id} desligado · o widget some da taskbar"));
        else if (rows.Count == 0) inner.Children.Add(Message($"Slot {slot.Id} vazio · configure no NexoBar"));
        else inner.Children.Add(SlotPreviewContent.Build(preferences, slot));
        bool over = slot.Enabled && rows.Count > 0 && SlotPreviewContent.EstimateWidth(preferences, slot) > effective;
        overflow.Visibility = over ? Visibility.Visible : Visibility.Collapsed;
        inner.Children.Add(overflow);
        bar.ToolTip = over ? "O conteúdo é maior que a largura do slot" : null;
        bar.Opacity = slot.Enabled ? 1 : .55;
        Highlight(highlighted);
    }

    private static TextBlock Message(string text) => new() { Text = text, FontSize = 12, Foreground = new SolidColorBrush(Color.FromRgb(0x88, 0x88, 0x88)),
        VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(8, 0, 8, 0), TextTrimming = TextTrimming.CharacterEllipsis };
}
