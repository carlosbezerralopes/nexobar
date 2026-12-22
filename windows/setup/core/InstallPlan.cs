namespace NexoBar.Setup.Core;

// Service: true creates or updates the "NexoBar Telemetria" task (and migrates the "NexoBar Serviço" task of 0.7.4); false only updates one that already exists; null leaves it alone.
// ServiceOnly: install only versions\<v>\nucleo\ and the task. No app, shortcuts, protocol key, preferences or companion; the service is always requested.
public sealed record InstallOptions(bool? BarEnabled = null, bool? TrayEnabled = null, bool? WidgetEnabled = null, bool? AutoStart = null, bool? Service = null, bool ServiceOnly = false);
public enum InstallKind { New, Upgrade, Reuse, Repair, RefuseDowngrade, UnknownCollision, Replace, RefuseServiceOnly }
// What the receipt says was installed. Receipts written before the service-only mode have no Mode: they are complete installs.
public static class InstallMode
{
    public const string Complete = "completo", ServiceOnly = "servico";
    public static string Of(bool serviceOnly) => serviceOnly ? ServiceOnly : Complete;
    // The mode a run installs, for /silent and for the window. Only an explicit request changes the mode the receipt records: /so-servico (or the window's box ticked)
    // asks for service only, /completo (or the box cleared) asks for the app. With neither, the receipt decides, so a plain /silent on a machine that only collects
    // never grows an app, shortcuts and a protocol key. No receipt means a complete install.
    public static bool ServiceOnlyFor(bool explicitServiceOnly, bool explicitComplete, InstallState? receipt) =>
        explicitServiceOnly || (!explicitComplete && receipt is { IsServiceOnly: true });
    // What the window's "only the service" box starts as.
    public static bool WindowDefault(InstallState? receipt) => receipt is { IsServiceOnly: true };
}
public sealed record InstallState(string Product, string Version, string Executable, string ManifestHash, string Mode = InstallMode.Complete)
{
    public bool IsServiceOnly => Mode == InstallMode.ServiceOnly;
}
public sealed record InstallPlan(InstallKind Kind, string Target, string Message)
{
    // Plans the install must not run: the caller shows Message and stops.
    public bool Refused => Kind is InstallKind.RefuseDowngrade or InstallKind.UnknownCollision or InstallKind.Repair or InstallKind.RefuseServiceOnly;
    // The file the receipt names as the installed program, and the one the plan compares it with.
    public static string ExecutableOf(string target, bool serviceOnly) =>
        serviceOnly ? Path.Combine(target, ServiceLayout.NucleoFolder, ServiceLayout.ServiceExecutable) : Path.Combine(target, "NexoBar.exe");
    public static InstallPlan Create(InstallManifest manifest, string root, InstallState? current, string manifestHash, bool serviceOnly = false)
    {
        manifest.Validate(); SafePaths.NoReparseParents(root);
        string target = SafePaths.Under(root, "versions/" + manifest.Version);
        if (current is not null)
        {
            if (current.Product != "NexoBar" || !Version.TryParse(current.Version, out var version))
                return new(InstallKind.UnknownCollision, target, "Recibo desconhecido. Nenhum arquivo será substituído.");
            if (version > Version.Parse(manifest.Version)) return new(InstallKind.RefuseDowngrade, target, "Uma versão mais nova já está instalada.");
            // A complete install is never turned into a service-only one: that would leave its shortcuts, protocol key and preferences behind.
            if (serviceOnly && !current.IsServiceOnly)
                return new(InstallKind.RefuseServiceOnly, target, "Já existe uma instalação completa do NexoBar. O modo só serviço é para máquinas sem o aplicativo e não rebaixa uma instalação completa.");
        }
        // Only a byte-identical install of this exact payload and mode is reused; any other folder for this version is replaced.
        if (Directory.Exists(target))
            return current is not null && current.Version == manifest.Version && current.ManifestHash == manifestHash && current.IsServiceOnly == serviceOnly &&
                string.Equals(Path.GetFullPath(current.Executable), ExecutableOf(target, serviceOnly), StringComparison.OrdinalIgnoreCase) && manifest.VerifyInstalled(target, serviceOnly) ?
                new(InstallKind.Reuse, target, "Versão íntegra: reutilizar arquivos existentes.") :
                new(InstallKind.Replace, target, "Substituir a pasta existente da versão " + manifest.Version + "; a versão anterior mais recente fica por 14 dias e as demais são removidas.");
        return new(current is null ? InstallKind.New : InstallKind.Upgrade,
            target, (serviceOnly ? "Instalar só o serviço de telemetria por usuário (sem aplicativo nem barra)" : "Instalar aplicativo por usuário") + "; a versão anterior mais recente fica por 14 dias e as demais são removidas.");
    }
}

public sealed record ComponentResult(bool Success, string Message);
public interface IInstallServices
{
    bool IsAppRunning();
    byte[] CreateShortcut(string executable);
    bool OwnsShortcut(byte[] content, string root);
    string? ReadProtocolCommand();
    void WriteProtocol(string executable);
    void RemoveProtocol();
    Task<ComponentResult> EnsureWidgetAsync(string package, CancellationToken cancellationToken, IProgress<string>? progress);
    IServiceController? Service => null;
    // Removes the legacy task with one administrator approval, for a task the standard token cannot delete (TaskAccessDeniedException).
    // true: removed. false: the helper ran and did not remove it. null: no administrator (UAC refused, or no interactive desktop).
    Task<bool?> DeleteLegacyTaskElevatedAsync(CancellationToken cancellationToken) => Task.FromResult<bool?>(null);
}
public sealed record InstallEnvironment(string Root, string Preferences, string StartMenuShortcut, string StartupShortcut, IInstallServices Services)
{
    public string StatePath => Path.Combine(Root, "install-state.json");
}
public sealed record InstallResult(bool AppInstalled, bool Complete, string Executable, IReadOnlyList<string> Messages);

public interface IWidgetPlatform
{
    Version? HostVersion();
    Version? CompanionVersion();
    Task<ComponentResult> EnsureHost(CancellationToken token, IProgress<string>? progress);
    Task<ComponentResult> EnsureCompanion(string package, CancellationToken token, IProgress<string>? progress);
}

public static class WidgetChoice
{
    // The WidBar companion is part of the default install: only an explicit stored alse turns it off.
    public static bool Initial(bool? stored) => stored ?? true;
    // A missing or older companion is pending work, resumed on every run while the widget stays enabled.
    public static bool CompanionPending(Version? installed) => installed is null || installed < InstallManifest.CompanionTarget;
}

public static class WidgetCoordinator
{
    public static async Task<ComponentResult> Ensure(IWidgetPlatform platform, string package, bool trusted,
        CancellationToken token, IProgress<string>? progress)
    {
        if (!trusted) return new(false, "Companion pendente: confiança no certificado não foi concedida.");
        if (platform.HostVersion() is not { } host || host < new Version(1, 2, 8, 0))
        {
            var request = await platform.EnsureHost(token, progress);
            if (!request.Success) return request;
            if (platform.HostVersion() is not { } verified || verified < new Version(1, 2, 8, 0))
                return new(false, "WidBar não confirmado após solicitação. Abra a Store e verifique novamente.");
        }
        if (platform.CompanionVersion() is { } installed && installed >= InstallManifest.CompanionTarget)
            return new(true, "Companion compatível já instalado; sem reinstalação/downgrade.");
        var result = await platform.EnsureCompanion(package, token, progress);
        if (!result.Success) return result;
        return platform.CompanionVersion() is { } version && version >= InstallManifest.CompanionTarget ?
            new(true, "Companion confirmado. Abra WidBar e adicione NexoBar pelo catálogo.") : new(false, "Companion não confirmado após solicitação; verifique novamente.");
    }
}
