using System.Windows;
using System.Windows.Controls;
using NexoBar.Core;
using ComboBox = System.Windows.Controls.ComboBox;

namespace NexoBar.Windows;

// "Formato dos valores": how memory, GPU memory and quotas read in the strip, tray and widgets, plus the theme of this window.
internal sealed class FormatPage : ISettingsPage
{
    private readonly ScrollViewer scroll;
    public FrameworkElement Content => scroll;

    public FormatPage(SettingsContext context)
    {
        var p = context.Preferences;
        var page = new StackPanel { Margin = new Thickness(28, 22, 28, 18) };
        SettingsControls.PageTitle("Formato dos valores", "Valem para a faixa, a bandeja e os widgets.", page);
        page.Children.Add(SettingsControls.Section("Memória"));
        page.Children.Add(SettingsControls.Row("Memória RAM", "Como a RAM aparece na faixa, na bandeja e nos widgets.", SettingsControls.Segmented([("Em uso / total (GB)", "gb"), ("Percentual", "percent")], p.MemoryNominal ? "gb" : "percent", tag => p.MemoryNominal = tag == "gb", "Memória")));
        var gpu = new ComboBox { MinWidth = 260 };
        foreach (var (text, tag) in new[] { ("Dedicada (padrão)", "dedicated"), ("Compartilhada em uso", "shared"), ("Dedicada e compartilhada", "both") })
            gpu.Items.Add(new ComboBoxItem { Content = text, Tag = tag });
        gpu.SelectedIndex = p.GpuMemory switch { "shared" => 1, "both" => 2, _ => 0 };
        gpu.SelectionChanged += (_, _) => p.GpuMemory = (string)((ComboBoxItem)gpu.SelectedItem).Tag;
        System.Windows.Automation.AutomationProperties.SetName(gpu, "Memória da GPU");
        page.Children.Add(SettingsControls.Row("Memória da GPU", "O detalhe da GPU sempre mostra as duas memórias. Não há opção Total porque o sensor não informa o total combinado.", gpu));

        page.Children.Add(SettingsControls.Section("Cotas de IA"));
        page.Children.Add(SettingsControls.Row("Cotas empilhadas", "Dentro de cada indicador, somente janelas reais.", SettingsControls.Switch(p.StackedQuotas, v => p.StackedQuotas = v, "Cotas empilhadas")));
        page.Children.Add(SettingsControls.Row("Mostrar tempo até a renovação", null, SettingsControls.Switch(p.ShowQuotaReset, v => p.ShowQuotaReset = v, "Mostrar tempo até a renovação")));
        page.Children.Add(SettingsControls.Row("Detalhar tempo restante", "Exemplos: 2h13m, 3d4h.", SettingsControls.Switch(p.DetailedCountdown, v => p.DetailedCountdown = v, "Detalhar tempo restante")));
        page.Children.Add(SettingsControls.Row("Avisar renovação confirmada pela fonte", null, SettingsControls.Switch(p.ResetAlerts, v => p.ResetAlerts = v, "Avisar renovação")));
        page.Children.Add(SettingsControls.Row("Exportar a leitura atual para o Mac (desligado por padrão)", "Grava a cada 5 s, por substituição, só o estado atual de CPU, memória, discos e GPUs em %USERPROFILE%\\.local\\state\\telemetria\\atual.json. Sem histórico, cotas de IA ou conversas; desligar apaga o arquivo.", SettingsControls.Switch(p.ExportTelemetry, v => p.ExportTelemetry = v, "Exportar a leitura atual")));

        page.Children.Add(SettingsControls.Section("Janela de opções"));
        var theme = SettingsControls.Segmented([("Escuro", "dark"), ("Seguir o Windows", "system")], Preferences.NormalizeSettingsTheme(p.SettingsTheme),
            tag => p.SettingsTheme = tag, "Tema destas opções");
        page.Children.Add(SettingsControls.Row("Tema destas opções", "Vale a partir da próxima vez que esta janela abrir. Faixa, bandeja e detalhe seguem o Windows.", theme));
        scroll = new ScrollViewer { Content = page, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled };
    }
}
