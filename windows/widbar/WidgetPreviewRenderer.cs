using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Markup;
using Microsoft.UI.Xaml.Media;
using NexoBar.Core;
using Windows.Foundation;

namespace NexoBar.Widget;

// References point only into the tree created here, never into the host's visual tree.
internal sealed class WidgetPreviewRenderer
{
    internal const double IconHeight = 16, LineHeight = 12, FontSize = 11;
    // Target carries the tooltip and automation data: the click button when the cell is interactive, else the cell itself.
    private sealed record Block(DisplayIndicator Item, Grid Cell, FrameworkElement Target, StackPanel Values, TextBlock[] Texts, TextBlock? Name);
    // Bare template: the button keeps the cell's look in every visual state (no pointer-over or pressed colors).
    private static readonly Lazy<ControlTemplate> BareTemplate = new(() => (ControlTemplate)XamlReader.Load(
        "<ControlTemplate xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" TargetType=\"Button\">" +
        "<ContentPresenter Background=\"{TemplateBinding Background}\" Padding=\"{TemplateBinding Padding}\" " +
        "HorizontalContentAlignment=\"{TemplateBinding HorizontalContentAlignment}\" VerticalContentAlignment=\"{TemplateBinding VerticalContentAlignment}\"/></ControlTemplate>"));
    private string slotId = "1";
    private readonly List<Block> blocks = [];
    private readonly List<Grid> rows = [];
    internal IReadOnlyList<IReadOnlyList<int>> LineCounts { get; private set; } = [];
    internal double RowGap { get; private set; }
    internal double RequiredHeight => PreviewLayoutMeasurement.Required(LineCounts, IconHeight, LineHeight, 0, 0, RowGap);
    private int openMenus, pressedCells;
    // An open context menu is anchored to its button; rebuilding the cells would close it (A5b: menu gone after 1-2.4 s).
    // A pressed cell is the same: replaced between press and release, its Click never fires (host test 15/12/2026: app closed,
    // the preview turned "indisponível" 6 ms after the press, capture lost, no Click).
    // The hold ends after 2 s even without release, so a lost release never freezes old readings in the preview.
    private long pressedAt;
    internal bool MenuOpen => openMenus > 0 || (pressedCells > 0 && Environment.TickCount64 - pressedAt < 2000);
    internal event Action? MenuClosed;
    internal bool HasBlocks => blocks.Count > 0;
    internal void Clear()
    {
        blocks.Clear(); rows.Clear(); LineCounts = [];
    }
    // Same cells (ids, labels, order, line counts): new readings go into the existing elements, so buttons and menus survive.
    internal bool Refresh(IReadOnlyList<WidgetCell<DisplayIndicator>> cells, WidgetInstanceSettings instance, DisplaySnapshot options, DateTimeOffset now)
    {
        if (cells.Count != blocks.Count) return false;
        for (int i = 0; i < cells.Count; i++)
            if (cells[i].Item.Id != blocks[i].Item.Id || cells[i].Item.Label != blocks[i].Item.Label ||
                Lines(cells[i].Item, instance, options, now).Count != blocks[i].Texts.Length) return false;
        for (int i = 0; i < cells.Count; i++) blocks[i] = blocks[i] with { Item = cells[i].Item };
        UpdateText(instance, options, now);
        return true;
    }
    internal void Build(Grid root, IReadOnlyList<WidgetCell<DisplayIndicator>> cells, WidgetInstanceSettings instance,
        DisplaySnapshot options, DateTimeOffset now, Action<AppCommand>? activate = null, string slot = "1", bool demonstration = false, string? highlight = null)
    {
        Clear();
        slotId = slot;
        bool showNames = instance.ShowNamesFor(options.WidgetOptions.ShowNames);
        root.Children.Clear(); root.RowDefinitions.Clear(); root.ColumnDefinitions.Clear();
        RowGap = Math.Clamp(options.WidgetOptions.RowGap, 0, 12);
        List<IReadOnlyList<int>> counts = [];
        // Star rows split the host's spare height, centering the block vertically in the taskbar.
        root.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        foreach (var group in cells.GroupBy(cell => cell.Row))
        {
            if (rows.Count > 0) root.RowDefinitions.Add(new RowDefinition { Height = new GridLength(RowGap) });
            // Content-sized columns packed by the chosen alignment: equal shares truncated long values (RAM) while short ones left gaps.
            var row = new Grid { VerticalAlignment = VerticalAlignment.Center, HorizontalAlignment = options.WidgetOptions.Alignment switch
                { "center" => HorizontalAlignment.Center, "right" => HorizontalAlignment.Right, _ => HorizontalAlignment.Left } };
            List<int> rowCounts = [];
            foreach (var entry in group)
            {
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                var item = entry.Item;
                var lines = Lines(item, instance, options, now);
                var values = new StackPanel { Orientation = Orientation.Vertical, Spacing = 0,
                    Margin = new Thickness(4, 0, 0, 0), VerticalAlignment = VerticalAlignment.Center };
                // Stacked quotas: the name gets its own column, centered beside the session (top) and weekly (bottom) lines.
                bool stacked = lines.Count > 1 && showNames;
                var texts = lines.Select((line, i) => new TextBlock { Text = Prefix(line, i, item, showNames, stacked), FontSize = FontSize,
                    LineHeight = LineHeight, LineStackingStrategy = LineStackingStrategy.BlockLineHeight,
                    TextTrimming = TextTrimming.CharacterEllipsis, VerticalAlignment = VerticalAlignment.Center }).ToArray();
                foreach (var text in texts) values.Children.Add(text);
                var cell = new Grid { VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 7, 0),
                    Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent) };
                cell.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto }); cell.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto }); cell.ColumnDefinitions.Add(new ColumnDefinition());
                var icon = IndicatorIcon.Create(item.Id, texts[0]);
                if (icon is FrameworkElement element) element.VerticalAlignment = VerticalAlignment.Center;
                TextBlock? name = stacked ? new TextBlock { Text = item.Label, FontSize = FontSize, Margin = new Thickness(4, 0, 2, 0),
                    VerticalAlignment = VerticalAlignment.Center, TextTrimming = TextTrimming.CharacterEllipsis } : null;
                cell.Children.Add(icon); if (name is not null) { Grid.SetColumn(name, 1); cell.Children.Add(name); }
                Grid.SetColumn(values, 2); cell.Children.Add(values);
                FrameworkElement target = cell, placed = cell;
                if (activate is not null)
                {
                    // The cell margin moves to the button, so the 1:1 layout and the measured height do not change.
                    var margin = cell.Margin; cell.Margin = new Thickness(0);
                    var button = CreateButton(cell, margin, item, slot, activate, MenuOpened, MenuDismissed);
                    target = button; placed = button;
                }
                SetDescription(target, item, options, now, demonstration);
                Grid.SetColumn(placed, entry.Column); row.Children.Add(placed);
                blocks.Add(new(item, cell, target, values, texts, name)); rowCounts.Add(texts.Length);
            }
            root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            Grid.SetRow(row, root.RowDefinitions.Count - 1); root.Children.Add(row); rows.Add(row); counts.Add(rowCounts);
        }
        root.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        LineCounts = counts;
        if (highlight is not null) AddHighlight(root, highlight);
    }
    private void MenuOpened() => openMenus++;
    private void MenuDismissed()
    {
        openMenus = Math.Max(0, openMenus - 1);
        if (!MenuOpen) MenuClosed?.Invoke();
    }
    private void CellPressed() { pressedCells++; pressedAt = Environment.TickCount64; }
    // The held rebuild runs after the current input event, so the button's Click is raised before the cells are replaced.
    private void CellReleased()
    {
        pressedCells = Math.Max(0, pressedCells - 1);
        if (MenuOpen) return;
        var queue = Microsoft.UI.Dispatching.DispatcherQueue.GetForCurrentThread();
        if (queue is null || !queue.TryEnqueue(() => { if (!MenuOpen) MenuClosed?.Invoke(); })) MenuClosed?.Invoke();
    }
    private Button CreateButton(Grid cell, Thickness margin, DisplayIndicator item, string slot, Action<AppCommand> activate,
        Action opened, Action closed)
    {
        var button = new Button { Content = cell, Template = BareTemplate.Value, Padding = new Thickness(0), BorderThickness = new Thickness(0),
            Margin = margin, MinWidth = 0, MinHeight = 0, UseSystemFocusVisuals = true, Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent),
            HorizontalAlignment = HorizontalAlignment.Stretch, VerticalAlignment = VerticalAlignment.Center,
            HorizontalContentAlignment = HorizontalAlignment.Stretch, VerticalContentAlignment = VerticalAlignment.Center };
        button.Click += (_, _) => { ActivationLog.Write("célula: Click"); activate(new AppCommand(AppCommand.Settings, "widgets", slot, item.Id)); };
        // A left press holds the rebuild until release or capture loss, so the button that got the press also gets the Click.
        bool pressed = false;
        long pressTick = 0;
        InputTrace.Attach(button, "célula", leftOnly: true, detail: e =>
        {
            var point = e.GetCurrentPoint(button);
            var position = point.Position;
            bool inside = position.X >= 0 && position.Y >= 0 && position.X <= button.ActualWidth && position.Y <= button.ActualHeight;
            // The press line itself carries no interval: pressTick still holds the previous press there.
            bool afterPress = pressTick != 0 && !point.Properties.IsLeftButtonPressed;
            return "IsPressed=" + button.IsPressed + ", sobre=" + button.IsPointerOver + ", dentro=" + inside +
                ", na árvore=" + (button.XamlRoot is not null) + (afterPress ? ", " + (Environment.TickCount64 - pressTick) + " ms do press" : "");
        });
        void Release() { if (!pressed) return; pressed = false; CellReleased(); }
        button.AddHandler(UIElement.PointerPressedEvent, new Microsoft.UI.Xaml.Input.PointerEventHandler((_, e) =>
        {
            if (pressed || !e.GetCurrentPoint(button).Properties.IsLeftButtonPressed) return;
            pressed = true; pressTick = Environment.TickCount64; CellPressed();
        }), true);
        button.AddHandler(UIElement.PointerReleasedEvent, new Microsoft.UI.Xaml.Input.PointerEventHandler((_, _) => Release()), true);
        button.AddHandler(UIElement.PointerCaptureLostEvent, new Microsoft.UI.Xaml.Input.PointerEventHandler((_, _) => Release()), true);
        button.AddHandler(UIElement.PointerCanceledEvent, new Microsoft.UI.Xaml.Input.PointerEventHandler((_, _) => Release()), true);
        // Logged only while pressed: a cell replaced between press and release explains a lost Click; every rebuild would be noise.
        button.Unloaded += (_, _) => { if (pressed) ActivationLog.Write("célula: Unloaded com o botão pressionado"); Release(); };
        // A new menu for every opening: a MenuFlyout shown again ignored mouse clicks on its items (host test 15/12/2026:
        // first opening of each menu 4 of 4, reopenings 0 of 6; press and release reached the item, Click did not).
        MenuFlyout? menu = null;
        long? openingSince = null;
        MenuFlyout NewMenu()
        {
            var created = new MenuFlyout();
            void Add(string text, string tag, AppCommand command)
            {
                var entry = new MenuFlyoutItem { Text = text };
                InputTrace.Attach(entry, "menu " + tag);
                var rescue = new ClickRescue(entry, "menu " + tag, () => { created.Hide(); activate(command); });
                entry.Click += (_, _) => { if (!rescue.TakeClick()) return; ActivationLog.Write("menu " + tag + ": Click"); activate(command); };
                created.Items.Add(entry);
            }
            Add("Detalhe de " + item.Label, "detalhe", new AppCommand(AppCommand.Detail, null, null, item.Id));
            Add("Personalizar este slot…", "personalizar", new AppCommand(AppCommand.Settings, "widgets", slot));
            Add("Abrir o NexoBar", "abrir", new AppCommand(AppCommand.Settings));
            // Only an instance that raised Opened releases the open count, so a menu closed before it opened cannot zero it.
            bool counted = false;
            // The cell tooltip would open over the menu (host test 15/12/2026: 4 of 8 menus had it); it returns on the next update.
            created.Opened += (_, _) =>
            {
                if (menu == created) openingSince = null;
                counted = true;
                ActivationLog.Write("menu: aberto (primeiro plano " + ClickRescue.Foreground() + ")"); opened(); ToolTipService.SetToolTip(button, null);
            };
            created.Closed += (_, _) =>
            {
                if (menu == created) openingSince = null;
                ActivationLog.Write("menu: fechado");
                if (counted) { counted = false; closed(); }
            };
            return created;
        }
        // Between ShowAt and Opened, IsOpen is still false. A second request in that gap (ContextRequested after the press,
        // host test 15/12/2026: 3 of 8 openings logged "fechado" before "aberto") would replace the menu that is opening.
        // The gap ends after 1 s even without Opened, so a menu that never opened does not block the next one.
        bool IsOpen() => menu?.IsOpen == true || (openingSince is { } since && Environment.TickCount64 - since < 1000);
        void Show(Point? position)
        {
            menu = NewMenu();
            openingSince = Environment.TickCount64;
            if (position is { } point) menu.ShowAt(button, new Microsoft.UI.Xaml.Controls.Primitives.FlyoutShowOptions { Position = point });
            else menu.ShowAt(button);
        }
        // No ContextFlyout: WinUI would open it again on RightTapped. The keyboard (Shift+F10, menu key) comes through ContextRequested.
        button.ContextRequested += (_, e) =>
        {
            e.Handled = true;
            ActivationLog.Write("menu: ContextRequested, menu " + (IsOpen() ? "já aberto" : "novo"));
            if (IsOpen()) return;
            Show(e.TryGetPosition(button, out var point) ? point : null);
        };
        // The right button is consumed on press and release and the menu opens from the press; an unhandled right click
        // would reach the host window as WM_CONTEXTMENU (see ContextMenuGuard).
        button.AddHandler(UIElement.PointerPressedEvent, new Microsoft.UI.Xaml.Input.PointerEventHandler((_, e) =>
        {
            if (!e.GetCurrentPoint(button).Properties.IsRightButtonPressed) return;
            e.Handled = true;
            ActivationLog.Write("menu: botão direito pressionado, menu " + (IsOpen() ? "já aberto" : "novo"));
            if (!IsOpen()) Show(e.GetCurrentPoint(button).Position);
        }), true);
        button.AddHandler(UIElement.PointerReleasedEvent, new Microsoft.UI.Xaml.Input.PointerEventHandler((_, e) =>
        {
            if (e.GetCurrentPoint(button).Properties.PointerUpdateKind == Microsoft.UI.Input.PointerUpdateKind.RightButtonReleased) e.Handled = true;
        }), true);
        button.RightTapped += (_, e) => e.Handled = true;
        return button;
    }
    // Overlay only: it adds no row or border to the preview, so the measured height is unchanged.
    private static void AddHighlight(Grid root, string label)
    {
        Windows.UI.Color color;
        try { color = new Windows.UI.ViewManagement.UISettings().GetColorValue(Windows.UI.ViewManagement.UIColorType.Accent); }
        catch (Exception) { color = Microsoft.UI.Colors.DodgerBlue; }
        var brush = new SolidColorBrush(color);
        int span = Math.Max(root.RowDefinitions.Count, 1);
        var frame = new Border { BorderBrush = brush, BorderThickness = new Thickness(2), CornerRadius = new CornerRadius(4), IsHitTestVisible = false };
        var tag = new Border { Background = brush, Padding = new Thickness(4, 0, 4, 0), HorizontalAlignment = HorizontalAlignment.Right,
            VerticalAlignment = VerticalAlignment.Top, IsHitTestVisible = false,
            Child = new TextBlock { Text = label, FontSize = 9, Foreground = new SolidColorBrush(Microsoft.UI.Colors.White), TextTrimming = TextTrimming.CharacterEllipsis } };
        foreach (var element in new FrameworkElement[] { frame, tag })
        {
            Grid.SetRow(element, 0); Grid.SetRowSpan(element, span); Canvas.SetZIndex(element, 10); root.Children.Add(element);
        }
    }
    internal void UpdateText(WidgetInstanceSettings instance, DisplaySnapshot options, DateTimeOffset now)
    {
        bool showNames = instance.ShowNamesFor(options.WidgetOptions.ShowNames);
        foreach (var block in blocks)
        {
            var lines = Lines(block.Item, instance, options, now);
            for (int i = 0; i < block.Texts.Length && i < lines.Count; i++)
            {
                string value = Prefix(lines[i], i, block.Item, showNames, block.Name is not null);
                if (block.Texts[i].Text != value) block.Texts[i].Text = value;
            }
            if (block.Name is not null && block.Name.Text != block.Item.Label) block.Name.Text = block.Item.Label;
            SetDescription(block.Target, block.Item, options, now, false);
        }
    }
    internal (double Top, double Bottom, bool Compressed) Bounds(Grid root)
    {
        double top = double.PositiveInfinity, bottom = double.NegativeInfinity;
        bool compressed = false;
        foreach (var row in rows)
        {
            Rect bounds = row.TransformToVisual(root).TransformBounds(new Rect(0, 0, row.ActualWidth, row.ActualHeight));
            top = Math.Min(top, bounds.Top); bottom = Math.Max(bottom, bounds.Bottom);
        }
        foreach (var block in blocks)
        {
            Rect cellBounds = block.Cell.TransformToVisual(root).TransformBounds(new Rect(0, 0, block.Cell.ActualWidth, block.Cell.ActualHeight));
            top = Math.Min(top, cellBounds.Top); bottom = Math.Max(bottom, cellBounds.Bottom);
            Rect bounds = block.Values.TransformToVisual(root).TransformBounds(new Rect(0, 0, block.Values.ActualWidth, block.Values.ActualHeight));
            top = Math.Min(top, bounds.Top); bottom = Math.Max(bottom, bounds.Bottom);
            compressed |= block.Cell.ActualHeight + .5 < Math.Max(IconHeight, block.Texts.Length * LineHeight) ||
                block.Values.ActualHeight + .5 < block.Texts.Length * LineHeight ||
                block.Texts.Any(text => text.ActualHeight + .5 < LineHeight);
            foreach (var text in block.Texts)
            {
                Rect textBounds = text.TransformToVisual(root).TransformBounds(new Rect(0, 0, text.ActualWidth, text.ActualHeight));
                top = Math.Min(top, textBounds.Top); bottom = Math.Max(bottom, textBounds.Bottom);
            }
        }
        return (rows.Count == 0 ? 0 : top, rows.Count == 0 ? 0 : bottom, compressed);
    }
    private static string Prefix(string line, int index, DisplayIndicator item, bool showNames, bool separateName) =>
        (index == 0 && showNames && !separateName ? item.Label + Presentation.Separator : "") + line;
    private static IReadOnlyList<string> Lines(DisplayIndicator item, WidgetInstanceSettings instance, DisplaySnapshot options, DateTimeOffset now)
    {
        if (item.Reading.Unavailable is not null) return [ProviderSetup.UnavailableText(item.Id)];
        return item.Reading.Windows is not null ? instance.PreviewQuotaLines(item.Reading, now,
            options.DetailedCountdown, options.StackedQuotas, options.ShowQuotaReset) :
            Presentation.MetricLines(item.Reading, new(item.Id, item.Label, true, item.ShowTemperature, item.ShowFreeSpace, item.ShowRates),
                new() { MemoryNominal = options.MemoryNominal, GpuMemory = options.GpuMemory });
    }
    private void SetDescription(FrameworkElement cell, DisplayIndicator item, DisplaySnapshot options, DateTimeOffset now, bool demo)
    {
        var lines = item.Reading.Windows is not null ? Presentation.QuotaDisplayLines(item.Reading, now, true,
            true, options.ShowQuotaReset, options.DetailedCountdown) :
            Presentation.MetricLines(item.Reading, new(item.Id, item.Label, true, item.ShowTemperature, item.ShowFreeSpace, item.ShowRates), new() { MemoryNominal = options.MemoryNominal, GpuMemory = options.GpuMemory });
        string label = item.Label;
        if (item.Id.StartsWith("gpu:", StringComparison.Ordinal) && GpuBrand.Wordmark(item.Reading.Vendor) is { } brand) label += " · " + brand;
        string description = label + " · " + string.Join(" | ", lines) + (demo ? " · demonstrativo" : "");
        if (openMenus == 0 && ToolTipService.GetToolTip(cell) as string != description) ToolTipService.SetToolTip(cell, description);
        var automation = Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(cell);
        if (cell is Button)
        {
            string name = AppActivation.CellName(slotId, item.Label);
            if (automation != name) Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(cell, name);
            if (Microsoft.UI.Xaml.Automation.AutomationProperties.GetHelpText(cell) != description)
                Microsoft.UI.Xaml.Automation.AutomationProperties.SetHelpText(cell, description);
        }
        else if (automation != description) Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(cell, description);
    }
}
