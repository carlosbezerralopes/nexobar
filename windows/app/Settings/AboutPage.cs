using System.Windows;
using System.Windows.Controls;
using System.Windows.Threading;
using NexoBar.Core;

namespace NexoBar.Windows;

// "Sobre e diagnóstico": state of the widget channel per slot and the fixed requirements. Nothing here is a setting.
internal sealed class AboutPage : ISettingsPage
{
    private readonly SettingsContext context;
    private readonly ScrollViewer scroll;
    private readonly TextBlock summary = new() { TextWrapping = TextWrapping.Wrap };
    private readonly StackPanel slotLines = new();
    private readonly DispatcherTimer timer;
    public FrameworkElement Content => scroll;

    public AboutPage(SettingsContext context)
    {
        this.context = context;
        context.Preferences.EnsureWidgetSlots();
        timer = new DispatcherTimer(TimeSpan.FromSeconds(2), DispatcherPriority.Background, (_, _) => Refresh(), context.Owner.Dispatcher);
        timer.Stop();
        context.Owner.Closed += (_, _) => timer.Stop();
        var page = new StackPanel { Margin = new Thickness(28, 22, 28, 18) };
        SettingsControls.PageTitle("Sobre e diagnóstico", "Estado dos widgets e requisitos de cada fonte.", page);
        page.Children.Add(SettingsControls.Section("Canal dos widgets"));
        var box = new StackPanel();
        box.Children.Add(summary); box.Children.Add(slotLines);
        page.Children.Add(SettingsControls.Card(box));
        page.Children.Add(SettingsControls.Note("O widget lê as mesmas medições do aplicativo. Não executa sensores ou consultas de IA."));
        page.Children.Add(SettingsControls.Section("Requisitos"));
        page.Children.Add(SettingsControls.Row("Claude", "Precisa do claude.exe nativo (não funciona por atalhos .cmd) e de uma sessão já autenticada no terminal.", null));
        page.Children.Add(SettingsControls.Row("Fontes sem suporte", "Cursor, Grok, OpenCode Go e GLM ainda não têm leitura no Windows: aparecem como indisponíveis.", null));
        page.Children.Add(SettingsControls.Row("Sensores e cotas", "Sensores inacessíveis e cotas ausentes aparecem como indisponíveis.", null));
        page.Children.Add(SettingsControls.Row("GPUs desconectadas", "Mantêm nome e ordem salvos. Elas voltam à barra quando forem detectadas novamente.", null));
        page.Children.Add(SettingsControls.Section("Inicialização"));
        page.Children.Add(SettingsControls.Row("Iniciar com o Windows", "Ligue pelo menu do ícone da bandeja (Iniciar com o Windows). Não pede elevação.", null));
        scroll = new ScrollViewer { Content = page, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled };
    }

    public void OnShown() { Refresh(); if (!timer.IsEnabled) timer.Start(); }

    private void Refresh()
    {
        summary.Text = context.WidgetConnected() ? "Cliente do widget ativo no canal de dados desta instância." :
            "Integração aguardando host WidBar. Ativar a opção prepara os dados; o host e o pacote do widget precisam estar instalados e ativos.";
        slotLines.Children.Clear();
        foreach (var slot in context.Preferences.Displays.WidgetSlots ?? [])
        {
            string text = SlotReadStatus.Text(context.Preferences.Displays.WidgetEnabled, slot.Enabled, context.SlotLastRead(slot.Id));
            slotLines.Children.Add(new TextBlock { Text = $"Slot {slot.Id} · {slot.Name}: {text}", Foreground = SettingsTheme.Muted, FontSize = 12, Margin = new Thickness(0, 4, 0, 0) });
        }
    }
}
