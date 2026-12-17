using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using NexoBar.Core;
using ComboBox = System.Windows.Controls.ComboBox;
using Screen = System.Windows.Forms.Screen;

namespace NexoBar.Windows;

// "Faixa e bandeja": the strip (area, opacity, monitor) and the tray. The two switches also live on the overview, so OnShown reads them again.
internal sealed class StripTrayPage : ISettingsPage
{
    private readonly DisplayOptions displays;
    private readonly ScrollViewer scroll;
    private readonly ToggleButton bar, tray, reserve;

    public FrameworkElement Content => scroll;

    public StripTrayPage(SettingsContext context)
    {
        var preferences = context.Preferences;
        displays = preferences.Displays;
        var page = new StackPanel { Margin = new Thickness(28, 22, 28, 18) };
        SettingsControls.PageTitle("Faixa e bandeja", "Faixa fixa junto à taskbar e indicadores dinâmicos na bandeja.", page);
        page.Children.Add(SettingsControls.Section("Faixa"));
        bar = SettingsControls.Switch(displays.BarEnabled, v => displays.BarEnabled = v, "Faixa fixa junto à taskbar");
        page.Children.Add(SettingsControls.Row("Faixa fixa junto à taskbar", null, bar, ""));
        reserve = SettingsControls.Switch(displays.BarReserveSpace, v => displays.BarReserveSpace = v, "Faixa: reservar área útil");
        page.Children.Add(SettingsControls.Row("Reservar área útil", "Janelas maximizadas param acima da faixa. Sem reserva, elas podem maximizar atrás dela.", reserve, "\uE740"));

        var percent = new TextBlock { VerticalAlignment = VerticalAlignment.Center, MinWidth = 44, TextAlignment = TextAlignment.Right, Margin = new Thickness(10, 0, 0, 0) };
        var slider = new Slider { Minimum = 10, Maximum = 100, Value = Math.Round(displays.BarOpacity * 100), TickFrequency = 1, IsSnapToTickEnabled = true, Width = 240, VerticalAlignment = VerticalAlignment.Center };
        SettingsControls.AccentSlider(slider);
        System.Windows.Automation.AutomationProperties.SetName(slider, "Opacidade do fundo da faixa (%)");
        percent.Text = (int)Math.Round(slider.Value) + "%";
        slider.ValueChanged += (_, _) => { int value = (int)Math.Round(slider.Value); percent.Text = value + "%"; displays.BarOpacity = value / 100d; };
        var opacity = new StackPanel { Orientation = System.Windows.Controls.Orientation.Horizontal };
        opacity.Children.Add(slider); opacity.Children.Add(percent);
        page.Children.Add(SettingsControls.Row("Opacidade do fundo da faixa", "A translucidez afeta somente o fundo; o texto conserva o contraste.", opacity, "\uE706"));

        var monitors = new ComboBox { MinWidth = 300 };
        monitors.Items.Add(new ComboBoxItem { Content = "Monitor principal (acompanhar o Windows)", Tag = (string?)null });
        foreach (var screen in Screen.AllScreens)
            monitors.Items.Add(new ComboBoxItem { Content = $"{screen.DeviceName} · {screen.Bounds.Width}×{screen.Bounds.Height}" + (screen.Primary ? " · principal" : ""), Tag = screen.DeviceName });
        monitors.SelectedIndex = 0;
        for (int i = 1; i < monitors.Items.Count; i++) if (((ComboBoxItem)monitors.Items[i]).Tag as string == preferences.MonitorId) monitors.SelectedIndex = i;
        monitors.SelectionChanged += (_, _) => preferences.MonitorId = ((ComboBoxItem)monitors.SelectedItem).Tag as string;
        System.Windows.Automation.AutomationProperties.SetName(monitors, "Monitor da faixa");
        page.Children.Add(SettingsControls.Row("Monitor da faixa", null, monitors, "\uE7F4"));

        page.Children.Add(SettingsControls.Section("Bandeja"));
        tray = SettingsControls.Switch(displays.TrayEnabled, v => displays.TrayEnabled = v, "Indicadores dinâmicos na bandeja");
        page.Children.Add(SettingsControls.Row("Indicadores dinâmicos na bandeja", "O ícone NexoBar de recuperação permanece na bandeja mesmo com tudo desligado.", tray, ""));
        scroll = new ScrollViewer { Content = page, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled };
    }

    public void OnShown()
    {
        if (bar.IsChecked != displays.BarEnabled) bar.IsChecked = displays.BarEnabled;
        if (tray.IsChecked != displays.TrayEnabled) tray.IsChecked = displays.TrayEnabled;
        if (reserve.IsChecked != displays.BarReserveSpace) reserve.IsChecked = displays.BarReserveSpace;
    }
}
