import XCTest
@testable import NexoBar
import WorkersTelemetry

/// Sessões abertas de Codex, Kiro e Antigravity pelo classificador de processos. Só dados sintéticos.
final class AISessionsTests: XCTestCase {
    private let me: UInt32 = 501
    private let own: Int32 = 100
    private let codexCLI = "/srv/exemplo/bin/codex"
    private let codexApp = "/Applications/App.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex"
    private let kiro = "/srv/exemplo/bin/kiro-cli"
    private let agy = "/srv/exemplo/bin/agy"

    private func proc(_ path: String, _ args: String = "", pid: Int32, ppid: Int32 = 1, uid: UInt32? = 501) -> ClaudeProcess {
        ClaudeProcess(path: path, args: ([path] + (args.isEmpty ? [] : [args])).joined(separator: " "), pid: pid, ppid: ppid, uid: uid)
    }
    private func count(_ list: [ClaudeProcess], files: [Int32: [String]] = [:], failing: Set<Int32> = []) -> OtherAISessions {
        AISessionClassifier.count(list, ownPID: own, userID: me) { failing.contains($0) ? nil : files[$0] ?? [] }
    }

    func testOnlyTheCurrentUsersProcessesCount() {
        let result = count([proc(codexCLI, pid: 200), proc(codexCLI, pid: 201, uid: 0), proc(kiro, pid: 202, uid: 502), proc(agy, pid: 203, uid: nil)])
        XCTAssertEqual(result, OtherAISessions(codex: 1, kiro: 0, antigravity: 0))
    }

    func testCodexTerminalAndExecCountOneEachAndPromptTextNeverChangesTheClass() {
        let list = [proc(codexCLI, pid: 200), proc(codexCLI, "exec --json fazer algo", pid: 201),
                    proc(codexCLI, "-c x=exec explique o app-server e o usage", pid: 202),
                    proc(codexCLI, "login", pid: 203), proc(codexCLI, "--version", pid: 204)]
        XCTAssertEqual(count(list).codex, 3, "terminal, exec e prompt contam; login e --version não")
    }

    func testFlagsInsideThePromptNeverChangeTheClass() {
        let codex = [proc(codexCLI, "exec rode grep -h foo e --version", pid: 300), proc(codexCLI, "explique --help", pid: 301)]
        XCTAssertEqual(count(codex).codex, 2)
        let kiros = [proc(kiro, "chat liste com -l e --list-models", pid: 302), proc(kiro, "chat --agent x resuma -d", pid: 303)]
        XCTAssertEqual(count(kiros).kiro, 2)
        let agys = [proc(agy, "-p explique o --worker", pid: 304), proc(agy, "--model m explique login --worker", pid: 305)]
        XCTAssertEqual(count(agys).antigravity, 2)
        XCTAssertEqual(count([proc(agy, "--worker", pid: 306), proc(kiro, "chat -l", pid: 307), proc(codexCLI, "-h", pid: 308)]),
                       OtherAISessions(codex: 0, kiro: 0, antigravity: 0), "as mesmas opções antes do prompt valem")
    }

    func testMissingProcessHasNoOpenFilesButUnreadableIsFailure() {
        XCTAssertEqual(AISessionClassifier.openFilePaths(of: 999_999), [], "pid inexistente: ESRCH, nenhum arquivo aberto")
        XCTAssertNotNil(AISessionClassifier.openFilePaths(of: getpid()))
    }

    func testCodexAppHelpersDoNotCountButTheirDistinctRolloutsDo() {
        let configs = "-c features.statsig_gates=true --enable respect_system_proxy -c forced_login_method=\"chatgpt\""
        let list = [proc(codexApp, "\(configs) app-server --listen stdio://", pid: 210), proc(codexApp, "\(configs) app-server", pid: 211),
                    proc(codexApp, "\(configs) exec-server", pid: 212),
                    proc("/Applications/App.app/Contents/Frameworks/Helpers/Codex (Aperitif).app/Contents/MacOS/Codex (Aperitif)", "--type=renderer", pid: 213),
                    proc("/srv/exemplo/.codex/computer-use/SkyComputerUseService", pid: 214)]
        let sameRollout = "/srv/exemplo/.codex/sessions/2026/12/23/rollout-2026-a.jsonl"
        let result = count(list, files: [210: [sameRollout, "/srv/exemplo/.codex/log.db"], 211: [sameRollout], 212: ["/srv/exemplo/.codex/sessions/2026/12/23/rollout-2026-b.jsonl"]])
        XCTAssertEqual(result.codex, 2, "dois app-server com o mesmo rollout contam um; o outro rollout é de outra conversa")
        XCTAssertEqual(count(list).codex, 0, "sem rollout aberto, zero (não ausente)")
    }

    func testRolloutHeldByTheTerminalChildIsNotCountedTwice() {
        let terminal = proc(codexCLI, pid: 220)
        let child = proc(codexCLI, "app-server", pid: 221, ppid: 220)
        let result = count([terminal, child], files: [221: ["/srv/exemplo/.codex/sessions/rollout-x.jsonl"]])
        XCTAssertEqual(result.codex, 1, "o app-server filho do terminal é a mesma conversa")
    }

    func testRolloutReadFailureLeavesOnlyCodexAbsent() {
        let list = [proc(codexApp, "app-server", pid: 230), proc(kiro, pid: 231), proc(agy, pid: 232)]
        let result = count(list, failing: [230])
        XCTAssertNil(result.codex, "falha de leitura é ausente, não 0")
        XCTAssertEqual(result.kiro, 1)
        XCTAssertEqual(result.antigravity, 1)
    }

    func testKiroAcpAndItsChildCountOnce() {
        let acp = proc(kiro, "acp --agent-engine v3", pid: 240)
        let node = proc("/opt/homebrew/bin/node", "/srv/exemplo/kiro/server.js", pid: 241, ppid: 240)
        let chat = proc(kiro, "chat --agent x", pid: 242)
        let plain = proc(kiro, "--resume", pid: 243)
        let notSessions = [proc(kiro, "login", pid: 244), proc(kiro, "whoami", pid: 245), proc(kiro, "chat --list-sessions", pid: 246), proc(kiro, "mcp list", pid: 247)]
        XCTAssertEqual(count([acp, node, chat, plain] + notSessions).kiro, 3)
        let child = proc(kiro, "chat", pid: 248, ppid: 240)
        XCTAssertEqual(count([acp, child]).kiro, 1, "filho do mesmo cliente não conta")
    }

    func testAntigravityAcpWorkerAndNonSessionCommands() {
        let acp = proc(agy, "acp", pid: 250)
        let worker = proc(agy, "acp --worker", pid: 251, ppid: 250)
        let interactive = proc(agy, "--model x", pid: 252)
        let print = proc(agy, "-p usage", pid: 253)
        let notSessions = [proc(agy, "usage", pid: 254), proc(agy, "models", pid: 255), proc(agy, "login", pid: 256), proc(agy, "--conversation abc agents", pid: 257)]
        XCTAssertEqual(count([acp, worker, interactive, print] + notSessions).antigravity, 3, "acp, interativo e -p; o worker e os comandos de consulta não")
    }

    func testNexoBarsOwnQueriesAndForeignExecutablesDoNotCount() {
        let query = proc(kiro, "acp --agent-engine v3", pid: 260, ppid: 100)
        let viaTerminal = proc(agy, "usage", pid: 262, ppid: 261)
        let wrapper = proc("/usr/bin/script", "script -q /dev/null agy usage", pid: 261, ppid: 100)
        let appServer = proc(codexCLI, "app-server --listen stdio://", pid: 263, ppid: 100)
        let node = proc("/opt/homebrew/bin/node", "node /srv/exemplo/lib/codex/bin/codex.js kiro-cli agy", pid: 264)
        let editor = proc("/Applications/Antigravity IDE.app/Contents/MacOS/Antigravity", "", pid: 265)
        let kiroApp = proc("/Applications/Kiro.app/Contents/MacOS/Kiro", "", pid: 266)
        XCTAssertEqual(count([query, viaTerminal, wrapper, appServer, node, editor, kiroApp], files: [263: ["/srv/exemplo/.codex/rollout-z.jsonl"]]),
                       OtherAISessions(codex: 0, kiro: 0, antigravity: 0), "só os clientes de verdade contam; o editor e o Kiro.app não")
    }

    func testParentCycleDoesNotHang() {
        let a = proc(kiro, "acp", pid: 270, ppid: 271), b = proc("/usr/bin/x", "", pid: 271, ppid: 270)
        XCTAssertEqual(count([a, b]).kiro, 1)
    }

    func testPsFailureLeavesEverythingAbsentInTheJSON() throws {
        let mac = MacTelemetry(home: FileManager.default.temporaryDirectory.appendingPathComponent("NexoBar/sess-\(UUID().uuidString)"))
        let reading = IndicatorReading(id: .codex, value: "x", detail: "d", sampledAt: Date(), windows: [QuotaWindow(name: "S", usedPercent: 1, id: "primary")])
        let absent = mac.ia([reading], others: OtherAISessions())
        XCTAssertNil((absent["contas"] as? [[String: Any]])?.first?["sessoes"])
        let zero = mac.ia([reading], others: OtherAISessions(codex: 0, kiro: nil, antigravity: nil))
        let json = try JSONSerialization.data(withJSONObject: zero)
        XCTAssertEqual(((zero["contas"] as? [[String: Any]])?.first?["sessoes"]) as? Int, 0, "zero sessões publica 0")
        let text = String(decoding: json, as: UTF8.self)
        XCTAssertFalse(text.contains("rollout") || text.contains("/srv/"), "nenhum caminho sai no JSON")
    }

    func testSessionsGoToTheMainAccountOfTheClientOnly() {
        let mac = MacTelemetry(home: FileManager.default.temporaryDirectory.appendingPathComponent("NexoBar/sess-\(UUID().uuidString)"))
        let readings = [IndicatorID.kiro, .antigravity, .codex].map { IndicatorReading(id: $0, value: "x", detail: "d", sampledAt: Date(), windows: [QuotaWindow(name: "S", usedPercent: 1, id: "primary")]) }
        let contas = (mac.ia(readings, others: OtherAISessions(codex: 2, kiro: 1, antigravity: 4))["contas"] as? [[String: Any]]) ?? []
        XCTAssertEqual(Dictionary(uniqueKeysWithValues: contas.map { ($0["cliente"] as! String, $0["sessoes"] as? Int) }), ["codex": 2, "kiro": 1, "antigravity": 4])
    }

    func testJoinWithOwnersFiltersOtherUsersAndFillsParents() {
        let uid = getuid()
        let paths = "10 /srv/exemplo/bin/kiro-cli\n11 /srv/exemplo/bin/agy\n12 /srv/exemplo/bin/codex\n"
        let args = "10 /srv/exemplo/bin/kiro-cli acp\n11 /srv/exemplo/bin/agy\n12 /srv/exemplo/bin/codex\n"
        let owners = "10 1 \(uid)\n11 10 \(uid)\n"
        let joined = MacTelemetry.joinProcesses(paths: paths, args: args, owners: owners).sorted { $0.pid < $1.pid }
        XCTAssertEqual(joined.map(\.pid), [10, 11], "o processo sem dono conhecido sai")
        XCTAssertEqual(joined[1].ppid, 10)
    }
}
