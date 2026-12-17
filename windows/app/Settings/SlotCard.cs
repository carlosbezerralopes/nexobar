using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Shapes;
using System.Windows.Threading;
using NexoBar.Core;
using Button = System.Windows.Controls.Button;
using ComboBox = System.Windows.Controls.ComboBox;
using Orientation = System.Windows.Controls.Orientation;
using TextBox = System.Windows.Controls.TextBox;

namespace NexoBar.Windows;

// What a slot card needs from the page. The card keeps only its slot id and looks the slot up on every use: a model or an undo replaces
// the slot objects, so a held reference would edit a slot nobody reads.
internal interface ISlotEditor
{
    Preferences Preferences { get; }
    ChipActions Actions { get; }
    DateTimeOffset? LastRead(string slotId);
    void Dropped(ChipKey source, string slotId, int row, int index);
    // The card changed its own options. palette: the indicator counts changed too.
    void Changed(string slotId, bool palette);
    void Identify(string slotId);
    void Hover(string slotId, bool on);
}

// One slot: name, switch, rows with the chips, width, alignment and the extra options. Built once; Refresh() redraws only what a change touches
// (the row chips, the counter, the fit text), so the expander, the name box and the focus stay where they are.
internal sealed class SlotCard : Border
{
    private static readonly Brush Good = Frozen(Color.FromRgb(0x6C, 0xCB, 0x5F));
    private static readonly Brush Idle = Frozen(Color.FromRgb(0x7D, 0x7D, 0x7D));

    private sealed class RowArea : Border
    {
        public int Row { get; }
        // One line of the slot is one row of chips; a long line scrolls sideways instead of wrapping into a second row.
        public StackPanel Chips { get; } = new() { Orientation = Orientation.Horizontal };
        public RowArea(int row)
        {
            Row = row;
            var scroller = new ScrollViewer { Content = Chips, HorizontalScrollBarVisibility = ScrollBarVisibility.Auto, VerticalScrollBarVisibility = ScrollBarVisibility.Disabled };
            // The inner scroller must not swallow the wheel: the page keeps scrolling over the cards.
            scroller.PreviewMouseWheel += (s, e) =>
            {
                if (e.Handled) return;
                e.Handled = true;
                RaiseEvent(new MouseWheelEventArgs(e.MouseDevice, e.Timestamp, e.Delta) { RoutedEvent = UIElement.MouseWheelEvent, Source = s });
            };
            Child = scroller;
        }
    }

    private readonly ISlotEditor editor;
    private readonly string slotId;
    private readonly TextBox name;
    private readonly Ellipse statusDot = new() { Width = 7, Height = 7, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 5, 0) };
    private readonly TextBlock statusText = new() { FontSize = 11, Foreground = SettingsTheme.Muted, VerticalAlignment = VerticalAlignment.Center };
    private readonly StackPanel body = new();
    private readonly RowArea[] rowAreas = [new(0), new(1)];
    private readonly TextBlock rowLabel2 = new() { Text = "Linha 2", FontSize = 11, Foreground = SettingsTheme.Muted, Margin = new Thickness(0, 8, 0, 3) };
    private readonly TextBlock counter = new() { FontSize = 12, Foreground = SettingsTheme.Muted, Margin = new Thickness(0, 6, 0, 0) };
    private readonly Slider width = SettingsControls.AccentSlider(new Slider { Minimum = WidgetLimits.MinWidth, Maximum = WidgetLimits.MaxWidth, SmallChange = 10, LargeChange = 50, TickFrequency = 10,
        IsSnapToTickEnabled = true, VerticalAlignment = VerticalAlignment.Center });
    private readonly TextBlock widthText = new() { Width = 54, TextAlignment = TextAlignment.Right, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(8, 0, 0, 0) };
    private readonly TextBlock fit = new() { FontSize = 11, TextWrapping = TextWrapping.Wrap, Margin = new Thickness(150, 2, 0, 2) };
    private readonly DockPanel gapRow = new();
    private readonly TextBlock gapText = new() { Width = 40, TextAlignment = TextAlignment.Right, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(8, 0, 0, 0) };
    private bool loading;

    public SlotCard(ISlotEditor editor, string slotId)
    {
        this.editor = editor; this.slotId = slotId;
        var slot = Slot ?? WidgetSlotOps.DefaultSlot(slotId);
        BorderBrush = SettingsTheme.CardBorder; BorderThickness = new Thickness(1); CornerRadius = new CornerRadius(8); Background = SettingsTheme.Card;
        AutomationProperties.SetName(this, "Slot " + slotId);

        var root = new StackPanel();
        // Header: number, editable name, switch; below it the catalog item, the reading state and Identificar.
        var head = new StackPanel { Margin = new Thickness(12, 10, 12, 8) };
        var line1 = new Grid();
        line1.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        line1.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        line1.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var number = new Border { Width = 22, Height = 22, CornerRadius = new CornerRadius(11), Background = SettingsTheme.Accent, VerticalAlignment = VerticalAlignment.Center,
            Child = new TextBlock { Text = slotId, FontWeight = FontWeights.Bold, FontSize = 12, Foreground = SettingsTheme.OnAccent, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center } };
        name = new TextBox { Text = slot.Name, MaxLength = WidgetLimits.MaxNameLength, FontWeight = FontWeights.SemiBold, FontSize = 14, Margin = new Thickness(8, 0, 8, 0),
            VerticalAlignment = VerticalAlignment.Center };
        AutomationProperties.SetName(name, "Nome do slot " + slotId);
        name.TextChanged += (_, _) => { if (loading || Slot is not { } s) return; s.Name = WidgetSlotOps.SafeName(name.Text, slotId); editor.Changed(slotId, false); };
        // The trim waits for the focus to leave: doing it on each key would eat the spaces being typed.
        name.LostFocus += (_, _) => { if (Slot is { } s) { s.Name = WidgetSlotOps.SafeName(name.Text, slotId); name.Text = s.Name; editor.Changed(slotId, false); } };
        var enabled = SettingsControls.Switch(slot.Enabled, value =>
        {
            if (Slot is not { } s) return;
            s.Enabled = value; Refresh(); editor.Changed(slotId, false);
        }, "Mostrar o Slot " + slotId);
        enabled.ToolTip = "Mostrar este slot";
        Grid.SetColumn(number, 0); Grid.SetColumn(name, 1); Grid.SetColumn(enabled, 2);
        line1.Children.Add(number); line1.Children.Add(name); line1.Children.Add(enabled);
        head.Children.Add(line1);
        var line2 = new WrapPanel { Margin = new Thickness(0, 6, 0, 0) };
        line2.Children.Add(new TextBlock { Text = "Item no WidBar: NexoBar · Slot " + slotId, FontSize = 11, Foreground = SettingsTheme.Muted, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 10, 0) });
        var badge = new Border { BorderBrush = SettingsTheme.CardBorder, BorderThickness = new Thickness(1), CornerRadius = new CornerRadius(10), Padding = new Thickness(8, 1, 8, 1),
            Margin = new Thickness(0, 0, 8, 0), Child = new StackPanel { Orientation = Orientation.Horizontal, Children = { statusDot, statusText } } };
        line2.Children.Add(badge);
        var identify = new Button { Content = "Identificar", Padding = new Thickness(10, 2, 10, 2), FontSize = 12, ToolTip = "Destaca por 5 s o widget que mostra este slot" };
        AutomationProperties.SetName(identify, "Identificar o Slot " + slotId);
        identify.Click += (_, _) => editor.Identify(slotId);
        line2.Children.Add(identify);
        head.Children.Add(line2);
        root.Children.Add(head);

        // Rows.
        var rows = Section();
        rows.Children.Add(Labeled("Linhas", SettingsControls.Segmented([("1", "1"), ("2", "2")], slot.Rows.ToString(), tag =>
        {
            if (Slot is not { } s) return;
            WidgetSlotOps.SetRows(s, int.Parse(tag)); Refresh(); editor.Changed(slotId, false);
        }, "Linhas do Slot " + slotId)));
        rows.Children.Add(new TextBlock { Text = "Linha 1", FontSize = 11, Foreground = SettingsTheme.Muted, Margin = new Thickness(0, 8, 0, 3) });
        rows.Children.Add(rowAreas[0]);
        rows.Children.Add(rowLabel2); rows.Children.Add(rowAreas[1]);
        foreach (var area in rowAreas) WireDrop(area);
        rows.Children.Add(counter);
        body.Children.Add(Pad(rows));

        // Width, alignment and the extra options.
        var layout = Section();
        layout.Children.Add(Labeled("Largura", SettingsControls.Segmented([("Automática", "auto"), ("Fixa", "fixed")], slot.Width is null ? "auto" : "fixed", tag =>
        {
            if (Slot is not { } s) return;
            s.Width = tag == "fixed" ? WidgetSlotOps.EffectiveWidth(s, editor.Preferences.EnabledIds()) : null;
            Refresh(); editor.Changed(slotId, false);
        }, "Largura do Slot " + slotId)));
        AutomationProperties.SetName(width, "Largura do Slot " + slotId + " em pixels");
        width.ValueChanged += (_, _) =>
        {
            if (loading || Slot is not { Width: not null } s) return;
            s.Width = Math.Clamp((int)Math.Round(width.Value), WidgetLimits.MinWidth, WidgetLimits.MaxWidth);
            RefreshFit(s); editor.Changed(slotId, false);
        };
        var widthRow = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(150, 4, 0, 0) };
        width.Width = 300; widthRow.Children.Add(width); widthRow.Children.Add(widthText);
        layout.Children.Add(widthRow);
        layout.Children.Add(fit);
        layout.Children.Add(Labeled("Alinhamento", SettingsControls.Segmented([("Esquerda", "left"), ("Centro", "center"), ("Direita", "right")], slot.Alignment, tag =>
        {
            if (Slot is not { } s) return;
            s.Alignment = tag; editor.Changed(slotId, false);
        }, "Alinhamento do Slot " + slotId)));
        layout.Children.Add(MoreOptions(slot));
        body.Children.Add(Pad(layout));
        root.Children.Add(body);
        Child = root;

        MouseEnter += (_, _) => editor.Hover(slotId, true);
        MouseLeave += (_, _) => editor.Hover(slotId, false);
        Refresh();
    }

    private WidgetSlot? Slot => WidgetSlotOps.Find(editor.Preferences.Displays.WidgetSlots, slotId);

    private static Brush Frozen(Color color) { var brush = new SolidColorBrush(color); brush.Freeze(); return brush; }

    private static StackPanel Section() => new();
    // Each section sits under a hairline with the card padding of the header.
    private static Border Pad(UIElement content) => new() { Child = content, Padding = new Thickness(12, 4, 12, 10), BorderBrush = SettingsTheme.CardBorder, BorderThickness = new Thickness(0, 1, 0, 0) };
    // Label on the left (fixed column, so the controls of the card line up), control on the right of it.
    private static Grid Labeled(string text, FrameworkElement control)
    {
        var line = new Grid { Margin = new Thickness(0, 6, 0, 0) };
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(150) });
        line.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        var label = new TextBlock { Text = text, FontSize = 12, Foreground = SettingsTheme.Muted, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 8, 0) };
        control.HorizontalAlignment = HorizontalAlignment.Left; control.VerticalAlignment = VerticalAlignment.Center;
        Grid.SetColumn(control, 1);
        line.Children.Add(label); line.Children.Add(control);
        return line;
    }

    // The expander is a persistent control: it stays open while the rest of the card redraws.
    private Expander MoreOptions(WidgetSlot slot)
    {
        var panel = new StackPanel { Margin = new Thickness(0, 4, 0, 0) };
        panel.Children.Add(Labeled("Mostrar nomes", SettingsControls.Switch(slot.ShowNames, value =>
        {
            if (Slot is not { } s) return;
            s.ShowNames = value; RefreshFit(s); editor.Changed(slotId, false);
        }, "Mostrar nomes no Slot " + slotId)));
        var gap = new Slider { Minimum = 0, Maximum = WidgetLimits.MaxRowGap, SmallChange = 1, LargeChange = 2, TickFrequency = 1, IsSnapToTickEnabled = true, Value = slot.RowGap,
            Width = 120, VerticalAlignment = VerticalAlignment.Center };
        SettingsControls.AccentSlider(gap);
        AutomationProperties.SetName(gap, "Espaço entre linhas do Slot " + slotId);
        gapText.Text = slot.RowGap + " px";
        gap.ValueChanged += (_, _) =>
        {
            if (loading || Slot is not { } s) return;
            s.RowGap = (int)Math.Round(gap.Value); gapText.Text = s.RowGap + " px"; editor.Changed(slotId, false);
        };
        var gapControl = new StackPanel { Orientation = Orientation.Horizontal, Children = { gap, gapText } };
        gapRow.Children.Clear();
        gapRow.Children.Add(Labeled("Espaço entre linhas", gapControl));
        panel.Children.Add(gapRow);
        var autoAdd = new ComboBox { MinWidth = 130 };
        foreach (var (text, tag) in new[] { ("Não", "none"), ("de hardware", "hardware"), ("de IA", "ai"), ("todos", "all") })
            autoAdd.Items.Add(new ComboBoxItem { Content = text, Tag = tag });
        autoAdd.SelectedIndex = Math.Max(0, Array.IndexOf(WidgetSlotOps.AutoAddModes, slot.AutoAdd));
        AutomationProperties.SetName(autoAdd, "Incluir novos indicadores no Slot " + slotId);
        autoAdd.SelectionChanged += (_, _) =>
        {
            if (loading || Slot is not { } s || autoAdd.SelectedItem is not ComboBoxItem { Tag: string mode }) return;
            s.AutoAdd = mode;
        };
        panel.Children.Add(Labeled("Incluir novos indicadores", autoAdd));
        return new Expander { Header = "Mais opções", Content = panel, Margin = new Thickness(0, 6, 0, 0), IsExpanded = false };
    }

    // ---- drop target ----------------------------------------------------------------------------------------------------
    private void WireDrop(RowArea area)
    {
        area.AllowDrop = true;
        area.MinHeight = 40; area.Padding = new Thickness(6, 6, 0, 4); area.CornerRadius = new CornerRadius(6);
        area.BorderThickness = new Thickness(1);
        Mark(area, false);
        void Over(object _, DragEventArgs e)
        {
            e.Handled = true;
            if (IndicatorChip.Decode(e.Data) is null) { e.Effects = DragDropEffects.None; return; }
            e.Effects = DragDropEffects.Move; Mark(area, true);
        }
        area.DragEnter += Over; area.DragOver += Over;
        area.DragLeave += (_, _) => Mark(area, false);
        area.Drop += (_, e) =>
        {
            e.Handled = true; Mark(area, false);
            if (IndicatorChip.Decode(e.Data) is not { } key) return;
            editor.Dropped(key, slotId, area.Row, IndicatorChip.IndexAt(area.Chips, e.GetPosition(area.Chips), key.Id));
        };
    }
    private static void Mark(RowArea area, bool over)
    {
        area.BorderBrush = over ? SettingsTheme.Accent : SettingsTheme.CardBorder;
        area.Background = over ? new SolidColorBrush(Color.FromArgb(0x28, 0x4C, 0xC9, 0xD6)) : new SolidColorBrush(Color.FromArgb(0x10, 0, 0, 0));
    }

    // ---- redraw ---------------------------------------------------------------------------------------------------------
    // Redraws the chips of the two rows, the counter, the fit text and the dimming. The page calls it after a drop, a menu move or an undo.
    public void Refresh()
    {
        if (Slot is not { } slot) return;
        loading = true;
        try
        {
            var prefs = editor.Preferences;
            for (int row = 0; row < rowAreas.Length; row++)
            {
                var area = rowAreas[row];
                area.Chips.Children.Clear();
                var ids = WidgetSlotOps.RowIds(slot, row);
                for (int i = 0; i < ids.Count; i++)
                {
                    var pref = prefs.Indicators.FirstOrDefault(p => p.Id == ids[i]);
                    string label = pref?.Label ?? ids[i];
                    area.Chips.Children.Add(IndicatorChip.Create(new ChipKey(ids[i], slotId), label, pref is null || !pref.Enabled, null,
                        $"{label}, Slot {slotId}, linha {row + 1}, posição {i + 1} de {ids.Count}", editor.Actions));
                }
                if (ids.Count == 0) area.Chips.Children.Add(new TextBlock { Text = "Arraste indicadores para cá", FontSize = 11, Foreground = SettingsTheme.Muted,
                    VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(2, 6, 0, 8) });
                AutomationProperties.SetName(area, $"Slot {slotId}, linha {row + 1}");
            }
            bool two = slot.Rows == 2;
            rowAreas[1].Visibility = rowLabel2.Visibility = two ? Visibility.Visible : Visibility.Collapsed;
            gapRow.Visibility = two ? Visibility.Visible : Visibility.Collapsed;
            counter.Text = $"{slot.Items.Count} de {WidgetLimits.MaxItemsPerSlot} indicadores";
            body.Opacity = slot.Enabled ? 1 : .55;
            // Automatic width has nothing to drag: the slider gives way to a plain reading.
            bool auto = slot.Width is null;
            width.Visibility = auto ? Visibility.Collapsed : Visibility.Visible;
            
            widthText.Width = auto ? double.NaN : 54; widthText.TextAlignment = TextAlignment.Left; widthText.Margin = new Thickness(auto ? 0 : 10, 0, 0, 0);
            RefreshFit(slot);
            RefreshStatus();
        }
        finally { loading = false; }
    }

    // Width text and the "cabe / não cabe" line. In automatic mode the slider only shows the width the slot gets.
    private void RefreshFit(WidgetSlot slot)
    {
        bool was = loading; loading = true;
        try
        {
            int effective = WidgetSlotOps.EffectiveWidth(slot, editor.Preferences.EnabledIds());
            width.Value = effective; widthText.Text = slot.Width is null ? $"Automática · {effective} px" : effective + " px";
            int need = SlotPreviewContent.EstimateWidth(editor.Preferences, slot);
            if (need == 0) { fit.Text = "Sem indicadores ligados neste slot."; fit.Foreground = SettingsTheme.Muted; }
            else if (need <= effective) { fit.Text = $"Conteúdo estimado {need} px · cabe"; fit.Foreground = Good; }
            else
            {
                fit.Text = $"Conteúdo estimado {need} px · não cabe em {effective} px: tire um indicador, passe para 2 linhas ou desligue os nomes";
                fit.Foreground = SettingsTheme.Warn;
            }
        }
        finally { loading = was; }
    }

    // "lido há N s" while a widget keeps reading this slot's channel; the bridge only proves that some widget read it.
    public void RefreshStatus()
    {
        if (Slot is not { } slot) return;
        var last = editor.LastRead(slotId);
        bool widgetsOn = editor.Preferences.Displays.WidgetEnabled;
        statusDot.Fill = widgetsOn && slot.Enabled && SlotReadStatus.IsFresh(last) ? Good : Idle;
        statusText.Text = SlotReadStatus.Text(widgetsOn, slot.Enabled, last);
    }

    // True when a widget read the slot recently (used by Identificar to warn when nothing will light up).
    public bool IsBeingRead => Slot is { Enabled: true } && SlotReadStatus.IsFresh(editor.LastRead(slotId));

    // The border is lit while the pointer is over the card or a command flash runs; each source keeps its own flag so neither switches the other off.
    private bool hovered, flashing;
    private DispatcherTimer? flashTimer;
    public void Highlight(bool on) { hovered = on; PaintBorder(); }
    private void PaintBorder() => BorderBrush = hovered || flashing ? SettingsTheme.Accent : SettingsTheme.CardBorder;
    public void Flash(TimeSpan duration)
    {
        flashing = true; PaintBorder();
        flashTimer?.Stop();
        flashTimer = new DispatcherTimer(duration, DispatcherPriority.Background, (_, _) => { flashTimer?.Stop(); flashing = false; PaintBorder(); }, Dispatcher);
        flashTimer.Start();
    }

    // ---- focus after a keyboard move ------------------------------------------------------------------------------------
    public bool FocusChip(string id)
    {
        foreach (var area in rowAreas)
            foreach (UIElement child in area.Chips.Children)
                if (child is Border { Tag: ChipKey key } chip && key.Id == id) { FocusLater(chip); return true; }
        return false;
    }
    // After a removal: the chip that took its place, else the one before it, else the first chip of the slot.
    public bool FocusNear(int row, int index)
    {
        var chips = rowAreas[Math.Clamp(row, 0, 1)].Chips.Children.OfType<Border>().Where(c => c.Tag is ChipKey).ToArray();
        if (chips.Length == 0) chips = rowAreas.SelectMany(a => a.Chips.Children.OfType<Border>()).Where(c => c.Tag is ChipKey).ToArray();
        if (chips.Length == 0) return false;
        FocusLater(chips[Math.Clamp(index, 0, chips.Length - 1)]);
        return true;
    }
    private void FocusLater(UIElement element) => Dispatcher.BeginInvoke(DispatcherPriority.Loaded, (Action)(() => Keyboard.Focus(element)));
}

// One rule for "is a widget reading this slot", shared by the cards, the overview and the about page.
internal static class SlotReadStatus
{
    private const double FreshSeconds = 15; // a widget reads every 3 s
    public static bool IsFresh(DateTimeOffset? last) => last is { } at && (DateTimeOffset.UtcNow - at).TotalSeconds <= FreshSeconds;
    public static string Text(bool widgetsOn, bool slotOn, DateTimeOffset? last) =>
        !widgetsOn ? "WidBar desligado" : !slotOn ? "desligado" :
        IsFresh(last) ? $"lido há {Math.Max(0, (int)(DateTimeOffset.UtcNow - last!.Value).TotalSeconds)} s" : "sem widget";
}
