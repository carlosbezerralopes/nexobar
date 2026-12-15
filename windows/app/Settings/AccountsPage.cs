using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using NexoBar.Core;
using Button = System.Windows.Controls.Button;
using MessageBox = System.Windows.MessageBox;
using Orientation = System.Windows.Controls.Orientation;
using TextBox = System.Windows.Controls.TextBox;

namespace NexoBar.Windows;

// CLI folders and Claude accounts (kept in servico.json by ServiceBinding, written when the window applies). NexoBar never reads a password or token: it opens a terminal for the person to sign in
// and asks `claude auth status` one account at a time. The full e-mail is read here and nowhere else.
internal sealed class AccountsPage : ISettingsPage
{
    private readonly SettingsContext context;
    private readonly Preferences preferences;
    private readonly StackPanel accountList = new();
    private readonly TextBlock claudeNote = SettingsControls.Note("", warn: true), codexNote = SettingsControls.Note("", warn: true);
    private readonly TextBlock cadenceNote = SettingsControls.Note("");
    private readonly Dictionary<string, ClaudeAccountState> accountStates = [];
    private readonly Dictionary<string, TextBlock> stateBlocks = [];
    private readonly Dictionary<string, Border> stateBadges = [];
    private readonly Dictionary<string, string> statePrefixes = [];
    private readonly ClaudeAuthProbe authProbe = new();
    private readonly ClaudeTerminal claudeTerminal = new();
    private Button? createButton, addButton;
    private bool loginPending, verifying, shownOnce;
    private string snapshot = "";
    private string AccountSnapshot() => string.Join("\n", preferences.ClaudeAccounts.Select(a => a.ConfigDir + "|" + a.Label));
    private static string Home => Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
    public FrameworkElement Content { get; }

    public AccountsPage(SettingsContext context)
    {
        this.context = context; preferences = context.Preferences;
        var root = new StackPanel { Margin = new Thickness(28, 22, 28, 18) };
        SettingsControls.PageTitle("Contas de IA", "O NexoBar não lê senha nem token. Ele só abre o terminal para você entrar e consulta o uso pela sessão que já existe.", root);

        root.Children.Add(SettingsControls.Section("Pastas das CLIs"));
        root.Children.Add(SettingsControls.Note("O Claude precisa de uma pasta que você já tenha aberto e aprovado no Claude Code. Escolher a pasta aqui não concede essa aprovação, e a consulta falha se o Claude pedir login, aprovação ou configuração inicial. Nenhuma pasta pessoal é escolhida sozinha."));
        root.Children.Add(FolderRow("Claude", "Obrigatória quando o Claude está ligado", preferences.ClaudeWorkingDirectory, value => preferences.ClaudeWorkingDirectory = value, claudeNote));
        root.Children.Add(FolderRow("Codex", "Opcional", preferences.CodexWorkingDirectory, value => preferences.CodexWorkingDirectory = value, codexNote));
        RefreshFolderNote();

        root.Children.Add(SettingsControls.Section("Contas do Claude"));
        root.Children.Add(SettingsControls.Note("Cada conta tem uma pasta própria de configuração e vira um indicador. O NexoBar só cria a pasta vazia e abre o terminal para você entrar; ele não lê nem guarda senha ou token. Contas que já estão logadas em pastas como ~\\.claude e ~\\.claude-<nome> são detectadas sozinhas, e contas repetidas não são consultadas duas vezes."));
        root.Children.Add(cadenceNote);
        root.Children.Add(accountList);
        root.Children.Add(NewAccountRow());
        root.Children.Add(SettingsControls.Note("E-mail completo só nesta página. No widget, nos logs e no diagnóstico ele aparece mascarado."));
        Content = new ScrollViewer { Content = root, VerticalScrollBarVisibility = ScrollBarVisibility.Auto };

        RebuildAccounts();
        // Back from the terminal: check the accounts again, as the login may have finished.
        context.Owner.Activated += (_, _) =>
        {
            if (!loginPending) return;
            loginPending = false; accountStates.Clear(); _ = VerifyAccounts();
        };
    }

    public void OnShown()
    {
        cadenceNote.Text = $"Consulta temporária a cada {context.Service.Tuning.AiMinutes} min (página Serviço e telemetria) ou por Atualizar Claude, uma conta por vez; nenhum terminal fica aberto entre as consultas. As pastas e as contas ficam no servico.json.";
        RefreshFolderNote();
        // Accounts may change elsewhere; rebuild when the list differs.
        if (AccountSnapshot() != snapshot) RebuildAccounts();
        if (shownOnce) return;
        shownOnce = true;
        _ = VerifyAccounts();
    }

    // The shell validates the folders on every save; this page only shows the reason next to the fields.
    private void RefreshFolderNote()
    {
        bool claudeOn = preferences.Indicators.Any(p => ClaudeSources.IsClaudeId(p.Id) && p.Enabled);
        Show(claudeNote, CLIWorkingDirectories.Validate(preferences.ClaudeWorkingDirectory, claudeOn, "Claude"));
        Show(codexNote, CLIWorkingDirectories.Validate(preferences.CodexWorkingDirectory, false, "Codex"));
        static void Show(TextBlock note, string? message) { note.Text = message ?? ""; note.Visibility = message is null ? Visibility.Collapsed : Visibility.Visible; }
    }

    private UIElement FolderRow(string title, string description, string? value, Action<string?> set, TextBlock error)
    {
        var folder = new TextBox { Text = value ?? "", Width = 300, MaxLength = 4096, VerticalAlignment = VerticalAlignment.Center };
        AutomationProperties.SetName(folder, "Pasta de trabalho do " + title);
        folder.TextChanged += (_, _) => { set(string.IsNullOrWhiteSpace(folder.Text) ? null : folder.Text.Trim()); RefreshFolderNote(); };
        var choose = new Button { Content = "Escolher…", Padding = new Thickness(12, 4, 12, 4), Margin = new Thickness(8, 0, 0, 0), VerticalAlignment = VerticalAlignment.Center };
        choose.Click += (_, _) =>
        {
            var dialog = new Microsoft.Win32.OpenFolderDialog { Title = "Escolha uma pasta já confiável no cliente", Multiselect = false };
            if (dialog.ShowDialog(context.Owner) == true) folder.Text = dialog.FolderName;
        };
        var controls = new StackPanel { Orientation = Orientation.Horizontal };
        controls.Children.Add(SettingsControls.WithPlaceholder(folder, "Nenhuma pasta escolhida")); controls.Children.Add(choose);
        var box = new StackPanel();
        box.Children.Add(SettingsControls.Row(title, description, controls)); box.Children.Add(error);
        return box;
    }

    private void Replace(string id, Func<IndicatorPreference, IndicatorPreference> change)
    {
        int index = preferences.Indicators.FindIndex(p => p.Id == id);
        if (index >= 0) preferences.Indicators[index] = change(preferences.Indicators[index]);
    }

    private Border NewAccountRow()
    {
        var name = new TextBox { Width = 190, MaxLength = 40, ToolTip = "Nome da conta (vira ~\\.claude-<nome>); vazio usa conta<n>" };
        AutomationProperties.SetName(name, "Nome da nova conta");
        var count = new TextBox { Text = "1", Width = 40, MaxLength = 1, Margin = new Thickness(8, 0, 0, 0), ToolTip = "Quantas contas criar (1 a 8); com mais de uma, só as pastas são criadas" };
        AutomationProperties.SetName(count, "Quantidade de contas");
        var create = createButton = new Button { Content = "Nova conta", Padding = new Thickness(14, 4, 14, 4), Margin = new Thickness(8, 0, 0, 0),
            ToolTip = "Cria a pasta ~\\.claude-<nome> (oculta), cadastra e abre o terminal de login", IsEnabled = preferences.ClaudeAccounts.Count < ClaudeSources.MaximumAccounts };
        var add = addButton = new Button { Content = "Adicionar pasta existente…", Padding = new Thickness(14, 4, 14, 4), Margin = new Thickness(8, 0, 0, 0),
            IsEnabled = preferences.ClaudeAccounts.Count < ClaudeSources.MaximumAccounts };
        create.Click += (_, _) =>
        {
            int quantity = int.TryParse(count.Text, out int n) ? Math.Clamp(n, 1, ClaudeSources.MaximumAccounts) : 1;
            ClaudeAccount? last = null;
            try
            {
                for (int i = 0; i < quantity; i++)
                {
                    string label = name.Text.Trim();
                    last = ClaudeAccountHelper.CreateAccount(preferences, Home, quantity == 1 || label.Length == 0 ? label : label + " " + (i + 1)) ?? last;
                    if (last is not null) Replace(last.Id, x => x with { Enabled = true });
                }
            }
            catch (Exception e) when (e is IOException or UnauthorizedAccessException) { MessageBox.Show(context.Owner, "Não foi possível criar a pasta: " + e.Message, "NexoBar"); }
            RebuildAccounts();
            if (quantity == 1 && last is not null) StartLogin(last);
        };
        add.Click += (_, _) =>
        {
            var dialog = new Microsoft.Win32.OpenFolderDialog { Title = "Escolha a pasta CLAUDE_CONFIG_DIR da conta (entre uma vez nela com /login)", Multiselect = false };
            if (dialog.ShowDialog(context.Owner) != true || ClaudeSources.Normalize(dialog.FolderName) is not { } folder) return;
            preferences.IgnoredClaudeDirs.RemoveAll(d => string.Equals(ClaudeSources.Normalize(d), folder, StringComparison.OrdinalIgnoreCase));
            preferences.ClaudeAccounts.Add(new("Claude " + (preferences.ClaudeAccounts.Count + 2), folder));
            preferences.SyncClaudeAccounts();
            if (preferences.ClaudeAccounts.LastOrDefault() is { } added) Replace(added.Id, x => x with { Enabled = true });
            RebuildAccounts();
        };
        var controls = new StackPanel { Orientation = Orientation.Horizontal };
        controls.Children.Add(name); controls.Children.Add(count); controls.Children.Add(create); controls.Children.Add(add);
        return SettingsControls.Row("Nova conta", "Cria ~\\.claude-<nome> e abre o terminal de login. Com várias contas, só as pastas são criadas: use \"Entrar / refazer login\" em cada uma.", controls);
    }

    private void RefreshLimits()
    {
        bool room = preferences.ClaudeAccounts.Count < ClaudeSources.MaximumAccounts;
        if (createButton is not null) createButton.IsEnabled = room;
        if (addButton is not null) addButton.IsEnabled = room;
    }

    // Rebuilds only the account list; the rest of the page, its focus and its scroll stay.
    private void RebuildAccounts()
    {
        accountList.Children.Clear(); stateBlocks.Clear(); stateBadges.Clear(); snapshot = AccountSnapshot();
        var desktop = ClaudeSources.DesktopIdentity();
        string? desktopSource = preferences.DesktopSourceId(desktop);
        if (desktop is not null && desktopSource is null)
            accountList.Children.Add(SettingsControls.Note("Conta do Claude Desktop (id " + desktop.Masked.Replace("conta ", "") + ") sem terminal logado: para ver o uso, use \"Nova conta\" com o nome Desktop e entre com ela no terminal. A pasta .claude-desktop é detectada sozinha ao reabrir estas opções."));
        accountList.Children.Add(AccountCard(null, desktopSource));
        foreach (var account in preferences.ClaudeAccounts.ToArray()) accountList.Children.Add(AccountCard(account, desktopSource));
        RefreshLimits();
    }

    // Full e-mail is shown only here, so the person remembers which account is in each slot; everywhere else it stays masked.
    private string AccountPrefix(string origin, string id, string? configDir, string? desktopSource)
    {
        var identity = ClaudeSources.Identity(configDir, Home);
        string who = identity?.Email ?? (id == desktopSource ? "conta do Desktop" : "sem conta logada");
        return origin + " · " + who;
    }

    private Border AccountCard(ClaudeAccount? account, string? desktopSource)
    {
        string id = account?.Id ?? ClaudeSources.MainId;
        var stack = new StackPanel();
        var header = new DockPanel { Margin = new Thickness(0, 0, 0, 2) };
        var badge = new Border { VerticalAlignment = VerticalAlignment.Center };
        stateBadges[id] = badge; SetBadge(id, accountStates.TryGetValue(id, out var shown) ? shown.Kind : null);
        DockPanel.SetDock(badge, Dock.Right); header.Children.Add(badge);
        if (account is null)
            header.Children.Add(new TextBlock { Text = "Claude · conta principal (~\\.claude)", FontWeight = FontWeights.SemiBold, VerticalAlignment = VerticalAlignment.Center });
        else
        {
            var label = new TextBox { Text = account.Label, MaxLength = 64, Width = 170, Margin = new Thickness(0, 0, 8, 0), ToolTip = "Nome do indicador" };
            AutomationProperties.SetName(label, "Nome do indicador da conta");
            DockPanel.SetDock(label, Dock.Left); header.Children.Add(label);
            var dir = new TextBox { Text = account.ConfigDir, MaxLength = 260, ToolTip = "Pasta CLAUDE_CONFIG_DIR" };
            AutomationProperties.SetName(dir, "Pasta CLAUDE_CONFIG_DIR");
            header.Children.Add(dir);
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
                preferences.SyncClaudeAccounts(); RebuildAccounts();
            };
        }
        stack.Children.Add(header);

        string origin = account is null ? "Principal" : account.Detected ? "Detectada automaticamente" : "Cadastrada";
        var state = new TextBlock { FontSize = 12, Foreground = SettingsTheme.Muted, TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 2, 0, 8) };
        statePrefixes[id] = AccountPrefix(origin, id, account?.ConfigDir, desktopSource);
        state.Text = statePrefixes[id] + " · " + (accountStates.TryGetValue(id, out var known) ? known.Text : id == desktopSource ? "conta do Claude Desktop · verificando…" : "verificando…");
        stateBlocks[id] = state; stack.Children.Add(state);

        var buttons = new WrapPanel();
        Button Make(string text, string tip, Action click, bool danger = false)
        {
            var button = new Button { Content = text, ToolTip = tip, Margin = new Thickness(0, 0, 8, 4), Padding = new Thickness(12, 4, 12, 4) };
            if (danger) button.Foreground = SettingsTheme.Danger;
            button.Click += (_, _) => click(); buttons.Children.Add(button); return button;
        }
        Make("Entrar / refazer login", "Abre um terminal com esta conta; você faz o login lá", () => StartLogin(account));
        Make("Verificar", "Confere o login, a confiança da pasta e duplicidade", () => _ = VerifyAccounts(id));
        if (account is not null)
        {
            Make("Remover do NexoBar", "Tira do NexoBar; a pasta e o login ficam como estão", () =>
            {
                // Detection also scans ~\.claude*, so a removed account (detected or created here) would come back; the folder itself stays on disk.
                preferences.IgnoreClaudeAccount(account.ConfigDir); RebuildAccounts();
            });
            if (ClaudeAccountHelper.CanDeleteFolder(Home, account.ConfigDir))
                Make("Apagar pasta…", "Apaga a pasta da conta do disco (pede confirmação)", () =>
                {
                    if (MessageBox.Show(context.Owner, "Apagar do disco a pasta " + account.ConfigDir + " e o login desta conta?\nIsso não pode ser desfeito.", "NexoBar · apagar pasta", MessageBoxButton.YesNo, MessageBoxImage.Warning, MessageBoxResult.No) != MessageBoxResult.Yes) return;
                    if (!ClaudeAccountHelper.DeleteFolder(Home, account.ConfigDir)) { MessageBox.Show(context.Owner, "Não foi possível apagar a pasta.", "NexoBar"); return; }
                    preferences.IgnoreClaudeAccount(account.ConfigDir); RebuildAccounts();
                }, danger: true);
        }
        stack.Children.Add(buttons);
        return SettingsControls.Card(stack);
    }

    // The seal of an account: what the check found, in one word.
    private void SetBadge(string id, string? kind)
    {
        if (!stateBadges.TryGetValue(id, out var holder)) return;
        holder.Child = kind switch
        {
            "ok" => SettingsControls.Pill("OK", "ok"), "nologin" => SettingsControls.Pill("Sem login", "warn"), "duplicate" => SettingsControls.Pill("Duplicada", "warn"),
            "trust" => SettingsControls.Pill("Falta confiança da pasta", "warn"), "error" => SettingsControls.Pill("Erro", "warn"), _ => SettingsControls.Pill("Verificando…")
        };
    }

    private void StartLogin(ClaudeAccount? account)
    {
        string? folder = account?.Folder ?? preferences.ClaudeWorkingDirectory;
        if (string.IsNullOrWhiteSpace(folder)) { MessageBox.Show(context.Owner, "Escolha antes a pasta de trabalho do Claude em \"Pastas das CLIs\" (ela precisa ser confiável).", "NexoBar"); return; }
        string? binary = OwnedCommand.Locate("claude");
        if (binary is null) { MessageBox.Show(context.Owner, "claude.exe nativo não encontrado. Instale o Claude Code e tente de novo.", "NexoBar"); return; }
        if (ClaudeAccountHelper.Login(claudeTerminal, account?.ConfigDir, folder, binary)) loginPending = true;
        else MessageBox.Show(context.Owner, "Não foi possível abrir o terminal.", "NexoBar");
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
                SetBadge(id, null);
                var state = await ClaudeAccountHelper.Verify(preferences, id, authProbe, Home, desktop, CancellationToken.None);
                accountStates[id] = state;
                SetBadge(id, state.Kind);
                // The e-mail is read again here: a login finished in the terminal changes it.
                string? dir = id == ClaudeSources.MainId ? null : preferences.ClaudeAccounts.FirstOrDefault(a => a.Id == id)?.ConfigDir;
                string origin = statePrefixes.GetValueOrDefault(id, "").Split(" · ")[0];
                statePrefixes[id] = AccountPrefix(origin, id, dir, preferences.DesktopSourceId(desktop));
                if (stateBlocks.TryGetValue(id, out block)) block.Text = statePrefixes[id] + " · " + state.Text;
            }
        }
        finally { verifying = false; }
    }
}
