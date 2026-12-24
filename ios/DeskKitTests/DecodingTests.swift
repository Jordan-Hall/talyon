import XCTest
@testable import DeskKit

final class Fixture {
    /// A JSON fixture from DeskKitTests/Fixtures. The state, bars, deals and
    /// signal-history ones are written by gd-core from its own types
    /// (src/api_fixtures.rs), so these tests decode exactly what the engine serves.
    static func data(_ name: String) throws -> Data {
        let url = try XCTUnwrap(Bundle(for: Fixture.self).url(forResource: name, withExtension: "json"), "missing fixture \(name)")
        return try Data(contentsOf: url)
    }

    static func decode<T: Decodable>(_ type: T.Type, _ name: String) throws -> T {
        try DeskClient.decode(T.self, try data(name))
    }
}

final class DecodingTests: XCTestCase {
    func testStateDecodesAccountPositionsOrdersSpecsQuotesAndEngine() throws {
        let s = try Fixture.decode(CoreState.self, "state")
        XCTAssertEqual(s.login, 51_234_567)
        XCTAssertEqual(s.accountMode, "demo")
        XCTAssertFalse(s.looksReal)
        XCTAssertEqual(s.currency, "GBP")
        XCTAssertEqual(s.serverUtcOffsetSeconds, 10_800)
        XCTAssertEqual(s.positions.count, 2)

        let gold = try XCTUnwrap(s.positions.first { $0.symbol == "XAUUSD" })
        XCTAssertTrue(gold.isBuy)
        XCTAssertEqual(gold.priceOpen, 2650.5)
        XCTAssertEqual(gold.net, 13.4, accuracy: 1e-9)
        let btc = try XCTUnwrap(s.positions.first { $0.symbol == "BTCUSD" })
        XCTAssertFalse(btc.isBuy)
        XCTAssertEqual(btc.magic, 7)

        let order = try XCTUnwrap(s.orders.first)
        XCTAssertEqual(order.kind, "buy_limit")
        XCTAssertTrue(order.isBuy)
        XCTAssertEqual(order.expiry, 0)

        XCTAssertEqual(s.specs["XAUUSD"]?.referencePrice, 2655)
        XCTAssertEqual(s.quotes["XAUUSD"]?.bid, 2652.03)
        XCTAssertTrue(s.engine.armed)
        XCTAssertTrue(s.engine.transportUp)
        XCTAssertEqual(s.engine.lease?.engineId, "desk")
        XCTAssertEqual(s.engine.staleMs, 120)
        XCTAssertTrue(s.engine.capabilities.orders)
        XCTAssertEqual(s.dailyTarget?.gainPct, 0.125)
    }

    func testAPartialStateStillDecodesWithDefaults() throws {
        let s = try Fixture.decode(CoreState.self, "state_sparse")
        XCTAssertNil(s.accountMode)
        XCTAssertTrue(s.looksReal, "an unknown account type is treated as real money")
        XCTAssertNil(s.dailyTarget)
        XCTAssertNil(s.engine.lease)
        XCTAssertNil(s.engine.staleMs)
        XCTAssertEqual(s.engine.uncertain, [])
        XCTAssertEqual(s.positions.first?.side, "buy")
        XCTAssertEqual(s.positions.first?.volume, 0)
        XCTAssertEqual(s.specs["XAUUSD"]?.digits, 2)
        XCTAssertEqual(s.specs["XAUUSD"]?.tickSize, 0.01)
    }

    func testAnEmptyObjectIsAnEmptyState() throws {
        let s = try DeskClient.decode(CoreState.self, Data("{}".utf8))
        XCTAssertEqual(s.positions, [])
        XCTAssertEqual(s.engine.engineId, "")
    }

    func testAFieldOfTheWrongTypeIsAContractBreakNotADefault() {
        XCTAssertThrowsError(try DeskClient.decode(CoreState.self, Data(#"{"login": "abc"}"#.utf8)))
    }

    func testBars() throws {
        let bars = try Fixture.decode([CoreBar].self, "bars")
        XCTAssertEqual(bars.count, 3)
        XCTAssertEqual(bars[1], CoreBar(time: 1_789_380_000, open: 2648.1, high: 2653.4, low: 2646.9, close: 2652.0, volume: 1234))
        XCTAssertThrowsError(try DeskClient.decode([CoreBar].self, Data(#"[{"time":1,"open":1,"high":2,"low":0.5,"close":1.5}]"#.utf8)))
    }

    func testDeals() throws {
        let deals = try Fixture.decode([CoreDeal].self, "deals")
        XCTAssertEqual(deals.count, 6)
        XCTAssertEqual(deals[1].entry, "out")
        XCTAssertEqual(deals[1].comment, "[tp 2640.00]")
        XCTAssertEqual(deals[0].net, -0.7, accuracy: 1e-9)
    }

    func testSignalsWaitingOpenBasketsAndChannels() throws {
        let s = try Fixture.decode(SignalsState.self, "signals")
        let p = try XCTUnwrap(s.pending.first)
        let offer = SignalWords.offer(p)
        XCTAssertEqual(offer.head, "Sell Gold at 2660.00, 2 entries")
        XCTAssertEqual(offer.detail, "Stop 2670.00 (the channel gave none; this is Talyon's own) · TP1 2650.00, TP2 2640.00 · "
                       + "risks 25.00 if stopped · more than your risk limit")
        XCTAssertTrue(SignalWords.offerNeedsCare(p))
        XCTAssertEqual(s.baskets.first?.tickets, [900_001])
        XCTAssertEqual(s.baskets.first?.targets, [2660])
        XCTAssertEqual(s.channels.map(\.mode), ["auto", "notify"])
        XCTAssertEqual(s.channels.map(\.channelMode), [.auto, .askMe])
        XCTAssertEqual(s.channels.map(\.channelMode.label), ["Auto", "Ask me"])
    }

    func testSignalHistoryReadsEveryOutcomeTheEngineWrites() throws {
        let h = try Fixture.decode([SignalRecord].self, "signal_history")
        XCTAssertEqual(h.map(\.outcome), ["placed", "managed", "ignored", "failed", "queued", "uncertain"])
        XCTAssertEqual(h.map(\.outcomeLabel), ["\u{2713} Traded", "\u{21BB} Updated a trade", "\u{25CB} Not traded",
                                               "\u{2715} Failed", "? Waiting for you", "! Not confirmed"])
        XCTAssertEqual(h.map(\.category), [.traded, .traded, .notTraded, .cancelled, .notTraded, .notTraded])
        XCTAssertEqual(h[2].reasonText, "No side")
        XCTAssertEqual(h[0].detail, "BUY ×2 XAUUSD @ 2650.00  SL 2640.00  TP 2660.00")
        XCTAssertEqual(h[1].detail, "stop moved to entry")
        XCTAssertEqual(h[1].message.replyTo, 4190)
        XCTAssertNil(h[0].message.replyTo)
        XCTAssertEqual(h[2].detail, "no_side")
        XCTAssertEqual(h[0].message.channel, "Omegas Pulses")
        XCTAssertEqual(SignalWords.outcome(""), "… Being read")
        XCTAssertEqual(SignalWords.outcome("withdrawn"), "\u{2013} Cancelled")
    }

    func testHealthAndAppRelease() throws {
        let h = try Fixture.decode(Health.self, "health")
        XCTAssertTrue(h.ok)
        XCTAssertEqual(h.engineId, "desk")
        let r = try Fixture.decode(AppRelease.self, "app_latest")
        XCTAssertTrue(r.available)
        XCTAssertEqual(r.versionName, "1.0.16")
        XCTAssertFalse(try DeskClient.decode(AppRelease.self, Data(#"{"available":false}"#.utf8)).available)
    }

    func testEngineErrorsAreReadLikeTheAndroidClient() {
        let lease = DeskError.parse(status: 409, body: Data(#"{"error":"lease_held_by","lease_held_by":"phone-1"}"#.utf8))
        XCTAssertTrue(lease.isLeaseHeld)
        XCTAssertEqual(lease.detail, "held by phone-1")
        let stale = DeskError.parse(status: 409, body: Data(#"{"error":"stale_quote","quote_age_ms":61000}"#.utf8))
        XCTAssertEqual(stale.detail, "quote 61000ms old")
        let plain = DeskError.parse(status: 502, body: Data("Bad Gateway".utf8))
        XCTAssertEqual(plain.error, "http_502")
        XCTAssertEqual(plain.detail, "Bad Gateway")
        XCTAssertTrue(DeskError.parse(status: 401, body: Data(#"{"error":"unauthorized"}"#.utf8)).isUnauthorized)
    }

    func testArmAcknowledgementUsesTheEngineFieldNames() throws {
        let json = try JSONSerialization.jsonObject(with: JSONEncoder().encode(ArmAck(warningRead: true, realAccount: false))) as? [String: Bool]
        XCTAssertEqual(json, ["warning_read": true, "real_account": false])
    }
}
