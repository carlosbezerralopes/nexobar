using System.Text.Json;
using System.Text.Json.Nodes;

namespace NexoBar.Setup.Core;

// Exit codes of /silent and /check. 3010 (restart) is not used: no step of this installer needs a restart.
public static class ExitCodes
{
    public const int Ok = 0, Failed = 1, Usage = 2, Pending = 4;
}

// /silent [/config <servico.json>] [/so-servico | /completo] [/sem-widbar] [/sem-autostart] [/sem-servico] [/sem-sensores] [/log <arquivo>]   |   /check [/log <arquivo>]
// /so-servico installs only the telemetry service (nucleo\ and the "NexoBar Telemetria" task): no app, shortcuts, protocol key, preferences or companion.
// /completo installs the app too. Without either, the mode of the receipt stays (a machine that only collects keeps only collecting).
public sealed record SilentArguments(bool Silent, bool Check, string? ConfigPath, bool NoWidget, bool NoAutoStart, bool NoService, bool NoSensors, string? LogPath, string? Error, bool ServiceOnly = false, bool Complete = false)
{
    public bool IsCommandLine => Silent || Check;
    // The one request that contradicts the mode the receipt keeps: /sem-servico on a service-only machine would install nothing. Null when there is none.
    public string? ConflictWith(InstallState? receipt) =>
        NoService && !ServiceOnly && !Complete && receipt is { IsServiceOnly: true }
            ? "Esta máquina tem só o serviço instalado: /sem-servico não se aplica. Use /completo para instalar o aplicativo (e então /sem-servico)."
            : null;
    public static SilentArguments Parse(IReadOnlyList<string> args)
    {
        bool silent = false, check = false, noWidget = false, noAuto = false, noService = false, noSensors = false, serviceOnly = false, complete = false; string? config = null, log = null, error = null;
        for (int i = 0; i < args.Count && error is null; i++)
        {
            string arg = args[i].ToLowerInvariant();
            if (arg.StartsWith("--")) arg = "/" + arg[2..];
            switch (arg)
            {
                case "/silent": silent = true; break;
                case "/check": check = true; break;
                case "/sem-widbar": noWidget = true; break;
                case "/sem-autostart": noAuto = true; break;
                case "/sem-servico": noService = true; break;
                case "/sem-sensores": noSensors = true; break;
                case "/so-servico": serviceOnly = true; break;
                case "/completo": complete = true; break;
                case "/config" or "/log":
                    if (i + 1 >= args.Count || args[i + 1].StartsWith('/')) { error = arg + " exige um caminho."; break; }
                    if (arg == "/config") config = args[++i]; else log = args[++i];
                    break;
                default: error = "Argumento não reconhecido: " + args[i]; break;
            }
        }
        if (error is null && silent == check && (silent || args.Count > 0)) error = silent ? "/silent e /check não se combinam." : "Informe /silent ou /check.";
        if (error is null && check && (config is not null || noWidget || noAuto || noService || noSensors || serviceOnly || complete)) error = "/check só lê: aceita apenas /log.";
        if (error is null && serviceOnly && complete) error = "/so-servico e /completo não se combinam: escolha um modo.";
        // The service-only mode has no app to leave out and no service to leave out: those flags would contradict it.
        if (error is null && serviceOnly && (noWidget || noAuto || noService)) error = "/so-servico não se combina com /sem-widbar, /sem-autostart nem /sem-servico: instala só o serviço.";
        return new(silent, check, config, noWidget, noAuto, noService, noSensors, log, error, serviceOnly, complete);
    }
}

// What the window shows before the user changes anything, and what /silent installs: the same rules for both.
public sealed record SetupChoices(bool Bar, bool Tray, bool Widget, bool AutoStart, bool PreferencesStored, bool Service = true)
{
    // A task the user disabled is not turned back on by default: the service choice starts unchecked, and the task is still retargeted. Another user's task says nothing about this user's choice: the default stays on, so the install reports it pending.
    // The task that decides the default: the one under the new name; with none, this user's "NexoBar Serviço" of 0.7.4 (the install migrates it,
    // so a legacy task the user disabled stays disabled). Another user's legacy task says nothing about this user's choice.
    public static TaskInfo? TaskForDefault(TaskInfo? current, TaskInfo? legacy) =>
        current is { Exists: true } || legacy is not { Exists: true, OtherUser: false } ? current : legacy;
    public static bool ServiceDefault(TaskInfo? task) => task is null || !task.Exists || task.Enabled || task.OtherUser;
    public static SetupChoices Resolve(byte[]? preferences, bool receiptExists, bool startupShortcutExists, TaskInfo? task = null)
    {
        bool bar = true, tray = false, widget = WidgetChoice.Initial(null), stored = false;
        try
        {
            var root = preferences is null ? null : JsonNode.Parse(preferences);
            if (root?["SchemaVersion"]?.GetValue<int>() == 1)
            {
                stored = true;
                bar = root["Displays"]?["BarEnabled"]?.GetValue<bool>() ?? true;
                tray = root["Displays"]?["TrayEnabled"]?.GetValue<bool>() ?? false;
                widget = WidgetChoice.Initial(root["Displays"]?["WidgetEnabled"]?.GetValue<bool>());
            }
        }
        catch (Exception e) when (e is JsonException or InvalidOperationException or FormatException) { }
        return new(bar, tray, widget, startupShortcutExists || !receiptExists, stored, ServiceDefault(task));
    }
    // Silent options. An explicit flag always writes; otherwise stored display preferences are re-read, never replaced
    // (Prepare leaves the file untouched when nothing changes) and the autostart shortcut is only created for a new install.
    // receipt: the install already on the machine; its mode stays unless /so-servico or /completo says otherwise (InstallMode.ServiceOnlyFor).
    public InstallOptions ToOptions(SilentArguments args, InstallState? receipt = null)
    {
        bool only = InstallMode.ServiceOnlyFor(args.ServiceOnly, args.Complete, receipt);
        return new(Bar, Tray, args.NoWidget ? false : Widget,
            args.NoAutoStart ? false : AutoStart ? true : null,
            !args.NoService && (only || Service), only);
    }
}

// Copies a user-supplied servico.json only when none exists; the service writes its own defaults when the file is missing.
public static class ServiceConfig
{
    public const int MaxBytes = 1024 * 1024;
    public static string? Validate(byte[] content)
    {
        if (content.Length is 0 or > MaxBytes) return "Config fora do tamanho aceito.";
        try
        {
            if (JsonNode.Parse(content) is not JsonObject root || root["v"]?.GetValue<int>() != 1) return "Config precisa ser um objeto com \"v\": 1.";
            return null;
        }
        catch (Exception e) when (e is JsonException or InvalidOperationException or FormatException) { return "Config não é um JSON válido."; }
    }
    // Returns a one-line report. Never overwrites.
    public static string Install(string sourcePath, string destination)
    {
        if (File.Exists(destination)) return "servico.json existente preservado.";
        byte[] content = File.ReadAllBytes(sourcePath);
        if (Validate(content) is { } problem) throw new InvalidDataException(problem);
        AtomicFiles.Write(destination, content, null);
        return "servico.json gravado a partir de " + Path.GetFileName(sourcePath) + ".";
    }
}
