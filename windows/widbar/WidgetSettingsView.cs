using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Data;
using NexoBar.Core;
using WidBar.SDK;

namespace NexoBar.Widget;

// Options of one catalog instance: which slot it shows, its own width and names. Indicators are chosen in the NexoBar app.
internal sealed class WidgetSettingsView : UserControl
{
    internal WidgetSettingsView(IWidgetSettingsContext context, WidgetInstanceSettings settings, WidgetGroup group,
        Func<DisplaySnapshot?> readOptions, Func<string, Task<DisplaySnapshot?>> readSlot,
        Func<string> readMeasurement, Func<AppCommand, Task<string?>> deliver, Func<Action, Action> subscribe)
    {
        string slotChoice = settings.Slot;
        var frames = new Dictionary<string, DisplaySnapshot>();
        var requested = new HashSet<string>();
        string Resolved() => WidgetGroups.ResolveSlot(group, slotChoice);
        // The live frame is the one of the slot this instance polls; any other slot is read once through its own channel.
        DisplaySnapshot? Frame(string id) => WidgetFrames.Accepts(readOptions(), id) ? readOptions() : frames.GetValueOrDefault(id);
        var panel = new StackPanel { Margin = new Thickness(20), Spacing = 12 };
        var title = new TextBlock { FontSize = 20, TextWrapping = TextWrapping.Wrap };
        panel.Children.Add(title);
        // Customizing happens in the NexoBar app. This click only delivers a command: it never saves or touches the draft.
        var customize = new Button { Content = "Personalizar no NexoBar" };
        var customizeResult = new TextBlock { TextWrapping = TextWrapping.Wrap, VerticalAlignment = VerticalAlignment.Center };
        customize.Click += async (_, _) =>
        {
            customize.IsEnabled = false;
            try { customizeResult.Text = await deliver(new AppCommand(AppCommand.Settings, "widgets", Resolved())) ?? ""; }
            catch (Exception) { customizeResult.Text = AppActivation.FallbackText; }
            finally { customize.IsEnabled = true; }
        };
        panel.Children.Add(new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12, Children = { customize, customizeResult } });
        panel.Children.Add(new TextBlock { Text = "Só esta cópia", FontSize = 16, Margin = new Thickness(0, 8, 0, 0) });
        var slotLabel = new TextBlock { Text = "Slot mostrado" };
        var slotBox = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        for (int n = 0; n < 4; n++) slotBox.Items.Add(new ComboBoxItem());
        slotBox.SelectedIndex = slotChoice == WidgetInstanceSettings.AutoSlot ? 0 : int.Parse(slotChoice);
        var inherit = new CheckBox { IsChecked = settings.WidthOverride is null };
        var width = new Slider { Minimum = WidgetLimits.MinWidth, Maximum = WidgetLimits.MaxWidth, StepFrequency = 1,
            Value = settings.EffectiveWidth(null), IsEnabled = settings.WidthOverride is not null };
        var caption = new TextBlock();
        var namesLabel = new TextBlock { Text = "Nomes" };
        var namesBox = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
        for (int n = 0; n < 3; n++) namesBox.Items.Add(new ComboBoxItem());
        namesBox.SelectedIndex = settings.ShowNamesOverride switch { null => 0, true => 1, false => 2 };
        var measurement = new TextBlock { TextWrapping = TextWrapping.Wrap };
        var example = new Border { HorizontalAlignment = HorizontalAlignment.Left, BorderThickness = new Thickness(1), Padding = new Thickness(3) };
        example.SetBinding(Border.BorderBrushProperty, new Binding { Source = caption, Path = new PropertyPath("Foreground"), Mode = BindingMode.OneWay });
        panel.Children.Add(slotLabel); panel.Children.Add(slotBox);
        panel.Children.Add(inherit); panel.Children.Add(caption); panel.Children.Add(width);
        panel.Children.Add(namesLabel); panel.Children.Add(namesBox);
        panel.Children.Add(new TextBlock { Text = "Prévia demonstrativa do slot. O host pode limitar a largura e a altura.", TextWrapping = TextWrapping.Wrap });
        panel.Children.Add(measurement);
        panel.Children.Add(new ScrollViewer { Content = example, HorizontalScrollMode = ScrollMode.Enabled,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Auto, VerticalScrollMode = ScrollMode.Disabled,
            VerticalScrollBarVisibility = ScrollBarVisibility.Disabled });
        bool refreshing = false;
        string? demoShape = null;
        // The closed combo box keeps the text it had when the item was selected, so a changed label reselects its item.
        static void SetLabel(ComboBox box, int index, string text)
        {
            var item = (ComboBoxItem)box.Items[index];
            if (item.Content as string == text) return;
            item.Content = text;
            if (box.SelectedIndex == index) { box.SelectedIndex = -1; box.SelectedIndex = index; }
        }
        bool? NamesChoice() => namesBox.SelectedIndex switch { 1 => true, 2 => false, _ => null };
        async Task LoadAsync(string id)
        {
            try { if (await readSlot(id) is { } frame) frames[id] = frame; }
            catch (Exception) { }
            Refresh(false);
        }
        void Refresh(bool save)
        {
            if (refreshing) return;
            refreshing = true;
            try
            {
                string resolved = Resolved();
                var live = readOptions();
                var frame = Frame(resolved);
                if (frame is null && requested.Add(resolved)) _ = LoadAsync(resolved);
                // The summary list is the same in every frame, so any recent frame names the three slots.
                var names = live ?? frame;
                title.Text = "Este widget mostra o " + WidgetFrames.SlotLabel(names, resolved);
                for (int n = 0; n < 4; n++) SetLabel(slotBox, n, n == 0 ? "Automático (" + WidgetFrames.SlotLabel(names, WidgetGroups.DefaultSlot(group)) + ")" : WidgetFrames.SlotLabel(names, n.ToString()));
                int inheritedWidth = frame?.WidgetOptions.Width ?? WidgetLimits.MaxWidth;
                // Unchecking "inherit" starts the slider at the inherited width, not at the limit.
                if (inherit.IsChecked == true && (int)Math.Round(width.Value) != inheritedWidth) width.Value = inheritedWidth;
                int effective = inherit.IsChecked == true ? inheritedWidth : (int)Math.Round(width.Value);
                inherit.Content = $"Largura do slot ({inheritedWidth} px)";
                caption.Text = inherit.IsChecked == true ? $"Largura herdada: {effective} px" : $"Largura própria: {effective} px";
                width.IsEnabled = inherit.IsChecked != true;
                example.Width = effective;
                bool slotNames = frame?.WidgetOptions.ShowNames ?? true;
                SetLabel(namesBox, 0, "Do slot (" + (slotNames ? "mostrar" : "ocultar") + ")");
                SetLabel(namesBox, 1, "Mostrar"); SetLabel(namesBox, 2, "Ocultar");
                measurement.Text = readMeasurement();
                // Offline settings retain a labelled default demo, never a measurement of the host.
                var options = frame ?? new DisplaySnapshot(1, PresentationDemo.ReferenceTime, true,
                    new(5, "customRows", Placements: [new("cpu", 0, 0), new("memory", 0, 1),
                        new("claude", 1, 0), new("codex", 1, 1), new("kiro", 1, 2)]), [], true, false, false);
                var demoItems = (frame?.Indicators ?? new[] {
                    new DisplayIndicator("cpu", "CPU", PresentationDemo.Reading("cpu", "CPU"), true),
                    new DisplayIndicator("memory", "Memória", PresentationDemo.Reading("memory", "Memória"), true),
                    new DisplayIndicator("claude", "Claude", PresentationDemo.Reading("claude", "Claude"), true),
                    new DisplayIndicator("codex", "Codex", PresentationDemo.Reading("codex", "Codex"), true),
                    new DisplayIndicator("kiro", "Kiro", PresentationDemo.Reading("kiro", "Kiro"), true)
                }).Select(item => item with { Reading = PresentationDemo.Reading(item.Id, item.Label) }).ToArray();
                string shape = System.Text.Json.JsonSerializer.Serialize(new { options.WidgetOptions,
                    options.MemoryNominal, options.StackedQuotas, options.DetailedCountdown, options.ShowQuotaReset, options.GpuMemory,
                    Names = NamesChoice(), Width = effective, Resolved = resolved, frame?.WidgetEnabled,
                    Items = demoItems.Select(item => new { item.Id, item.Label, item.ShowTemperature }) });
                if (demoShape != shape)
                {
                    var chosen = settings.With(slotChoice, inherit.IsChecked == true ? null : effective, NamesChoice());
                    var cells = WidgetPaging.LayoutPage(demoItems, item => item.Id, 0, Math.Max(options.WidgetOptions.ItemsPerPage, demoItems.Length),
                        options.WidgetOptions.Layout, options.WidgetOptions.Placements);
                    if (cells.Count == 0)
                        example.Child = new TextBlock { Text = frame?.WidgetEnabled == false ? "Slot desligado no NexoBar." : "Slot sem indicadores." };
                    else
                    {
                        var demo = new Grid();
                        new WidgetPreviewRenderer().Build(demo, cells, chosen, options, PresentationDemo.ReferenceTime, demonstration: true);
                        example.Child = demo;
                    }
                    demoShape = shape;
                }
                if (save) context.SaveSettings(settings.With(slotChoice, inherit.IsChecked == true ? null : effective, NamesChoice()).ToJson());
            }
            finally { refreshing = false; }
        }
        // Handlers come last: the initial selections above must not save.
        slotBox.SelectionChanged += (_, _) =>
        {
            if (refreshing || slotBox.SelectedIndex < 0) return;
            slotChoice = slotBox.SelectedIndex == 0 ? WidgetInstanceSettings.AutoSlot : slotBox.SelectedIndex.ToString();
            Refresh(true);
        };
        namesBox.SelectionChanged += (_, _) => { if (!refreshing && namesBox.SelectedIndex >= 0) Refresh(true); };
        inherit.Checked += (_, _) => Refresh(true); inherit.Unchecked += (_, _) => Refresh(true);
        width.ValueChanged += (_, _) => Refresh(true);
        var reset = new Button { Content = "Usar largura do slot" };
        reset.Click += (_, _) => { inherit.IsChecked = true; Refresh(true); };
        panel.Children.Add(reset);
        Action? unsubscribe = null;
        Loaded += (_, _) => { unsubscribe?.Invoke(); unsubscribe = subscribe(() => Refresh(false)); Refresh(false); };
        Unloaded += (_, _) => { unsubscribe?.Invoke(); unsubscribe = null; };
        Refresh(false); Content = new ScrollViewer { Content = panel };
    }
}
