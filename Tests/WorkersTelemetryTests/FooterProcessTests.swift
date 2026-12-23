import XCTest
@testable import WorkersTelemetry

final class FooterProcessTests: XCTestCase {
    func testCountsGoFromMaximumDownToZero() {
        XCTAssertEqual(WorkerFormat.footerProcessCounts(maximum: 3), [3, 2, 1, 0])
        XCTAssertEqual(WorkerFormat.footerProcessCounts(maximum: 1), [1, 0])
    }

    func testAlwaysHasTheEmptyVariant() {
        XCTAssertEqual(WorkerFormat.footerProcessCounts(maximum: 0), [0])
        XCTAssertEqual(WorkerFormat.footerProcessCounts(maximum: -2), [0])
    }
}
