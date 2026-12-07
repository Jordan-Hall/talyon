import XCTest
@testable import DeskKit

/// The `/events` stream as gd-core writes it: `event: name` then `data: {json}`,
/// with the JSON internally tagged by "type", and `:` keep-alives between.
final class EventsTests: XCTestCase {
    func testANamedEventCarriesItsData() {
        var p = SSEParser()
        XCTAssertNil(p.feed("event: tick"))
        let e = p.feed(#"data: {"type":"tick","symbol":"XAUUSD","time_ms":5,"bid":2350.1,"ask":2350.4}"#)
        XCTAssertEqual(e?.type, "tick")
        let tick = try? DeskClient.decode(CoreTick.self, e?.data ?? Data())
        XCTAssertEqual(tick?.bid, 2350.1)
    }

    func testTheTypeComesFromTheJsonWhenBlankLinesAreDropped() {
        var p = SSEParser()
        XCTAssertNil(p.feed("event: lease"))
        XCTAssertEqual(p.feed(#"data: {"type":"lease","armed":false}"#)?.type, "lease")
        // No blank line between events (a line reader may drop them), and no name.
        XCTAssertEqual(p.feed(#"data: {"type":"snapshot","login":1}"#)?.type, "snapshot", "the name does not carry over")
    }

    func testKeepAlivesAndJunkAreIgnored() {
        var p = SSEParser()
        XCTAssertNil(p.feed(": keep-alive"))
        XCTAssertNil(p.feed(""))
        XCTAssertNil(p.feed("data:"))
        XCTAssertNil(p.feed("data: not json"))
        XCTAssertNil(p.feed("id: 4"))
    }

    func testASnapshotKeepsTheEngineBlockAndTheNewerQuotes() throws {
        var before = try Fixture.decode(CoreState.self, "state")
        before.quotes["XAUUSD"] = CoreTick(symbol: "XAUUSD", timeMs: 9_000_000_000_000, bid: 1, ask: 2)
        // A snapshot event: the account alone, no engine or daily target.
        let snap = try DeskClient.decode(CoreState.self, Data(#"{"type":"snapshot","login":51234567,"server":"Demo","balance":10,"quotes":{"XAUUSD":{"symbol":"XAUUSD","time_ms":1,"bid":3,"ask":4}}}"#.utf8))
        XCTAssertFalse(snap.engine.armed)
        let after = before.applying(snapshot: snap)
        XCTAssertEqual(after.engine, before.engine, "a snapshot never reads as disarmed with the broker link down")
        XCTAssertEqual(after.dailyTarget, before.dailyTarget)
        XCTAssertEqual(after.balance, 10)
        XCTAssertEqual(after.quotes["XAUUSD"]?.bid, 1, "an older quote does not replace a newer one")
    }

    func testTicksMergeNewestFirst() {
        let old = CoreTick(symbol: "BTCUSD", timeMs: 10, bid: 1, ask: 1)
        let new = CoreTick(symbol: "BTCUSD", timeMs: 20, bid: 2, ask: 2)
        XCTAssertEqual(mergedQuotes([:], with: [new, old])["BTCUSD"], new)
        XCTAssertEqual(mergedQuotes(["BTCUSD": old], with: [new])["BTCUSD"], new)
        XCTAssertTrue(mergedQuotes([:], with: [CoreTick()]).isEmpty)
    }
}
