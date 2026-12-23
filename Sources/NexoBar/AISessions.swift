import Foundation

/// Um processo do `ps`: caminho do executável (`comm`), linha de comando inteira (`args`) e, quando o `ps` os deu, pid, pai e dono.
struct ClaudeProcess: Equatable {
    var path: String
    var args: String
    var pid: Int32 = 0
    var ppid: Int32 = 0
    var uid: UInt32?

    /// Argumentos depois do executável; o caminho pode ter espaços, então tira o prefixo quando `args` o repete.
    var argumentTokens: [String] {
        let rest = args.hasPrefix(path) ? args.dropFirst(path.count) : args.drop(while: { $0 != " " })
        return rest.split(separator: " ", omittingEmptySubsequences: true).map(String.init)
    }
    /// Primeiro argumento depois do executável.
    var firstArgument: String? { argumentTokens.first }
    var executableName: String { (path as NSString).lastPathComponent }
}

/// Sessões abertas de Codex, Kiro e Antigravity. `nil` é leitura que falhou (o campo fica ausente); 0 é zero sessões.
struct OtherAISessions: Equatable {
    var codex: Int?
    var kiro: Int?
    var antigravity: Int?
}

/// Classificador puro: o caminho do executável decide o cliente e o subcomando decide se o processo é sessão. O texto de um prompt
/// nunca muda a classe. Só entram processos do usuário atual; processos descendentes do próprio NexoBar (consultas de cota) e filhos de uma
/// sessão do mesmo cliente (o `node` do `kiro-cli acp`, o `agy --worker`, um `app-server` aberto por um terminal) não contam.
enum AISessionClassifier {
    enum Client { case codex, kiro, antigravity }
    enum Kind { case session, helper, other }

    /// Opções que consomem o argumento seguinte, por cliente (`--x=y` já vem em um token só).
    private static let valueOptions: [Client: Set<String>] = [
        .codex: ["-c", "--config", "--enable", "--disable", "--remote", "--remote-auth-token-env", "-i", "--image", "-m", "--model", "--local-provider",
                 "-p", "--profile", "-s", "--sandbox", "-C", "--cd", "--add-dir", "-a", "--ask-for-approval", "--env"],
        .kiro: ["--agent", "--resume-id", "--model", "--effort", "--trust-tools", "--workspace-trust", "-f", "--format", "--output-format", "-d",
                "--delete-session", "--session-source", "-w", "--wrap", "--agent-engine", "--mode", "--repo"],
        .antigravity: ["--add-dir", "--agent", "--conversation", "-r", "--resume", "--effort", "--input-format", "--json-schema", "--log-file", "--mode",
                       "--model", "--output-format", "--print-timeout", "--project", "--remote-agent", "--settings"],
    ]
    private static let codexSessions: Set<String> = ["exec", "e", "review", "resume", "fork"]
    private static let codexHelpers: Set<String> = ["app-server", "exec-server", "mcp", "mcp-server", "remote-control"]
    private static let codexOthers: Set<String> = ["agents", "login", "logout", "plugin", "app", "completion", "update", "doctor", "sandbox", "debug", "queue",
                                                    "archive", "delete", "migrate-rollouts", "migrate-nfs-db", "unarchive", "features", "help", "apply", "cloud", "proto"]
    private static let kiroSessions: Set<String> = ["chat", "acp"]
    private static let kiroOthers: Set<String> = ["agent", "login", "logout", "whoami", "profile", "settings", "diagnostic", "issue", "crew", "mcp", "powers", "update", "integrations", "help"]
    private static let kiroListing: Set<String> = ["-l", "--list-sessions", "--list-models", "-d", "--delete-session", "--help", "-h", "--version", "-V"]
    private static let agyOthers: Set<String> = ["agent", "agents", "agentview", "changelog", "conversations", "help", "install", "login", "logout", "mcp", "mic-serve",
                                                  "models", "plugin", "plugins", "remote-control", "server", "update", "usage"]
    private static let agyPrompt: Set<String> = ["-p", "--print", "--prompt", "-i", "--prompt-interactive"]

    static func client(of process: ClaudeProcess) -> Client? {
        switch process.executableName {
        case "codex": return .codex
        case "kiro-cli": return .kiro
        case "agy": return .antigravity
        default: return nil
        }
    }

    /// Lê os argumentos até o prompt: o subcomando (primeiro posicional, se for conhecido) e as opções que vêm antes dele e as do subcomando.
    /// Opções e valores de opção são pulados pela tabela do cliente. O primeiro posicional que não é subcomando conhecido é o prompt, e a
    /// leitura para ali: nada do texto do prompt vira opção nem subcomando.
    static func parse(_ tokens: [String], client: Client) -> (sub: String?, flags: Set<String>, prompt: Bool) {
        let values = valueOptions[client] ?? []
        var sub: String?, flags: Set<String> = []
        var index = 0
        while index < tokens.count {
            let token = tokens[index]
            if token == "--" { return (sub, flags, true) }
            if token.hasPrefix("-") {
                flags.insert(token.split(separator: "=", maxSplits: 1).first.map(String.init) ?? token)
                if client == .antigravity, agyPrompt.contains(token) { return (sub, flags, true) }
                index += values.contains(token) ? 2 : 1
                continue
            }
            if sub == nil, knownSubcommands(client).contains(token) { sub = token; index += 1; continue }
            return (sub, flags, true)
        }
        return (sub, flags, false)
    }

    private static func knownSubcommands(_ client: Client) -> Set<String> {
        switch client {
        case .codex: return codexSessions.union(codexHelpers).union(codexOthers)
        case .kiro: return kiroSessions.union(kiroOthers)
        case .antigravity: return agyOthers.union(["acp"])
        }
    }

    static func kind(of process: ClaudeProcess, client: Client) -> Kind {
        let (sub, flags, _) = parse(process.argumentTokens, client: client)
        switch client {
        case .codex:
            if !flags.isDisjoint(with: ["-h", "--help", "-V", "--version"]) { return .other }
            guard let sub else { return .session }
            if codexSessions.contains(sub) { return .session }
            return codexHelpers.contains(sub) ? .helper : .other
        case .kiro:
            if !flags.isDisjoint(with: kiroListing) { return .other }
            guard let sub else { return .session }
            return kiroSessions.contains(sub) ? .session : .other
        case .antigravity:
            if flags.contains("--worker") { return .other }
            if !flags.isDisjoint(with: agyPrompt) { return .session }
            guard let sub else { return .session }
            return sub == "acp" ? .session : .other
        }
    }

    /// Conta as sessões. `openFiles` devolve os arquivos abertos de um pid, ou `nil` se a leitura falhou.
    static func count(_ processes: [ClaudeProcess], ownPID: Int32, userID: UInt32, openFiles: (Int32) -> [String]?) -> OtherAISessions {
        let mine = processes.filter { $0.uid == userID && $0.pid > 0 }
        var byPID: [Int32: ClaudeProcess] = [:]
        for process in mine { byPID[process.pid] = process }
        var classes: [Int32: (client: Client, kind: Kind)] = [:]
        for process in mine { if let client = client(of: process) { classes[process.pid] = (client, kind(of: process, client: client)) } }

        /// Sobe pelos pais (com limite e proteção contra ciclo): é descendente do NexoBar, ou de uma sessão do mesmo cliente?
        func excluded(_ process: ClaudeProcess, client: Client) -> Bool {
            var seen: Set<Int32> = [process.pid]
            var parent = process.ppid
            for _ in 0..<32 {
                if parent <= 1 || !seen.insert(parent).inserted { return false }
                if parent == ownPID { return true }
                guard let up = byPID[parent] else { return false }
                if let c = classes[up.pid], c.client == client, c.kind == .session { return true }
                parent = up.ppid
            }
            return false
        }

        var result = OtherAISessions(codex: 0, kiro: 0, antigravity: 0)
        var rollouts: Set<String> = []
        var codexFailed = false
        for process in mine {
            guard let (client, kind) = classes[process.pid], !excluded(process, client: client) else { continue }
            switch (client, kind) {
            case (.codex, .session): result.codex? += 1
            case (.kiro, .session): result.kiro? += 1
            case (.antigravity, .session): result.antigravity? += 1
            case (.codex, .helper):
                guard let files = openFiles(process.pid) else { codexFailed = true; continue }
                for file in files where rolloutName(file) { rollouts.insert(URL(fileURLWithPath: file).standardizedFileURL.path) }
            default: break
            }
        }
        result.codex = codexFailed ? nil : (result.codex ?? 0) + rollouts.count
        return result
    }

    private static func rolloutName(_ path: String) -> Bool {
        let name = (path as NSString).lastPathComponent
        return name.hasPrefix("rollout-") && name.hasSuffix(".jsonl")
    }

    /// Caminhos dos arquivos abertos de um processo, ou `nil` se a leitura falhou. Processo que já saiu não tem arquivo aberto.
    static func openFilePaths(of pid: Int32) -> [String]? {
        // A libproc devolve 0 (e não -1) quando falha; o `errno` diz se o processo já saiu (ESRCH: nenhum arquivo aberto).
        errno = 0
        let size = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, nil, 0)
        if size <= 0 { return errno == ESRCH ? [] : nil }
        var fds = [proc_fdinfo](repeating: proc_fdinfo(), count: min(4096, Int(size) / MemoryLayout<proc_fdinfo>.stride + 8))
        errno = 0
        let bytes = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, &fds, Int32(fds.count * MemoryLayout<proc_fdinfo>.stride))
        if bytes <= 0 { return errno == ESRCH ? [] : nil }
        return fds.prefix(min(fds.count, Int(bytes) / MemoryLayout<proc_fdinfo>.stride)).compactMap { fd in
            guard fd.proc_fdtype == UInt32(PROX_FDTYPE_VNODE) else { return nil }
            var info = vnode_fdinfowithpath()
            let size = Int32(MemoryLayout<vnode_fdinfowithpath>.size)
            guard proc_pidfdinfo(pid, fd.proc_fd, PROC_PIDFDVNODEPATHINFO, &info, size) == size else { return nil }
            return withUnsafePointer(to: &info.pvip.vip_path) { $0.withMemoryRebound(to: CChar.self, capacity: Int(MAXPATHLEN)) { String(cString: $0) } }
        }
    }
}
