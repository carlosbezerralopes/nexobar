import XCTest
@testable import NexoBar
import WorkersTelemetry

final class MacTelemetryTests: XCTestCase {
    func testTopProcessesComeFromPsSortedByCPU() {
        let top = MacTelemetry.parseTop("""
              1   0,0   16384 launchd
            812  12.5  204800 Google Chrome Helper
            900   3.0   10240 claude
            901   7.0    1024 WindowServer
            lixo
            """)
        XCTAssertEqual(top.map { $0["nome"] as? String }, ["Google Chrome Helper", "WindowServer", "claude"])
        XCTAssertEqual(top.first?["ram_mb"] as? Double, 200)
    }

    private let home = "/srv/exemplo"
    private var desktopPath: String { "\(home)/Library/Application Support/Claude/claude-code/2.1.317/abc/claude.app/Contents/MacOS/claude" }
    private func cli(_ args: String = "") -> ClaudeProcess { ClaudeProcess(path: "\(home)/.local/bin/claude", args: "\(home)/.local/bin/claude \(args)") }
    private func desktop(_ args: String = "--output-format stream-json") -> ClaudeProcess { ClaudeProcess(path: desktopPath, args: "\(desktopPath) \(args)") }
    private var wrapper: ClaudeProcess {
        ClaudeProcess(path: "/Applications/Claude.app/Contents/Helpers/disclaimer",
                      args: "/Applications/Claude.app/Contents/Helpers/disclaimer --pgroup -- \(desktopPath) --output-format stream-json")
    }

    func testDesktopSessionCountsOnceDespiteTheWrapper() {
        XCTAssertEqual(MacTelemetry.countClaude([desktop(), wrapper]), ClaudeSessions(cli: 0, desktop: 1))
        XCTAssertEqual(MacTelemetry.countClaude([desktop(), wrapper, desktop(), wrapper, desktop(), wrapper]).desktop, 3)
    }

    func testCLISessionsAndVersionsAreSeparatedFromDesktop() {
        let versions = ClaudeProcess(path: "\(home)/.local/share/claude/versions/2.1.319", args: "\(home)/.local/share/claude/versions/2.1.319 --print --sdk-url https://x")
        let result = MacTelemetry.countClaude([cli("--resume"), cli("-p x"), versions, desktop(), wrapper])
        XCTAssertEqual(result, ClaudeSessions(cli: 3, desktop: 1))
        XCTAssertEqual(result.total, 4)
    }

    func testPromptThatQuotesThePathsDoesNotCount() {
        let quoting = ClaudeProcess(path: "/opt/homebrew/bin/node", args: "node run.js \(desktopPath) /Applications/Claude.app/Contents/Helpers/disclaimer \(home)/.local/bin/claude")
        let prompt = cli("-p confira \(desktopPath) e /claude/versions/ no texto")
        XCTAssertEqual(MacTelemetry.countClaude([quoting, prompt]), ClaudeSessions(cli: 1, desktop: 0), "o prompt é uma sessão do CLI; o texto não cria outra")
    }

    func testRemoteControlProcessSkippedButItsSessionsCount() {
        let remote = cli("remote-control --prefix mac")
        let child = ClaudeProcess(path: "\(home)/.local/share/claude/versions/2.1.319", args: "\(home)/.local/share/claude/versions/2.1.319 --sdk-url x remote-control")
        let promptWithWord = cli("-p explique o remote-control")
        XCTAssertEqual(MacTelemetry.countClaude([remote, child, promptWithWord]), ClaudeSessions(cli: 2, desktop: 0))
    }

    func testOtherProcessesAndTheMainAppDoNotCount() {
        let main = ClaudeProcess(path: "/Applications/Claude.app/Contents/MacOS/Claude", args: "/Applications/Claude.app/Contents/MacOS/Claude")
        let helper = ClaudeProcess(path: "/Applications/Claude.app/Contents/Frameworks/Claude Helper.app/Contents/MacOS/Claude Helper", args: "Claude Helper --type=gpu")
        let other = ClaudeProcess(path: "/usr/bin/claudette", args: "claudette")
        XCTAssertEqual(MacTelemetry.countClaude([main, helper, other]), ClaudeSessions(cli: 0, desktop: 0))
    }

    func testJoinProcessesPairsPathAndArgsByPid() {
        let paths = "  925 /Applications/Claude.app/Contents/MacOS/Claude\n11688 \(desktopPath)\n"
        let args = " 925 /Applications/Claude.app/Contents/MacOS/Claude\n11688 \(desktopPath) --x\n99 solto\n"
        let joined = MacTelemetry.joinProcesses(paths: paths, args: args)
        XCTAssertEqual(joined.count, 2)
        XCTAssertEqual(MacTelemetry.countClaude(joined), ClaudeSessions(cli: 0, desktop: 1))
    }

    func testSessionsGoToTheirAccountAndSingleAccountGetsTheSum() {
        let sessions = ClaudeSessions(cli: 5, desktop: 15)
        XCTAssertEqual(MacTelemetry.sessionsByAccount(claudeIDs: ["claude", "claude:desktop"], sessions: sessions), ["claude": 5, "claude:desktop": 15])
        XCTAssertEqual(MacTelemetry.sessionsByAccount(claudeIDs: ["claude"], sessions: sessions), ["claude": 20], "conta única: a soma")
        XCTAssertEqual(MacTelemetry.sessionsByAccount(claudeIDs: ["claude:desktop"], sessions: sessions), ["claude:desktop": 20])
        XCTAssertEqual(MacTelemetry.sessionsByAccount(claudeIDs: ["claude", "claude:abc12345", "claude:desktop"], sessions: sessions), ["claude": 5, "claude:desktop": 15])
        XCTAssertTrue(MacTelemetry.sessionsByAccount(claudeIDs: [], sessions: sessions).isEmpty)
    }

    func testUptimeFromBootTime() {
        let boot = Date(timeIntervalSince1970: 1_000_000)
        XCTAssertEqual(MacTelemetry.uptimeSeconds(boot: boot, now: boot.addingTimeInterval(273_600.9)), 273_600)
        XCTAssertNil(MacTelemetry.uptimeSeconds(boot: boot, now: boot.addingTimeInterval(-1)), "relógio antes do boot não vira 0")
        XCTAssertNotNil(MacTelemetry.bootTime())
    }

    func testDiskActivityIsBusyTimeOverTheIntervalAndRejectsResets() {
        let a = MacTelemetry.DiskCounters(bytesRead: 0, bytesWritten: 0, busyNanoseconds: 0)
        let b = MacTelemetry.DiskCounters(bytesRead: 10_485_760, bytesWritten: 5_242_880, busyNanoseconds: 1.4e9)
        let rates = MacTelemetry.diskActivity(from: a, to: b, seconds: 5)
        XCTAssertEqual(rates?.active, 28)
        XCTAssertEqual(rates?.read, 2_097_152)
        XCTAssertEqual(rates?.write, 1_048_576)
        XCTAssertEqual(MacTelemetry.diskActivity(from: a, to: MacTelemetry.DiskCounters(bytesRead: 0, bytesWritten: 0, busyNanoseconds: 9e9), seconds: 5)?.active, 100)
        XCTAssertNil(MacTelemetry.diskActivity(from: b, to: a, seconds: 5))
        XCTAssertNil(MacTelemetry.diskActivity(from: a, to: b, seconds: 0))
    }

    func testWrittenFileDecodesAsAWorkerReadingWithoutInventedValues() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent("NexoBar/mac-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: directory) }
        try MacTelemetry().write(hardware: .init(cpu: 12.4, cpuTemperature: nil, gpu: 3, gpuTemperature: 41.6, memoryUsedBytes: 8 * 1_073_741_824),
                                 now: Date(timeIntervalSince1970: 1000), directory: directory)
        let snapshot = try XCTUnwrap(WorkersTelemetry.load(directory: directory).first)
        XCTAssertEqual(snapshot.id, "mac")
        let reading = try XCTUnwrap(snapshot.reading)
        XCTAssertEqual(reading.cpu?.uso, 12)
        XCTAssertNil(reading.cpu?.temp)
        XCTAssertEqual(reading.gpu?.temp, 42)
        XCTAssertNotNil(reading.gpu?.vram_total_mb, "limite da GPU pelo Metal")
        XCTAssertNil(reading.gpu?.watts, "watts só a partir da segunda leitura")
        XCTAssertEqual(reading.ram?.usada_gb, 8)
        XCTAssertEqual(reading.ram?.instalada_gb, (Double(ProcessInfo.processInfo.physicalMemory) / 1_073_741_824).rounded())
        XCTAssertEqual(reading.recebido, 1000)
        XCTAssertNil(reading.ssd?.ativo, "a primeira leitura não tem intervalo para o tempo ativo")
    }
}

final class SMCNumberTests: XCTestCase {
    func testFanSpeedIsReadWithoutTheTemperatureFilter() {
        let rpm: [UInt8] = [0, 64, 169, 68]   // flt 1354, medido no F0Ac de um Mac17,8
        XCTAssertEqual(HardwareSensorDecoding.smcNumber(type: "flt ", bytes: rpm), 1354)
        XCTAssertNil(HardwareSensorDecoding.smcValue(type: "flt ", bytes: rpm), "1354 não é temperatura")
    }
}

final class GPUEnergyTests: XCTestCase {
    func testEnergyUnitsConvertToJoulesAndUnknownUnitsAreDropped() {
        XCTAssertEqual(GPUEnergy.joules(139_193_801, unit: "nJ"), 0.139193801)
        XCTAssertEqual(GPUEnergy.joules(2500, unit: "mJ"), 2.5)
        XCTAssertEqual(GPUEnergy.joules(2_000_000, unit: "uJ"), 2)
        XCTAssertNil(GPUEnergy.joules(5, unit: "W"))
    }

    func testSecondSampleGivesWattsWhenIOReportIsAvailable() {
        let energy = GPUEnergy()
        XCTAssertNil(energy.watts(uptime: 1), "primeira leitura não tem intervalo")
        Thread.sleep(forTimeInterval: 0.3)
        if let watts = energy.watts(uptime: 1.3) { XCTAssertGreaterThanOrEqual(watts, 0) }
    }
}

final class WorkerWakerTests: XCTestCase {
    func testOnlyWorkersWithTheScriptPresentCanBeWoken() throws {
        let home = FileManager.default.temporaryDirectory.appendingPathComponent("NexoBar/waker-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: home) }
        let script = WorkerWaker.script(home: home)
        XCTAssertFalse(WorkerWaker.canWake("worker-a", script: script), "sem o script do ~/.agents, sem a opção")
        try FileManager.default.createDirectory(at: script.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data("exit 0".utf8).write(to: script)
        XCTAssertTrue(WorkerWaker.canWake("worker-a", script: script))
        XCTAssertFalse(WorkerWaker.canWake("mac", script: script), "o Mac não se acorda")
    }
}
