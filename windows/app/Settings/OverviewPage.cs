using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Threading;
using NexoBar.Core;
using Button = System.Windows.Controls.Button;
using Orientation = System.Windows.Controls.Orientation;

namespace NexoBar.Windows;

// "Visão geral": the three presentation switches, a summary of the three slots and the warnings. No e-mail or path is shown here.
internal sealed class OverviewPage : ISettingsPage
{
    private readonly SettingsContext context;
    private readonly ScrollViewer scroll;
    private readonly UniformGrid slotsBox = new() { Columns = 3, Margin = new Thickness(0, 0, -8, 0) };
    private readonly TextBlock widgetsOffNote = SettingsControls.Note("O interruptor \"Widgets do WidBar\" está desligado: nenhum slot aparece na barra enquanto ele ficar assim.", warn: true);
    private readonly TextBlock attentionHeader = SettingsControls.Section("Atenção");
    private readonly StackPanel warnings = new();
    private readonly Dictionary<string, Border> readPills = [];
    private readonly DispatcherTimer timer;
    private ToggleButton? bar, tray, widgets;
    private DisplayOptions Displays => context.Preferences.Displays;

    public FrameworkElement Content => scroll;

    public OverviewPage(SettingsContext context)
    {
        this.context = context;
        context.Preferences.EnsureWidgetSlots();
        timer = new DispatcherTimer(TimeSpan.FromSeconds(2), DispatcherPriority.Background, (_, _) => RefreshReads(), context.Owner.Dispatcher);
        timer.Stop();
        context.Owner.Closed += (_, _) => timer.Stop();

        var page = new StackPanel { Margin = new Thickness(28, 22, 28, 18) };
        SettingsControls.PageTitle("Visão geral",
            "Os três modos podem coexistir. O ícone NexoBar de recuperação permanece na bandeja para personalizar ou sair, inclusive com os três modos desligados.", page);
        page.Children.Add(SettingsControls.Section("Apresentação"));
        bar = SettingsControls.Switch(Displays.BarEnabled, v => Displays.BarEnabled = v, "Faixa fixa junto à taskbar");
        tray = SettingsControls.Switch(Displays.TrayEnabled, v => Displays.TrayEnabled = v, "Indicadores dinâmicos na bandeja");
        widgets = SettingsControls.Switch(Displays.WidgetEnabled, v => { Displays.WidgetEnabled = v; RefreshReads(); }, "Widgets do WidBar");
        page.Children.Add(SettingsControls.Row("Faixa fixa junto à taskbar", "Opções da faixa em \"Faixa e bandeja\".", bar, ""));
        page.Children.Add(SettingsControls.Row("Indicadores dinâmicos na bandeja", null, tray, ""));
        var edit = new Button { Content = "Editar slots", Padding = new Thickness(12, 4, 12, 4) };
        edit.Click += (_, _) => context.Navigate("widgets");
        var widgetControl = new StackPanel { Orientation = Orientation.Horizontal };
        widgetControl.Children.Add(edit);
        widgets.Margin = new Thickness(14, 0, 0, 0); widgets.VerticalAlignment = VerticalAlignment.Center;
        widgetControl.Children.Add(widgets);
        page.Children.Add(SettingsControls.Row("Widgets do WidBar", "Os três slots mostram os indicadores que você escolher.", widgetControl, ""));
        page.Children.Add(SettingsControls.Section("Slots do WidBar"));
        page.Children.Add(widgetsOffNote);
        page.Children.Add(slotsBox);
        page.Children.Add(attentionHeader);
        page.Children.Add(warnings);
        scroll = new ScrollViewer { Content = page, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled };
    }

    // Other pages edit the same switches and the slots; the page is cached, so everything is read again.
    public void OnShown()
    {
        SetSwitch(bar, Displays.BarEnabled); SetSwitch(tray, Displays.TrayEnabled); SetSwitch(widgets, Displays.WidgetEnabled);
        BuildSlots(); BuildWarnings(); RefreshReads();
        if (!timer.IsEnabled) timer.Start();
    }

    private static void SetSwitch(ToggleButton? toggle, bool value) { if (toggle is not null && toggle.IsChecked != value) toggle.IsChecked = value; }

    private void BuildSlots()
    {
        slotsBox.Children.Clear(); readPills.Clear();
        var enabledIds = context.Preferences.EnabledIds();
        var slots = Displays.WidgetSlots ?? [];
        foreach (var slot in slots)
        {
            int count = slot.Items.Count, on = slot.Items.Count(x => enabledIds.Contains(x.Id));
            var text = new StackPanel();
            text.Children.Add(new TextBlock { Text = $"Slot {slot.Id} · {slot.Name}", FontWeight = FontWeights.SemiBold, TextTrimming = TextTrimming.CharacterEllipsis });
            // One state pill (what the widget does with the slot) and plain facts, so the card never says "ligado" and "desligado" together.
            var pills = new WrapPanel { Margin = new Thickness(0, 8, 0, 0) };
            var state = new Border();
            readPills[slot.Id] = state; pills.Children.Add(state);
            pills.Children.Add(SettingsControls.Pill($"{count} de {WidgetLimits.MaxItemsPerSlot} indicadores" + (on < count ? $" ({on} ligados)" : "")));
            pills.Children.Add(SettingsControls.Pill($"{slot.Rows} {(slot.Rows == 1 ? "linha" : "linhas")}"));
            pills.Children.Add(SettingsControls.Pill($"{WidgetSlotOps.EffectiveWidth(slot, enabledIds)} px" + (slot.Width is null ? " · automática" : "")));
            text.Children.Add(pills);
            text.Children.Add(new TextBlock { Text = "Item no WidBar: NexoBar · Slot " + slot.Id, FontSize = 11, Foreground = SettingsTheme.Muted, Margin = new Thickness(0, 2, 0, 0) });
            var open = new Button { Content = "Editar", Padding = new Thickness(12, 3, 12, 3), HorizontalAlignment = HorizontalAlignment.Left, Margin = new Thickness(0, 10, 0, 0) };
            open.Click += (_, _) => context.Navigate("widgets");
            System.Windows.Automation.AutomationProperties.SetName(open, $"Editar o Slot {slot.Id}");
            text.Children.Add(open);
            var card = SettingsControls.Card(text, new Thickness(14, 12, 14, 12));
            card.Margin = new Thickness(0, 0, 8, 8);
            if (!slot.Enabled) card.Opacity = .65;
            slotsBox.Children.Add(card);
        }
        if (slots.Count == 0) slotsBox.Children.Add(SettingsControls.Note("Nenhum slot configurado."));
    }

    private void RefreshReads()
    {
        widgetsOffNote.Visibility = Displays.WidgetEnabled ? Visibility.Collapsed : Visibility.Visible;
        foreach (var (id, holder) in readPills)
        {
            var slot = Displays.WidgetSlots?.FirstOrDefault(s => s.Id == id);
            bool slotOn = slot?.Enabled ?? true;
            var last = context.SlotLastRead(id);
            string text = SlotReadStatus.Text(Displays.WidgetEnabled, slotOn, last);
            string? tone = !Displays.WidgetEnabled ? "warn" : slotOn && SlotReadStatus.IsFresh(last) ? "ok" : null;
            if (tone == "ok") text = "No WidBar · " + text;
            holder.Child = SettingsControls.Pill(text, tone);
        }
    }

    private void BuildWarnings()
    {
        warnings.Children.Clear();
        bool claudeOn = context.Preferences.Indicators.Any(p => ClaudeSources.IsClaudeId(p.Id) && p.Enabled);
        if (CLIWorkingDirectories.Validate(context.Preferences.ClaudeWorkingDirectory, claudeOn, "Claude") is not null)
            warnings.Children.Add(Warning("Claude: escolha a pasta de trabalho, já confiável no Claude Code, em ", "Contas de IA", true, null));
        if (CLIWorkingDirectories.Validate(context.Preferences.CodexWorkingDirectory, false, "Codex") is not null)
            warnings.Children.Add(Warning("Codex: a pasta de trabalho informada não existe. Corrija em ", "Contas de IA", true, null));
        if (Displays.WidgetMigratedAt is { } at)
            warnings.Children.Add(Warning($"Perfil migrado para slots em {at.LocalDateTime:dd/MM/yyyy}: a rotação foi desligada e o layout anterior virou o Slot 1. Os slots 2 e 3 receberam Hardware e IA, como antes.",
                null, false, () => { Displays.WidgetMigratedAt = null; BuildWarnings(); }));
        int dropped = Displays.WidgetMigrationDropped;
        if (dropped > 0)
            warnings.Children.Add(Warning(SettingsControls.DroppedText(dropped), null, false, () => { Displays.WidgetMigrationDropped = 0; BuildWarnings(); }));
        attentionHeader.Visibility = warnings.Children.Count == 0 ? Visibility.Collapsed : Visibility.Visible;
    }

    // A message with an optional link at the end (to another page) and an optional Dispensar button. warn: amber border; otherwise the accent one (information).
    private UIElement Warning(string message, string? link, bool warn, Action? dismiss)
    {
        var line = new DockPanel();
        if (dismiss is not null)
        {
            var close = new Button { Content = "Dispensar", Padding = new Thickness(10, 2, 10, 2), VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(12, 0, 0, 0) };
            close.Click += (_, _) => dismiss();
            DockPanel.SetDock(close, Dock.Right); line.Children.Add(close);
        }
        var text = new TextBlock { TextWrapping = TextWrapping.Wrap, VerticalAlignment = VerticalAlignment.Center, };
        if (warn) text.Foreground = SettingsTheme.Warn;
        text.Inlines.Add(new System.Windows.Documents.Run(message));
        if (link is not null)
        {
            var anchor = new System.Windows.Documents.Hyperlink(new System.Windows.Documents.Run(link)) { Foreground = SettingsTheme.Accent };
            anchor.Click += (_, _) => context.Navigate("accounts");
            text.Inlines.Add(anchor); text.Inlines.Add(new System.Windows.Documents.Run("."));
        }
        line.Children.Add(text);
        var card = SettingsControls.Card(line); card.BorderBrush = warn ? SettingsTheme.Warn : SettingsTheme.Accent; card.Margin = new Thickness(0, 0, 0, 8);
        return card;
    }
}
