import XCTest
@testable import DeskKit

/// The Android DeskHealthTest cases, plus the words and ages around them.
final class DeskHealthTests: XCTestCase {
    private let now: Int64 = 1_000_000_000

    private func state(armed: Bool = true, up: Bool = true, positions: [CorePosition] = [], uncertain: [String] = []) -> CoreState {
        var s = CoreState()
        s.login = 1
        s.engine.armed = armed
        s.engine.transportUp = up
        s.engine.uncertain = uncertain
        s.positions = positions
        return s
    }

    private func gold(sl: Double = 2300) -> CorePosition { CorePosition(ticket: 7, symbol: "XAUUSD", sl: sl) }

    private var fresh: [String: CoreTick] { ["XAUUSD": CoreTick(symbol: "XAUUSD", timeMs: now - 1_000, bid: 2350, ask: 2350.3)] }

    func testAHealthyArmedDeskHasNothingToSay() {
        XCTAssertEqual(deskIssues(hasEngine: true, connected: true, state: state(positions: [gold()]), quotes: fresh, nowMs: now), [])
    }

    func testNoEngineIsAnAlarm() {
        let issues = deskIssues(hasEngine: false, connected: false, state: nil, quotes: [:], nowMs: now)
        XCTAssertEqual(issues.count, 1)
        XCTAssertEqual(issues.first?.tone, .alarm)
    }

    func testBrokerDownOutranksEverythingElse() {
        let issues = deskIssues(hasEngine: true, connected: true, state: state(armed: false, up: false, positions: [gold(sl: 0)]),
                                quotes: [:], nowMs: now)
        XCTAssertEqual(issues.first?.title, "Broker link down")
        XCTAssertTrue(issues.contains { $0.title.hasPrefix("No stop") })
        XCTAssertTrue(issues.contains { $0.title == "Disarmed with trades open" && $0.tone == .caution })
    }

    func testAStalePriceIsOnlyRaisedWhereThereIsMoneyOnIt() {
        let old = ["XAUUSD": CoreTick(symbol: "XAUUSD", timeMs: now - 3_600_000, bid: 1, ask: 1),
                   "BTCUSD": CoreTick(symbol: "BTCUSD", timeMs: now - 9_000_000, bid: 1, ask: 1)]
        let issues = deskIssues(hasEngine: true, connected: true, state: state(positions: [gold()]), quotes: old, nowMs: now) {
            $0 == "XAUUSD" ? "Gold" : $0
        }
        XCTAssertEqual(issues.map(\.title), ["Gold price 60 min old"])
    }

    func testARoutineCloseIsAQuietNoticeThatCanBeClosed() {
        func at(_ iso: String, _ symbol: String) -> DeskIssue? {
            let ms = Int64(ISO8601DateFormatter().date(from: iso)!.timeIntervalSince1970 * 1000)
            let old = [symbol: CoreTick(symbol: symbol, timeMs: ms - 600_000, bid: 1, ask: 1)]
            return deskIssues(hasEngine: true, connected: true,
                              state: state(positions: [CorePosition(ticket: 7, symbol: symbol, sl: 1)]), quotes: old, nowMs: ms).first
        }
        XCTAssertEqual(at("2026-11-30T22:10:00Z", "NAS100")?.tone, .ok)
        XCTAssertNotNil(at("2026-11-30T22:10:00Z", "NAS100")?.closeKey)
        XCTAssertEqual(at("2026-11-30T15:00:00Z", "NAS100")?.tone, .caution)
        XCTAssertNotNil(at("2026-11-30T15:00:00Z", "NAS100")?.closeKey)
        XCTAssertEqual(at("2026-11-28T12:00:00Z", "BTCUSD")?.tone, .caution)
        XCTAssertEqual(at("2026-11-30T22:10:00Z", "GBPCAD")?.tone, .caution)
        XCTAssertEqual(at("2026-11-27T22:30:00Z", "XAUUSD")?.tone, .ok)
        XCTAssertEqual(at("2026-11-30T23:01:00Z", "NAS100")?.tone, .ok)
        XCTAssertEqual(at("2026-11-30T23:03:00Z", "NAS100")?.tone, .caution)
    }

    func testDisarmedWithNothingOpenIsQuiet() {
        let issues = deskIssues(hasEngine: true, connected: true, state: state(armed: false), quotes: [:], nowMs: now)
        XCTAssertEqual(issues.map(\.tone), [.ok])
    }

    func testUnconfirmedCommandsAreCounted() {
        let issues = deskIssues(hasEngine: true, connected: true, state: state(uncertain: ["a-trail-1", "b-close-2"]), quotes: [:], nowMs: now)
        XCTAssertEqual(issues.map(\.title), ["2 commands not confirmed"])
    }

    func testEqualTonesKeepTheOrderTheyWereRaisedIn() {
        var s = state(armed: false, positions: [CorePosition(ticket: 1, symbol: "XAUUSD"), CorePosition(ticket: 2, symbol: "BTCUSD")])
        s.engine.uncertain = ["x"]
        let titles = deskIssues(hasEngine: true, connected: true, state: s, quotes: [:], nowMs: now).map(\.title)
        XCTAssertEqual(titles, ["1 command not confirmed", "Disarmed with trades open", "No stop on XAUUSD #1", "No stop on BTCUSD #2",
                                "No XAUUSD price", "No BTCUSD price"])
    }

    func testATradeWithoutAStopNeverCoversDisarmed() {
        let fresh = ["XAUUSD": CoreTick(symbol: "XAUUSD", timeMs: now, bid: 1, ask: 1)]
        let issues = deskIssues(hasEngine: true, connected: true, state: state(armed: false, positions: [gold(sl: 0)]), quotes: fresh, nowMs: now)
        XCTAssertEqual(issues.first?.title, "Disarmed with trades open")
        XCTAssertEqual(issues.first?.opensAccounts, true)
    }

    func testWordsForMarketsAgesAndTheAllClear() {
        XCTAssertEqual(marketName("XAUUSD.r"), "Gold")
        XCTAssertEqual(marketName("BTCUSD"), "Bitcoin")
        XCTAssertEqual(marketName("USDX"), "Dollar index")
        XCTAssertEqual(marketName("EURUSD"), "EURUSD")
        XCTAssertEqual(ageText(45_000), "45s")
        XCTAssertEqual(ageText(14 * 60_000), "14 min")
        XCTAssertEqual(ageText(3 * 3_600_000), "3 h")
        XCTAssertEqual(ageText(3 * 86_400_000), "3 days")
        var s = state()
        s.engine.staleMs = 22
        XCTAssertEqual(deskAllClear(s), "Armed · broker link up · 22 ms · prices live")
        XCTAssertEqual(StatusTone.alarm.glyph, "\u{25C6}")
        XCTAssertTrue(StatusTone.alarm > .caution && StatusTone.caution > .ok)
    }
}
