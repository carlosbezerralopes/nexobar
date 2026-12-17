using System.Diagnostics;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Threading;
using NexoBar.Core;
using Button = System.Windows.Controls.Button;
using Orientation = System.Windows.Controls.Orientation;
using TextBox = System.Windows.Controls.TextBox;

namespace NexoBar.Windows;

// "Serviço e telemetria": how often the service reads, how long it keeps history, and what it reports about itself.
// The values go to servico.json when the window applies; the service reloads the file by itself. This page never measures or queries.
internal sealed class ServicePage : ISettingsPage
{
    private readonly SettingsContext context;
    private readonly ServiceBinding service;
    private readonly DispatcherTimer timer;
    private readonly StackPanel status = new();
    private readonly TextBlock requestNote = SettingsControls.Note("");
    private readonly List<Action> refreshFields = [];
    public FrameworkElement Content { get; }

    public ServicePage(SettingsContext context)
    {
        this.context = context; service = context.Service;
        timer = new DispatcherTimer(TimeSpan.FromSeconds(2), DispatcherPriority.Background, (_, _) => RefreshStatus(), context.Owner.Dispatcher);
        timer.Stop();
        context.Owner.Closed += (_, _) => timer.Stop();
        var root = new StackPanel { Margin = new Thickness(28, 22, 28, 18) };
        SettingsControls.PageTitle("Serviço e telemetria", "O serviço mede a máquina e consulta as cotas de IA; a faixa, a bandeja e os widgets só leem os arquivos dele. Os valores valem depois de Aplicar, e o serviço os relê sozinho.", root);
        if (service.Error is not null) root.Children.Add(SettingsControls.Note(service.Error + ". Corrija o arquivo " + service.Paths.ConfigFile + "; nada é gravado nele até lá.", warn: true));

        root.Children.Add(SettingsControls.Section("Frequência"));
        root.Children.Add(SettingsControls.Row("Máquina a cada", "Leitura de CPU, memória, GPU e discos. De 2 a 15 segundos (padrão 5).",
            Number("segundos", ServiceTuning.MachineMin, ServiceTuning.MachineMax, t => t.MachineS, (t, v) => t with { MachineS = v }, "Frequência da máquina em segundos")));
        root.Children.Add(SettingsControls.Row("IA a cada", "Consulta das cotas, uma conta por vez. De 2 a 60 minutos (padrão 5).",
            Number("minutos", ServiceTuning.AiMin / 60, ServiceTuning.AiMax / 60, t => t.AiMinutes, (t, v) => t with { AiS = v * 60 }, "Frequência da IA em minutos")));
        root.Children.Add(SettingsControls.Row("Manter histórico por", "Histórico local, logs e cópias das outras máquinas. De 1 a 365 dias (padrão 14).",
            Number("dias", ServiceTuning.RetentionMin, ServiceTuning.RetentionMax, t => t.RetentionDays, (t, v) => t with { RetentionDays = v }, "Retenção em dias")));
        root.Children.Add(SettingsControls.Row("Histórico a cada", "Avançado. Uma linha do histórico a cada tantos segundos, de \"Máquina a cada\" até 300 (padrão 30).",
            Number("segundos", ServiceTuning.MachineMin, ServiceTuning.HistoryMax, t => t.HistoryS, (t, v) => t with { HistoryS = v }, "Histórico em segundos")));
        var publish = SettingsControls.Switch(service.Tuning.Publish, on => service.Tuning = service.Tuning with { Publish = on }, "Publicar telemetria em arquivo");
        // The service has no private-folder mode yet (decision D4): turning it off would only write a key nothing honors. A file that already says off can still be turned back on.
        void SyncPublish() { publish.IsChecked = service.Tuning.Publish; publish.IsEnabled = !service.Tuning.Publish; }
        SyncPublish(); refreshFields.Add(SyncPublish);
        root.Children.Add(SettingsControls.Row("Publicar telemetria em arquivo", "Os outros programas (esteira, widgets, outras máquinas) leem a pasta de telemetria. Ligado e fixo nesta versão: o modo sem publicação (pasta privada, sem histórico) ainda não existe no serviço, por isso a chave fica bloqueada.", publish));
        root.Children.Add(SettingsControls.Note("A frequência da IA é por conta: o serviço consulta a Claude, o Codex, o Kiro e o Antigravity cada um no seu ritmo, e respeita 30 s entre uma consulta e um pedido seu."));

        root.Children.Add(SettingsControls.Section("Estado do serviço"));
        root.Children.Add(status);
        var buttons = new WrapPanel { Margin = new Thickness(0, 6, 0, 0) };
        var ask = new Button { Content = "Pedir atualização das cotas", Margin = new Thickness(0, 0, 8, 4), Padding = new Thickness(12, 4, 12, 4), ToolTip = "Cria um pedido em pedidos\\; o serviço consulta as contas assim que puder" };
        ask.Click += (_, _) =>
        {
            string? error = ServiceRequests.Ask(service.Paths);
            requestNote.Text = error ?? "Pedido enviado. O serviço lê os pedidos a cada tique (até " + (service.Tuning.MachineS + 30) + " s) e consulta as contas.";
        };
        var open = new Button { Content = "Abrir pasta de telemetria", Margin = new Thickness(0, 0, 8, 4), Padding = new Thickness(12, 4, 12, 4) };
        open.Click += (_, _) =>
        {
            try { string folder = service.Paths.EffectiveDirectory(); Directory.CreateDirectory(folder); Process.Start(new ProcessStartInfo("explorer.exe", "\"" + folder + "\"") { UseShellExecute = true }); }
            catch (Exception e) when (e is IOException or UnauthorizedAccessException or System.ComponentModel.Win32Exception) { requestNote.Text = "Não foi possível abrir a pasta: " + e.Message; }
        };
        buttons.Children.Add(ask); buttons.Children.Add(open);
        root.Children.Add(buttons); root.Children.Add(requestNote);
        root.Children.Add(SettingsControls.Note("Pasta: " + service.Paths.EffectiveDirectory()));
        Content = new ScrollViewer { Content = root, VerticalScrollBarVisibility = ScrollBarVisibility.Auto };
    }

    // A whole number in a box: commits on Enter or when it loses focus, always inside the range.
    private UIElement Number(string unit, int minimum, int maximum, Func<ServiceTuning, int> get, Func<ServiceTuning, int, ServiceTuning> set, string name)
    {
        var box = new TextBox { Text = get(service.Tuning).ToString(), Width = 64, MaxLength = 4, HorizontalContentAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Center };
        AutomationProperties.SetName(box, name);
        void Commit()
        {
            // Leaving the box untouched keeps the value as it is (an ia_s that is not a whole number of minutes is not rounded by tabbing through).
            if (box.Text.Trim() == get(service.Tuning).ToString()) return;
            int value = int.TryParse(box.Text.Trim(), out int n) ? Math.Clamp(n, minimum, maximum) : get(service.Tuning);
            service.Tuning = set(service.Tuning, value).Normalized();
            foreach (var refresh in refreshFields) refresh();
        }
        box.LostFocus += (_, _) => Commit();
        box.KeyDown += (_, e) => { if (e.Key == System.Windows.Input.Key.Enter) { Commit(); e.Handled = true; } };
        refreshFields.Add(() => box.Text = get(service.Tuning).ToString());
        var row = new StackPanel { Orientation = Orientation.Horizontal };
        row.Children.Add(box); row.Children.Add(new TextBlock { Text = unit, Foreground = SettingsTheme.Muted, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(6, 0, 0, 0) });
        return row;
    }

    public void OnShown() { RefreshStatus(); if (!timer.IsEnabled) timer.Start(); }

    // Names for the screen: never an e-mail or a key, only the label the person gave.
    private string LabelOf(string id)
    {
        var preferences = context.Preferences;
        return preferences.Indicators.FirstOrDefault(p => p.Id == id)?.Label ?? preferences.ClaudeAccounts.FirstOrDefault(a => a.Id == id)?.Label ?? id;
    }

    private void RefreshStatus()
    {
        var info = ServiceStatus.Read(service.Paths);
        long now = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
        status.Children.Clear();
        bool running = info.IsRunning(now);
        var head = new StackPanel { Orientation = Orientation.Horizontal };
        head.Children.Add(running ? SettingsControls.Pill("Em execução", "ok") : SettingsControls.Pill(info.Present ? "Parado ou sem resposta" : "Sem dados do serviço", "warn"));
        if (info.Present && info.Publish == false) head.Children.Add(SettingsControls.Pill("Publicação desligada"));
        status.Children.Add(head);
        var lines = new List<string>();
        if (!info.Present) lines.Add(info.Problem ?? "O serviço ainda não gravou o estado.json. Ele inicia com o logon (tarefa \"NexoBar Telemetria\"); sem ele a faixa mostra os valores como indisponíveis.");
        else
        {
            lines.Add($"Escrito há {FormatAge(info.AgeSeconds(now))}" + (info.Producer is null ? "" : " · " + info.Producer) + (info.Pid is { } pid ? " · pid " + pid : ""));
            if (info.MachineS is { } m && info.AiS is { } a) lines.Add($"Em uso: máquina a cada {m} s · IA a cada {a / 60} min" + (info.RetentionDays is { } r ? $" · histórico {r} dias" : ""));
            foreach (string adjusted in info.Adjustments) lines.Add("Valor ajustado pelo serviço: " + adjusted);
            foreach (var (id, due) in info.Next.OrderBy(p => p.Key == ClaudeSources.MainId ? "" : p.Key))
                lines.Add($"{LabelOf(id)}: " + (info.Querying.Contains(id) ? "consultando…" : due <= now ? "consulta devida" : "próxima consulta em " + FormatAge(due - now)));
        }
        if (info.Complements.Count > 0) lines.Add("Complementos: " + string.Join(", ", info.Complements));
        foreach (string outside in info.ComplementsOut) lines.Add("Complemento ignorado: " + outside);
        foreach (var remote in info.Remotes) lines.Add($"Remoto {remote.Label ?? remote.Name}: {remote.State}" + (remote.Since > 0 ? " há " + FormatAge(now - remote.Since) : ""));
        foreach (var error in info.Errors.TakeLast(3)) lines.Add("Erro (há " + FormatAge(now - error.Timestamp) + "): " + error.Message);
        foreach (string line in lines) status.Children.Add(new TextBlock { Text = line, FontSize = 12, Foreground = SettingsTheme.Muted, TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 3, 0, 0) });
    }

    private static string FormatAge(long? seconds) => seconds switch
    {
        null => "—", < 1 => "agora", < 90 => seconds + " s", < 5400 => (seconds / 60) + " min", < 172800 => (seconds / 3600) + " h", _ => (seconds / 86400) + " dias"
    };
}
