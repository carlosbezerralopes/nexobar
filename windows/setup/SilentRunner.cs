using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Security.Cryptography.X509Certificates;
using System.Security.Principal;
using System.Text.Json.Nodes;
using NexoBar.Setup.Core;

namespace NexoBar.Setup;

// /silent and /check: no window, no MessageBox. Output goes to the console that started the EXE (when there is one) and to /log.
public static class SilentRunner
{
    [DllImport("kernel32.dll")] static extern bool AttachConsole(int processId);
    const int AttachParent = -1;

    sealed class Log(string? path) : IDisposable
    {
        readonly StreamWriter? file = path is null ? null : new(new FileStream(path, FileMode.Append, FileAccess.Write, FileShare.ReadWrite), new System.Text.UTF8Encoding(false)) { AutoFlush = true };
        public void Line(string text)
        {
            file?.WriteLine(DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss") + " " + text);
            try { Console.Out.WriteLine(text); } catch (IOException) { }
        }
        public void Dispose() => file?.Dispose();
    }

    // The setup EXE is a windowed program: without AttachConsole the usage error would reach no console. It goes to /log too, when the line names one.
    public static int Usage(SilentArguments args, string text)
    {
        AttachConsole(AttachParent);
        try { Console.Error.WriteLine(text); } catch (IOException) { }
        if (args.LogPath is not null)
            try
            {
                string path = Path.GetFullPath(args.LogPath); Directory.CreateDirectory(Path.GetDirectoryName(path)!);
                File.AppendAllText(path, DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss") + " " + text + System.Environment.NewLine);
            }
            catch (Exception e) when (e is IOException or UnauthorizedAccessException or ArgumentException or NotSupportedException) { }
        return ExitCodes.Usage;
    }

    public static int Run(SilentArguments args)
    {
        AttachConsole(AttachParent);
        Log log;
        try
        {
            string? logPath = args.LogPath is null ? null : Path.GetFullPath(args.LogPath);
            if (logPath is not null) Directory.CreateDirectory(Path.GetDirectoryName(logPath)!);
            log = new(logPath);
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or ArgumentException or NotSupportedException)
        { Console.Error.WriteLine("Log inacessível: " + e.Message); return ExitCodes.Failed; }
        using (log)
        {
            try
            {
                if (!OperatingSystem.IsWindowsVersionAtLeast(10, 0, 22000) || RuntimeInformation.OSArchitecture != Architecture.X64)
                { log.Line("O instalador exige Windows 11 x64."); return ExitCodes.Failed; }
                return args.Check ? Check(log) : Install(args, log).GetAwaiter().GetResult();
            }
            catch (Exception e) { log.Line("Falha: " + e.Message); return ExitCodes.Failed; }
        }
    }

    static InstallEnvironment Environment_(WindowsInstallServices services) => WindowsInstallServices.EnvironmentForUser(services);
    static string Home() => System.Environment.GetEnvironmentVariable("USERPROFILE") is { Length: > 0 } h ? h : System.Environment.GetFolderPath(System.Environment.SpecialFolder.UserProfile);
    // The one resolution of the app and of the Rust service (NexoBar.Core.ServicePaths, linked from windows/core): the variables name folders, not files.
    static NexoBar.Core.ServicePaths ServiceFolders() => NexoBar.Core.ServicePaths.Resolve(null, System.Environment.GetEnvironmentVariable, Home());
    // The folder the service writes now (servico.json "publicar", or the estado.json the service keeps there when servico.json cannot be read); /check and the wait of /silent read it.
    public static string TelemetryDirectory() => ServiceFolders().EffectiveDirectory();
    public static string ConfigDirectory() => ServiceFolders().ConfigDirectory;

    internal static bool IsElevated() { using var identity = WindowsIdentity.GetCurrent(); return new WindowsPrincipal(identity).IsInRole(WindowsBuiltInRole.Administrator); }
    // Elevated helper modes run in-process when this EXE is already elevated; otherwise the UAC prompt is the one approval.
    internal static async Task<int?> Elevated(string argument, Func<int> inProcess)
    {
        if (IsElevated()) return inProcess();
        try
        {
            using var helper = Process.Start(new ProcessStartInfo(System.Environment.ProcessPath!) { UseShellExecute = true, Verb = "runas", Arguments = argument });
            if (helper is null) return null;
            // The UAC prompt waits for a person; five minutes without an answer leaves the item pending.
            using var limit = new CancellationTokenSource(TimeSpan.FromMinutes(5));
            await helper.WaitForExitAsync(limit.Token);
            return helper.ExitCode;
        }
        // UAC refused (1223), no interactive desktop (SSH, services) or any other failure to start the helper: the administrator is unavailable, not a failed install.
        catch (Exception e) when (e is Win32Exception or InvalidOperationException or OperationCanceledException) { return null; }
    }

    static async Task<int> Install(SilentArguments args, Log log)
    {
        var requested = args;
        if (WindowsInstallServices.IsSandbox)
        {
            args = args with { NoWidget = true, NoSensors = true, NoService = true };
            log.Line("NEXOBAR_SETUP_DIR ativo: companion, serviço de sensores e tarefa do serviço ficam desligados.");
        }
        using var payload = new SetupPayload();
        using var cert = payload.PublicCertificate();
        var deployment = new PackageDeployment(); var services = new WindowsInstallServices(deployment);
        var environment = Environment_(services); var transaction = new InstallTransaction(environment, payload.Manifest, payload.ManifestHash);
        SafePaths.NoReparseParents(environment.Preferences);
        byte[]? observed = File.Exists(environment.Preferences) ? File.ReadAllBytes(environment.Preferences) : null;
        TaskInfo? existingTask = null;
        try { existingTask = SetupChoices.TaskForDefault(services.Service?.ReadTask(), services.Service?.ReadLegacyTask()); } catch (Exception e) when (e is IOException or System.Runtime.InteropServices.COMException) { }
        var choices = SetupChoices.Resolve(observed, File.Exists(environment.StatePath), File.Exists(environment.StartupShortcut), existingTask);
        // The receipt's mode is the default: a plain /silent keeps a service-only machine service-only; /completo (or /so-servico) is the explicit change.
        // An unknown receipt throws here, as it does in Plan: the run stops with the receipt message and touches nothing.
        var receipt = transaction.ReadState();
        if (requested.ConflictWith(receipt) is { } conflict) { log.Line(conflict); return ExitCodes.Usage; }
        var options = choices.ToOptions(args, receipt);
        bool only = options.ServiceOnly;
        if (only && !args.ServiceOnly) log.Line("Modo só serviço mantido: o recibo desta máquina é só do serviço. Use /completo para instalar o aplicativo.");
        else if (!only && receipt is { IsServiceOnly: true }) log.Line("Modo completo pedido (/completo): o aplicativo será instalado sobre a instalação só do serviço.");
        var plan = transaction.Plan(only);
        log.Line("Plano: " + plan.Message + " Destino: " + plan.Target);
        if (plan.Refused) return ExitCodes.Failed;
        // The companion is not installed in the service-only mode: its package is neither checked nor trusted.
        var signature = only ? new SignatureStatus(true, false, "", null) : SignatureVerifier.Verify(payload.Companion, payload.Manifest.CompanionName, payload.Manifest.CompanionPublisher, payload.Manifest.CompanionVersion, cert);
        if (!signature.Integrity) { log.Line("Falha na integridade do companion: " + signature.Detail); return ExitCodes.Failed; }
        var pending = new List<string>();
        if (args.ConfigPath is not null)
        {
            string source = Path.GetFullPath(args.ConfigPath);
            if (!File.Exists(source)) { log.Line("/config: arquivo não encontrado: " + source); return ExitCodes.Failed; }
            log.Line(ServiceConfig.Install(source, Path.Combine(ConfigDirectory(), "servico.json")));
        }
        if (options.WidgetEnabled == true)
        {
            services.CompanionTrusted = signature.Trusted;
            if (!signature.Trusted)
            {
                if (cert is null) log.Line("Certificado público não incluído: companion pendente.");
                else
                {
                    int? code = await Elevated("--trust-embedded-certificate", Program.TrustEmbeddedCertificate);
                    services.CompanionTrusted = code == 0 && SignatureVerifier.Verify(payload.Companion, payload.Manifest.CompanionName, payload.Manifest.CompanionPublisher, payload.Manifest.CompanionVersion, cert).Trusted;
                    if (!services.CompanionTrusted) log.Line("Confiança no certificado não concedida (UAC recusado ou indisponível): companion pendente.");
                }
            }
        }
        // The service-only mode never touches the app: nothing to close, nothing to reopen.
        bool reopen = !only && await Task.Run(services.CloseApp);
        var progress = new Progress<string>(m => log.Line(m));
        var result = await StaRunner.Run(() => transaction.ExecuteAsync(SetupPayload.OpenArchive, options, observed, default, progress));
        foreach (string message in result.Messages) log.Line(message);
        if (!result.Complete) pending.Add(only ? "etapas do serviço pendentes (veja as mensagens acima)" : "etapas do aplicativo ou do companion pendentes (veja as mensagens acima)");
        if (!args.NoSensors && SensorInstaller.UpToDate(payload.Manifest)) log.Line("Serviço de sensores já instalado e atualizado; nada a elevar.");
        else if (!args.NoSensors)
        {
            int? code = await Elevated(SensorInstaller.Argument, SensorInstaller.Run);
            log.Line(code is null ? "Administrador indisponível: temperaturas de CPU e SSD ficam indisponíveis." : SensorInstaller.Message(code.Value));
            if (code != 0) pending.Add("serviço de sensores");
        }
        // An elevated setup would start the app with the administrator token (and everything it opens): the person opens it from the Start menu instead.
        if (reopen && IsElevated()) log.Line("Setup elevado: abra o NexoBar pelo menu Iniciar (reabrir aqui o executaria como administrador).");
        else if (reopen)
            try { Process.Start(new ProcessStartInfo(result.Executable) { UseShellExecute = true }); log.Line("NexoBar reaberto na nova versão."); }
            catch (Exception e) when (e is Win32Exception or InvalidOperationException) { log.Line("Não foi possível reabrir o NexoBar: " + e.Message); }
        if (options.Service == true)
        {
            // The task starts the service asynchronously: give it up to 30 s to write fresh files.
            IReadOnlyList<CheckItem> items = [];
            for (int i = 0; i < 15; i++)
            {
                items = Evaluate(payload.Manifest, payload.ManifestHash, environment, services, filesToo: false);
                if (items.Where(x => x.Name is "tarefa" or "serviço" or "telemetria").All(x => x.Ok)) break;
                await Task.Delay(2000);
            }
            foreach (var item in items.Where(x => x.Name is "tarefa" or "serviço" or "telemetria" && !x.Ok)) { log.Line("FALTA " + item.Name + ": " + item.Detail); pending.Add("serviço de telemetria"); }
        }
        pending = pending.Distinct().ToList();
        log.Line(pending.Count == 0 ? "Instalação concluída." : "Instalação com pendências: " + string.Join("; ", pending) + ".");
        return result.AppInstalled && pending.Count == 0 ? ExitCodes.Ok : result.AppInstalled ? ExitCodes.Pending : ExitCodes.Failed;
    }

    static int Check(Log log)
    {
        var (manifest, hash) = SetupPayload.ReadManifestOnly();
        var services = new WindowsInstallServices(new PackageDeployment()); var environment = Environment_(services);
        var items = Evaluate(manifest, hash, environment, services, filesToo: true);
        foreach (string line in SetupCheck.Format(items).Split(System.Environment.NewLine)) log.Line(line);
        int code = SetupCheck.ExitCode(items);
        log.Line(code == 0 ? "Tudo instalado e o serviço está gravando." : "Há itens faltando.");
        return code;
    }

    static IReadOnlyList<CheckItem> Evaluate(InstallManifest manifest, string hash, InstallEnvironment environment, WindowsInstallServices services, bool filesToo)
    {
        InstallState? receipt = null;
        try { receipt = new InstallTransaction(environment, manifest, hash).ReadState(); } catch (IOException) { }
        string folder = Path.Combine(environment.Root, "versions", manifest.Version);
        bool intact = false, signed = false;
        if (receipt is not null && filesToo)
            try { intact = manifest.VerifyInstalled(folder, receipt.IsServiceOnly); } catch (Exception e) when (e is IOException or InvalidDataException or UnauthorizedAccessException) { }
        else intact = receipt is not null;
        if (receipt is not null)
            try
            {
                signed = new[] { ServiceLayout.CliExecutable, ServiceLayout.ServiceExecutable }.All(name =>
                {
#pragma warning disable SYSLIB0057 // no X509CertificateLoader entry point reads the signer of a PE file
                    using var cert = X509Certificate.CreateFromSignedFile(Path.Combine(ServiceLayout.NucleoDirectory(folder), name));
#pragma warning restore SYSLIB0057
                    return cert.Subject == manifest.CompanionPublisher;
                });
            }
            catch (Exception e) when (e is IOException or System.Security.Cryptography.CryptographicException) { }
        var telemetry = TelemetryDirectory();
        byte[]? estado = ReadBounded(Path.Combine(telemetry, "estado.json")); string? image = null;
        if (estado is not null)
            try
            {
                long pid = JsonNode.Parse(estado)?["pid"]?.GetValue<long>() ?? 0;
                if (pid > 0) using (var process = Process.GetProcessById((int)pid)) image = process.MainModule?.FileName;
            }
            catch (Exception e) when (e is ArgumentException or InvalidOperationException or Win32Exception or System.Text.Json.JsonException or FormatException) { }
        string atual = Path.Combine(telemetry, "atual.json");
        int machine = 5;
        try { if (ReadBounded(Path.Combine(ConfigDirectory(), "servico.json")) is { } config && JsonNode.Parse(config)?["maquina_s"]?.GetValue<int>() is { } m) machine = m; }
        catch (Exception e) when (e is System.Text.Json.JsonException or InvalidOperationException or FormatException) { }
        return SetupCheck.Evaluate(new(manifest.Version, environment.Root, hash, receipt, intact, signed, services.ReadProtocolCommand(),
            services.Service?.ReadTask() ?? TaskInfo.Missing, estado, image, File.Exists(atual) ? File.GetLastWriteTimeUtc(atual) : null, machine, DateTime.UtcNow, telemetry,
            services.Service?.ReadLegacyTask() is { Exists: true, OtherUser: false }));
    }
    static byte[]? ReadBounded(string path)
    {
        try { var info = new FileInfo(path); return info.Exists && info.Length <= ServiceConfig.MaxBytes ? File.ReadAllBytes(path) : null; }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { return null; }
    }
}

internal static class StaRunner
{
    // WScript.Shell (shortcuts) needs an STA thread.
    public static Task<T> Run<T>(Func<Task<T>> action)
    {
        var completion = new TaskCompletionSource<T>(TaskCreationOptions.RunContinuationsAsynchronously);
        var thread = new Thread(async () => { try { completion.SetResult(await action()); } catch (Exception e) { completion.SetException(e); } }) { IsBackground = true };
        thread.SetApartmentState(ApartmentState.STA); thread.Start(); return completion.Task;
    }
}
