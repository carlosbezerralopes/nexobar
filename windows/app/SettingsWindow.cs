using System.Windows;
using System.Windows.Controls;
using NexoBar.Core;
using Button = System.Windows.Controls.Button;
using CheckBox = System.Windows.Controls.CheckBox;
using ComboBox = System.Windows.Controls.ComboBox;
using MessageBox = System.Windows.MessageBox;
using Orientation = System.Windows.Controls.Orientation;
using TextBox = System.Windows.Controls.TextBox;
using Screen = System.Windows.Forms.Screen;

namespace NexoBar.Windows;

internal sealed class SettingsWindow : Window
{
    private readonly Preferences preferences;
    private readonly Func<string?> apply;
    private readonly Func<bool> widgetConnected;
    private readonly Border widgetPreview = new() { Margin = new Thickness(0, 8, 0, 8), BorderThickness = new Thickness(1), Padding = new Thickness(6) };
    private int previewPage;
    private TextBlock? widgetStatus;
    private StackPanel? widgetRows;
    private ScrollViewer? settingsScroll;
    private readonly System.Windows.Threading.DispatcherTimer statusRefresh;
    private readonly Func<string, string?> officialName;
    internal SettingsWindow(Preferences preferences, Func<string?> apply, Func<bool>? widgetConnected = null, Func<string, string?>? officialName = null)
    {
        this.preferences = preferences; this.apply = apply; this.widgetConnected = widgetConnected ?? (() => false); this.officialName = officialName ?? (_ => null);
        Title = "NexoBar · Personalizar"; Width = 750; Height = 650; MinWidth = 620; MinHeight = 400;
        WindowStartupLocation = WindowStartupLocation.CenterScreen;
        statusRefresh = new System.Windows.Threading.DispatcherTimer(TimeSpan.FromSeconds(3), System.Windows.Threading.DispatcherPriority.Background,
            (_, _) => RefreshWidgetStatus(), Dispatcher);
        Loaded += (_, _) => { statusRefresh.Start(); _ = VerifyAccounts(); };
        Activated += (_, _) => { if (loginPending) { loginPending = false; accountStates.Clear(); _ = VerifyAccounts(); } };
        Closed += (_, _) => statusRefresh.Stop();
        Render();
    }
    private bool applied;
    // Closing with the title-bar X applies the same way Fechar does, only when the folders validate (otherwise nothing is saved, as before).
    protected override void OnClosing(System.ComponentModel.CancelEventArgs e)
    {
        base.OnClosing(e);
        if (applied || e.Cancel) return;
        applied = true; Focus();
        try { if (ValidateFolders() is null) apply(); } catch (Exception ex) when (ex is IOException or UnauthorizedAccessException) { }
    }
    private void Render()
    {
        double offset = settingsScroll?.VerticalOffset ?? 0;
        DesktopIntegration.Theme(this);
        var root = new DockPanel { Margin = new Thickness(18) };
        var footer = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right, Margin = new Thickness(0, 12, 0, 0) };
        var save = new Button { Content = "Aplicar", Padding = new Thickness(18, 6, 18, 6) };
        save.Click += (_, _) =>
        {
            Focus();
            string? error = ValidateFolders() ?? apply();
            if (error is not null) MessageBox.Show(error, "NexoBar");
        };
        var close = new Button { Content = "Fechar", Margin = new Thickness(10, 0, 0, 0), Padding = new Thickness(18, 6, 18, 6) };
        close.Click += (_, _) => { Focus(); string? error = ValidateFolders() ?? apply(); if (error is null) { applied = true; Close(); } else MessageBox.Show(error, "NexoBar"); };
        footer.Children.Add(save); footer.Children.Add(close);
        DockPanel.SetDock(footer, Dock.Bottom); root.Children.Add(footer);
        var panel = new StackPanel();
        panel.Children.Add(Label("Apresentação", 20));
        panel.Children.Add(Label("Os três modos podem coexistir. O ícone NexoBar de recuperação permanece na bandeja para personalizar ou sair, inclusive com os três modos desligados."));
        panel.Children.Add(Toggle("Faixa fixa junto à taskbar", preferences.Displays.BarEnabled, v => preferences.Displays.BarEnabled = v));
        panel.Children.Add(Toggle("Indicadores dinâmicos na bandeja", preferences.Displays.TrayEnabled, v => preferences.Displays.TrayEnabled = v));
        panel.Children.Add(Toggle("Widget WidBar", preferences.Displays.WidgetEnabled, v => preferences.Displays.WidgetEnabled = v));
        panel.Children.Add(Toggle("Faixa: reservar área útil (janelas maximizadas param acima dela)", preferences.Displays.BarReserveSpace, v => preferences.Displays.BarReserveSpace = v));
        panel.Children.Add(Label("Sem reserva, as janelas podem maximizar atrás da faixa. A translucidez afeta somente o fundo; o texto conserva o contraste."));
        Number(panel, "Opacidade do fundo da faixa (%)", (int)Math.Round(preferences.Displays.BarOpacity * 100), 10, 100,
            v => preferences.Displays.BarOpacity = v / 100d);
        AddWidgetOptions(panel);
        var monitors = new ComboBox { Margin = new Thickness(0, 8, 0, 8), MinWidth = 300, HorizontalAlignment = HorizontalAlignment.Left };
        monitors.Items.Add(new ComboBoxItem { Content = "Monitor principal (acompanhar o Windows)", Tag = (string?)null });
        foreach (var screen in Screen.AllScreens)
            monitors.Items.Add(new ComboBoxItem { Content = $"{screen.DeviceName} · {screen.Bounds.Width}×{screen.Bounds.Height}" + (screen.Primary ? " · principal" : ""), Tag = screen.DeviceName });
        monitors.SelectedIndex = 0;
        for (int i = 1; i < monitors.Items.Count; i++) if (((ComboBoxItem)monitors.Items[i]).Tag as string == preferences.MonitorId) monitors.SelectedIndex = i;
        monitors.SelectionChanged += (_, _) => preferences.MonitorId = ((ComboBoxItem)monitors.SelectedItem).Tag as string;
        panel.Children.Add(monitors);
        panel.Children.Add(Toggle("Memória: em uso / total (GB)", preferences.MemoryNominal, v => { preferences.MemoryNominal = v; PreviewWidget(); }));
        panel.Children.Add(Label("Memória da GPU no widget, faixa e bandeja"));
        var gpuMemory = new ComboBox { HorizontalAlignment = HorizontalAlignment.Left, MinWidth = 260, Margin = new Thickness(0, 0, 0, 6) };
        foreach (var (text, tag) in new[] { ("Dedicada (padrão)", "dedicated"), ("Compartilhada em uso", "shared"), ("Dedicada e compartilhada", "both") })
            gpuMemory.Items.Add(new ComboBoxItem { Content = text, Tag = tag });
        gpuMemory.SelectedIndex = preferences.GpuMemory switch { "shared" => 1, "both" => 2, _ => 0 };
        gpuMemory.SelectionChanged += (_, _) => { preferences.GpuMemory = (string)((ComboBoxItem)gpuMemory.SelectedItem).Tag; PreviewWidget(); };
        panel.Children.Add(gpuMemory);
        panel.Children.Add(Label("O detalhe da GPU sempre mostra as duas. O total combinado e o limite compartilhado não são expostos pelo sensor, por isso não há opção Total.", 11));
        panel.Children.Add(Toggle("Cotas empilhadas dentro de cada indicador (somente janelas reais)", preferences.StackedQuotas, v => { preferences.StackedQuotas = v; PreviewWidget(); }));
        panel.Children.Add(Toggle("Mostrar tempo até a renovação", preferences.ShowQuotaReset, v => { preferences.ShowQuotaReset = v; PreviewWidget(); }));
        panel.Children.Add(Toggle("Detalhar tempo restante (2h13m, 3d4h)", preferences.DetailedCountdown, v => { preferences.DetailedCountdown = v; PreviewWidget(); }));
        panel.Children.Add(Toggle("Avisar renovação confirmada pela fonte", preferences.ResetAlerts, v => preferences.ResetAlerts = v));
        panel.Children.Add(Label("Tema acompanha o sistema; GPU usa a identidade física informada pelo monitor de hardware."));
        panel.Children.Add(Label("Pastas das CLIs", 17));
        panel.Children.Add(Label("Claude exige uma pasta já confiável no cliente. Escolher aqui não concede confiança; login, trust e setup interrompem a consulta. Nenhuma pasta pessoal é escolhida automaticamente."));
        AddFolder(panel, "Claude (obrigatória quando habilitado)", preferences.ClaudeWorkingDirectory, value => preferences.ClaudeWorkingDirectory = value);
        AddFolder(panel, "Codex (opcional)", preferences.CodexWorkingDirectory, value => preferences.CodexWorkingDirectory = value);
        panel.Children.Add(Label("Claude: consulta temporária a cada 5min ou por Atualizar Claude; sem terminal aberto entre consultas."));
        panel.Children.Add(Label("Contas do Claude", 17));
        panel.Children.Add(Label("Cada conta é um ambiente de terminal próprio (pasta CLAUDE_CONFIG_DIR) e vira um indicador. O NexoBar só cria a pasta vazia e abre o terminal para você entrar; ele não lê nem guarda senha ou token. Contas já logadas em ~\\.claude*, ~\\claude-*, CLAUDE_CONFIG_DIR e pastas vizinhas são detectadas sozinhas. Contas repetidas não consultam duas vezes; as consultas rodam uma por vez, a cada 5min."));
        var desktop = ClaudeSources.DesktopIdentity();
        string? desktopSource = preferences.DesktopSourceId(desktop);
        if (desktop is not null && desktopSource is null)
        {
            var notice = Label("Conta do Claude Desktop (id " + desktop.Masked.Replace("conta ", "") + ") sem terminal logado: para ver o uso, use \"Nova conta\" com o nome Desktop e entre com ela no terminal. A pasta .claude-desktop é detectada sozinha ao reabrir estas opções.", 12);
            notice.Opacity = .9; notice.Margin = new Thickness(0, 4, 0, 8); panel.Children.Add(notice);
        }
        stateBlocks.Clear();
        AddClaudeAccountRow(panel, null, desktopSource);
        foreach (var account in preferences.ClaudeAccounts.ToArray()) AddClaudeAccountRow(panel, account, desktopSource);
        var create = new DockPanel { Margin = new Thickness(0, 6, 0, 2) };
        var createButton = new Button { Content = "Nova conta", Padding = new Thickness(10, 4, 10, 4), Margin = new Thickness(8, 0, 0, 0), ToolTip = "Cria a pasta ~\\.claude-<nome> (oculta), cadastra e abre o terminal de login",
            IsEnabled = preferences.ClaudeAccounts.Count < ClaudeSources.MaximumAccounts };
        var countBox = new TextBox { Text = "1", Width = 32, MaxLength = 1, Margin = new Thickness(8, 0, 0, 0), ToolTip = "Quantas contas criar (1 a 8); com mais de uma, só as pastas são criadas" };
        var newName = new TextBox { MinWidth = 160, MaxLength = 40, ToolTip = "Nome da conta (vira ~\\.claude-<nome>); vazio usa conta<n>" };
        DockPanel.SetDock(createButton, Dock.Right); DockPanel.SetDock(countBox, Dock.Right);
        create.Children.Add(createButton); create.Children.Add(countBox); create.Children.Add(newName);
        createButton.Click += (_, _) =>
        {
            int count = int.TryParse(countBox.Text, out int n) ? Math.Clamp(n, 1, ClaudeSources.MaximumAccounts) : 1;
            string home = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
            ClaudeAccount? last = null;
            try
            {
                for (int i = 0; i < count; i++)
                {
                    string name = newName.Text.Trim();
                    last = ClaudeAccountHelper.CreateAccount(preferences, home, count == 1 || name.Length == 0 ? name : name + " " + (i + 1)) ?? last;
                    if (last is not null) Replace(last.Id, x => x with { Enabled = true });
                }
            }
            catch (Exception e) when (e is IOException or UnauthorizedAccessException) { MessageBox.Show("Não foi possível criar a pasta: " + e.Message, "NexoBar"); }
            Render();
            if (count == 1 && last is not null) StartLogin(last);
        };
        panel.Children.Add(create);
        panel.Children.Add(Label("Nome da nova conta, quantidade e botão acima. Com uma conta, o terminal de login abre em seguida; com várias, use \"Entrar / refazer login\" em cada uma.", 11));
        var addAccount = new Button { Content = "Adicionar pasta existente…", HorizontalAlignment = HorizontalAlignment.Left, Margin = new Thickness(0, 4, 0, 8), Padding = new Thickness(10, 4, 10, 4),
            IsEnabled = preferences.ClaudeAccounts.Count < ClaudeSources.MaximumAccounts };
        addAccount.Click += (_, _) =>
        {
            var dialog = new Microsoft.Win32.OpenFolderDialog { Title = "Escolha a pasta CLAUDE_CONFIG_DIR da conta (entre uma vez nela com /login)", Multiselect = false };
            if (dialog.ShowDialog(this) != true || ClaudeSources.Normalize(dialog.FolderName) is not { } folder) return;
            preferences.ClaudeAccounts.Add(new("Claude " + (preferences.ClaudeAccounts.Count + 2), folder));
            preferences.SyncClaudeAccounts();
            if (preferences.ClaudeAccounts.LastOrDefault() is { } added) Replace(added.Id, x => x with { Enabled = true });
            Render();
        };
        panel.Children.Add(addAccount);
        panel.Children.Add(Label("Indicadores · mostrar, nome, temperatura e ordem", 17));
        foreach (var pref in preferences.Indicators.ToArray())
        {
            var row = new Grid { Margin = new Thickness(0, 4, 0, 4) };
            foreach (var width in new[] { new GridLength(30), new GridLength(1, GridUnitType.Star), new GridLength(155), new GridLength(36), new GridLength(36) }) row.ColumnDefinitions.Add(new ColumnDefinition { Width = width });
            var enabled = new CheckBox { IsChecked = pref.Enabled, VerticalAlignment = VerticalAlignment.Center };
            System.Windows.Automation.AutomationProperties.SetName(enabled, "Mostrar " + pref.Label);
            enabled.Checked += (_, _) => Replace(pref.Id, p => p with { Enabled = true });
            enabled.Unchecked += (_, _) => Replace(pref.Id, p => p with { Enabled = false });
            row.Children.Add(enabled);
            var name = new TextBox { Text = pref.Label, MaxLength = 64, Margin = new Thickness(0, 0, 12, 0), ToolTip = pref.Id };
            name.TextChanged += (_, _) => Replace(pref.Id, p => p with { Label = Preferences.SafeLabel(name.Text, pref.Id) });
            FrameworkElement nameCell = name;
            // The hardware's own name (e.g. the GPU model) is always one click away from a short custom label.
            if (officialName(pref.Id) is { } official)
            {
                var dock = new DockPanel { Margin = new Thickness(0, 0, 12, 0) };
                var restore = new Button { Content = "↺", ToolTip = "Usar o nome oficial: " + official, Padding = new Thickness(6, 1, 6, 1), Margin = new Thickness(4, 0, 0, 0) };
                restore.Click += (_, _) => name.Text = official;
                System.Windows.Automation.AutomationProperties.SetName(restore, "Usar o nome oficial " + official);
                DockPanel.SetDock(restore, Dock.Right); dock.Children.Add(restore);
                name.Margin = new Thickness(0); dock.Children.Add(name); nameCell = dock;
            }
            Grid.SetColumn(nameCell, 1); row.Children.Add(nameCell);
            if (pref.Id == "cpu" || Preferences.IsDevice(pref.Id))
            {
                var options = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
                options.Children.Add(Toggle("Temperatura", pref.ShowTemperature, v => Replace(pref.Id, p => p with { ShowTemperature = v })));
                if (pref.Id.StartsWith("disk:", StringComparison.Ordinal))
                {
                    options.Children.Add(Toggle("Espaço livre", pref.ShowFreeSpace, v => Replace(pref.Id, p => p with { ShowFreeSpace = v })));
                    options.Children.Add(Toggle("Leitura/escrita", pref.ShowRates, v => Replace(pref.Id, p => p with { ShowRates = v })));
                }
                Grid.SetColumn(options, 2); row.Children.Add(options);
            }
            for (int direction = -1; direction <= 1; direction += 2)
            {
                int move = direction;
                var button = new Button { Content = move < 0 ? "↑" : "↓", Margin = new Thickness(2, 0, 2, 0), Padding = new Thickness(6, 3, 6, 3) };
                button.Click += (_, _) => { preferences.Move(pref.Id, move); Render(); };
                Grid.SetColumn(button, move < 0 ? 3 : 4); row.Children.Add(button);
            }
            panel.Children.Add(row);
            if (ProviderSetup.Requirement(pref.Id) is { } requirement)
            {
                // Shown while the indicator is on: the data appears only after the person sets up that agent in the terminal.
                var note = Label(requirement, 11); note.Margin = new Thickness(30, 0, 0, 6); note.Opacity = .8;
                note.Visibility = pref.Enabled ? Visibility.Visible : Visibility.Collapsed;
                enabled.Checked += (_, _) => note.Visibility = Visibility.Visible;
                enabled.Unchecked += (_, _) => note.Visibility = Visibility.Collapsed;
                panel.Children.Add(note);
            }
        }
        panel.Children.Add(Label("GPUs desconectadas mantêm nome e ordem salvos. Elas voltam à barra quando forem detectadas novamente."));
        panel.Children.Add(Label("Inicialização automática pelo menu da bandeja (Iniciar com o Windows); sem elevação. Sensores inacessíveis e cotas ausentes aparecem como indisponíveis."));
        panel.Children.Add(Label("Claude exige o executável nativo claude.exe e uma sessão já autenticada; shims .cmd não são executados. Cursor, Grok, OpenCode Go e GLM não têm uma fonte segura validada no Windows."));
        settingsScroll = new ScrollViewer { Content = panel, VerticalScrollBarVisibility = ScrollBarVisibility.Auto };
        settingsScroll.Loaded += (_, _) => settingsScroll.ScrollToVerticalOffset(offset);
        root.Children.Add(settingsScroll);
        Content = root;
    }
    private void AddWidgetOptions(StackPanel panel)
    {
        panel.Children.Add(Label("Widget WidBar · opções independentes", 17));
        widgetStatus = Label("");
        RefreshWidgetStatus(); panel.Children.Add(widgetStatus);
        panel.Children.Add(Label("O widget lê as mesmas medições do aplicativo. Não executa sensores ou consultas de IA."));
        var layout = new ComboBox { HorizontalAlignment = HorizontalAlignment.Left, MinWidth = 220, Margin = new Thickness(0, 4, 0, 6) };
        layout.Items.Add(new ComboBoxItem { Content = "Horizontal", Tag = "horizontal" });
        layout.Items.Add(new ComboBoxItem { Content = "Duas linhas de componentes", Tag = "twoRows" });
        layout.Items.Add(new ComboBoxItem { Content = "Personalizado — duas linhas de componentes", Tag = "customRows" });
        layout.SelectedIndex = preferences.Displays.WidgetLayout == "customRows" ? 2 : preferences.Displays.WidgetLayout == "twoRows" ? 1 : 0;
        layout.SelectionChanged += (_, _) => {
            string chosen = (string)((ComboBoxItem)layout.SelectedItem).Tag;
            if (chosen == "customRows") preferences.Displays.UseCustomLayout(EnabledWidgetIds());
            else preferences.Displays.WidgetLayout = chosen;
            previewPage = 0; Render();
        };
        panel.Children.Add(layout);
        var alignment = new ComboBox { HorizontalAlignment = HorizontalAlignment.Left, MinWidth = 220, Margin = new Thickness(0, 4, 0, 6) };
        foreach (var (text, tag) in new[] { ("Alinhar à esquerda", "left"), ("Centralizar", "center"), ("Alinhar à direita", "right") })
            alignment.Items.Add(new ComboBoxItem { Content = text, Tag = tag });
        alignment.SelectedIndex = preferences.Displays.WidgetAlignment switch { "center" => 1, "right" => 2, _ => 0 };
        alignment.SelectionChanged += (_, _) => { preferences.Displays.WidgetAlignment = (string)((ComboBoxItem)alignment.SelectedItem).Tag; PreviewWidget(); };
        panel.Children.Add(alignment);
        var preset = new Button { Content = "CPU, GPU, SSD e RAM acima; Claude, Codex e Kiro abaixo", HorizontalAlignment = HorizontalAlignment.Left, Padding = new Thickness(8, 4, 8, 4) };
        preset.Click += (_, _) => { preferences.Displays.UseHardwareAgentsPreset(preferences.Indicators.Where(p => p.Enabled && Preferences.IsDevice(p.Id)).Select(p => p.Id).ToArray()); previewPage = 0; Render(); };
        panel.Children.Add(preset);
        panel.Children.Add(Label("2+3 é um preset: organize livremente 1+4, 3+2 ou outra distribuição. O limite é de oito indicadores no total por página, não por linha. Cotas empilhadas são linhas internas de cada indicador."));
        widgetRows = new StackPanel(); panel.Children.Add(widgetRows); RefreshWidgetRows();
        Number(panel, "Indicadores no total por página", preferences.Displays.WidgetItemsPerPage, 1, 8, v => { preferences.Displays.WidgetItemsPerPage = v; previewPage = 0; PreviewWidget(); });
        Number(panel, "Largura do widget (px)", preferences.Displays.WidgetWidth, 120, 600, v => { preferences.Displays.WidgetWidth = v; PreviewWidget(); });
        Number(panel, "Espaço entre linhas de componentes (px)", preferences.Displays.WidgetRowGap, 0, 12, v => { preferences.Displays.WidgetRowGap = v; PreviewWidget(); });
        panel.Children.Add(Label("A altura e a largura disponíveis dependem do host/taskbar. O espaço só se aplica entre linhas não vazias."));
        panel.Children.Add(Toggle("Alternar páginas automaticamente", preferences.Displays.WidgetRotate, v => preferences.Displays.WidgetRotate = v));
        Number(panel, "Intervalo de rotação (segundos)", preferences.Displays.WidgetRotationSeconds, 2, 60, v => preferences.Displays.WidgetRotationSeconds = v);
        panel.Children.Add(Toggle("Pausar rotação com o ponteiro sobre o widget", preferences.Displays.WidgetPauseOnHover, v => preferences.Displays.WidgetPauseOnHover = v));
        panel.Children.Add(Label("Prévia com valores demonstrativos · não são medições atuais"));
        if (widgetPreview.Parent is Panel previous) previous.Children.Remove(widgetPreview);
        panel.Children.Add(widgetPreview);
        var next = new Button { Content = "Próxima página da prévia →", HorizontalAlignment = HorizontalAlignment.Left, Padding = new Thickness(10, 4, 10, 4) };
        next.Click += (_, _) => { previewPage++; PreviewWidget(); };
        panel.Children.Add(next);
        PreviewWidget();
    }
    private void RefreshWidgetStatus()
    {
        if (widgetStatus is not null) widgetStatus.Text = widgetConnected() ? "Cliente do widget ativo no canal de dados desta instância." :
            "Integração aguardando host WidBar. Ativar a opção prepara os dados; o host e o pacote do widget precisam estar instalados e ativos.";
    }
    private void PreviewWidget()
    {
        var options = preferences.Displays;
        var demo = preferences.Indicators.Where(p => p.Enabled).ToArray();
        var page = WidgetPaging.LayoutPage(demo, p => p.Id, previewPage, options.WidgetItemsPerPage, options.WidgetLayout, options.WidgetPlacements);
        var grid = new Grid();
        foreach (var row in page.GroupBy(x => x.Row))
        {
            var line = new Grid { HorizontalAlignment = options.WidgetAlignment switch { "center" => HorizontalAlignment.Center, "right" => HorizontalAlignment.Right, _ => HorizontalAlignment.Left } };
            foreach (var cell in row)
            {
                line.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                var item = cell.Item;
                var values = new StackPanel { Orientation = Orientation.Vertical, VerticalAlignment = VerticalAlignment.Center,
                    Margin = new Thickness(5, 0, 5, 0), ToolTip = item.Id + " · demonstrativo" };
                var lines = PresentationDemo.Lines(item, preferences);
                bool stacked = lines.Count > 1; // name centered beside the stacked session/weekly lines, as in the widget
                for (int i = 0; i < lines.Count; i++) values.Children.Add(new TextBlock {
                    Text = (i == 0 && !stacked ? item.Label + Presentation.Separator : "") + lines[i],
                    TextTrimming = TextTrimming.CharacterEllipsis, Foreground = Foreground, FontSize = 11,
                    LineHeight = 12, LineStackingStrategy = LineStackingStrategy.BlockLineHeight });
                FrameworkElement block = values;
                if (stacked)
                {
                    var group = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center, Margin = values.Margin, ToolTip = values.ToolTip };
                    values.Margin = new Thickness(4, 0, 0, 0);
                    group.Children.Add(new TextBlock { Text = item.Label, Foreground = Foreground, FontSize = 11, VerticalAlignment = VerticalAlignment.Center });
                    group.Children.Add(values); block = group;
                }
                Grid.SetColumn(block, cell.Column); line.Children.Add(block);
            }
            if (grid.RowDefinitions.Count > 0) grid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(options.WidgetRowGap) });
            grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            Grid.SetRow(line, grid.RowDefinitions.Count - 1); grid.Children.Add(line);
        }
        if (page.Count == 0) grid.Children.Add(Label("Nenhum indicador habilitado"));
        widgetPreview.Width = options.WidgetWidth; widgetPreview.HorizontalAlignment = HorizontalAlignment.Left;
        widgetPreview.BorderBrush = Foreground; widgetPreview.Child = grid;
        int count = WidgetPaging.PageCount(demo.Length, options.WidgetItemsPerPage);
        widgetPreview.ToolTip = $"Página {(count == 0 ? 0 : previewPage % count + 1)} de {count} · valores demonstrativos";
    }
    private string[] EnabledWidgetIds() => preferences.Indicators.Where(p => p.Enabled).Select(p => p.Id).ToArray();
    private void RefreshWidgetRows()
    {
        widgetRows?.Children.Clear();
        if (widgetRows is not null && preferences.Displays.WidgetLayout == "customRows") AddWidgetRows(widgetRows);
    }
    private void AddWidgetRows(StackPanel panel)
    {
        var ids = EnabledWidgetIds();
        preferences.Displays.EnsurePlacements(ids);
        for (int row = 0; row < 2; row++)
        {
            var items = preferences.Displays.WidgetPlacements.Where(x => x.Row == row && ids.Contains(x.Id)).ToArray();
            panel.Children.Add(Label($"Linha {row + 1} · {items.Length} indicadores", 14));
            if (items.Length == 0) panel.Children.Add(Label("Vazia · não ocupa altura no widget"));
            for (int i = 0; i < items.Length; i++)
            {
                var item = items[i];
                var line = new StackPanel { Orientation = Orientation.Horizontal };
                line.Children.Add(new TextBlock { Text = preferences.Indicators.First(p => p.Id == item.Id).Label,
                    Width = 190, VerticalAlignment = VerticalAlignment.Center, TextTrimming = TextTrimming.CharacterEllipsis, ToolTip = item.Id });
                foreach (int direction in new[] { -1, 1 })
                {
                    int move = direction;
                    var button = new Button { Content = move < 0 ? "← Ordem" : "Ordem →", IsEnabled = move < 0 ? i > 0 : i < items.Length - 1,
                        Margin = new Thickness(3), Padding = new Thickness(8, 2, 8, 2) };
                    button.Click += (_, _) => { preferences.Displays.MoveWidget(item.Id, move, ids); previewPage = 0; Render(); };
                    line.Children.Add(button);
                }
                var changeRow = new Button { Content = "Mover para linha " + (2 - row), Margin = new Thickness(3), Padding = new Thickness(8, 2, 8, 2) };
                changeRow.Click += (_, _) => { preferences.Displays.ChangeWidgetRow(item.Id, ids); previewPage = 0; Render(); };
                line.Children.Add(changeRow); panel.Children.Add(line);
            }
        }
    }
    private void Number(StackPanel panel, string title, int value, int minimum, int maximum, Action<int> changed)
    {
        var caption = Label($"{title}: {value}");
        panel.Children.Add(caption);
        var slider = new Slider { Minimum = minimum, Maximum = maximum, Value = value, TickFrequency = 1, IsSnapToTickEnabled = true,
            HorizontalAlignment = HorizontalAlignment.Left, Width = 280, Margin = new Thickness(0, 0, 0, 6) };
        System.Windows.Automation.AutomationProperties.SetName(slider, title);
        slider.ValueChanged += (_, _) => { int current = (int)Math.Round(slider.Value); caption.Text = $"{title}: {current}"; changed(current); };
        panel.Children.Add(slider);
    }
    private readonly Dictionary<string, ClaudeAccountState> accountStates = [];
    private readonly Dictionary<string, TextBlock> stateBlocks = [];
    private readonly Dictionary<string, string> statePrefixes = [];
    // Full e-mail is shown only here, in the options, so the person remembers which account is in each slot; everywhere else it stays masked.
    private string AccountPrefix(string origin, string id, string? configDir, string? desktopSource)
    {
        var identity = ClaudeSources.Identity(configDir, Home);
        string who = identity?.Email ?? (id == desktopSource ? "conta do Desktop" : "sem conta logada");
        return origin + " · " + who;
    }
    private readonly ClaudeAuthProbe authProbe = new();
    private readonly ClaudeTerminal claudeTerminal = new();
    private bool loginPending, verifying;
    private static string Home => Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
    private void AddClaudeAccountRow(StackPanel panel, ClaudeAccount? account, string? desktopSource)
    {
        string id = account?.Id ?? ClaudeSources.MainId;
        var line = new DockPanel { Margin = new Thickness(0, 4, 0, 2) };
        if (account is null)
        {
            line.Children.Add(Label("Conta principal (~/.claude)", 13));
        }
        else
        {
            var label = new TextBox { Text = account.Label, MaxLength = 64, Width = 140, Margin = new Thickness(0, 0, 8, 0), ToolTip = "Nome do indicador" };
            DockPanel.SetDock(label, Dock.Left); line.Children.Add(label);
            var dir = new TextBox { Text = account.ConfigDir, MinWidth = 220, MaxLength = 260, ToolTip = "Pasta CLAUDE_CONFIG_DIR", IsReadOnly = false };
            line.Children.Add(dir);
            string current = account.ConfigDir;
            label.TextChanged += (_, _) =>
            {
                int at = preferences.ClaudeAccounts.FindIndex(x => x.ConfigDir == current); if (at < 0) return;
                string text = Preferences.SafeLabel(label.Text, "Claude");
                preferences.ClaudeAccounts[at] = preferences.ClaudeAccounts[at] with { Label = text };
                Replace(preferences.ClaudeAccounts[at].Id, x => x with { Label = text });
            };
            // A new folder is a new account id: swap it on commit (lost focus), never per keystroke.
            dir.LostFocus += (_, _) =>
            {
                string? normalized = ClaudeSources.Normalize(dir.Text);
                if (normalized is null || string.Equals(normalized, current, StringComparison.OrdinalIgnoreCase)) { dir.Text = current; return; }
                int at = preferences.ClaudeAccounts.FindIndex(x => x.ConfigDir == current); if (at < 0) return;
                preferences.ClaudeAccounts[at] = preferences.ClaudeAccounts[at] with { ConfigDir = normalized };
                preferences.SyncClaudeAccounts(); Render();
            };
        }
        panel.Children.Add(line);
        var buttons = new WrapPanel { Margin = new Thickness(0, 0, 0, 2) };
        Button Make(string text, string tip, Action click)
        {
            var button = new Button { Content = text, ToolTip = tip, Margin = new Thickness(0, 0, 8, 4), Padding = new Thickness(10, 3, 10, 3) };
            button.Click += (_, _) => click(); buttons.Children.Add(button); return button;
        }
        Make("Entrar / refazer login", "Abre um terminal com esta conta; você faz o login lá", () => StartLogin(account));
        Make("Verificar", "Confere o login, a confiança da pasta e duplicidade", () => _ = VerifyAccounts(id));
        if (account is not null)
        {
            Make("Remover", "Tira do NexoBar; a pasta e o login ficam como estão", () => { preferences.ClaudeAccounts.RemoveAll(x => x.ConfigDir == account.ConfigDir); preferences.SyncClaudeAccounts(); Render(); });
            if (ClaudeAccountHelper.CanDeleteFolder(Home, account.ConfigDir))
                Make("Apagar pasta…", "Apaga a pasta da conta do disco (pede confirmação)", () =>
                {
                    if (MessageBox.Show("Apagar do disco a pasta " + account.ConfigDir + " e o login desta conta?\nIsso não pode ser desfeito.", "NexoBar · apagar pasta", MessageBoxButton.YesNo, MessageBoxImage.Warning, MessageBoxResult.No) != MessageBoxResult.Yes) return;
                    if (!ClaudeAccountHelper.DeleteFolder(Home, account.ConfigDir)) { MessageBox.Show("Não foi possível apagar a pasta.", "NexoBar"); return; }
                    preferences.IgnoreClaudeAccount(account.ConfigDir); Render();
                });
        }
        panel.Children.Add(buttons);
        string origin = account is null ? "Principal" : account.Detected ? "Detectada automaticamente" : "Cadastrada";
        var state = Label("", 11); state.Margin = new Thickness(0, 0, 0, 8); state.Opacity = .85;
        statePrefixes[id] = AccountPrefix(origin, id, account?.ConfigDir, desktopSource);
        state.Text = statePrefixes[id] + " · " + (accountStates.TryGetValue(id, out var known) ? known.Text : id == desktopSource ? "conta do Claude Desktop · verificando…" : "verificando…");
        stateBlocks[id] = state; panel.Children.Add(state);
        if (account is not null && account.Detected) { /* origin text above says it; Remover + ignore stays one click away */ }
    }
    private void StartLogin(ClaudeAccount? account)
    {
        string? folder = account?.Folder ?? preferences.ClaudeWorkingDirectory;
        if (string.IsNullOrWhiteSpace(folder)) { MessageBox.Show("Escolha antes a pasta de trabalho do Claude em \"Pastas das CLIs\" (ela precisa ser confiável).", "NexoBar"); return; }
        string? binary = OwnedCommand.Locate("claude");
        if (binary is null) { MessageBox.Show("claude.exe nativo não encontrado. Instale o Claude Code e tente de novo.", "NexoBar"); return; }
        if (ClaudeAccountHelper.Login(claudeTerminal, account?.ConfigDir, folder, binary)) loginPending = true;
        else MessageBox.Show("Não foi possível abrir o terminal.", "NexoBar");
    }
    // One at a time: each check runs claude.exe auth status.
    private async Task VerifyAccounts(params string[] only)
    {
        if (verifying) return;
        verifying = true;
        try
        {
            var desktop = ClaudeSources.DesktopIdentity();
            var ids = (only.Length > 0 ? only : [ClaudeSources.MainId, .. preferences.ClaudeAccounts.Select(a => a.Id)]).ToArray();
            foreach (string id in ids)
            {
                if (stateBlocks.TryGetValue(id, out var block)) block.Text = statePrefixes.GetValueOrDefault(id, "") + " · verificando…";
                var state = await ClaudeAccountHelper.Verify(preferences, id, authProbe, Home, desktop, CancellationToken.None);
                accountStates[id] = state;
                // The e-mail is read again here: a login finished in the terminal changes it.
                string? dir = id == ClaudeSources.MainId ? null : preferences.ClaudeAccounts.FirstOrDefault(a => a.Id == id)?.ConfigDir;
                string origin = statePrefixes.GetValueOrDefault(id, "").Split(" · ")[0];
                statePrefixes[id] = AccountPrefix(origin, id, dir, preferences.DesktopSourceId(desktop));
                if (stateBlocks.TryGetValue(id, out block)) block.Text = statePrefixes[id] + " · " + state.Text;
            }
        }
        finally { verifying = false; }
    }
    private string? ValidateFolders() => CLIWorkingDirectories.Validate(preferences.ClaudeWorkingDirectory,
        preferences.Indicators.Any(p => ClaudeSources.IsClaudeId(p.Id) && p.Enabled), "Claude") ?? CLIWorkingDirectories.Validate(preferences.CodexWorkingDirectory, false, "Codex");
    private void AddFolder(StackPanel panel, string label, string? value, Action<string?> set)
    {
        panel.Children.Add(Label(label));
        var row = new DockPanel { Margin = new Thickness(0, 2, 0, 6) };
        var choose = new Button { Content = "Escolher…", Margin = new Thickness(8, 0, 0, 0), Padding = new Thickness(10, 4, 10, 4) };
        DockPanel.SetDock(choose, Dock.Right); row.Children.Add(choose);
        var folder = new TextBox { Text = value ?? "", MinWidth = 250, MaxLength = 4096 };
        folder.TextChanged += (_, _) => set(string.IsNullOrWhiteSpace(folder.Text) ? null : folder.Text.Trim());
        choose.Click += (_, _) =>
        {
            var dialog = new Microsoft.Win32.OpenFolderDialog { Title = "Escolha uma pasta já confiável no cliente", Multiselect = false };
            if (dialog.ShowDialog(this) == true) { folder.Text = dialog.FolderName; }
        };
        row.Children.Add(folder); panel.Children.Add(row);
    }
    private void Replace(string id, Func<IndicatorPreference, IndicatorPreference> change)
    {
        int index = preferences.Indicators.FindIndex(p => p.Id == id);
        if (index >= 0) preferences.Indicators[index] = change(preferences.Indicators[index]);
        RefreshWidgetRows();
        PreviewWidget();
    }
    private CheckBox Toggle(string title, bool value, Action<bool> changed)
    {
        var control = new CheckBox { Content = title, IsChecked = value, Margin = new Thickness(0, 5, 0, 5), Foreground = Foreground };
        control.Checked += (_, _) => changed(true); control.Unchecked += (_, _) => changed(false); return control;
    }
    private TextBlock Label(string text, double size = 12) => new() { Text = text, TextWrapping = TextWrapping.Wrap, Foreground = Foreground, FontSize = size, Margin = new Thickness(0, 6, 0, 6) };
}
