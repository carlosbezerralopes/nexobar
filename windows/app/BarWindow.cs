using System.ComponentModel;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Threading;
using NexoBar.Core;
using Application = System.Windows.Application;
using Button = System.Windows.Controls.Button;
using ContextMenu = System.Windows.Controls.ContextMenu;
using Orientation = System.Windows.Controls.Orientation;
using MenuItem = System.Windows.Controls.MenuItem;
using ToolTip = System.Windows.Controls.ToolTip;

namespace NexoBar.Windows;

internal sealed class BarWindow : Window, IDisposable
{
    private readonly string preferencesPath;
    // The old in-process collectors exist only while no NexoBar service writes the telemetry files (see ServiceState); they are created on first use.
    private HardwareReader? hardware;
    private AIReader? ai;
    private readonly CancellationTokenSource lifetime = new();
    // Token of the collectors of the current mode; replaced when a service takes over, so a late result of a query started before is dropped.
    private CancellationTokenSource collection;
    private readonly ServicePaths servicePaths;
    private readonly TelemetryEnvironment telemetry;
    private readonly ServiceWatcher watcher;
    private ServiceView? view;
    private ServiceState serviceState = ServiceState.Absent;
    private bool serviceExpected;
    private string serviceDetail = "Sem serviço NexoBar";
    private DateTimeOffset lastViewTime;
    private readonly Dictionary<string, DateTimeOffset> observedQuota = [];
    private readonly DispatcherTimer refresh;
    private readonly System.Windows.Forms.NotifyIcon tray;
    private readonly IndicatorTray indicatorTray;
    // One read-only channel per slot plus the legacy one; the workers only read the immutable frame set published by UpdateDisplays.
    private readonly Dictionary<string, DisplayBridgeServer> displayBridges = [];
    private SlotFrameSet displayFrames;
    private readonly ResetWatcher resets = new();
    private readonly Dictionary<string, Reading> readings = [];
    private readonly HashSet<string> pending = [];
    private readonly Dictionary<string, DateTimeOffset> nextPoll = [];
    private readonly History history = new();
    private readonly Preferences preferences;
    private bool sensorsPending, exiting, disposed;
    private string? saveError;
    private DetailWindow? detail;
    private SettingsWindow? settings;
    private AppBarDock? docking;
    private int openMenus;
    private readonly bool isolated;
    private readonly string? exportOverride;
    private readonly string exportDefault;
    private readonly DispatcherTimer exportTimer;
    internal BarWindow(string directory, bool isolated = false, string? exportTelemetryPath = null)
    {
        this.isolated = isolated;
        exportOverride = exportTelemetryPath;
        // Isolated runs (--data-directory) never write to the real home folder.
        exportDefault = isolated ? Path.Combine(directory, "telemetria", "atual.json") : TelemetryExport.DefaultPath(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile));
        preferencesPath = Path.Combine(directory, "indicators.json");
        preferences = Preferences.Load(preferencesPath);
        // One resolution of the service folders for the strip, the Options, the requests and the query lock: an isolated run (--data-directory) keeps them
        // beside its profile unless TELEMETRIA_DIR names one, so tests never meet the real service.
        servicePaths = ServicePaths.Resolve(preferencesPath);
        telemetry = TelemetryEnvironment.For(servicePaths);
        collection = CancellationTokenSource.CreateLinkedTokenSource(lifetime.Token);
        watcher = new ServiceWatcher(Dispatcher, () => Tick());
        Title = "NexoBar"; WindowStyle = WindowStyle.None; ResizeMode = ResizeMode.NoResize;
        ShowInTaskbar = false; ShowActivated = false; Topmost = true;
        AllowsTransparency = true; SizeToContent = SizeToContent.Manual;
        SourceInitialized += (_, _) => { DesktopIntegration.NonActivating(this); docking = new AppBarDock(this, () => Render()); };
        Loaded += (_, _) => { Tick(); };
        Closing += OnClosing;
        tray = new System.Windows.Forms.NotifyIcon { Icon = AppIcon(), Text = "NexoBar · configurações e sair (sempre disponível)", Visible = true };
        var trayMenu = new System.Windows.Forms.ContextMenuStrip();
        trayMenu.Items.Add("Mostrar faixa", null, (_, _) => Dispatcher.Invoke(Recover));
        var barToggle = trayMenu.Items.Add("Faixa fixa", null, (_, _) => Dispatcher.Invoke(() => ToggleDisplay("bar"))) as System.Windows.Forms.ToolStripMenuItem;
        var trayToggle = trayMenu.Items.Add("Indicadores na bandeja", null, (_, _) => Dispatcher.Invoke(() => ToggleDisplay("tray"))) as System.Windows.Forms.ToolStripMenuItem;
        var widgetToggle = trayMenu.Items.Add("Widget WidBar", null, (_, _) => Dispatcher.Invoke(() => ToggleDisplay("widget"))) as System.Windows.Forms.ToolStripMenuItem;
        var autoStartToggle = isolated ? null : trayMenu.Items.Add("Iniciar com o Windows", null, (_, _) => Dispatcher.Invoke(ToggleAutoStart)) as System.Windows.Forms.ToolStripMenuItem;
        trayMenu.Opening += (_, _) => { barToggle!.Checked = preferences.Displays.BarEnabled; trayToggle!.Checked = preferences.Displays.TrayEnabled; widgetToggle!.Checked = preferences.Displays.WidgetEnabled; if (autoStartToggle is not null) autoStartToggle.Checked = AutoStart.Enabled; };
        trayMenu.Items.Add("Personalizar barra…", null, (_, _) => Dispatcher.Invoke(OpenSettings));
        trayMenu.Items.Add("Atualizar Claude", null, (_, _) => Dispatcher.Invoke(RefreshClaude));
        trayMenu.Items.Add("Reler cotas", null, (_, _) => Dispatcher.Invoke(Reread));
        trayMenu.Items.Add("Sair", null, (_, _) => Dispatcher.Invoke(Quit));
        tray.ContextMenuStrip = trayMenu;
        tray.MouseClick += (_, e) => { if (e.Button == System.Windows.Forms.MouseButtons.Left) Dispatcher.Invoke(OpenSettings); };
        indicatorTray = new IndicatorTray(OpenDetail, OpenSettings, Reread, Quit);
        displayFrames = Frames();
        string? isolation = isolated ? Path.GetFullPath(directory) : null;
        displayBridges[""] = new DisplayBridgeServer(() => Volatile.Read(ref displayFrames).Legacy, isolation);
        foreach (string slotId in WidgetSlotOps.Ids)
            displayBridges[slotId] = new DisplayBridgeServer(() => Volatile.Read(ref displayFrames).For(slotId), isolation, slotId);
        refresh = new DispatcherTimer(TimeSpan.FromSeconds(3), DispatcherPriority.Background, (_, _) => Tick(), Dispatcher);
        refresh.Start();
        exportTimer = new DispatcherTimer(TimeSpan.FromSeconds(TelemetryExport.CadenceSeconds), DispatcherPriority.Background, (_, _) => ExportTelemetry(), Dispatcher);
        exportTimer.Start();
    }
    internal void Start()
    {
        // Create the message hooks without briefly showing a disabled bar.
        new System.Windows.Interop.WindowInteropHelper(this).EnsureHandle();
        bool detected = preferences.DetectClaudeAccounts();
        // The profile's folders and accounts go to servico.json once, before the service (which reads only that file) has to guess them.
        if (!preferences.ServiceMigrated)
        {
            string? failure = ServiceBinding.MigrateIfNeeded(preferences, servicePaths);
            if (failure is null) detected = true; else System.Diagnostics.Trace.TraceWarning("NexoBar: migração para servico.json adiada: " + failure);
        }
        if (detected) Save();
        if (!isolated) ProtocolRegistration.RepairIfOwned();
        // A file left by a previous run would look live on the Mac: with the option off, remove the one this exporter wrote.
        if (exportOverride is null && !preferences.ExportTelemetry) _ = Task.Run(() => StopExport(exportDefault));
        if (preferences.Displays.BarEnabled) Show(); else Tick();
    }
    private void Tick()
    {
        if (disposed) return;
        var now = DateTimeOffset.UtcNow;
        history.Prune(now);
        watcher.Ensure(telemetry.Folders);
        ApplyService(ServiceFiles.Probe(telemetry, now, view), now);
        if (ServiceFallback.ShouldCollect(serviceState, serviceExpected)) Collect(now);
        UpdateDisplays();
        Render();
        detail?.Refresh();
    }
    // Opt-in: only the latest physical readings, no history. Writes and deletes share one lock and one flag, so a slow
    // write never recreates the file after it was removed; a leftover file would look live on the Mac, so Quit and
    // turning the option off delete it (only if this exporter wrote it).
    private readonly object exportLock = new();
    private bool exportActive;
    private void ExportTelemetry()
    {
        if (disposed) return;
        bool enabled = exportOverride is not null || preferences.ExportTelemetry;
        string path = exportOverride ?? exportDefault;
        if (!enabled)
        {
            if (exportActive) _ = Task.Run(() => StopExport(path));
            return;
        }
        // With a service producing the files, the app has no readings of its own and the file belongs to the service.
        if (!ServiceFallback.ShouldCollect(serviceState, serviceExpected)) return;
        string json;
        try
        {
            var version = typeof(BarWindow).Assembly.GetName().Version;
            json = TelemetryExport.Build(readings.Values.ToArray(), Environment.MachineName, DateTimeOffset.Now, Environment.TickCount64 / 1000d,
                "nexobar-windows/" + (version is null ? "0" : $"{version.Major}.{version.Minor}.{version.Build}"));
        }
        catch (Exception) { return; }
        _ = Task.Run(() => { lock (exportLock) { exportActive = true; TelemetryExport.Write(path, json); } });
    }
    private void StopExport(string path) { lock (exportLock) { exportActive = false; TelemetryExport.RemoveOwn(path); } }
    // The collectors of the app itself: the behavior before the service, kept only while no service has ever written here (ServiceFallback).
    private void Collect(DateTimeOffset now)
    {
        if (!sensorsPending)
        {
            sensorsPending = true;
            _ = ReadSensors(collection.Token);
        }
        foreach (var pref in preferences.Indicators.Where(p => p.Enabled && Preferences.IsProvider(p.Id)).ToArray())
        {
            if (pending.Contains(pref.Id) || nextPoll.GetValueOrDefault(pref.Id) > now) continue;
            pending.Add(pref.Id);
            nextPoll[pref.Id] = now.AddMinutes(ClaudeSources.IsClaudeId(pref.Id) ? 5 : 1);
            _ = ReadAI(pref.Id, collection.Token);
        }
    }
    // Service mode change: a service that appears stops the collectors (and drops what they were running); one that goes away starts them again.
    private void ApplyService(ServiceProbe probe, DateTimeOffset now)
    {
        bool wasCollecting = ServiceFallback.ShouldCollect(serviceState, serviceExpected);
        serviceState = probe.State; serviceExpected = probe.ServiceExpected; serviceDetail = probe.Detail;
        bool collecting = ServiceFallback.ShouldCollect(serviceState, serviceExpected);
        // No service writing: the last files are history, not a reading (the unavailable text names the stopped service).
        if (serviceState == ServiceState.Absent) view = null;
        if (wasCollecting && !collecting)
        {
            collection.Cancel(); collection = CancellationTokenSource.CreateLinkedTokenSource(lifetime.Token);
            pending.Clear(); nextPoll.Clear(); readings.Clear(); sensorsPending = false;
        }
        else if (!wasCollecting && collecting)
        {
            view = null; observedQuota.Clear(); readings.Clear(); nextPoll.Clear();
        }
        if (probe.View is { } fresh && !ReferenceEquals(fresh, view)) { view = fresh; OnNewView(fresh, now); }
    }
    // A new set of files: identities first (R4c), then the new devices, the history and the renewal alerts.
    private void OnNewView(ServiceView current, DateTimeOffset now)
    {
        bool changed = DeviceIdMigration.Apply(preferences, current.Gpus);
        changed |= preferences.Discover(current.HardwareReadings.Where(r => Preferences.IsDevice(r.Id)));
        if (changed) Save();
        if (current.At != lastViewTime)
        {
            lastViewTime = current.At;
            foreach (var reading in current.HardwareReadings) history.Add(reading, current.At);
        }
        foreach (var pref in preferences.Indicators.Where(p => p.Enabled && Preferences.IsProvider(p.Id)))
        {
            var reading = current.Quota(pref.Id, pref.Label, now);
            if (reading.Unavailable is not null || observedQuota.TryGetValue(pref.Id, out var seen) && seen == reading.CapturedAt) continue;
            observedQuota[pref.Id] = reading.CapturedAt;
            NotifyRenewals(reading);
        }
    }
    private void NotifyRenewals(Reading value)
    {
        var renewed = resets.Observe(value);
        if (preferences.ResetAlerts && renewed.Count > 0)
            tray.ShowBalloonTip(5000, "NexoBar · renovação confirmada", value.Name + ": " + string.Join(", ", renewed), System.Windows.Forms.ToolTipIcon.Info);
    }
    private async Task ReadSensors(CancellationToken token)
    {
        try
        {
            hardware ??= new();
            var reader = hardware;
            var values = await Task.Run(reader.Read, token);
            if (disposed || token.IsCancellationRequested) return;
            // Until the profile is migrated the old collector names a GPU by its LibreHardwareMonitor id; a migrated one is told by its alias.
            values = values.Select(r => Preferences.IsDevice(r.Id) ? r with { Id = preferences.CanonicalId(r.Id) } : r).ToArray();
            var oldGpu = readings.Keys.Where(Preferences.IsDevice).ToArray();
            foreach (string id in oldGpu) if (!values.Any(r => r.Id == id)) readings.Remove(id);
            foreach (var reading in values) { readings[reading.Id] = reading; history.Add(reading, DateTimeOffset.UtcNow); }
            if (preferences.Discover(values)) Save();
        }
        catch (OperationCanceledException) { }
        catch (Exception) when (!token.IsCancellationRequested) { readings["cpu"] = new("cpu", "CPU", DateTimeOffset.UtcNow, Unavailable: "Falha ao ler sensores"); }
        finally
        {
            if (!token.IsCancellationRequested) { sensorsPending = false; if (!disposed) { Render(); detail?.Refresh(); } }
        }
    }
    private string? FolderFor(string id) => id == ClaudeSources.MainId ? preferences.ClaudeWorkingDirectory :
        ClaudeSources.IsClaudeId(id) ? (preferences.ClaudeAccounts.FirstOrDefault(a => a.Id == id) is { } account ? (account.Folder ?? preferences.ClaudeWorkingDirectory) + "|" + account.ConfigDir : null) :
        id == "codex" ? preferences.CodexWorkingDirectory : null;
    private async Task ReadAI(string id, CancellationToken token)
    {
        string? folder = FolderFor(id);
        ai ??= new(preferences);
        var reader = ai;
        // Process/pipe operations start on a worker; CLI activity never blocks the WPF dispatcher. Every query takes the service's per-client lock in the
        // effective folder (ServiceFallback.GuardedQuery): a query the service holds is not doubled. The fallback leaves at the cutover (W6).
        var value = await Task.Run(() => ServiceFallback.GuardedQuery(servicePaths.EffectiveDirectory(), ClaudeSources.IsClaudeId(id) ? "claude" : id,
            () => reader.Read(id, token), () => AIReader.Unavailable(id, DateTimeOffset.UtcNow, "Outra consulta desta conta está em andamento")), token).ContinueWith(t =>
            t.Status == TaskStatus.RanToCompletion ? t.Result : AIReader.Unavailable(id, DateTimeOffset.UtcNow, "Consulta cancelada"), TaskScheduler.Default);
        // A service took over while the query ran: its result is not shown, so the file stays the only source.
        if (disposed || token.IsCancellationRequested) return;
        pending.Remove(id);
        string? currentFolder = FolderFor(id);
        if (folder != currentFolder) { readings.Remove(id); nextPoll.Remove(id); Tick(); return; }
        readings[id] = value;
        NotifyRenewals(value);
        Render(); detail?.Refresh();
    }
    private bool HasReading(string id) => ServiceFallback.ShouldCollect(serviceState, serviceExpected) ? readings.ContainsKey(id) : view?.Has(id) == true;
    private string? HardwareNameOf(string id) =>
        (ServiceFallback.ShouldCollect(serviceState, serviceExpected) ? readings.GetValueOrDefault(id) : view?.Hardware(id, DateTimeOffset.UtcNow)) is { HardwareName: { Length: > 0 } hardwareName } ? hardwareName :
        id == "memory" ? "Memória" : null;
    private Reading Current(string id)
    {
        if (!ServiceFallback.ShouldCollect(serviceState, serviceExpected))
        {
            var at = DateTimeOffset.UtcNow;
            string label = preferences.Indicators.FirstOrDefault(p => p.Id == id)?.Label ?? id;
            if (Preferences.IsProvider(id))
                return view?.Quota(id, label, at) ?? AIReader.Unavailable(id, at, serviceDetail);
            return view?.Hardware(id, at) ?? new(id, label, at, Unavailable: view is null ? serviceDetail : Preferences.IsDevice(id) ? "Dispositivo não encontrado nesta leitura" : "Fonte indisponível");
        }
        if (readings.TryGetValue(id, out var reading))
        {
            if (reading.DuplicateOf is not null) return reading;
            var now = DateTimeOffset.UtcNow;
            if (!Preferences.IsProvider(id) && now - reading.CapturedAt > TimeSpan.FromSeconds(15))
                return new(id, reading.Name, now, Source: reading.Source, Unavailable: "A leitura do sensor não responde há mais de 15s", Vendor: reading.Vendor);
            if (!ClaudeSources.IsClaudeId(id) && Preferences.IsProvider(id) && now - reading.CapturedAt >= TimeSpan.FromMinutes(2))
                return AIReader.Unavailable(id, now, "A consulta da CLI não entregou uma leitura recente");
            if (reading.DuplicateOf is null && ClaudeSources.IsClaudeId(reading.Id) && now - reading.CapturedAt >= TimeSpan.FromMinutes(6)) return AIReader.Unavailable(id, now, "A consulta Claude não entregou cotas recentes");
            if (ClaudeSources.IsClaudeId(reading.Id) && reading.Windows is { Count: > 0 } windows)
            {
                var fresh = windows.Where(w => w.ResetsAt is null || w.ResetsAt > now).ToArray();
                var headline = fresh.FirstOrDefault(w => w.AccountWindow);
                if (headline is null) return AIReader.Unavailable(id, now, "As janelas Claude venceram; aguardando nova consulta");
                reading = reading with { Windows = fresh, Percent = headline.UsedPercent };
            }
            return reading;
        }
        return new(id, preferences.Indicators.FirstOrDefault(p => p.Id == id)?.Label ?? id, DateTimeOffset.UtcNow,
            Unavailable: pending.Contains(id) || sensorsPending ? "Aguardando leitura" : Preferences.IsDevice(id) ? "Dispositivo não encontrado nesta leitura" : "Fonte indisponível");
    }
    private void Render()
    {
        if (disposed) return;
        if (!preferences.Displays.BarEnabled)
        {
            docking?.Release();
            if (IsVisible) Hide();
            return;
        }
        if (!IsVisible) Show();
        if (!IsLoaded || openMenus > 0) return;
        DesktopIntegration.Theme(this);
        var solid = (SolidColorBrush)Background;
        var color = solid.Color;
        var backdrop = new SolidColorBrush(Color.FromArgb((byte)Math.Round(preferences.Displays.BarOpacity * 255), color.R, color.G, color.B));
        Background = Brushes.Transparent;
        var screen = DesktopIntegration.Selected(preferences.MonitorId);
        double maximum = Math.Max(200, screen.Bounds.Width / DesktopIntegration.Scale(screen) - 16);
        var panel = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(3) };
        var missing = new List<IndicatorPreference>();
        double used = 6;
        foreach (var pref in preferences.Indicators.Where(p => p.Enabled && (!Preferences.IsDevice(p.Id) || HasReading(p.Id))))
        {
            var reading = Current(pref.Id);
            var button = IndicatorButton(pref, reading);
            button.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
            double width = button.DesiredSize.Width;
            if (used + width + 56 > maximum) { missing.Add(pref); continue; }
            used += width; panel.Children.Add(button);
        }
        if (missing.Count > 0)
        {
            var more = SmallButton("+" + missing.Count, () => { });
            more.Click += (_, _) =>
            {
                var menu = new ContextMenu { PlacementTarget = more };
                Track(menu);
                foreach (var pref in missing) { var item = new MenuItem { Header = pref.Label }; string id = pref.Id; item.Click += (_, _) => OpenDetail(id); menu.Items.Add(item); }
                menu.IsOpen = true;
            };
            panel.Children.Add(more);
        }
        if (panel.Children.Count == 0) panel.Children.Add(SmallButton("NexoBar", OpenSettings));
        panel.Measure(new Size(maximum, double.PositiveInfinity));
        double height = Math.Clamp(panel.DesiredSize.Height, 34, 82);
        var container = new DockPanel();
        panel.HorizontalAlignment = HorizontalAlignment.Right;
        container.Children.Add(panel);
        Content = new Border { BorderBrush = Foreground, BorderThickness = new Thickness(0.5), Background = backdrop, Child = container };
        ContextMenu = RightMenu();
        Width = maximum + 16; Height = height + 1;
        docking?.Position(screen, Height, preferences.Displays.BarEnabled, preferences.Displays.BarReserveSpace);
    }
    private Button IndicatorButton(IndicatorPreference pref, Reading reading)
    {
        var lines = new StackPanel { Orientation = Orientation.Vertical };
        var strings = Preferences.IsProvider(pref.Id) ? Presentation.QuotaLines(reading, preferences, DateTimeOffset.UtcNow) : Presentation.MetricLines(reading, pref, preferences);
        foreach (string text in strings) lines.Children.Add(new TextBlock { Text = text, FontSize = 11, TextTrimming = TextTrimming.None });
        var row = new StackPanel { Orientation = Orientation.Horizontal };
        if (reading.Id.StartsWith("gpu:", StringComparison.Ordinal)) row.Children.Add(GpuBrandMark.Create(reading, Foreground, compact: true));
        row.Children.Add(new TextBlock { Text = Presentation.Name(pref.Label, reading), FontWeight = FontWeights.SemiBold, Margin = new Thickness(0, 0, 7, 0), VerticalAlignment = VerticalAlignment.Center });
        row.Children.Add(lines);
        var button = new Button { Content = row, Padding = new Thickness(9, 5, 9, 5), Margin = new Thickness(1, 0, 1, 0), Background = Background,
            Foreground = Foreground, BorderThickness = new Thickness(0), Focusable = false, Cursor = System.Windows.Input.Cursors.Hand,
            ToolTip = new ToolTip { Content = pref.Label + " · " + (reading.Unavailable ?? reading.Source) } };
        button.Click += (_, _) => OpenDetail(pref.Id);
        System.Windows.Automation.AutomationProperties.SetName(button, pref.Label + " · abrir detalhes");
        return button;
    }
    private Button SmallButton(string text, Action action)
    {
        var button = new Button { Content = text, Foreground = Foreground, Background = Background, Padding = new Thickness(10, 5, 10, 5), Focusable = false };
        button.Click += (_, _) => action(); return button;
    }
    private ContextMenu RightMenu()
    {
        var menu = new ContextMenu();
        Track(menu);
        Add("Personalizar barra…", OpenSettings);
        Add("Atualizar Claude", RefreshClaude);
        Add("Reler cotas", Reread);
        AddToggle("Faixa fixa", preferences.Displays.BarEnabled, () => ToggleDisplay("bar"));
        AddToggle("Indicadores na bandeja", preferences.Displays.TrayEnabled, () => ToggleDisplay("tray"));
        AddToggle("Widget WidBar", preferences.Displays.WidgetEnabled, () => ToggleDisplay("widget"));
        if (!isolated) AddToggle("Iniciar com o Windows", AutoStart.Enabled, ToggleAutoStart);
        menu.Items.Add(new Separator());
        Add("Sair", Quit);
        return menu;
        void AddToggle(string title, bool selected, Action action) { var item = new MenuItem { Header = title, IsChecked = selected }; item.Click += (_, _) => action(); menu.Items.Add(item); }
        void Add(string title, Action action) { var item = new MenuItem { Header = title }; item.Click += (_, _) => action(); menu.Items.Add(item); }
    }
    private void Track(ContextMenu menu)
    {
        menu.Opened += (_, _) => openMenus++;
        menu.Closed += (_, _) => { openMenus = Math.Max(0, openMenus - 1); Render(); };
    }
    internal void OpenSettings() => OpenSettings(null);
    // A command from the pipe or the arguments: Customize (optionally on a page, slot or indicator) or the detail of an indicator.
    internal void Execute(AppCommand command)
    {
        if (disposed) return;
        if (command.Action == AppCommand.Detail && command.Indicator is { } id) OpenDetail(id);
        else OpenSettings(command);
    }
    internal void OpenSettings(AppCommand? command)
    {
        if (settings is { IsVisible: true })
        {
            if (settings.WindowState == WindowState.Minimized) settings.WindowState = WindowState.Normal;
            settings.Activate();
            // A bare command (second launch with no target) only brings the window forward, on the page the person was on.
            if (command is { Page: not null } or { Slot: not null } or { Indicator: not null }) settings.Navigate(command.Page, command.Slot, command.Indicator);
            return;
        }
        if (preferences.DetectClaudeAccounts()) { Save(); Tick(); }
        string? claudeFolder = preferences.ClaudeWorkingDirectory;
        string? codexFolder = preferences.CodexWorkingDirectory;
        settings = new SettingsWindow(preferences, servicePaths, () =>
        {
            Save();
            if (claudeFolder != preferences.ClaudeWorkingDirectory)
            {
                foreach (string id in readings.Keys.Where(ClaudeSources.IsClaudeId).ToArray()) { readings.Remove(id); nextPoll.Remove(id); }
                claudeFolder = preferences.ClaudeWorkingDirectory;
            }
            if (codexFolder != preferences.CodexWorkingDirectory)
            {
                readings.Remove("codex"); nextPoll.Remove("codex");
                codexFolder = preferences.CodexWorkingDirectory;
            }
            Tick();
            return saveError;
        }, () => displayBridges.Values.Any(b => b.HasClient), HardwareNameOf, SlotLastRead, UpdateDisplays);
        settings.Show();
        if (command is not null) settings.Navigate(command.Page, command.Slot, command.Indicator);
        settings.Activate();
    }
    internal void OpenDetail(string id)
    {
        if (preferences.Indicators.All(p => p.Id != id)) { OpenSettings(new AppCommand(AppCommand.Settings, "indicators")); return; }
        detail?.Close();
        detail = new DetailWindow(() => Current(id), () => preferences.Indicators.First(p => p.Id == id).Label,
            () => history.Get(id, DateTimeOffset.UtcNow), OpenSettings, () => { if (!Ask(ServiceFiles.ClientOf(id))) { nextPoll.Remove(id); } Tick(); });
        detail.Show();
    }
    private void Save()
    {
        try { preferences.Save(preferencesPath); saveError = null; }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { saveError = "Não foi possível salvar as preferências nesta pasta."; }
    }
    // "Atualizar agora" with a service is a request file (pedidos/); the service decides, respecting its own 30 s rule. The UI never queries.
    private bool Ask(string? client)
    {
        if (serviceState == ServiceState.Absent) return false;
        ServiceFiles.Request(servicePaths.EffectiveDirectory(), client);
        return true;
    }
    private void RefreshClaude()
    {
        if (!Ask("claude")) foreach (string id in nextPoll.Keys.Where(ClaudeSources.IsClaudeId).ToArray()) nextPoll.Remove(id);
        Tick();
    }
    private void Reread()
    {
        if (!Ask(null)) { nextPoll.Clear(); hardware?.Rediscover(); }
        Tick();
    }
    private void Recover() { preferences.Displays.BarEnabled = true; Save(); Tick(); }
    private void ToggleDisplay(string mode)
    {
        if (mode == "bar") preferences.Displays.BarEnabled = !preferences.Displays.BarEnabled;
        else if (mode == "tray") preferences.Displays.TrayEnabled = !preferences.Displays.TrayEnabled;
        else preferences.Displays.WidgetEnabled = !preferences.Displays.WidgetEnabled;
        Save(); Tick();
    }
    private void UpdateDisplays()
    {
        var values = preferences.Indicators.Where(p => !Preferences.IsDevice(p.Id) || HasReading(p.Id))
            .Select(p => Current(p.Id)).ToArray();
        indicatorTray.Update(preferences, values);
        Volatile.Write(ref displayFrames, Frames());
    }
    // Last time a widget read the slot's channel (null = none yet); feeds the "lido há N s" status of the options.
    internal DateTimeOffset? SlotLastRead(string slotId)
    {
        DateTimeOffset? own = displayBridges.TryGetValue(slotId, out var bridge) ? bridge.LastClientAt : null;
        // A companion that predates slots reads the legacy channel, which carries Slot 1's identity: count it for slot "1".
        DateTimeOffset? legacy = slotId == "1" && displayBridges.TryGetValue("", out var old) ? old.LastClientAt : null;
        return own is { } a && legacy is { } b ? (a > b ? a : b) : own ?? legacy;
    }
    // Built on the UI thread: slots are mutable and edited there. Nothing leaves the app while the WidBar display is off.
    private SlotFrameSet Frames()
    {
        var indicators = preferences.Displays.WidgetEnabled ? preferences.Indicators.Where(p => p.Enabled &&
            (!Preferences.IsDevice(p.Id) || HasReading(p.Id))).Select(p =>
        {
            var reading = Current(p.Id);
            return SlotSnapshots.Indicator(p, reading, Presentation.Name(p.Label, reading));
        }).ToArray() : [];
        return SlotSnapshots.BuildAll(preferences, indicators, DateTimeOffset.UtcNow);
    }
    private void OnClosing(object? sender, CancelEventArgs e)
    {
        if (!exiting) { e.Cancel = true; preferences.Displays.BarEnabled = false; Save(); docking?.Release(); Hide(); }
    }
    // The tray takes the small-icon size for the current DPI from the multi-size embedded icon.
    internal static System.Drawing.Icon AppIcon()
    {
        using var stream = typeof(BarWindow).Assembly.GetManifestResourceStream("NexoBar.ico");
        return stream is null ? System.Drawing.SystemIcons.Application : new System.Drawing.Icon(stream, System.Windows.Forms.SystemInformation.SmallIconSize);
    }
    private static void ToggleAutoStart()
    {
        try { AutoStart.Set(!AutoStart.Enabled); }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or System.Runtime.InteropServices.COMException)
        { System.Windows.MessageBox.Show(e.Message, "NexoBar · inicialização automática", MessageBoxButton.OK, MessageBoxImage.Warning); }
    }
    private void Quit() { exiting = true; Dispose(); Close(); Application.Current.Shutdown(); }
    public void Dispose()
    {
        if (disposed) return;
        disposed = true; refresh.Stop(); exportTimer.Stop(); StopExport(exportOverride ?? exportDefault); watcher.Dispose(); lifetime.Cancel(); ai?.Dispose(); docking?.Dispose(); foreach (var bridge in displayBridges.Values) bridge.Dispose(); indicatorTray.Dispose(); tray.Visible = false; tray.ContextMenuStrip?.Dispose(); tray.Dispose();
        // Sensor update owns the hardware lock; disposal runs off-dispatcher and cannot freeze shutdown.
        if (hardware is { } reader) _ = Task.Run(reader.Dispose);
        detail?.Close(); settings?.Close();
    }
}
