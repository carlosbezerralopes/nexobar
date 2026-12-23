import XCTest
@testable import NexoBar

/// Os leitores de conta relêem o arquivo quando ele muda, também numa fila de fundo (sem run loop): a `URL` guardada não pode
/// segurar a data de modificação lida da primeira vez.
final class AccountFileReadTests: XCTestCase {
    private var home: URL!
    override func setUpWithError() throws {
        home = FileManager.default.temporaryDirectory.appendingPathComponent("NexoBar/account-file-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: home.appendingPathComponent("Library/Application Support/Claude"), withIntermediateDirectories: true)
    }
    override func tearDownWithError() throws { try? FileManager.default.removeItem(at: home) }

    private func background<T>(_ work: @escaping () -> T) -> T {
        let done = expectation(description: "fila de fundo"); var result: T!
        DispatchQueue.global(qos: .utility).async { result = work(); done.fulfill() }
        wait(for: [done], timeout: 5)
        return result
    }
    private func write(_ json: String, to url: URL, secondsAhead: TimeInterval) throws {
        try Data(json.utf8).write(to: url)
        try FileManager.default.setAttributes([.modificationDate: Date().addingTimeInterval(secondsAhead)], ofItemAtPath: url.path)
    }

    func testClaudeAccountRereadsAfterTheFileChangesOnABackgroundQueue() throws {
        let url = home.appendingPathComponent(".claude.json")
        let reader = ClaudeAccount(home: home)
        try write(#"{"oauthAccount":{"emailAddress":"antiga@example.com","accountUuid":"conta-antiga"}}"#, to: url, secondsAhead: 0)
        let first = background { reader.read() }
        try write(#"{"oauthAccount":{"emailAddress":"nova@example.com","accountUuid":"conta-nova"}}"#, to: url, secondsAhead: 60)
        let second = background { reader.read() }
        XCTAssertEqual(first?.label, "a***@example.com")
        XCTAssertEqual(second?.label, "n***@example.com", "a conta nova, não a primeira para sempre")
        XCTAssertNotEqual(first?.key, second?.key)
    }

    func testDesktopAccountRereadsAfterTheFileChangesOnABackgroundQueue() throws {
        let url = home.appendingPathComponent("Library/Application Support/Claude/config.json")
        let reader = ClaudeDesktopAccount(home: home)
        try write(#"{"lastKnownAccountUuid":"conta-antiga"}"#, to: url, secondsAhead: 0)
        let first = background { reader.read() }
        try write(#"{"lastKnownAccountUuid":"conta-nova"}"#, to: url, secondsAhead: 60)
        let second = background { reader.read() }
        XCTAssertNotNil(first)
        XCTAssertNotEqual(first, second, "a chave da conta nova")
    }

    func testFileRemovedThenRestoredIsReadAgain() throws {
        let url = home.appendingPathComponent(".claude.json")
        let reader = ClaudeAccount(home: home)
        try write(#"{"oauthAccount":{"emailAddress":"a@example.com","accountUuid":"u1"}}"#, to: url, secondsAhead: 0)
        XCTAssertNotNil(background { reader.read() })
        try FileManager.default.removeItem(at: url)
        XCTAssertNil(background { reader.read() })
        try write(#"{"oauthAccount":{"emailAddress":"b@example.com","accountUuid":"u2"}}"#, to: url, secondsAhead: 0)
        XCTAssertEqual(background { reader.read() }?.label, "b***@example.com")
    }
}
