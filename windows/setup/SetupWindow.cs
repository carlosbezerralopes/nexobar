using System.ComponentModel;
using System.Diagnostics;
using System.Security.Cryptography;
using System.Text.Json.Nodes;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using NexoBar.Setup.Core;

namespace NexoBar.Setup;

public sealed class SetupWindow : Window
{
    readonly StackPanel body = new() { Margin = new Thickness(28) };
    readonly CheckBox bar = Choice("Faixa junto à barra de tarefas"), tray = Choice("Ícones por indicador na bandeja"), widget = Choice("Widget no WidBar");
    readonly CheckBox autostart = Choice("Iniciar NexoBar ao entrar no Windows");
    readonly CheckBox service = Choice("Serviço de telemetria (tarefa \"NexoBar Telemetria\" do usuário, sem janela e sem administrador): mede o hardware e consulta as cotas uma vez para todas as telas");
    // Telemetry only: for a machine with no screen to read the bar. Installs nucleo\ and the task; the app and everything it leaves behind stay out.
    readonly CheckBox onlyService = Choice("Instalar só o serviço de telemetria (sem o aplicativo, a faixa, os atalhos nem o widget)");
    readonly CheckBox sensors = Choice("Temperaturas de CPU e SSD (instala o serviço NexoBar Sensores e o driver PawnIO; pede administrador uma única vez)");
    readonly TextBlock status = new() { TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 16, 0, 10) };
    readonly Button next = new() { Content = "Revisar instalação", Padding = new Thickness(16, 8, 16, 8), HorizontalAlignment = HorizontalAlignment.Left };
    readonly Button cancel = new() { Content = "Cancelar", Padding = new Thickness(16, 8, 16, 8), Margin = new Thickness(12, 0, 0, 0) };
    SetupPayload? payload; readonly PackageDeployment deployment = new(); WindowsInstallServices services = null!;
    InstallEnvironment environment = null!; InstallTransaction transaction = null!; byte[]? observed;
    bool autoChanged, running, reviewing, finished, receiptServiceOnly; CancellationTokenSource? cancellation; string? installedExe;
    static CheckBox Choice(string label) => new() { Content = new TextBlock { Text = label, TextWrapping = TextWrapping.Wrap }, Margin = new Thickness(0, 7, 0, 7) };
    public SetupWindow()
    {
        Title = "Instalar NexoBar 0.7.5"; Width = 700; Height = 650; MinWidth = 600; MinHeight = 480; WindowStartupLocation = WindowStartupLocation.CenterScreen;
        Content = new ScrollViewer { Content = body, VerticalScrollBarVisibility = ScrollBarVisibility.Auto };
        body.Children.Add(new TextBlock { Text = "NexoBar", FontSize = 30, FontWeight = FontWeights.SemiBold });
        body.Children.Add(new TextBlock { Text = "Hardware e cotas à vista · Windows 11 x64", Margin = new Thickness(0, 4, 0, 18) });
        body.Children.Add(onlyService);
        foreach (var control in new[] { bar, tray, widget, autostart, service, sensors }) body.Children.Add(control);
        sensors.IsChecked = true; service.IsChecked = true;
        var store = new Button { Content = "WidBar na Microsoft Store — informações e licença", HorizontalAlignment = HorizontalAlignment.Left, Margin = new Thickness(0, 8, 0, 8) };
        store.Click += (_, _) => OpenUrl(PackageDeployment.StoreUrl); body.Children.Add(store);
        body.Children.Add(new TextBlock { Text = "WidBar é um produto separado. Ao selecionar Widget e instalar, você solicita a instalação do host oficial pela Store/winget, conforme os termos exibidos na Store. O companion NexoBar será instalado para seu usuário. Nenhuma consulta de IA será feita pelo instalador.", TextWrapping = TextWrapping.Wrap });
        body.Children.Add(status); var buttons = new StackPanel { Orientation = Orientation.Horizontal }; buttons.Children.Add(next); buttons.Children.Add(cancel); body.Children.Add(buttons);
        autostart.Click += (_, _) => autoChanged = true;
        foreach (var choice in new[] { bar, tray, widget, autostart, service, sensors, onlyService }) choice.Click += (_, _) => {
            if (ReferenceEquals(choice, onlyService)) ApplyMode();
            if (reviewing) { reviewing = false; next.Content = "Revisar instalação"; status.Text = "Escolhas alteradas. Revise novamente antes de instalar."; }
        };
        next.Click += async (_, _) => { if (finished) { Close(); return; } if (!reviewing) Review(); else await Install(); };
        cancel.Click += (_, _) => { if (running) { cancellation?.Cancel(); status.Text = "Cancelamento solicitado. O aplicativo já confirmado é preservado; componentes pendentes podem ser retomados."; } else Close(); };
        next.IsEnabled = false;
        Closing += OnClosing; Loaded += async (_, _) => await Initialize();
    }
    async Task Initialize()
    {
        running = true; cancellation = new(); status.Text = "Conferindo o conteúdo incorporado do instalador…";
        try
        {
            payload = await Task.Run(() => new SetupPayload(cancellation.Token)); services = new(deployment); environment = WindowsInstallServices.EnvironmentForUser(services);
            transaction = new(environment, payload.Manifest, payload.ManifestHash);
            RefreshPreferences();
            // The mode of the install on the machine is the default: a computer that only collects starts with the box ticked, and clearing it is the explicit change to the complete install.
            receiptServiceOnly = InstallMode.WindowDefault(transaction.ReadState());
            onlyService.IsChecked = receiptServiceOnly; ApplyMode();
            status.Text = receiptServiceOnly ? "Esta máquina tem só o serviço de telemetria instalado. Desmarque \"Instalar só o serviço\" para instalar também o aplicativo." : "Escolha os modos. Os indicadores de IA começam desligados em uma instalação nova."; next.IsEnabled = true;
        }
        catch (Exception e) { status.Text = e.Message; next.IsEnabled = false; }
        finally { running = false; cancellation.Dispose(); cancellation = null; }
    }
    // Service only: the choices of the app do not apply, and the service is the whole point.
    void ApplyMode()
    {
        bool only = onlyService.IsChecked == true;
        foreach (var c in new[] { bar, tray, widget, autostart }) c.IsEnabled = !only;
        if (only) service.IsChecked = true;
        service.IsEnabled = !only;
    }
    void RefreshPreferences()
    {
        SafePaths.NoReparseParents(environment.Preferences);
        observed = File.Exists(environment.Preferences) ? File.ReadAllBytes(environment.Preferences) : null;
        bar.IsChecked = true; tray.IsChecked = false; widget.IsChecked = WidgetChoice.Initial(null);
        try
        {
            var root = observed is null ? null : JsonNode.Parse(observed);
            if (root?["SchemaVersion"]?.GetValue<int>() == 1)
            {
                bar.IsChecked = root["Displays"]?["BarEnabled"]?.GetValue<bool>() ?? true;
                tray.IsChecked = root["Displays"]?["TrayEnabled"]?.GetValue<bool>() ?? false;
                widget.IsChecked = WidgetChoice.Initial(root["Displays"]?["WidgetEnabled"]?.GetValue<bool>());
            }
        }
        catch (Exception e) when (e is System.Text.Json.JsonException or InvalidOperationException or FormatException) { }
        // New installs start enabled; upgrades keep the user's choice and retarget an existing shortcut to the new version.
        autostart.IsChecked = File.Exists(environment.StartupShortcut) || !File.Exists(environment.StatePath); autoChanged = autostart.IsChecked == true;
        // A task the user disabled starts unchecked: ticking the box is the explicit request to turn it on again.
        try { service.IsChecked = SetupChoices.ServiceDefault(SetupChoices.TaskForDefault(services.Service?.ReadTask(), services.Service?.ReadLegacyTask())); } catch (Exception e) when (e is IOException or System.Runtime.InteropServices.COMException) { service.IsChecked = true; }
    }
    void Review()
    {
        try
        {
            if (!PreferencesPatch.Matches(environment.Preferences, observed)) { RefreshPreferences(); throw new IOException("As preferências mudaram e foram relidas. Confira as escolhas e revise novamente."); }
            bool only = onlyService.IsChecked == true;
            var plan = transaction.Plan(only);
            if (plan.Refused) throw new IOException(plan.Message);
            if (only)
            {
                status.Text = $"Destino: {plan.Target}\n{plan.Message}\nModo: só o serviço{(receiptServiceOnly ? " (o mesmo desta máquina)" : "")}\nServiço de telemetria: a tarefa \"{services.Service?.TaskName ?? ServiceLayout.TaskName}\" passa a apontar para a versão nova; o serviço em execução é reiniciado e a tarefa \"{ServiceLayout.LegacyTaskName}\" da versão anterior, se existir, é removida.\nTemperaturas de CPU e SSD: {Yes(sensors)}{(sensors.IsChecked == true ? " — o Windows pedirá administrador uma vez para instalar o serviço em Arquivos de Programas e o driver PawnIO (GPL-2.0, assinado por namazso.eu)" : "")}\nClique Instalar para confirmar as escolhas.";
                reviewing = true; next.Content = "Instalar"; return;
            }
            using var cert = payload!.PublicCertificate();
            var signature = SignatureVerifier.Verify(payload.Companion, payload.Manifest.CompanionName, payload.Manifest.CompanionPublisher, payload.Manifest.CompanionVersion, cert);
            if (!signature.Integrity) throw new IOException("Falha na integridade do companion: " + signature.Detail);
            status.Text = $"Destino: {plan.Target}\n{plan.Message}\n{(receiptServiceOnly ? "Modo: completo — troca pedida: esta máquina tinha só o serviço e o aplicativo será instalado.\n" : "")}Faixa: {Yes(bar)} · Bandeja: {Yes(tray)} · Widget: {Yes(widget)}\nInicialização automática: {(autoChanged ? Yes(autostart) : "preservar opção atual")}\nServiço de telemetria: {Yes(service)}{(service.IsChecked == true ? " (a tarefa passa a apontar para a versão nova; o serviço em execução é reiniciado)" : " (uma tarefa existente é atualizada, nunca removida)")}\nTemperaturas de CPU e SSD: {Yes(sensors)}{(sensors.IsChecked == true ? " — o Windows pedirá administrador uma vez para instalar o serviço em Arquivos de Programas e o driver PawnIO (GPL-2.0, assinado por namazso.eu)" : "")}\n{signature.Detail}{(services.IsAppRunning() ? "\nO NexoBar em execução será fechado e reaberto ao final." : "")}\nSe o WidBar estiver usando o widget, ele será fechado e reaberto.\nClique Instalar para confirmar as escolhas.";
            if (widget.IsChecked == true)
                status.Text += (signature.Trusted ? "" : cert is null ? "\nCertificado público não incluído no pacote: o companion ficará pendente." : $"\nO Windows pedirá administrador uma vez para confiar neste certificado público (somente ele, sem chave privada) em TrustedPeople: {cert.Subject}, validade {cert.NotBefore:d} a {cert.NotAfter:d}, SHA256 {Convert.ToHexStringLower(SHA256.HashData(cert.RawData))}. Instalar confirma essa autorização.") +
                    (WidgetChoice.CompanionPending(deployment.CompanionVersion()) ? "\nCompanion WidBar ausente ou desatualizado: será instalado nesta execução." : "");
            reviewing = true; next.Content = "Instalar";
        }
        catch (Exception e) { status.Text = e.Message; next.Content = "Verificar novamente"; reviewing = false; }
    }
    static string Yes(CheckBox c) => c.IsChecked == true ? "sim" : "não";
    async Task<bool> EnsureTrust()
    {
        using var cert = payload!.PublicCertificate();
        var signature = SignatureVerifier.Verify(payload.Companion, payload.Manifest.CompanionName, payload.Manifest.CompanionPublisher, payload.Manifest.CompanionVersion, cert);
        if (!signature.Integrity) throw new IOException(signature.Detail);
        if (signature.Trusted) return true;
        if (cert is null) { status.Text = "Certificado público não incluído. Instale apenas o aplicativo e retome após obter um pacote confiável."; return false; }
        try
        {
            using var helper = Process.Start(new ProcessStartInfo(Environment.ProcessPath!) { UseShellExecute = true, Verb = "runas", Arguments = "--trust-embedded-certificate" });
            if (helper is null) return false;
            await helper.WaitForExitAsync();
            if (helper.ExitCode != 0) { status.Text = "Importação do certificado não confirmada; widget pendente."; return false; }
            return SignatureVerifier.Verify(payload.Companion, payload.Manifest.CompanionName, payload.Manifest.CompanionPublisher, payload.Manifest.CompanionVersion, cert).Trusted;
        }
        catch (Win32Exception e) when (e.NativeErrorCode == 1223) { status.Text = "UAC cancelado; widget pendente."; return false; }
    }
    async Task Install()
    {
        if (running) return;
        if (WindowsInstallServices.IsSandbox) { widget.IsChecked = false; sensors.IsChecked = false; service.IsChecked = false; }
        bool only = onlyService.IsChecked == true;
        running = true; cancellation = new(); next.IsEnabled = false;
        foreach (var c in new[] { bar, tray, widget, autostart, service, sensors, onlyService }) c.IsEnabled = false;
        try
        {
            if (!only && widget.IsChecked == true) services.CompanionTrusted = await EnsureTrust();
            var options = only ? new InstallOptions(Service: !WindowsInstallServices.IsSandbox, ServiceOnly: true)
                : new InstallOptions(bar.IsChecked == true, tray.IsChecked == true, widget.IsChecked == true, autoChanged ? autostart.IsChecked == true : null, service.IsChecked == true);
            var progress = new Progress<string>(message => status.Text = message);
            bool reopen = false;
            if (!only) { status.Text = "Fechando o NexoBar em execução…"; reopen = await Task.Run(services.CloseApp); }
            var result = await StaRunner.Run(() => transaction.ExecuteAsync(SetupPayload.OpenArchive, options, observed, cancellation.Token, progress));
            installedExe = result.Executable; receiptServiceOnly = only;
            status.Text = (result.Complete ? "Instalação concluída." : only ? "Serviço instalado; há etapas pendentes." : "Aplicativo instalado; há etapas pendentes.") + "\n" + string.Join("\n", result.Messages);
            if (!only && widget.IsChecked == true) status.Text += "\nNo WidBar, abra o catálogo de widgets e adicione/arraste NexoBar para a barra desejada.";
            if (sensors.IsChecked == true && result.Executable is not null) status.Text += "\n" + await InstallSensors();
            if (reopen && installedExe is not null && SilentRunner.IsElevated()) status.Text += "\nInstalador elevado: abra o NexoBar pelo menu Iniciar.";
            else if (reopen && installedExe is not null) { Process.Start(new ProcessStartInfo(installedExe) { UseShellExecute = true }); status.Text += "\nNexoBar reaberto na nova versão."; }
            if (!only) AddLaunchButtons();
            if (result.Complete) { finished = true; next.Content = "Concluir"; }
            else { reviewing = false; next.Content = "Verificar novamente"; RefreshPreferences(); }
        }
        catch (OperationCanceledException) { status.Text = "Instalação cancelada antes de confirmar o aplicativo. Você pode verificar e retomar."; reviewing = false; next.Content = "Verificar novamente"; }
        catch (Exception e) { status.Text = e.Message; reviewing = false; next.Content = "Verificar novamente"; }
        finally { running = false; next.IsEnabled = true; foreach (var c in new[] { bar, tray, widget, autostart, service, sensors, onlyService }) c.IsEnabled = !finished; if (!finished) ApplyMode(); cancellation.Dispose(); cancellation = null; }
    }
    async Task<string> InstallSensors()
    {
        status.Text = "Instalando o serviço de sensores (o Windows pedirá administrador)…";
        try
        {
            using var helper = Process.Start(new ProcessStartInfo(Environment.ProcessPath!) { UseShellExecute = true, Verb = "runas", Arguments = SensorInstaller.Argument });
            if (helper is null) return "Serviço de sensores não instalado.";
            await helper.WaitForExitAsync();
            return SensorInstaller.Message(helper.ExitCode);
        }
        catch (Win32Exception e) when (e.NativeErrorCode == 1223) { return "Administrador recusado: temperaturas de CPU e SSD ficam indisponíveis. Execute o instalador novamente para ativá-las."; }
    }
    bool launchAdded;
    void AddLaunchButtons()
    {
        if (launchAdded) return; launchAdded = true;
        var app = new Button { Content = "Abrir NexoBar", HorizontalAlignment = HorizontalAlignment.Left, Margin = new Thickness(0, 14, 0, 5) };
        app.Click += (_, _) => { if (installedExe is not null) Process.Start(new ProcessStartInfo(installedExe) { UseShellExecute = true }); }; body.Children.Add(app);
        var host = new Button { Content = "Abrir WidBar / adicionar NexoBar no catálogo", HorizontalAlignment = HorizontalAlignment.Left };
        host.Click += async (_, _) => { try { await deployment.OpenHost(); } catch (Exception e) { status.Text = e.Message; PackageDeployment.OpenStore(); } }; body.Children.Add(host);
    }
    static void OpenUrl(string url) => Process.Start(new ProcessStartInfo(url) { UseShellExecute = true });
    void OnClosing(object? sender, CancelEventArgs e)
    {
        if (running) { e.Cancel = true; cancellation?.Cancel(); status.Text = "Aguardando cancelamento seguro…"; return; }
        payload?.Dispose();
    }
}
