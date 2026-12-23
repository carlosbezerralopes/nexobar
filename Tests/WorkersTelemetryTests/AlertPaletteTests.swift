import XCTest
@testable import WorkersTelemetry

final class AlertPaletteTests: XCTestCase {
    func testLightModeAlertTextKeepsContrastOnLightCard() {
        let card = AlertPalette.lightCard
        for (name, color) in [("laranja", AlertPalette.orangeText), ("vermelho", AlertPalette.redText)] {
            XCTAssertGreaterThanOrEqual(color.contrast(with: card), AlertPalette.minimumContrast, name)
            XCTAssertGreaterThanOrEqual(color.contrast(with: AlertPalette.RGB(255, 255, 255)), AlertPalette.minimumContrast, "\(name) no branco")
        }
    }

    func testHexValuesAreTheOnesInTheBrief() {
        XCTAssertEqual(AlertPalette.orangeText, AlertPalette.RGB(0xB0, 0x52, 0x00))
        XCTAssertEqual(AlertPalette.redText, AlertPalette.RGB(0xC2, 0x1A, 0x1A))
    }

    func testOrangeLosesContrastOnlyOnDarkerGraysThanTheReferenceCard() {
        XCTAssertGreaterThanOrEqual(AlertPalette.orangeText.contrast(with: AlertPalette.RGB(0xEF, 0xEF, 0xEF)), AlertPalette.minimumContrast)
        XCTAssertLessThan(AlertPalette.orangeText.contrast(with: AlertPalette.RGB(0xEE, 0xEE, 0xEE)), AlertPalette.minimumContrast)
    }

    func testContrastFormulaMatchesKnownValues() {
        let black = AlertPalette.RGB(0, 0, 0), white = AlertPalette.RGB(255, 255, 255)
        XCTAssertEqual(black.contrast(with: white), 21, accuracy: 0.001)
        XCTAssertEqual(white.contrast(with: white), 1, accuracy: 0.001)
    }
}
