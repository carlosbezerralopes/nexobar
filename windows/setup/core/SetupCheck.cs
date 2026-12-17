using System.Text.Json;
using System.Text.Json.Nodes;

namespace NexoBar.Setup.Core;

// Everything /check reads, gathered by the host (real files, registry, Task Scheduler, process list) or by a fake in tests.
public sealed record CheckInput(
    string Version, string Root, string ManifestHash, InstallState? Receipt, bool FilesIntact, bool NucleoSigned,
    string? ProtocolCommand, TaskInfo Task, byte[]? EstadoJson, string? ServiceImage, DateTime? AtualWrittenUtc, int MachineSeconds, DateTime NowUtc, string? Folder = null,
    // The "NexoBar Serviço" task of 0.7.4 is still registered for this user: it would start a second service at the next logon.
    bool LegacyTaskPresent = false);

public sealed record CheckItem(string Name, bool Ok, string Detail);

// Read-only. It never runs `nexobar estado`: that probe takes the service lock and can make a starting service exit with code 3.
public static class SetupCheck
{
    public static int FreshSeconds(int machineSeconds) => Math.Max(10, 3 * Math.Clamp(machineSeconds, 2, 15));
    public static IReadOnlyList<CheckItem> Evaluate(CheckInput input)
    {
        var items = new List<CheckItem>();
        void Add(string name, bool ok, string detail) => items.Add(new(name, ok, detail));
        string folder = Path.Combine(input.Root, "versions", input.Version);
        string service = Path.Combine(folder, ServiceLayout.NucleoFolder, ServiceLayout.ServiceExecutable);
        var receipt = input.Receipt;
        if (receipt is null) Add("recibo", false, "install-state.json ausente: o NexoBar não está instalado.");
        else if (receipt.Product != "NexoBar" || receipt.Version != input.Version) Add("recibo", false, $"versão instalada {receipt.Version}; este instalador é {input.Version}.");
        else if (!string.Equals(receipt.ManifestHash, input.ManifestHash, StringComparison.Ordinal)) Add("recibo", false, "a versão instalada vem de outra compilação deste número de versão.");
        else Add("recibo", true, "versão " + input.Version + (receipt.IsServiceOnly ? " (só o serviço)" : ""));
        Add("arquivos", input.FilesIntact, input.FilesIntact ? "todos os arquivos conferem com o manifesto" : "arquivo ausente ou alterado na pasta da versão");
        Add("assinatura", input.NucleoSigned, input.NucleoSigned ? "nexobar.exe e " + ServiceLayout.ServiceExecutable + " assinados por CN=NexoBar" : "executável do núcleo sem assinatura CN=NexoBar");
        // The service-only mode has no app: it owns no protocol key.
        if (receipt is { IsServiceOnly: true }) Add("protocolo", true, "não se aplica: instalação só do serviço");
        else
        {
            string expectedProtocol = NexoBar.Core.AppProtocol.CommandFor(Path.Combine(folder, "NexoBar.exe"));
            bool protocolOk = string.Equals(input.ProtocolCommand, expectedProtocol, StringComparison.OrdinalIgnoreCase);
            Add("protocolo", protocolOk, protocolOk ? "nexobar: abre o NexoBar.exe da versão " + input.Version :
                input.ProtocolCommand is null ? "chave nexobar: ausente" : NexoBar.Core.AppProtocol.IsOwned(input.ProtocolCommand, input.Root) ? "chave aponta para outra versão" : "chave de outro aplicativo");
        }
        var task = input.Task; var expected = ServiceLayout.Definition(folder);
        if (!task.Exists) Add("tarefa", false, "tarefa \"" + ServiceLayout.TaskName + "\" ausente");
        else if (!task.Enabled) Add("tarefa", false, "tarefa desabilitada");
        else if (task.Definition is null || !string.Equals(task.Definition.Command, expected.Command, StringComparison.OrdinalIgnoreCase) || task.Definition.Arguments != expected.Arguments)
            Add("tarefa", false, "a ação da tarefa não é " + expected.Command + " " + expected.Arguments);
        else Add("tarefa", true, "ação " + expected.Command + " " + expected.Arguments);
        if (input.LegacyTaskPresent) Add("tarefa antiga", false, "a tarefa \"" + ServiceLayout.LegacyTaskName + "\" da versão anterior ainda existe: ela sobe um segundo serviço no logon. Rode o instalador de novo ou remova-a: schtasks /delete /tn \"" + ServiceLayout.LegacyTaskName + "\" /f");
        // estado.json: pid vivo com a imagem do núcleo desta versão, produtor desta versão, tique fresco.
        long limit = FreshSeconds(input.MachineSeconds); long? pid = null, tick = null; string? producer = null;
        if (input.EstadoJson is null) Add("serviço", false, "estado.json ausente: o serviço ainda não gravou");
        else
        {
            try
            {
                var doc = JsonNode.Parse(input.EstadoJson)?.AsObject();
                pid = doc?["pid"]?.GetValue<long>(); tick = doc?["ultimo_tique"]?.GetValue<long>(); producer = doc?["produtor"]?.GetValue<string>();
            }
            catch (Exception e) when (e is JsonException or InvalidOperationException or FormatException) { }
            if (pid is null || producer is null) Add("serviço", false, "estado.json fora do contrato");
            else if (!string.Equals(producer, $"nexobar/{input.Version} (windows)", StringComparison.Ordinal)) Add("serviço", false, $"produtor {producer}: não é o núcleo {input.Version}");
            else if (input.ServiceImage is null) Add("serviço", false, $"o processo {pid} do estado.json não está vivo");
            else if (!string.Equals(Path.GetFullPath(input.ServiceImage), Path.GetFullPath(service), StringComparison.OrdinalIgnoreCase)) Add("serviço", false, $"o processo {pid} roda de {input.ServiceImage}, não de {service}");
            else if (tick is null || (input.NowUtc - DateTimeOffset.FromUnixTimeSeconds(tick.Value).UtcDateTime).TotalSeconds > limit) Add("serviço", false, $"último tique há mais de {limit} s");
            else Add("serviço", true, $"pid {pid}, tique de {(input.NowUtc - DateTimeOffset.FromUnixTimeSeconds(tick.Value).UtcDateTime).TotalSeconds:0} s atrás");
        }
        if (input.AtualWrittenUtc is not { } written) Add("telemetria", false, "atual.json ausente");
        else if ((input.NowUtc - written).TotalSeconds > limit) Add("telemetria", false, $"atual.json parado há mais de {limit} s");
        else Add("telemetria", true, "atual.json fresco");
        // Says which folder was read: the active one (servico.json "publicar"), not always the canonical one.
        if (input.Folder is { } read) return items.Select(i => i.Name is "serviço" or "telemetria" ? i with { Detail = i.Detail + " (pasta " + read + ")" } : i).ToList();
        return items;
    }
    public static int ExitCode(IEnumerable<CheckItem> items) => items.All(i => i.Ok) ? ExitCodes.Ok : ExitCodes.Failed;
    public static string Format(IEnumerable<CheckItem> items) => string.Join(Environment.NewLine, items.Select(i => (i.Ok ? "OK    " : "FALTA ") + i.Name + ": " + i.Detail));
}
