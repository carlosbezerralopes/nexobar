using NexoBar.Core;

namespace NexoBar.Windows;

internal sealed class AIReader(Preferences preferences) : IDisposable
{
    private const string CodexCli = "codex", KiroCli = "kiro-cli", AntigravityCli = "agy";
    internal static IEnumerable<(string Id, bool Available)> DiscoverClients()
    {
        yield return ("codex", OwnedCommand.Locate(CodexCli) is not null);
        yield return ("kiro", OwnedCommand.Locate(KiroCli) is not null);
        yield return ("antigravity", OwnedCommand.Locate(AntigravityCli) is not null);
    }

    private readonly OwnedCommand command = new();
    private readonly ClaudeConPty claude = new();
    internal int ActiveClaudeJobs => claude.ActiveJobs;
    // Claude queries run one at a time, whatever the number of accounts, so the extra sources never double the CPU.
    private static readonly SemaphoreSlim ClaudeGate = new(1, 1);
    private async Task<Reading> ReadClaude(string id, CancellationToken cancellation)
    {
        string home = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
        var account = preferences.ClaudeAccounts.FirstOrDefault(a => a.Id == id);
        var sources = new List<(string Id, string Label, ClaudeIdentity? Identity)> { (ClaudeSources.MainId, preferences.Indicators.FirstOrDefault(p => p.Id == ClaudeSources.MainId)?.Label ?? "Claude", ClaudeSources.Identity(null, home)) };
        sources.AddRange(preferences.ClaudeAccounts.Select(a => (a.Id, a.Label, ClaudeSources.Identity(a.ConfigDir, home))));
        if (ClaudeSources.Duplicates(sources).TryGetValue(id, out var owner))
            return new(id, account?.Label ?? "Claude", DateTimeOffset.UtcNow, Unavailable: "Mesma conta do indicador " + owner, DuplicateOf: owner);
        await ClaudeGate.WaitAsync(cancellation);
        try
        {
            var reading = await claude.Read(account?.Folder ?? preferences.ClaudeWorkingDirectory, cancellation, account?.ConfigDir);
            return reading with { Id = id, Name = account?.Label ?? reading.Name };
        }
        finally { ClaudeGate.Release(); }
    }
    internal async Task<Reading> Read(string id, CancellationToken cancellation)
    {
        var now = DateTimeOffset.UtcNow;
        try
        {
            return id switch
            {
                _ when ClaudeSources.IsClaudeId(id) => await ReadClaude(id, cancellation),
                "codex" => QuotaParsers.Codex(await command.Run(CodexCli, ["app-server"], RpcExchange.Codex, cancellation, preferences.CodexWorkingDirectory), now),
                "kiro" => await KiroQuery.Read(() => command.Run(KiroCli, KiroQuery.AcpArguments, RpcExchange.KiroAcp(Version), cancellation),
                    () => command.Run(KiroCli, KiroQuery.FallbackArguments, null, cancellation), now),
                "antigravity" => QuotaParsers.Antigravity(await command.Run(AntigravityCli, ["--print", "/usage"], null, cancellation), now),
                "copilot" => QuotaParsers.Copilot(await command.Run("gh", ["api", "--hostname", "github.com", "copilot_internal/user"], null, cancellation), now),
                _ => Unavailable(id, now, "Interface de sessão segura não validada no Windows")
            };
        }
        catch (OperationCanceledException) { return Unavailable(id, now, ClaudeSources.IsClaudeId(id) ? "Consulta cancelada ou timeout (45s)" : "Consulta cancelada ou timeout (20s)"); }
        catch (QuotaRefusedException e) { return Unavailable(id, now, e.Message + "; sem login/fallback"); }
        catch (FormatException e) { return Unavailable(id, now, ClaudeSources.IsClaudeId(id) ? e.Message : "Resposta inválida; sem fallback"); }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or ArgumentException or NotSupportedException or System.Text.Json.JsonException or System.ComponentModel.Win32Exception)
        { return Unavailable(id, now, ClaudeSources.IsClaudeId(id) && string.IsNullOrWhiteSpace(preferences.ClaudeWorkingDirectory) ? "Escolha uma pasta já confiável no Claude Code em Personalizar barra" : "Fonte indisponível, CLI nativa ausente ou resposta inválida; sem login/fallback"); }
    }
    private static readonly string Version = typeof(AIReader).Assembly.GetName().Version?.ToString(3) ?? "0";
    internal static Reading Unavailable(string id, DateTimeOffset now, string reason) =>
        new(id, Preferences.Defaults().FirstOrDefault(p => p.Id == id)?.Label ?? id, now, Unavailable: reason,
            Source: ClaudeSources.IsClaudeId(id) ? "Claude Code · /usage · ConPTY temporário" : "Somente cliente existente, sem leitura de credenciais");
    public void Dispose() { claude.Dispose(); command.Dispose(); }
}
