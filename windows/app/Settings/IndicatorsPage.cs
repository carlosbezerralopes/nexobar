using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using NexoBar.Core;
using Button = System.Windows.Controls.Button;
using CheckBox = System.Windows.Controls.CheckBox;
using Orientation = System.Windows.Controls.Orientation;
using TextBox = System.Windows.Controls.TextBox;

namespace NexoBar.Windows;

// Indicators: on/off, name, per-device details and the order shared by the strip and the tray.
// The order inside a widget slot belongs to the slot, not to this list.
internal sealed class IndicatorsPage : ISettingsPage
{
    private const string DragFormat = "NexoBar.Indicator";
    private readonly SettingsContext context;
    private readonly Preferences preferences;
    private readonly StackPanel list = new();
    private readonly Dictionary<string, TextBlock> slotTexts = [];
    private string snapshot = "";
    private System.Windows.Point dragStart;
    public FrameworkElement Content { get; }

    public IndicatorsPage(SettingsContext context)
    {
        this.context = context; preferences = context.Preferences;
        var root = new StackPanel { Margin = new Thickness(28, 22, 28, 18) };
        SettingsControls.PageTitle("Indicadores", "Ligue, renomeie e escolha os detalhes de cada indicador. Vale para faixa, bandeja e widgets. A ordem desta lista é a da faixa e da bandeja; nos widgets, a ordem é a do slot.", root);
        root.Children.Add(Header());
        root.Children.Add(list);
        root.Children.Add(SettingsControls.Note("GPUs e discos desconectados mantêm nome e ordem e voltam quando forem detectados. Arraste pela alça ⋮⋮ ou use ↑ e ↓ para mudar a ordem."));
        Content = new ScrollViewer { Content = root, VerticalScrollBarVisibility = ScrollBarVisibility.Auto };
        Rebuild();
    }

    // Accounts or devices may have changed on other pages; rebuild only when the list itself changed.
    public void OnShown()
    {
        if (Snapshot() != snapshot) Rebuild(); else RefreshSlotColumn();
    }

    private string Snapshot() => string.Join("\n", preferences.Indicators);

    private int IndexOf(string id) => preferences.Indicators.FindIndex(p => p.Id == id);

    private void Replace(string id, Func<IndicatorPreference, IndicatorPreference> change)
    {
        int index = IndexOf(id);
        if (index >= 0) preferences.Indicators[index] = change(preferences.Indicators[index]);
    }

    private void Rebuild(string? focusId = null, int focusDirection = 0)
    {
        list.Children.Clear(); slotTexts.Clear();
        Button? focus = null;
        foreach (var pref in preferences.Indicators.ToArray())
        {
            var card = Row(pref, out var up, out var down);
            list.Children.Add(card);
            if (pref.Id == focusId) focus = focusDirection < 0 && up.IsEnabled ? up : down.IsEnabled ? down : up;
        }
        snapshot = Snapshot();
        RefreshSlotColumn();
        focus?.Dispatcher.BeginInvoke(() => focus.Focus(), System.Windows.Threading.DispatcherPriority.Background);
    }

    private void RefreshSlotColumn()
    {
        var slots = preferences.Displays.WidgetSlots ?? [];
        foreach (var (id, text) in slotTexts)
        {
            var with = slots.Where(s => WidgetSlotOps.Contains(s, id)).Select(s => s.Id).ToArray();
            text.Text = with.Length == 0 ? "—" : (with.Length == 1 ? "Slot " : "Slots ") + string.Join(", ", with);
        }
    }

    // The same column widths for the header and every row, so names, details and slots line up.
    private static void Columns(Grid grid)
    {
        foreach (var width in new[] { new GridLength(24), new GridLength(52), new GridLength(30), new GridLength(1.1, GridUnitType.Star), new GridLength(38),
            new GridLength(1.6, GridUnitType.Star), new GridLength(92), new GridLength(70) })
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = width });
    }

    private static UIElement Header()
    {
        var grid = new Grid { Margin = new Thickness(13, 0, 13, 4) };
        Columns(grid);
        void Label(string text, int column, int span = 1)
        {
            var block = new TextBlock { Text = text, FontSize = 11, Foreground = SettingsTheme.Muted };
            Grid.SetColumn(block, column); Grid.SetColumnSpan(block, span); grid.Children.Add(block);
        }
        Label("Ligado", 1); Label("Nome", 2, 3); Label("Detalhes", 5); Label("Nos widgets", 6); Label("Ordem", 7);
        return grid;
    }

    private Border Row(IndicatorPreference pref, out Button up, out Button down)
    {
        var grid = new Grid();
        Columns(grid);
        var stack = new StackPanel();
        stack.Children.Add(grid);

        var handle = new TextBlock { Text = "⋮⋮", Foreground = SettingsTheme.Muted, VerticalAlignment = VerticalAlignment.Center, Cursor = System.Windows.Input.Cursors.SizeAll,
            ToolTip = "Arraste para mudar a ordem", Background = System.Windows.Media.Brushes.Transparent };
        handle.PreviewMouseLeftButtonDown += (_, e) => dragStart = e.GetPosition(null);
        handle.PreviewMouseMove += (_, e) =>
        {
            if (e.LeftButton != MouseButtonState.Pressed) return;
            var now = e.GetPosition(null);
            if (Math.Abs(now.X - dragStart.X) < SystemParameters.MinimumHorizontalDragDistance && Math.Abs(now.Y - dragStart.Y) < SystemParameters.MinimumVerticalDragDistance) return;
            DragDrop.DoDragDrop(handle, new System.Windows.DataObject(DragFormat, pref.Id), System.Windows.DragDropEffects.Move);
        };
        grid.Children.Add(handle);

        string name = pref.Label;
        var enabled = SettingsControls.Switch(pref.Enabled, value =>
        {
            Replace(pref.Id, p => p with { Enabled = value });
            grid.Opacity = value ? 1 : .6;
            foreach (var note in stack.Children.OfType<TextBlock>()) note.Visibility = value ? Visibility.Visible : Visibility.Collapsed;
        }, "Mostrar " + name);
        enabled.HorizontalAlignment = HorizontalAlignment.Left;
        Grid.SetColumn(enabled, 1); grid.Children.Add(enabled);

        // The colour disc of the indicator, as in the slot editor.
        var disc = new Border { Width = 18, Height = 18, CornerRadius = new CornerRadius(9), Background = new System.Windows.Media.SolidColorBrush(IndicatorVisuals.ColorOf(pref.Id)),
            HorizontalAlignment = HorizontalAlignment.Left, VerticalAlignment = VerticalAlignment.Center,
            Child = new TextBlock { Text = IndicatorVisuals.Mark(pref.Label), FontSize = 8, FontWeight = FontWeights.Bold, Foreground = System.Windows.Media.Brushes.Black,
                HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center } };
        Grid.SetColumn(disc, 2); grid.Children.Add(disc);

        var label = new TextBox { Text = pref.Label, MaxLength = 64, ToolTip = pref.Id, Margin = new Thickness(0, 0, 8, 0), VerticalAlignment = VerticalAlignment.Center };
        label.TextChanged += (_, _) => Replace(pref.Id, p => p with { Label = Preferences.SafeLabel(label.Text, pref.Id) });
        AutomationProperties.SetName(label, "Nome de " + name);
        Grid.SetColumn(label, 3); grid.Children.Add(label);
        // The hardware's own name (e.g. the GPU model) stays one click away from a short custom label. Rows without one keep the column empty, so the boxes align.
        if (context.OfficialName(pref.Id) is { } official)
        {
            var restore = new Button { Content = "↺", ToolTip = "Usar o nome oficial: " + official, Padding = new Thickness(8, 3, 8, 3), Margin = new Thickness(0, 0, 10, 0), VerticalAlignment = VerticalAlignment.Center };
            restore.Click += (_, _) => label.Text = official;
            AutomationProperties.SetName(restore, "Usar o nome oficial " + official);
            Grid.SetColumn(restore, 4); grid.Children.Add(restore);
        }

        var details = new WrapPanel { VerticalAlignment = VerticalAlignment.Center };
        if (pref.Id == "cpu" || Preferences.IsDevice(pref.Id))
        {
            details.Children.Add(Option("Temperatura", pref.ShowTemperature, v => Replace(pref.Id, p => p with { ShowTemperature = v })));
            if (pref.Id.StartsWith("disk:", StringComparison.Ordinal))
            {
                details.Children.Add(Option("Espaço livre", pref.ShowFreeSpace, v => Replace(pref.Id, p => p with { ShowFreeSpace = v })));
                details.Children.Add(Option("Leitura/escrita", pref.ShowRates, v => Replace(pref.Id, p => p with { ShowRates = v })));
            }
        }
        else if (Preferences.IsProvider(pref.Id))
            details.Children.Add(SettingsControls.Pill("Cotas informadas pelo cliente"));
        Grid.SetColumn(details, 5); grid.Children.Add(details);

        var inSlots = new TextBlock { FontSize = 12, Foreground = SettingsTheme.Muted, VerticalAlignment = VerticalAlignment.Center, ToolTip = "Slots do WidBar que mostram este indicador" };
        slotTexts[pref.Id] = inSlots;
        Grid.SetColumn(inSlots, 6); grid.Children.Add(inSlots);

        var order = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Center };
        up = OrderButton("↑", "Subir " + name, pref.Id, -1);
        down = OrderButton("↓", "Descer " + name, pref.Id, 1);
        order.Children.Add(up); order.Children.Add(down);
        Grid.SetColumn(order, 7); grid.Children.Add(order);

        if (ProviderSetup.Requirement(pref.Id) is { } requirement)
        {
            // Shown while the indicator is on: the data appears only after the person sets up that agent in the terminal.
            // Extra Claude accounts get one short line (the full text sits on the first Claude); Claude and Codex link to the page that holds their folder.
            bool extraClaude = ClaudeSources.IsClaudeId(pref.Id) && pref.Id != ClaudeSources.MainId;
            var note = SettingsControls.Note(extraClaude ? "Conta extra do Claude: o login e a pasta dela ficam em Contas de IA." : requirement);
            note.FontSize = 11; note.Margin = new Thickness(104, 4, 0, 0);
            if (ClaudeSources.IsClaudeId(pref.Id) || pref.Id == "codex")
            {
                var link = new System.Windows.Documents.Hyperlink(new System.Windows.Documents.Run("Abrir Contas de IA")) { Foreground = SettingsTheme.Accent };
                link.Click += (_, _) => context.Navigate("accounts");
                note.Inlines.Add(new System.Windows.Documents.Run(" ")); note.Inlines.Add(link);
            }
            note.Visibility = pref.Enabled ? Visibility.Visible : Visibility.Collapsed;
            stack.Children.Add(note);
        }
        grid.Opacity = pref.Enabled ? 1 : .6;

        var card = SettingsControls.Card(stack, new Thickness(12, 8, 12, 8));
        card.AllowDrop = true;
        card.DragOver += (_, e) =>
        {
            e.Effects = e.Data.GetDataPresent(DragFormat) ? System.Windows.DragDropEffects.Move : System.Windows.DragDropEffects.None; e.Handled = true;
        };
        card.Drop += (_, e) =>
        {
            e.Handled = true;
            if (e.Data.GetData(DragFormat) is not string moving || moving == pref.Id) return;
            MoveTo(moving, pref.Id);
            // Not inside the drag loop: the handle that started it is removed by the rebuild.
            card.Dispatcher.BeginInvoke(() => Rebuild(), System.Windows.Threading.DispatcherPriority.Background);
        };
        return card;
    }

    private ToggleButton Option(string text, bool value, Action<bool> changed) => SettingsControls.OptionPill(text, value, changed, text);

    private Button OrderButton(string text, string name, string id, int direction)
    {
        int index = IndexOf(id), last = preferences.Indicators.Count - 1;
        var button = new Button { Content = text, Padding = new Thickness(9, 3, 9, 3), Margin = new Thickness(2, 0, 2, 0), ToolTip = name,
            IsEnabled = direction < 0 ? index > 0 : index >= 0 && index < last };
        AutomationProperties.SetName(button, name);
        button.Click += (_, _) => { preferences.Move(id, direction); Rebuild(id, direction); };
        return button;
    }

    // Moves one indicator to the place of another using the model's single-step Move.
    private void MoveTo(string id, string targetId)
    {
        int from = IndexOf(id), to = IndexOf(targetId);
        if (from < 0 || to < 0) return;
        int step = Math.Sign(to - from);
        for (int i = from; i != to; i += step) preferences.Move(id, step);
    }
}
