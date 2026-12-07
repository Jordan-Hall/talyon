import XCTest
@testable import DeskKit

final class ProfileImportTests: XCTestCase {
    private let flat = #"{"server":"Broker Live","broker":"Broker","address":"broker.test:443","client_build":6182,"server_build":6000,"environment":"opaque"}"#

    func testBothFormatsExcludeAccountCredentialsFromUpload() throws {
        let parsed = try NativeProfileImport.parse(Data(flat.utf8))
        XCTAssertEqual(parsed.server, "Broker Live")
        XCTAssertEqual(parsed.broker, "Broker")
        let bundle = #"{"address":"broker.test:443","password":"private","profile":{"client_build":6182,"server_build":6000,"environment":"opaque","account":{"server":"Broker Live","login":123,"password":"private"}}}"#
        let upload = try NativeProfileImport.parse(Data(bundle.utf8)).uploadPayload()
        let document = try XCTUnwrap(JSONSerialization.jsonObject(with: upload) as? [String: Any])
        XCTAssertEqual(Set(document.keys), Set(["server", "broker", "address", "client_build", "server_build", "environment"]))
        XCTAssertFalse(String(decoding: upload, as: UTF8.self).contains("private"))
        XCTAssertFalse(String(decoding: upload, as: UTF8.self).contains("login"))
    }

    func testMalformedAndOversizedProfilesAreRejected() {
        for value in ["[]", "{}", flat.replacingOccurrences(of: "6182", with: "6181"),
                      flat.replacingOccurrences(of: "6000", with: "true"),
                      flat.replacingOccurrences(of: "broker.test:443", with: "broker.test:0"),
                      flat.replacingOccurrences(of: "opaque", with: ""),
                      flat.replacingOccurrences(of: "Broker Live", with: "Broker\\nLive")] {
            XCTAssertThrowsError(try NativeProfileImport.parse(Data(value.utf8)))
        }
        XCTAssertThrowsError(try NativeProfileImport.parse(Data(repeating: 32, count: 65537)))
        XCTAssertThrowsError(try NativeProfileImport.parse(Data([255])))
    }

    func testMalformedJSONDoesNotExposeSourceText() {
        XCTAssertThrowsError(try NativeProfileImport.parse(Data(#"{"password":"private-secret", broken}"#.utf8))) { error in
            XCTAssertEqual(error.localizedDescription, "Invalid profile JSON.")
        }
    }

    func testFileReadStopsOneByteBeyondTheLimit() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: url) }
        try Data(repeating: 32, count: 1024 * 1024).write(to: url)
        let file = try FileHandle(forReadingFrom: url)
        defer { try? file.close() }
        XCTAssertThrowsError(try NativeProfileImport.read(file))
        XCTAssertEqual(try file.offset(), 65537)
    }
}
