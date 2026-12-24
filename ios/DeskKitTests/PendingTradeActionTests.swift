import XCTest
@testable import DeskKit

final class PendingTradeActionTests: XCTestCase {
    private let scope = BrokerReceiptScope(brand: "tmt", accountMode: "real", hub: "https://hub.test", tenant: "tmt", member: 7)
    private let id = "4BDBFB8C-7A93-479D-A27D-71094623933B"
    private func action(login: Int64 = 42, server: String = "Broker Live", ticket: Int64 = 9223372036854775806) -> PendingTradeAction {
        let body = "{\"account\":{\"login\":\(login),\"server\":\"\(server)\",\"currency\":\"USD\"},\"ticket\":\(ticket),\"expected\":{\"symbol\":\"XAUUSD.m\"},\"operation\":{\"action\":\"close\"},\"mutation_id\":\"rn-action:\(id)\"}"
        return PendingTradeAction(reviewId: id, login: String(login), server: server, request: Data(body.utf8), scope: scope)
    }
    private func withStore(_ test: (URL, PendingTradeActionStore) throws -> Void) throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let file = directory.appendingPathComponent("actions.json")
        try test(file, PendingTradeActionStore(file: file))
    }
    func testRestartRecoversExactRequestAndOnlyOriginalAccount() throws {
        try withStore { file, store in
            let saved = action()
            try store.remember(saved)
            let restarted = PendingTradeActionStore(file: file)
            XCTAssertEqual(try restarted.pending(login: "42", server: "Broker Live", scope: scope), [saved])
            XCTAssertTrue(try restarted.pending(login: "43", server: "Broker Live", scope: scope).isEmpty)
            XCTAssertTrue(try restarted.pending(login: "42", server: "Broker Demo", scope: scope).isEmpty)
            XCTAssertEqual(try saved.metadata()["ticket"], "9223372036854775806")
            try restarted.settle(id)
            XCTAssertTrue(try store.pending(login: "42", server: "Broker Live", scope: scope).isEmpty)
        }
    }
    func testImmutableRequestCannotBeReplacedAndDuplicateRememberIsIdempotent() throws {
        try withStore { _, store in
            let saved = action()
            try store.remember(saved)
            try store.remember(saved)
            XCTAssertThrowsError(try store.remember(action(ticket: 123)))
            XCTAssertEqual(try store.pending(login: "42", server: "Broker Live", scope: scope), [saved])
        }
    }
    func testCorruptFileAndMismatchedIdentityFailClosed() throws {
        try withStore { file, store in
            let saved = action()
            XCTAssertThrowsError(try store.remember(PendingTradeAction(reviewId: id, login: "43", server: saved.server, request: saved.request, scope: scope)))
            try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
            try Data("broken".utf8).write(to: file)
            XCTAssertThrowsError(try store.pending(login: "42", server: saved.server, scope: scope))
            XCTAssertThrowsError(try store.remember(saved))
            XCTAssertEqual(try Data(contentsOf: file), Data("broken".utf8))
        }
    }

    func testCredentialFieldsCannotEnterTheRecoveryFile() throws {
        try withStore { file, store in
            let saved = action()
            var object = try XCTUnwrap(JSONSerialization.jsonObject(with: saved.request) as? [String: Any])
            var account = try XCTUnwrap(object["account"] as? [String: Any])
            account["password"] = "must-not-persist"
            object["account"] = account
            let unsafe = PendingTradeAction(reviewId: id, login: saved.login, server: saved.server, request: try JSONSerialization.data(withJSONObject: object), scope: scope)
            XCTAssertThrowsError(try store.remember(unsafe))
            XCTAssertFalse(FileManager.default.fileExists(atPath: file.path))
        }
    }

    func testNativeReceiptsKeepMobileMutationAndRemainSeparateFromRN() throws {
        try withStore { file, rn in
            let original = action()
            var body = try XCTUnwrap(JSONSerialization.jsonObject(with: original.request) as? [String: Any])
            body["mutation_id"] = "mobile:\(id)"
            body["operation"] = ["action": "breakeven", "price": 2000]
            let saved = PendingTradeAction(reviewId: id, login: original.login, server: original.server,
                request: try JSONSerialization.data(withJSONObject: body), scope: scope, origin: .native)
            XCTAssertEqual(try saved.metadata()["kind"], "breakeven")
            XCTAssertThrowsError(try rn.remember(saved))
            let nativeFile = file.deletingLastPathComponent().appendingPathComponent("native.json")
            let native = PendingTradeActionStore(file: nativeFile, origin: .native)
            try native.remember(saved)
            XCTAssertEqual(try PendingTradeActionStore(file: nativeFile, origin: .native).pending(login: saved.login, server: saved.server, scope: scope), [saved])
            XCTAssertTrue(try rn.pending(login: saved.login, server: saved.server, scope: scope).isEmpty)
            XCTAssertThrowsError(try native.remember(original))
        }
    }

    func testAStopWithoutATargetIsKeptUntilItsAnswerIsKnown() throws {
        try withStore { file, _ in
            var body = try XCTUnwrap(JSONSerialization.jsonObject(with: action().request) as? [String: Any])
            body["mutation_id"] = "mobile:\(id)"
            body["operation"] = ["action": "edit", "sl": 1990, "tp": 0] as [String: Any]
            let saved = PendingTradeAction(reviewId: id, login: "42", server: "Broker Live",
                request: try JSONSerialization.data(withJSONObject: body), scope: scope, origin: .native)
            let native = PendingTradeActionStore(file: file, origin: .native)
            try native.remember(saved)
            XCTAssertEqual(try native.pending(login: "42", server: "Broker Live", scope: scope), [saved])
            XCTAssertEqual(try saved.metadata()["kind"], "modify")
        }
    }

    func testEarlierScopedRNReceiptWithoutOriginKeepsItsExactRequest() throws {
        try withStore { file, store in
            let saved = action()
            var value = try XCTUnwrap(JSONSerialization.jsonObject(with: JSONEncoder().encode(saved)) as? [String: Any])
            value.removeValue(forKey: "origin")
            try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
            try JSONSerialization.data(withJSONObject: [value]).write(to: file)
            XCTAssertEqual(try store.pending(login: saved.login, server: saved.server, scope: scope), [saved])
            value.removeValue(forKey: "scope")
            try JSONSerialization.data(withJSONObject: [value]).write(to: file)
            XCTAssertThrowsError(try store.pending(login: saved.login, server: saved.server, scope: scope))
        }
    }
    func testOversizedCorruptReceiptFileIsPreservedAndBlocksNewRequests() throws {
        try withStore { file, store in
            try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
            XCTAssertTrue(FileManager.default.createFile(atPath: file.path, contents: nil))
            let handle = try FileHandle(forWritingTo: file)
            try handle.truncate(atOffset: UInt64(BrokerReceiptFiles.maximumBytes + 1))
            try handle.close()
            let saved = action()
            XCTAssertThrowsError(try store.pending(login: saved.login, server: saved.server, scope: scope)) { error in
                XCTAssertTrue(error.localizedDescription.contains("too large"))
            }
            XCTAssertThrowsError(try store.remember(saved)) { error in
                XCTAssertTrue(error.localizedDescription.contains("too large"))
            }
            XCTAssertEqual(try file.resourceValues(forKeys: [.fileSizeKey]).fileSize, BrokerReceiptFiles.maximumBytes + 1)
        }
    }
}
