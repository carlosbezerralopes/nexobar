using System.Windows;
using System.Windows.Automation;
using System.Windows.Automation.Peers;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Media;
using System.Windows.Threading;
using NexoBar.Core;
using Button = System.Windows.Controls.Button;
using ComboBox = System.Windows.Controls.ComboBox;
using ContextMenu = System.Windows.Controls.ContextMenu;
using MenuItem = System.Windows.Controls.MenuItem;
using Orientation = System.Windows.Controls.Orientation;

namespace NexoBar.Windows;

// "Widgets do WidBar": the palette, the 1:1 preview of the three slots and the three slot cards. All edits go through WidgetSlotOps;
// the page only translates drops, menus and buttons into those calls and redraws what changed (never the whole page).
internal sealed class WidgetsPage : ISettingsPage, ISlotEditor
{
    private const double StatusSeconds = 2, NoticeSeconds = 5, HighlightSeconds = 5, ReadCycleSeconds = 3;
    private readonly SettingsContext context;
    private readonly ScrollViewer scroll;
    private readonly Grid root = new();
    private readonly WrapPanel paletteChips = new();
    private readonly Border paletteBox;
    // The cards carry a 10 px right margin as the column gap; the negative margin brings the last column flush with the panels above.
    private readonly UniformGrid slotGrid = new() { Columns = 3, Margin = new Thickness(0, 0, -10, 0) };
    private readonly Dictionary<string, SlotCard> cards = [];
    private readonly Dictionary<string, SlotPreviewLine> previews = [];
    private readonly StackPanel previewHost = new();
    private readonly Border notice = new() { Visibility = Visibility.Collapsed, CornerRadius = new CornerRadius(4), Padding = new Thickness(12, 7, 8, 7),
        Margin = new Thickness(28, 0, 28, 14), BorderThickness = new Thickness(1), VerticalAlignment = VerticalAlignment.Bottom,
        HorizontalAlignment = HorizontalAlignment.Center, MaxWidth = 720, Effect = new System.Windows.Media.Effects.DropShadowEffect { BlurRadius = 16, ShadowDepth = 2, Opacity = .5 } };
    private readonly TextBlock noticeText = new() { VerticalAlignment = VerticalAlignment.Center, TextWrapping = TextWrapping.Wrap, Foreground = SettingsTheme.TaskbarText };
    private readonly Button undo = new() { Content = "Desfazer", Padding = new Thickness(12, 3, 12, 3), Margin = new Thickness(12, 0, 0, 0), VerticalAlignment = VerticalAlignment.Center };
    private readonly ComboBox presets = new() { MinWidth = 330 };
    private readonly DispatcherTimer noticeTimer;
    private readonly DispatcherTimer statusTimer;
    private ToggleButton? widgetsSwitch;
    private Action? undoAction;
    private bool started;

    public FrameworkElement Content => root;
    public ChipActions Actions { get; }
    public Preferences Preferences => context.Preferences;
    private List<WidgetSlot> Slots => Preferences.Displays.WidgetSlots ?? [];

    public WidgetsPage(SettingsContext context)
    {
        this.context = context;
        // The page never sees a profile without slots (a fresh profile gets the factory ones).
        Preferences.EnsureWidgetSlots();
        Actions = new ChipActions(RemoveItem, BuildMenu);
        noticeTimer = new DispatcherTimer(TimeSpan.FromSeconds(NoticeSeconds), DispatcherPriority.Background, (_, _) => { if (!notice.IsMouseOver && !notice.IsKeyboardFocusWithin) HideNotice(); }, context.Owner.Dispatcher);
        noticeTimer.Stop();
        // The toast waits while the pointer or the keyboard is on it, and counts its time again when they leave.
        notice.MouseLeave += (_, _) => RestartNoticeTimer();
        notice.IsKeyboardFocusWithinChanged += (_, _) => RestartNoticeTimer();
        AutomationProperties.SetLiveSetting(noticeText, AutomationLiveSetting.Polite);
        statusTimer = new DispatcherTimer(TimeSpan.FromSeconds(StatusSeconds), DispatcherPriority.Background, (_, _) => RefreshStatus(), context.Owner.Dispatcher);
        statusTimer.Stop();
        context.Owner.Closed += (_, _) => { noticeTimer.Stop(); statusTimer.Stop(); };
        undo.Click += (_, _) => { var action = undoAction; HideNotice(); action?.Invoke(); };

        var page = new StackPanel { Margin = new Thickness(28, 22, 28, 18) };
        SettingsControls.PageTitle("Widgets do WidBar",
            "Cada item do catálogo do WidBar mostra um slot. Arraste os indicadores para as linhas; cada slot tem uma ou duas linhas, largura e alinhamento próprios. " +
            "Sem páginas e sem rotação: o slot mostra tudo o que está nele.", page);
        page.Children.Add(Toolbar());
        if (Preferences.Displays.WidgetMigrationDropped > 0)
            page.Children.Add(SettingsControls.Note(SettingsControls.DroppedText(Preferences.Displays.WidgetMigrationDropped), warn: true));
        var noticeLine = new DockPanel();
        DockPanel.SetDock(undo, Dock.Right); noticeLine.Children.Add(undo); noticeLine.Children.Add(noticeText);
        notice.Child = noticeLine;

        paletteBox = Box("Indicadores", "arraste para um slot · o número mostra em quantos slots ele está · solte aqui para tirar de um slot · teclado: Enter abre “Mover para…”", paletteChips);
        WirePaletteDrop();
        page.Children.Add(paletteBox);

        previewHost.Margin = new Thickness(0, 0, 0, 0);
        page.Children.Add(Box("Como fica na barra", "1:1 · valores demonstrativos · passe o ponteiro num slot para destacá-lo", previewHost));

        BuildCards();
        page.Children.Add(slotGrid);
        page.Children.Add(SettingsControls.Note($"A borda laranja na prévia indica conteúdo maior que a largura do slot. Na largura automática, o slot cresce conforme a linha mais longa, até {WidgetLimits.MaxWidth} px. Cada linha do slot rola para o lado quando tem muitos indicadores; na barra, ela fica numa linha só."));
        scroll = new ScrollViewer { Content = page, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled };
        root.Children.Add(scroll);
        root.Children.Add(notice);
        // One card per line: the chips of a slot line need the width. Three columns only on a very wide window.
        // The page does not scroll by itself during a drag: near the top or bottom edge it does, so a chip reaches the slots below.
        scroll.PreviewDragOver += (_, e) =>
        {
            double y = e.GetPosition(scroll).Y;
            if (y < 48) scroll.ScrollToVerticalOffset(scroll.VerticalOffset - 24);
            else if (y > scroll.ActualHeight - 48) scroll.ScrollToVerticalOffset(scroll.VerticalOffset + 24);
        };
        scroll.SizeChanged += (_, e) => slotGrid.Columns = e.NewSize.Width >= 1600 ? 3 : 1;
        RefreshPalette();
    }

    // The indicators or their labels may have changed on another page while this one stayed cached.
    public void OnShown()
    {
        if (widgetsSwitch is not null && widgetsSwitch.IsChecked != Preferences.Displays.WidgetEnabled) widgetsSwitch.IsChecked = Preferences.Displays.WidgetEnabled;
        RefreshPalette();
        foreach (var card in cards.Values) card.Refresh();
        UpdatePreviews();
        RefreshStatus();
        if (!started) { started = true; statusTimer.Start(); }
        else if (!statusTimer.IsEnabled) statusTimer.Start();
    }

    // Command from the app: scroll to the slot card, light it for 2 s and focus the indicator chip when it is in the slot.
    public void Focus(string? slot, string? indicator)
    {
        if (slot is null || !cards.TryGetValue(slot, out var card)) return;
        // The page may have just been shown and not laid out yet.
        card.Dispatcher.BeginInvoke(DispatcherPriority.Loaded, (Action)(() =>
        {
            scroll.UpdateLayout();
            card.BringIntoView();
            card.Flash(TimeSpan.FromSeconds(2));
            if (indicator is not null) card.FocusChip(indicator);
        }));
    }

    // ---- layout ---------------------------------------------------------------------------------------------------------
    private FrameworkElement Toolbar()
    {
        var bar = new DockPanel { Margin = new Thickness(0, 0, 0, 12) };
        var enable = widgetsSwitch = SettingsControls.Switch(Preferences.Displays.WidgetEnabled, v => Preferences.Displays.WidgetEnabled = v, "Widgets ligados");
        var left = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
        enable.VerticalAlignment = VerticalAlignment.Center;
        left.Children.Add(enable);
        left.Children.Add(new TextBlock { Text = "Widgets ligados", Margin = new Thickness(8, 0, 0, 0), VerticalAlignment = VerticalAlignment.Center });
        DockPanel.SetDock(left, Dock.Left); bar.Children.Add(left);

        var right = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Center };
        right.Children.Add(new TextBlock { Text = "Modelo", Foreground = SettingsTheme.Muted, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 8, 0) });
        presets.Items.Add(new ComboBoxItem { Content = "Escolher…", Tag = "" });
        foreach (var (text, tag) in new[] { ("De fábrica · Tudo | Hardware | IA", "factory"), ("Dois widgets · Hardware (1 linha) | IA (2 linhas)", "two"),
            ("Três widgets · Hardware | Claude | Outras IAs", "three"), ("Um widget · tudo em 2 linhas", "one") })
            presets.Items.Add(new ComboBoxItem { Content = text, Tag = tag });
        presets.SelectedIndex = 0;
        AutomationProperties.SetName(presets, "Modelo dos três slots");
        right.Children.Add(presets);
        var apply = new Button { Content = "Aplicar modelo", Margin = new Thickness(8, 0, 0, 0), Padding = new Thickness(12, 4, 12, 4) };
        apply.Click += (_, _) => ApplyPreset();
        right.Children.Add(apply);
        bar.Children.Add(right);
        return bar;
    }

    private static Border Box(string title, string hint, UIElement content)
    {
        var inner = new StackPanel();
        var header = new TextBlock { TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 0, 0, 8), FontSize = 12, Foreground = SettingsTheme.Muted };
        header.Inlines.Add(new System.Windows.Documents.Run(title) { FontWeight = FontWeights.SemiBold, Foreground = SettingsTheme.IsDark ? Brushes.White : Brushes.Black });
        header.Inlines.Add(new System.Windows.Documents.Run(" · " + hint));
        inner.Children.Add(header); inner.Children.Add(content);
        return SettingsControls.Card(inner, new Thickness(12, 10, 12, 8));
    }

    private void BuildCards()
    {
        slotGrid.Children.Clear(); cards.Clear(); previewHost.Children.Clear(); previews.Clear();
        foreach (string id in WidgetSlotOps.Ids)
        {
            var card = new SlotCard(this, id) { Margin = new Thickness(0, 0, 10, 10) };
            cards[id] = card; slotGrid.Children.Add(card);
            var line = new SlotPreviewLine(Preferences, id);
            previews[id] = line; previewHost.Children.Add(line);
        }
    }

    // ---- palette --------------------------------------------------------------------------------------------------------
    private void RefreshPalette()
    {
        paletteChips.Children.Clear();
        foreach (var pref in Preferences.Indicators)
        {
            int count = WidgetSlotOps.SlotsWith(Slots, pref.Id);
            paletteChips.Children.Add(IndicatorChip.Create(new ChipKey(pref.Id, null), pref.Label, !pref.Enabled, count > 0 ? count.ToString() : null,
                count == 0 ? $"{pref.Label}, fora dos slots" : $"{pref.Label}, em {count} {(count == 1 ? "slot" : "slots")}", Actions));
        }
    }
    private void WirePaletteDrop()
    {
        paletteBox.AllowDrop = true;
        void Over(object _, DragEventArgs e)
        {
            e.Handled = true;
            bool fromSlot = IndicatorChip.Decode(e.Data)?.SlotId is not null;
            e.Effects = fromSlot ? DragDropEffects.Move : DragDropEffects.None;
            paletteBox.BorderBrush = fromSlot ? SettingsTheme.Accent : SettingsTheme.CardBorder;
        }
        paletteBox.DragEnter += Over; paletteBox.DragOver += Over;
        paletteBox.DragLeave += (_, _) => paletteBox.BorderBrush = SettingsTheme.CardBorder;
        paletteBox.Drop += (_, e) =>
        {
            e.Handled = true; paletteBox.BorderBrush = SettingsTheme.CardBorder;
            if (IndicatorChip.Decode(e.Data) is { SlotId: not null } key) RemoveItem(key);
        };
    }

    // ---- editing --------------------------------------------------------------------------------------------------------
    private string LabelOf(string id) => Preferences.Indicators.FirstOrDefault(p => p.Id == id)?.Label ?? id;
    private static string SlotTitle(WidgetSlot slot) => $"Slot {slot.Id} · {slot.Name}";

    public void Dropped(ChipKey source, string slotId, int row, int index)
    {
        if (WidgetSlotOps.Find(Slots, slotId) is not { } target) return;
        string id = source.Id;
        var touched = new List<string> { slotId };
        bool enabledChanged = false;
        if (source.SlotId is { } from)
        {
            touched.Add(from);
            if (from == slotId)
            {
                if (!WidgetSlotOps.Move(target, id, row, index)) Notice(FullText);
            }
            else if (WidgetSlotOps.Contains(target, id))
            {
                WidgetSlotOps.Remove(WidgetSlotOps.Find(Slots, from)!, id);
                Notice($"{LabelOf(id)} já estava no Slot {slotId}; saiu do Slot {from}.");
            }
            else if (!WidgetSlotOps.Move(Slots, id, from, slotId, row, index)) Notice(FullText);
        }
        else if (WidgetSlotOps.Contains(target, id)) WidgetSlotOps.Move(target, id, row, index);
        else if (WidgetSlotOps.Add(target, id, row, index)) enabledChanged = EnableIndicator(id);
        else Notice(FullText);
        Redraw(enabledChanged ? WidgetSlotOps.Ids : touched.Distinct().ToArray(), slotId, id);
    }

    private static string FullText => $"Limite de {WidgetLimits.MaxItemsPerSlot} indicadores por slot.";

    // Dropping an indicator that is off turns it on (Indicadores page keeps the switch); the notice says so.
    private bool EnableIndicator(string id)
    {
        int index = Preferences.Indicators.FindIndex(p => p.Id == id);
        if (index < 0 || Preferences.Indicators[index].Enabled) return false;
        Preferences.Indicators[index] = Preferences.Indicators[index] with { Enabled = true };
        Notice($"{Preferences.Indicators[index].Label} foi ligado em Indicadores.");
        return true;
    }

    private void RemoveItem(ChipKey key)
    {
        if (key.SlotId is not { } slotId || WidgetSlotOps.Find(Slots, slotId) is not { } slot) return;
        var item = slot.Items.FirstOrDefault(x => x.Id == key.Id);
        if (item is null) return;
        int row = item.Row, position = WidgetSlotOps.RowIds(slot, row).ToList().IndexOf(key.Id);
        WidgetSlotOps.Remove(slot, key.Id);
        Redraw([slotId], null, null);
        // Focus goes to the chip that took its place; without one, to the same indicator in the palette.
        if (!cards[slotId].FocusNear(row, position)) FocusPalette(key.Id);
    }

    // Moves by keyboard or menu. index counts the target row without the item, as WidgetSlotOps.Move expects.
    private void MoveTo(ChipKey key, string toSlotId, int row, int index)
    {
        Dropped(key, toSlotId, row, index);
    }

    private void Redraw(IReadOnlyCollection<string> slotIds, string? focusSlot, string? focusId)
    {
        foreach (string id in slotIds) { cards[id].Refresh(); previews[id].Update(); }
        RefreshPalette();
        if (focusSlot is not null && focusId is not null && !cards[focusSlot].FocusChip(focusId)) FocusPalette(focusId);
    }

    private void FocusPalette(string id)
    {
        foreach (var chip in paletteChips.Children.OfType<Border>())
            if (chip.Tag is ChipKey { SlotId: null } key && key.Id == id)
            { chip.Dispatcher.BeginInvoke(DispatcherPriority.Loaded, (Action)(() => System.Windows.Input.Keyboard.Focus(chip))); return; }
    }

    private ContextMenu? BuildMenu(ChipKey key)
    {
        var menu = new ContextMenu();
        if (key.SlotId is { } slotId && WidgetSlotOps.Find(Slots, slotId) is { } slot && slot.Items.FirstOrDefault(x => x.Id == key.Id) is { } item)
        {
            var ids = WidgetSlotOps.RowIds(slot, item.Row).ToList();
            int position = ids.IndexOf(key.Id);
            if (position > 0) menu.Items.Add(Entry("← Mover antes", () => MoveTo(key, slotId, item.Row, position - 1)));
            if (position < ids.Count - 1) menu.Items.Add(Entry("→ Mover depois", () => MoveTo(key, slotId, item.Row, position + 1)));
            var move = new MenuItem { Header = "Mover para…" };
            foreach (var target in Slots)
                for (int row = 0; row < target.Rows; row++)
                {
                    if ((target.Id == slotId && row == item.Row) || (target.Id != slotId && WidgetSlotOps.Contains(target, key.Id))) continue;
                    string targetId = target.Id; int targetRow = row;
                    move.Items.Add(Entry($"{SlotTitle(target)} · linha {row + 1}", () => MoveTo(key, targetId, targetRow, WidgetSlotOps.RowIds(target, targetRow).Count(x => x != key.Id))));
                }
            if (move.Items.Count > 0) menu.Items.Add(move);
            menu.Items.Add(new Separator());
            menu.Items.Add(Entry("Tirar do slot", () => RemoveItem(key)));
        }
        else if (key.SlotId is null)
        {
            var add = new MenuItem { Header = "Adicionar a…" };
            foreach (var target in Slots.Where(s => !WidgetSlotOps.Contains(s, key.Id)))
                for (int row = 0; row < target.Rows; row++)
                {
                    string targetId = target.Id; int targetRow = row;
                    add.Items.Add(Entry($"{SlotTitle(target)} · linha {row + 1}", () => MoveTo(key, targetId, targetRow, WidgetSlotOps.RowIds(target, targetRow).Count)));
                }
            if (add.Items.Count > 0) menu.Items.Add(add);
            foreach (var holder in Slots.Where(s => WidgetSlotOps.Contains(s, key.Id)))
            {
                string holderId = holder.Id;
                menu.Items.Add(Entry($"Tirar do {SlotTitle(holder)}", () => RemoveItem(new ChipKey(key.Id, holderId))));
            }
        }
        return menu.Items.Count == 0 ? null : menu;
    }
    private static MenuItem Entry(string header, Action click)
    {
        var item = new MenuItem { Header = header };
        item.Click += (_, _) => click();
        return item;
    }

    // ---- slot card callbacks --------------------------------------------------------------------------------------------
    public DateTimeOffset? LastRead(string slotId) => context.SlotLastRead(slotId);

    public void Changed(string slotId, bool palette)
    {
        if (previews.TryGetValue(slotId, out var line)) line.Update();
        if (palette) RefreshPalette();
    }

    public void Hover(string slotId, bool on)
    {
        if (previews.TryGetValue(slotId, out var line)) line.Highlight(on);
        if (cards.TryGetValue(slotId, out var card)) card.Highlight(on);
    }

    // Marks the slot for 5 s of drawing. The frame carries it as data and is published now; the widget reads every 3 s, so the deadline allows one more cycle.
    public void Identify(string slotId)
    {
        if (WidgetSlotOps.Find(Slots, slotId) is not { } slot) return;
        if (!slot.Enabled) { Notice($"O Slot {slotId} está desligado. Ligue-o para identificar o widget."); return; }
        if (!Preferences.Displays.WidgetEnabled) { Notice("Widgets estão desligados. Ligue “Widgets ligados” para identificar o slot."); return; }
        slot.HighlightUntil = DateTimeOffset.UtcNow.AddSeconds(HighlightSeconds + ReadCycleSeconds);
        context.PublishFrames();
        Notice(cards[slotId].IsBeingRead ? $"Slot {slotId} destacado no widget por 5 s."
            : $"Nenhum widget está lendo o Slot {slotId}. Adicione “NexoBar · Slot {slotId}” no WidBar.");
    }

    // ---- presets --------------------------------------------------------------------------------------------------------
    private void ApplyPreset()
    {
        if (presets.SelectedItem is not ComboBoxItem { Tag: string tag } || tag.Length == 0) return;
        var previous = WidgetSlotOps.ApplyPreset(Preferences.Displays, tag, Preferences.EnabledIds());
        Rebuild();
        Notice("Modelo aplicado aos 3 slots.", () =>
        {
            Preferences.Displays.WidgetSlots = WidgetSlotOps.Normalize(previous);
            Rebuild();
            Notice("Modelo desfeito.");
        });
        presets.SelectedIndex = 0;
        // The notice is the last thing in tab order; the focus goes straight to Desfazer.
        notice.Dispatcher.BeginInvoke(DispatcherPriority.Loaded, (Action)(() => { if (undo.IsVisible) System.Windows.Input.Keyboard.Focus(undo); }));
    }
    // The slot objects were replaced: the cards, the preview lines and the palette counts start again from the model.
    private void Rebuild()
    {
        BuildCards(); RefreshPalette(); RefreshStatus();
    }

    // ---- notice (the toast of the mockup, inline) -----------------------------------------------------------------------
    private void Notice(string text, Action? undoClick = null)
    {
        noticeText.Text = text;
        undoAction = undoClick;
        undo.Visibility = undoClick is null ? Visibility.Collapsed : Visibility.Visible;
        SetNoticeColors();
        notice.Visibility = Visibility.Visible;
        RestartNoticeTimer();
        // WPF raises nothing by itself when a live region changes text: the screen reader needs the event.
        notice.Dispatcher.BeginInvoke(DispatcherPriority.Loaded, (Action)(() =>
            (UIElementAutomationPeer.FromElement(noticeText) ?? UIElementAutomationPeer.CreatePeerForElement(noticeText))?.RaiseAutomationEvent(AutomationEvents.LiveRegionChanged)));
    }
    private void RestartNoticeTimer() { if (notice.Visibility != Visibility.Visible) return; noticeTimer.Stop(); noticeTimer.Start(); }
    private void HideNotice()
    {
        noticeTimer.Stop();
        bool hadFocus = notice.IsKeyboardFocusWithin;
        notice.Visibility = Visibility.Collapsed; undoAction = null;
        if (hadFocus) System.Windows.Input.Keyboard.Focus(presets); // a hidden control would drop the focus
    }
    private void SetNoticeColors()
    {
        notice.Background = new SolidColorBrush(Color.FromRgb(0x2F, 0x2F, 0x2F));
        notice.BorderBrush = SettingsTheme.Accent;
    }

    private void RefreshStatus()
    {
        if (!Content.IsVisible) return;
        foreach (var card in cards.Values) card.RefreshStatus();
    }
    private void UpdatePreviews() { foreach (var line in previews.Values) line.Update(); }
}
