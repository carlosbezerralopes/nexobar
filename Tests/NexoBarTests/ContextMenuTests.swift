import XCTest
@testable import NexoBar

final class ContextMenuTests: XCTestCase {
    private func directory() -> URL {
        FileManager.default.temporaryDirectory.appendingPathComponent("nexobar/context-menu-tests/\(UUID().uuidString)")
    }

    func testRefreshClaudeIsEnabledOnlyWhileClaudeIsOn() async {
        let folder = directory(); defer { try? FileManager.default.removeItem(at: folder) }
        await MainActor.run {
            let delegate = ApplicationDelegate()
            let dashboard = Dashboard(directory: folder)
            delegate.dashboard = dashboard
            @MainActor func refreshEnabled(claudeOn: Bool) -> Bool? {
                dashboard.items = dashboard.items.map { item in
                    var item = item
                    if item.id == .claude { item.enabled = claudeOn }
                    return item
                }
                return delegate.contextMenu(for: nil).item(withTitle: "Atualizar Claude")?.isEnabled
            }
            XCTAssertEqual(refreshEnabled(claudeOn: true), true)
            XCTAssertEqual(refreshEnabled(claudeOn: false), false)
        }
    }

    func testDetailItemFollowsQuotaResetOption() async {
        let folder = directory(); defer { try? FileManager.default.removeItem(at: folder) }
        await MainActor.run {
            let delegate = ApplicationDelegate()
            let dashboard = Dashboard(directory: folder)
            delegate.dashboard = dashboard
            dashboard.appearance.showQuotaReset = true
            XCTAssertEqual(delegate.contextMenu(for: nil).item(withTitle: "Detalhar tempo restante")?.isEnabled, true)
            dashboard.appearance.showQuotaReset = false
            XCTAssertEqual(delegate.contextMenu(for: nil).item(withTitle: "Detalhar tempo restante")?.isEnabled, false)
        }
    }
}
