namespace NexoBar.Core;

// What each AI indicator needs before it shows data; mirrors what the collectors really read (AIReader.cs, AI-PARITY.md).
// NexoBar never logs in, never reads credentials and never answers trust prompts: the person does that in the terminal.
public static class ProviderSetup
{
    public static bool IsProvider(string id) => Preferences.IsProvider(id);
    // Only these five have a Windows reader; the others stay "indisponível" until a safe session interface exists.
    public static bool HasWindowsReader(string id) => id is "claude" or "codex" or "kiro" or "copilot" or "antigravity";
    public static string? Requirement(string id) => (ClaudeSources.IsClaudeId(id) ? "claude" : id) switch
    {
        "claude" => "Só mostra dados depois de você fazer login no Claude Code pelo terminal uma vez (rode `claude`, escolha o tema e use /login); o login do Claude Desktop não conta. Depois, escolha abaixo, em Pastas das CLIs, uma pasta já confiável nele. O NexoBar apenas lê o /usage; não faz login nem aceita confiança. Se aparecer a escolha de tema, rode `claude` uma vez no terminal e conclua a configuração inicial.",
        "codex" => "Só mostra dados depois de você instalar a CLI codex e entrar na conta pelo terminal. A pasta em Pastas das CLIs é opcional. O NexoBar apenas lê os limites de uso; não faz login.",
        "kiro" => "Só mostra dados depois de você instalar a kiro-cli e entrar na conta pelo terminal. O NexoBar apenas lê o uso; não faz login.",
        "copilot" => "Só mostra dados depois de você instalar o GitHub CLI (gh) e entrar com `gh auth login` numa conta com Copilot. O NexoBar usa a sessão do gh; não lê nem exporta o token.",
        "antigravity" => "Só mostra dados depois de você instalar a CLI do Antigravity (agy) e entrar na conta pelo terminal. O NexoBar executa apenas `agy --print /usage`; não faz login.",
        "cursor" or "grok" or "opencode" or "glm" =>
            "Ainda não há leitura para este agente no Windows (sem interface de sessão segura validada): o indicador aparece como indisponível, mesmo com login feito.",
        _ => null
    };
    // Short text for the widget cell, replacing the bare "indisponível".
    public static string UnavailableText(string id) => (ClaudeSources.IsClaudeId(id) ? "claude" : id) switch
    {
        "claude" or "codex" or "kiro" or "antigravity" => "indisponível · login na CLI",
        "copilot" => "indisponível · login no gh",
        _ when IsProvider(id) => "sem leitura no Windows",
        _ => "indisponível"
    };
}
