import XCTest
@testable import DeskKit

final class PendingEntryOrderTests: XCTestCase {
    private let scope = BrokerReceiptScope(brand: "tmt", accountMode: "real", hub: "https://hub.test", tenant: "tmt", member: 7)
    private let id = "74d238ee-95ce-4965-aa80-1a788b995a40"
    private func saved() throws -> PendingEntryOrder {
        let command = Data(#"{"type":"market","symbol":"XAUUSD.m","side":"buy","volume":0.1,"sl":2000,"tp":2100,"comment":"rn-reviewed"}"#.utf8)
        return PendingEntryOrder(id: id, login: 9223372036854775806, server: "Broker Live", request: try DeskClient.mutationBody(command, id: "rn:\(id)", riskCash: 10), scope: scope)
    }
    func testRestartKeepsExactBodyAndOriginalAccountIdentity() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let file = directory.appendingPathComponent("orders.json")
        let store = PendingEntryOrderStore(file: file)
        let order = try saved()
        try store.remember(order)
        try store.remember(order)
        let restart = PendingEntryOrderStore(file: file)
        XCTAssertEqual(try restart.pending(login: order.login, server: order.server, scope: scope), [order])
        XCTAssertTrue(try restart.pending(login: 42, server: order.server, scope: scope).isEmpty)
        XCTAssertTrue(try restart.pending(login: order.login, server: "Broker Demo", scope: scope).isEmpty)
        for changed in [BrokerReceiptScope(brand: "other", accountMode: "real", hub: "https://hub.test", tenant: "tmt", member: 7),
                        BrokerReceiptScope(brand: "tmt", accountMode: "demo", hub: "https://hub.test", tenant: "tmt", member: 7),
                        BrokerReceiptScope(brand: "tmt", accountMode: "real", hub: "https://other.test", tenant: "tmt", member: 7),
                        BrokerReceiptScope(brand: "tmt", accountMode: "real", hub: "https://hub.test", tenant: "other", member: 7),
                        BrokerReceiptScope(brand: "tmt", accountMode: "real", hub: "https://hub.test", tenant: "tmt", member: 8)] {
            XCTAssertTrue(try restart.pending(login: order.login, server: order.server, scope: changed).isEmpty)
        }
        XCTAssertEqual(try order.metadata()["symbol"] as? String, "XAUUSD.m")
        try restart.settle(id)
        XCTAssertTrue(try store.pending(login: order.login, server: order.server, scope: scope).isEmpty)
    }
    func testReplacementAndCredentialFieldsAreRefused() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let store = PendingEntryOrderStore(file: directory.appendingPathComponent("orders.json"))
        let order = try saved()
        try store.remember(order)
        XCTAssertThrowsError(try store.remember(PendingEntryOrder(id: id, login: 42, server: order.server, request: order.request, scope: scope)))
        var body = try XCTUnwrap(JSONSerialization.jsonObject(with: order.request) as? [String: Any])
        body["password"] = "private"
        XCTAssertThrowsError(try store.remember(PendingEntryOrder(id: id, login: order.login, server: order.server, request: try JSONSerialization.data(withJSONObject: body), scope: scope)))
        XCTAssertEqual(try store.pending(login: order.login, server: order.server, scope: scope), [order])
    }
    func testAnOrderWithNoStopIsKeptAndResentOnTheRouteThatAllowsIt() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let store = PendingEntryOrderStore(file: directory.appendingPathComponent("orders.json"))
        let plain = try OrderCommand.body(OrderCommand.market(symbol: "XAUUSD", buy: true, volume: 0.1, sl: 0, tp: 0), id: "rn:\(id)")
        let order = PendingEntryOrder(id: id, login: 42, server: "Broker", request: plain, scope: scope)
        try store.remember(order)
        XCTAssertEqual(try store.pending(login: 42, server: "Broker", scope: scope), [order])
        XCTAssertEqual(try OrderCommand.path(body: order.request), "/one-click")
        XCTAssertEqual(try OrderCommand.path(body: saved().request), "/mutate")
    }
}
