using System.Windows;
using System.Windows.Controls;
using NexoBar.Core;
using Button = System.Windows.Controls.Button;
using MessageBox = System.Windows.MessageBox;
using Orientation = System.Windows.Controls.Orientation;

namespace NexoBar.Windows;

internal sealed class SettingsWindow : Window
{
    private readonly Preferences preferences;
    private readonly ServiceBinding service;
    private readonly Func<string?> apply;
    private readonly Func<bool> widgetConnected;
    private readonly Func<string, DateTimeOffset?> slotLastRead;
    private readonly Action publishFrames;
    private readonly Func<string, string?> officialName;
    private readonly Border pageHost = new();
    private readonly ListBox navigation = new() { BorderThickness = new Thickness(0), Background = System.Windows.Media.Brushes.Transparent, Margin = new Thickness(8, 6, 8, 6) };
    private readonly Dictionary<string, ISettingsPage> pages = [];
    private IReadOnlyList<SettingsPageInfo> catalog = [];
    private bool navigating;
    private readonly System.Windows.Controls.TextBox search = new() { Margin = new Thickness(0), MaxLength = 64 };
    // Selected page: a discreet highlight and a bar in the one accent, not the Windows accent block.
    private const string NavItemXaml = "<Style xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" TargetType=\"ListBoxItem\">" +
        "<Setter Property=\"Template\"><Setter.Value><ControlTemplate TargetType=\"ListBoxItem\"><Grid Margin=\"0,1,0,1\" Background=\"Transparent\">" +
        "<Border x:Name=\"Bd\" CornerRadius=\"4\" Background=\"Transparent\"/><Border x:Name=\"Bar\" Width=\"3\" CornerRadius=\"2\" Background=\"#4CC9D6\" HorizontalAlignment=\"Left\" Margin=\"0,9,0,9\" Visibility=\"Collapsed\"/>" +
        "<ContentPresenter Margin=\"10,4,8,4\" VerticalAlignment=\"Center\"/></Grid><ControlTemplate.Triggers>" +
        "<Trigger Property=\"IsMouseOver\" Value=\"True\"><Setter TargetName=\"Bd\" Property=\"Background\" Value=\"#14808080\"/></Trigger>" +
        "<Trigger Property=\"IsSelected\" Value=\"True\"><Setter TargetName=\"Bd\" Property=\"Background\" Value=\"#26808080\"/><Setter TargetName=\"Bar\" Property=\"Visibility\" Value=\"Visible\"/></Trigger>" +
        "</ControlTemplate.Triggers></ControlTemplate></Setter.Value></Setter></Style>";
    internal SettingsWindow(Preferences preferences, Func<string?> apply, Func<bool>? widgetConnected = null, Func<string, string?>? officialName = null, Func<string, DateTimeOffset?>? slotLastRead = null, Action? publishFrames = null)
    {
        this.preferences = preferences; this.apply = apply; this.widgetConnected = widgetConnected ?? (() => false); this.officialName = officialName ?? (_ => null);
        this.slotLastRead = slotLastRead ?? (_ => null);
        this.publishFrames = publishFrames ?? (() => { });
        // servico.json holds the service tuning and the CLI folders and Claude accounts; join them with the profile before any page reads it.
        service = new(preferences, ServicePaths.Resolve(preferences.SourcePath)); service.Open();
        SettingsTheme.Apply(this, preferences.SettingsTheme);
        var work = SystemParameters.WorkArea;
        Title = "NexoBar · Personalizar"; Width = Math.Min(1240, work.Width - 40); Height = Math.Min(780, work.Height - 40); MinWidth = Math.Min(980, work.Width - 40); MinHeight = Math.Min(640, work.Height - 40);
        WindowStartupLocation = WindowStartupLocation.CenterScreen;
        BuildShell();
        System.Diagnostics.Debug.Assert(catalog.Select(p => p.Key).SequenceEqual(AppCommand.Pages), "SettingsWindow.Pages and AppCommand.Pages must list the same keys.");
        Show("overview");
    }
    private bool applied;
    // Closing with the title-bar X applies the same way Fechar does, only when the pages validate (otherwise nothing is saved, as before).
    protected override void OnClosing(System.ComponentModel.CancelEventArgs e)
    {
        base.OnClosing(e);
        if (applied || e.Cancel) return;
        applied = true; Focus();
        try { if (ValidateAll() is null) Commit(); } catch (Exception ex) when (ex is IOException or UnauthorizedAccessException) { }
    }
    private IReadOnlyList<SettingsPageInfo> Pages(SettingsContext context) =>
    [
        new("overview", "Visão geral", "\uE80F", "faixa bandeja widgets slots atenção apresentação aviso", c => new OverviewPage(c)),
        new("widgets", "Widgets do WidBar", "\uE8A1", "slot slots linhas largura alinhamento modelo identificar arrastar paleta prévia nomes espaço", c => new WidgetsPage(c)),
        new("indicators", "Indicadores", "\uE9D9", "cpu gpu ram ssd disco temperatura nome ordem claude codex kiro copilot antigravity detalhes espaço livre leitura escrita", c => new IndicatorsPage(c)),
        new("stripTray", "Faixa e bandeja", "\uE90E", "faixa bandeja opacidade monitor reservar área útil transparência taskbar", c => new StripTrayPage(c)),
        new("format", "Formato dos valores", "\uE8D2", "memória gpu cotas empilhadas renovação tempo percentual tema escuro", c => new FormatPage(c)),
        new("accounts", "Contas de IA", "\uE77B", "claude codex pasta conta contas login e-mail terminal nova conta", c => new AccountsPage(c)),
        new("service", "Serviço e telemetria", "\uE9D2", "serviço telemetria frequência máquina ia retenção histórico publicar arquivo pasta estado atualizar pedido segundos minutos dias", c => new ServicePage(c)),
        new("about", "Sobre e diagnóstico", "\uE946", "diagnóstico requisitos inicialização iniciar com o windows canal sobre", c => new AboutPage(c)),
    ];
    private void BuildShell()
    {
        var context = new SettingsContext(preferences, apply, widgetConnected, officialName, slotLastRead, publishFrames, this, Show, service);
        catalog = Pages(context);
        foreach (var info in catalog)
        {
            var line = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(4, 5, 4, 5) };
            line.Children.Add(new TextBlock { Text = info.Glyph, FontFamily = new System.Windows.Media.FontFamily("Segoe Fluent Icons, Segoe MDL2 Assets"), Width = 24, FontSize = 15, VerticalAlignment = VerticalAlignment.Center });
            line.Children.Add(new TextBlock { Text = info.Title, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(6, 0, 0, 0) });
            var item = new ListBoxItem { Content = line, Tag = info.Key };
            System.Windows.Automation.AutomationProperties.SetName(item, info.Title);
            navigation.Items.Add(item);
        }
        navigation.ItemContainerStyle = (Style)System.Windows.Markup.XamlReader.Parse(NavItemXaml);
        navigation.SelectionChanged += (_, _) => { if (!navigating && navigation.SelectedItem is ListBoxItem { Tag: string key }) Show(key); };
        var root = new Grid();
        root.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        root.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(240) });
        root.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        var side = new DockPanel { Margin = new Thickness(8, 8, 8, 6) };
        System.Windows.Automation.AutomationProperties.SetName(search, "Pesquisar opção");
        search.TextChanged += (_, _) => FilterNavigation();
        search.KeyDown += (_, e) =>
        {
            if (e.Key == System.Windows.Input.Key.Escape) { search.Clear(); e.Handled = true; }
            else if (e.Key == System.Windows.Input.Key.Enter && navigation.Items.OfType<ListBoxItem>().FirstOrDefault(i => i.Visibility == Visibility.Visible) is { Tag: string first }) { Show(first); e.Handled = true; }
        };
        var searchBox = SettingsControls.WithPlaceholder(search, "Pesquisar opção");
        searchBox.Margin = new Thickness(0, 0, 0, 8);
        DockPanel.SetDock(searchBox, Dock.Top); side.Children.Add(searchBox); side.Children.Add(navigation);
        navigation.Margin = new Thickness(0);
        Grid.SetRow(side, 0); root.Children.Add(side);
        var main = new Border { Background = new System.Windows.Media.SolidColorBrush(SettingsTheme.IsDark ? System.Windows.Media.Color.FromArgb(0x70, 0x27, 0x27, 0x27) : System.Windows.Media.Color.FromArgb(0xA0, 255, 255, 255)),
            BorderBrush = SettingsTheme.CardBorder, BorderThickness = new Thickness(1, 1, 0, 0), CornerRadius = new CornerRadius(8, 0, 0, 0), Child = pageHost };
        Grid.SetColumn(main, 1); root.Children.Add(main);
        var footer = new DockPanel { Margin = new Thickness(0), LastChildFill = true };
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(12, 0, 0, 0) };
        var save = SettingsControls.Primary(this, "Aplicar", () =>
        {
            Focus();
            string? error = Commit();
            if (error is not null) MessageBox.Show(error, "NexoBar");
        });
        var close = new Button { Content = "Fechar", Margin = new Thickness(10, 0, 0, 0), Padding = new Thickness(18, 6, 18, 6), MinWidth = 88 };
        close.Click += (_, _) => { Focus(); string? error = Commit(); if (error is null) { applied = true; Close(); } else MessageBox.Show(error, "NexoBar"); };
        buttons.Children.Add(save); buttons.Children.Add(close);
        DockPanel.SetDock(buttons, Dock.Right); footer.Children.Add(buttons);
        footer.Children.Add(new TextBlock { Text = "Os widgets recebem as mudanças em até 3 s. Fechar pelo X também salva.", Foreground = SettingsTheme.Muted, FontSize = 12, VerticalAlignment = VerticalAlignment.Center, TextWrapping = TextWrapping.Wrap });
        var footerBar = new Border { Padding = new Thickness(20, 10, 20, 10), BorderBrush = SettingsTheme.CardBorder, BorderThickness = new Thickness(0, 1, 0, 0),
            Background = new System.Windows.Media.SolidColorBrush(SettingsTheme.IsDark ? System.Windows.Media.Color.FromArgb(0x90, 0x23, 0x23, 0x23) : System.Windows.Media.Color.FromArgb(0xC0, 0xF3, 0xF3, 0xF3)), Child = footer };
        Grid.SetRow(footerBar, 1); Grid.SetColumnSpan(footerBar, 2); root.Children.Add(footerBar);
        Content = root;
    }
    // Filters the side list by title and by the words of each page; no match leaves the list empty.
    private void FilterNavigation()
    {
        string query = Fold(search.Text.Trim());
        foreach (ListBoxItem item in navigation.Items)
        {
            var info = catalog.First(p => p.Key == (string)item.Tag);
            item.Visibility = query.Length == 0 || Fold(info.Title + " " + info.Keywords).Contains(query) ? Visibility.Visible : Visibility.Collapsed;
        }
    }
    private static string Fold(string text) => new string(text.Normalize(System.Text.NormalizationForm.FormD).Where(c => System.Globalization.CharUnicodeInfo.GetUnicodeCategory(c) != System.Globalization.UnicodeCategory.NonSpacingMark).ToArray()).ToLowerInvariant();

    // Opens a page by key (an unknown or missing key means overview) and asks it to show the slot and the indicator.
    internal void Navigate(string? page, string? slot, string? indicator)
    {
        string key = page is not null && AppCommand.Pages.Contains(page) && catalog.Any(p => p.Key == page) ? page : "overview";
        Show(key);
        if (pages.TryGetValue(key, out var shown)) shown.Focus(slot, indicator);
    }

    // Pages are built once, on first visit, and kept; switching only swaps what the host shows.
    private void Show(string key)
    {
        var info = catalog.FirstOrDefault(p => p.Key == key); if (info is null) return;
        if (!pages.TryGetValue(key, out var page))
            pages[key] = page = info.Create(new SettingsContext(preferences, apply, widgetConnected, officialName, slotLastRead, publishFrames, this, Show, service));
        navigating = true;
        foreach (ListBoxItem item in navigation.Items) if ((string)item.Tag == key) navigation.SelectedItem = item;
        navigating = false;
        pageHost.Child = page.Content;
        page.OnShown();
    }
    // Pages valid: write servico.json first (the profile keeps its mirror either way), then let the bar save. A servico.json problem never blocks Aplicar, Fechar or the X:
    // an unreadable file is already warned about on the service page, and a failed write is shown once.
    private string? lastServiceWarning;
    private string? Commit()
    {
        if (ValidateAll() is { } invalid) return invalid;
        string? serviceError = service.Persist();
        string? error = apply();
        if (serviceError is not null && service.Error is null && serviceError != lastServiceWarning) { lastServiceWarning = serviceError; MessageBox.Show(this, serviceError, "NexoBar"); }
        return error;
    }
    private string? ValidateAll() => SettingsValidation.Folders(preferences) ?? pages.Values.Select(p => p.Validate()).FirstOrDefault(m => m is not null);
}
