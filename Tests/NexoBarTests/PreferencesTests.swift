import XCTest
@testable import NexoBar

final class PreferencesTests: XCTestCase {
    func testOrderVisibilityAndLabelsSurviveRelaunch() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent("nexobar/preferences-tests/\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: directory) }
        try await MainActor.run {
            let store = Dashboard(directory: directory)
            var item = try XCTUnwrap(store.items.first(where: { $0.id == .kiro }))
            item.enabled = false
            item.label = "Minha cota"
            item.showLabel = true
            store.update(item)
            store.move(.kiro, offset: -1)
            let restored = Dashboard(directory: directory)
            XCTAssertEqual(restored.items, store.items)
            XCTAssertEqual(restored.items.first(where: { $0.id == .kiro })?.enabled, false)
            XCTAssertNil(store.saveError)
        }
    }

    /// DP13: o layout `primary` foi removido; quem o tinha salvo passa ao horizontal sem perder o resto.
    func testRemovedPrimaryQuotaLayoutMigratesToHorizontalKeepingOtherChoices() async throws {
        let json = #"{"quotaLayout":"primary","iconStyle":"letters","identity":"connection","showPlan":false,"detailedTime":true}"#
        let decoded = try JSONDecoder().decode(BarAppearance.self, from: Data(json.utf8))
        XCTAssertEqual(decoded.quotaLayout, .inline)
        XCTAssertEqual(decoded.iconStyle, .letters)
        XCTAssertFalse(decoded.showPlan)
        XCTAssertTrue(decoded.detailedTime)
        XCTAssertEqual(QuotaBarLayout.allCases, [.stacked, .inline])
        XCTAssertEqual(try JSONDecoder().decode(BarAppearance.self, from: Data(#"{"quotaLayout":"stacked"}"#.utf8)).quotaLayout, .stacked)
        XCTAssertEqual(try JSONDecoder().decode(BarAppearance.self, from: Data(#"{"quotaLayout":"qualquer"}"#.utf8)).quotaLayout, .inline)

        let directory = FileManager.default.temporaryDirectory.appendingPathComponent("nexobar/preferences-tests/\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: directory) }
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        try Data(json.utf8).write(to: directory.appendingPathComponent("appearance.json"))
        await MainActor.run {
            let store = Dashboard(directory: directory)
            XCTAssertEqual(store.appearance.quotaLayout, .inline)
            XCTAssertEqual(store.appearance.iconStyle, .letters)
            XCTAssertFalse(store.appearance.showPlan)
            XCTAssertNil(store.saveError)
        }
    }
}
