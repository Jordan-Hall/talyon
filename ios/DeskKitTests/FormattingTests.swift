import XCTest
@testable import DeskKit

final class FormattingTests: XCTestCase {
    func testMoneyCarriesSignArrowAndCurrency() {
        XCTAssertEqual(Format.money(12.346, currency: "GBP"), "\u{25B2} +12.35 GBP")
        XCTAssertEqual(Format.money(-5, currency: "GBP"), "\u{25BC} \u{2212}5.00 GBP")
        XCTAssertEqual(Format.money(0, currency: "USD"), "0.00 USD", "zero is neutral: no sign, no arrow")
        XCTAssertEqual(Format.money(-0.001, currency: "USD"), "0.00 USD", "a rounded-away loss is not shown as a loss")
        XCTAssertEqual(Format.money(3, currency: ""), "\u{25B2} +3.00")
    }

    func testSignedUsesATrueMinusAndNeverSignsZero() {
        // The Android TradeViewTest cases.
        XCTAssertEqual(Format.signed(12.4), "+12.40")
        XCTAssertEqual(Format.signed(-3.1), "\u{2212}3.10")
        XCTAssertEqual(Format.signed(-0.001), "0.00")
        XCTAssertFalse(Format.signed(-3.1).contains("-"), "a hyphen is not a minus")
        XCTAssertEqual(Format.signed(.nan), "—")
    }

    func testPipsAreSignedToOneDecimalWithoutAnArrow() {
        XCTAssertEqual(Format.pips(15.3), "+15.3 pips")
        XCTAssertEqual(Format.pips(-200), "\u{2212}200.0 pips")
        XCTAssertEqual(Format.pips(0), "0.0 pips")
        XCTAssertEqual(Format.pips(41), "+41.0 pips")
        XCTAssertEqual(Format.pips(.nan), "— pips")
    }

    func testNumbersIgnoreThePhonesRegion() {
        XCTAssertEqual(Format.number(2650.5, digits: 2), "2650.50")
        XCTAssertEqual(Format.number(65000, digits: 0), "65000")
        XCTAssertEqual(Format.number(.infinity), "—")
        XCTAssertEqual(Format.price(0, digits: 2), "Not set")
        XCTAssertEqual(Format.price(2640, digits: 2), "2640.00")
    }

    func testVolumesDropTrailingZeros() {
        XCTAssertEqual(Format.volume(0.1), "0.1")
        XCTAssertEqual(Format.volume(1), "1")
        XCTAssertEqual(Format.volume(0.25), "0.25")
        XCTAssertEqual(Format.volume(10), "10")
    }

    func testDirectionIsAnArrowAndAWordInSentenceCase() {
        XCTAssertEqual(Format.direction("buy"), "Buy")
        XCTAssertEqual(Format.direction("sell_stop_limit"), "Sell stop limit")
        XCTAssertEqual(Format.directionTag("buy"), "\u{25B2} Buy")
        XCTAssertEqual(Format.directionTag("sell_limit"), "\u{25BC} Sell limit")
        XCTAssertTrue(Format.isBuy("buy_stop"))
        XCTAssertFalse(Format.isBuy("sell"))
    }

    func testToneFollowsTheSignAsShown() {
        XCTAssertEqual(Tone(1), .gain)
        XCTAssertEqual(Tone(-1), .loss)
        XCTAssertEqual(Tone(0), .neutral)
        XCTAssertEqual(Tone(.nan), .neutral)
        XCTAssertEqual(Tone(-0.001), .neutral, "shown as 0.00, so not a loss")
        XCTAssertEqual(Tone(0.04, digits: 1), .neutral)
        XCTAssertEqual(Tone(0.06, digits: 1), .gain)
    }

    func testBrokerTimeUsesTheBrokerClock() {
        // 1789380000 is 10:00 UTC on 14 Sep 2026; the broker is UTC+3.
        XCTAssertEqual(Format.brokerTime(1_789_380_000, offsetSeconds: 10_800, pattern: "HH:mm"), "13:00")
        XCTAssertEqual(Format.brokerTime(1_789_380_000, offsetSeconds: nil, pattern: "HH:mm"), "10:00")
    }
}

final class PipTests: XCTestCase {
    private func spec(digits: Int, point: Double, reference: Double) -> CoreSpec {
        CoreSpec(symbol: "X", digits: digits, point: point, tickSize: point, tickValue: 1, referencePrice: reference)
    }

    func testPipSizeMatchesTheAndroidRule() {
        XCTAssertEqual(spec(digits: 2, point: 0.01, reference: 2655).pipSize, 0.1, accuracy: 1e-12, "gold")
        XCTAssertEqual(CoreSpec(symbol: "XAUUSD", digits: 3, point: 0.001).pipSize, 0.1, accuracy: 1e-12, "gold at three decimals")
        XCTAssertEqual(CoreSpec(symbol: "SP500", digits: 2, point: 0.01, referencePrice: 6000).pipSize, 1.0, "an index point")
        XCTAssertEqual(spec(digits: 2, point: 0.01, reference: 64_800).pipSize, 1.0, "bitcoin: a pip is a dollar")
        XCTAssertEqual(spec(digits: 5, point: 0.00001, reference: 1.1).pipSize, 0.0001, accuracy: 1e-12, "5-digit FX")
        XCTAssertEqual(spec(digits: 3, point: 0.001, reference: 150).pipSize, 0.01, accuracy: 1e-12, "JPY")
        XCTAssertEqual(spec(digits: 1, point: 0.1, reference: 0).pipSize, 0.1, accuracy: 1e-12)
        XCTAssertEqual(spec(digits: 2, point: 0.01, reference: 0).pipSize, 0.1, accuracy: 1e-12, "unknown price: FX-style")
    }

    func testPipValueMatchesTheAndroidClientTest() {
        // CoreClientTest: gold with tick 0.01 worth 1.0 → 0.1 lots is 1.0 per pip.
        let gold = CoreSpec(symbol: "XAUUSD", digits: 2, point: 0.01, tickSize: 0.01, tickValue: 1.0, referencePrice: 2655)
        XCTAssertEqual(gold.pipValue(volume: 0.1), 1.0, accuracy: 1e-9)
        XCTAssertEqual(CoreSpec(tickSize: 0).pipValue(volume: 1), 0)
    }

    func testOpenPipsCloseAtTheBidForBuysAndTheAskForSells() throws {
        let s = try Fixture.decode(CoreState.self, "state")
        let gold = try XCTUnwrap(s.positions.first { $0.symbol == "XAUUSD" })
        let btc = try XCTUnwrap(s.positions.first { $0.symbol == "BTCUSD" })
        // Buy 2650.50, bid 2652.03, pip 0.1.
        XCTAssertEqual(try XCTUnwrap(openPips(gold, quote: s.quotes["XAUUSD"], spec: s.specs["XAUUSD"])), 15.3, accuracy: 1e-6)
        // Sell 65000, ask 64800, pip 1.0: in profit.
        XCTAssertEqual(try XCTUnwrap(openPips(btc, quote: s.quotes["BTCUSD"], spec: s.specs["BTCUSD"])), 200, accuracy: 1e-6)
        XCTAssertNil(openPips(gold, quote: nil, spec: s.specs["XAUUSD"]))
        XCTAssertNil(openPips(gold, quote: CoreTick(symbol: "XAUUSD"), spec: s.specs["XAUUSD"]))
    }

    func testClosedPips() {
        let gold = CoreSpec(symbol: "XAUUSD", digits: 2, point: 0.01, tickSize: 0.01, tickValue: 1, referencePrice: 2655)
        XCTAssertEqual(try XCTUnwrap(closedPips(buy: true, entry: 2630, exit: 2632.5, spec: gold)), 25, accuracy: 1e-6)
        XCTAssertEqual(try XCTUnwrap(closedPips(buy: false, entry: 2630, exit: 2632.5, spec: gold)), -25, accuracy: 1e-6)
    }
}

final class HistoryTests: XCTestCase {
    func testDealsGroupIntoClosedTradesNewestFirst() throws {
        let trades = aggregateTrades(try Fixture.decode([CoreDeal].self, "deals"))
        XCTAssertEqual(trades.map(\.positionId), [900_004, 900_003], "the open position has no exit and is left out")

        // The channel the signals fixture lists.
        let channels = [ChannelRef(id: -1_001_234_567_890, name: "Omegas Pulses")]

        let btc = trades[0]
        XCTAssertEqual(btc.side, "sell")
        XCTAssertEqual(btc.source(channels: channels), .auto)
        XCTAssertEqual(btc.closeLabel, "closed")
        XCTAssertEqual(btc.net, 18.95, accuracy: 1e-9)

        let gold = trades[1]
        XCTAssertEqual(gold.entry, 2630, accuracy: 1e-9)
        XCTAssertEqual(gold.exit, 2632.5, accuracy: 1e-9)
        XCTAssertEqual(gold.volume, 0.2, accuracy: 1e-9)
        XCTAssertEqual(gold.closeReason, "tp")
        XCTAssertEqual(gold.closeLabel, "\u{2713} target")
        XCTAssertEqual(gold.source(channels: channels), .signals)
        XCTAssertEqual(gold.channel(channels)?.name, "Omegas Pulses")
        XCTAssertEqual(gold.source(channels: []), .signals, "a removed channel's trade is still a signal")
        XCTAssertEqual(gold.channel([])?.name, TradeOrigin.telegram)
        XCTAssertEqual(gold.openTime, 1_789_300_000)
        XCTAssertEqual(gold.closeTime, 1_789_320_000)
        XCTAssertEqual(gold.net, 7.9 - 3.95 - 0.7 - 0.35 - 0.35, accuracy: 1e-9)
    }

    func testServerDayStart() {
        // 14 Sep 2026 23:30 UTC is already 15 Sep on a UTC+3 broker.
        let now: Int64 = 1_789_428_600
        XCTAssertEqual(serverDayStart(now, offsetSeconds: 10_800), 1_789_430_400 - 10_800)
        XCTAssertEqual(serverDayStart(now, offsetSeconds: 0), 1_789_344_000)
    }
}

final class EngineTextTests: XCTestCase {
    func testUncertainCommandsAreCountedByKind() {
        XCTAssertNil(EngineText.uncertainSummary([]))
        XCTAssertEqual(EngineText.uncertainSummary(["sig-trail-900001-1", "mobile-close-900002", "sig-trail-900001-2"]),
                       "Waiting on the broker: 2 stop moves, 1 close")
        XCTAssertEqual(EngineText.uncertainSummary(["m-1"]), "Waiting on the broker: 1 order")
    }

    func testBrokerLinkAndAccountAreSaidInWords() throws {
        var s = try Fixture.decode(CoreState.self, "state")
        XCTAssertEqual(EngineText.brokerLink(s.engine), "up · 120 ms")
        XCTAssertEqual(EngineText.accountKind(s), "demo")
        s.accountMode = nil
        XCTAssertEqual(EngineText.accountKind(s), "real money", "an unknown account is treated as real money")
    }

    func testTheArmWordingUsesTheGlossary() {
        for text in [EngineText.armWarning, EngineText.armHint(nil)] {
            XCTAssertFalse(text.lowercased().contains("lease"), text)
        }
    }
}
