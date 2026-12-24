import XCTest
@testable import DeskKit

/// Cases from Android's PaperRulesTest: the trader's own rules on a paper
/// account are kept, or refused in words. Never passed over.
final class PaperRulesTests: XCTestCase {
    private let now: Int64 = 1_766_400_000_000

    private func account(positions: String = "", orders: String = "", trades: String = "", equity: Double = 10_000) throws -> PaperAccount {
        let json = """
        {"id":7,"name":"P","currency":"USD","balance":10000,"equity":\(equity),"peak_equity":10000,"day_start_equity":10000,
         "positions":[\(positions)],"orders":[\(orders)],"recent_trades":[\(trades)],
         "markets":[{"symbol":"XAUUSD","digits":2,"contract_size":100,"per_unit":100}]}
        """
        return try JSONDecoder().decode(PaperAccount.self, from: Data(json.utf8))
    }
    private func quotes(note: String = "") throws -> [PaperQuote] {
        let json = #"[{"symbol":"XAUUSD","bid":4000,"ask":4000.2,"note":"\#(note)"}]"#
        return try JSONDecoder().decode([PaperQuote].self, from: Data(json.utf8))
    }
    private func rule(_ metric: String, _ op: String, _ value: Double, event: String = "entry", action: Any = "refuse", then: [[String: Any]] = []) -> [String: Any] {
        var r: [String: Any] = ["id": metric, "when": ["event": event] as [String: Any],
                                "limit": ["metric": metric, "op": op, "value": value] as [String: Any], "action": action]
        if !then.isEmpty { r["then"] = then }
        return r
    }
    private func order(_ buy: Bool = true, lots: Double = 0.1, sl: Double = 0, tp: Double = 0) -> OrderDraft {
        OrderDraft(symbol: "XAUUSD", buy: buy, kind: "market", entry: buy ? 4000.2 : 4000, lots: lots, sl: sl, tp: tp, account: .paper(id: "7"))
    }
    private func check(_ rules: [[String: Any]], _ a: PaperAccount, _ sources: RuleSources = RuleSources(), standing: RuleStanding = RuleStanding(),
                       note: String = "", at: Int64? = nil) throws -> PaperRules {
        PaperRules(rules: rules, account: a, quotes: try quotes(note: note), sources: sources, standing: standing, nowMs: at ?? now)
    }

    func testAStopIsAskedForOnlyWhenARuleDoes() throws {
        var none = try check([], account())
        XCTAssertNil(none.entry(order()))
        var needs = try check([rule("has_stop", "is", 0)], account())
        XCTAssertTrue(needs.entry(order())?.contains("has no stop") == true)
        XCTAssertNil(needs.entry(order(sl: 3990)))
    }

    func testARuleThatCannotBeReadRefusesEverything() throws {
        var moon = try check([rule("moon_phase", "max", 1)], account())
        XCTAssertTrue(moon.entry(order(sl: 3990))?.contains("can\u{2019}t check on a paper account") == true)
        var event = try check([rule("lots", "max", 1, event: "full_moon")], account())
        XCTAssertNotNil(event.entry(order()))
    }

    func testWhatCannotBeMeasuredIsSaidAndRefused() throws {
        let news = [rule("minutes_to_news", "min", 15)]
        var blind = try check(news, account())
        XCTAssertTrue(blind.entry(order())?.contains("news calendar") == true)
        XCTAssertEqual(blind.standing.until, 0)
        var clear = try check(news, account(), RuleSources(news: []))
        XCTAssertNil(clear.entry(order()))
        let cpi = NewsEvent(title: "CPI", currency: "USD", importance: "high", time: Double(now) / 1000 + 300)
        var near = try check(news, account(), RuleSources(news: [cpi]))
        XCTAssertTrue(near.entry(order())?.contains("Big news is 5 min away") == true)
        var spread = try check([rule("spread_pips", "max", 30)], account(), note: "Mid price, no spread")
        XCTAssertTrue(spread.entry(order())?.contains("without a spread") == true)
        var trend = try check([rule("with_trend", "is", 4)], account())
        XCTAssertTrue(trend.entry(order())?.contains("trend can\u{2019}t be read") == true)
    }

    func testTheTrendIsFollowed() throws {
        var c = try check([rule("with_trend", "is", 4)], account(), RuleSources(trends: [4: true]))
        XCTAssertNil(c.entry(order(true)))
        XCTAssertTrue(c.entry(order(false))?.contains("against the 4-hour trend") == true)
        XCTAssertEqual(PaperRules.trendUp((0..<100).map { 100 - Double($0) }), false)
        XCTAssertNil(PaperRules.trendUp(Array(repeating: 1, count: 59)))
    }

    func testRiskIsMeasuredFromTheStop() throws {
        var c = try check([rule("risk_pct", "max", 0.5)], account())
        XCTAssertNil(c.entry(order(sl: 3996)))
        XCTAssertTrue(c.entry(order(sl: 3990))?.contains("risks 1.02%") == true)
    }

    func testTradesADayCountWaitingOrders() throws {
        let position = #"{"id":1,"symbol":"XAUUSD","side":"buy","volume":0.1,"entry_price":4000,"opened_ms":\#(now - 60_000)}"#
        let waiting = #"{"id":2,"symbol":"XAUUSD","kind":"buy_limit","volume":0.1,"price":3990,"created_ms":\#(now - 50_000)}"#
        var c = try check([rule("trades_day", "max", 2)], account(positions: position, orders: waiting))
        XCTAssertTrue(c.entry(order())?.contains("trade 3 today; your limit is 2") == true)
    }

    private var loss: String {
        #"{"id":3,"symbol":"XAUUSD","side":"buy","volume":0.1,"entry_price":4000,"exit_price":3990,"pnl":-100,"opened_ms":\#(now - 90_000),"closed_ms":\#(now - 80_000)}"#
    }

    func testARuleThatStopsTheDayKeepsItStopped() throws {
        var c = try check([rule("losses_day", "max", 1, action: "stop_for_day")], account(trades: loss))
        XCTAssertTrue(c.entry(order())?.contains("Trading stops until tomorrow") == true)
        let kept = c.standing
        var later = try check([rule("has_stop", "is", 0)], account(), standing: kept, at: now + 60_000)
        XCTAssertTrue(later.entry(order(sl: 3990))?.contains("until tomorrow") == true)
        var tomorrow = try check([rule("has_stop", "is", 0)], account(), standing: kept, at: now + 25 * 3_600_000)
        XCTAssertNil(tomorrow.entry(order(sl: 3990)))
    }

    func testStepsMoveOnOnlyWithMoreLosses() throws {
        let then: [[String: Any]] = [["after": ["metric": "losses_day", "op": "max", "value": 1] as [String: Any], "same_day": true, "action": "stop_for_day"]]
        let chain = [rule("loss_streak", "max", 1, action: ["pause_minutes": 30], then: then)]
        var c = try check(chain, account(trades: loss))
        XCTAssertNotNil(c.entry(order()))
        XCTAssertEqual(c.standing.until, now + 30 * 60_000)
        var after = try check(chain, account(trades: loss), standing: c.standing, at: now + 31 * 60_000)
        XCTAssertNil(after.entry(order()), "the pause has run out and nothing more was lost")
    }

    func testMovingAStopAnswersToTheRules() throws {
        let position = #"{"id":1,"symbol":"XAUUSD","side":"buy","volume":0.1,"entry_price":4000,"sl":3990,"opened_ms":1}"#
        let a = try account(positions: position)
        let c = try check([rule("stop_further", "is", 1, event: "stop_change"), rule("stop_removed", "is", 1, event: "stop_change")], a)
        XCTAssertTrue(c.stopChange(a.positions[0], to: 3980)?.contains("further away") == true)
        XCTAssertTrue(c.stopChange(a.positions[0], to: 0)?.contains("taken off") == true)
        XCTAssertNil(c.stopChange(a.positions[0], to: 3995))
    }

    func testNewsIsMatchedToTheMarket() {
        XCTAssertEqual(PaperRules.currencies("XAUUSD.r"), ["USD"]); XCTAssertEqual(PaperRules.currencies("GBPJPY"), ["GBP", "JPY"])
        XCTAssertEqual(PaperRules.currencies("GER40"), ["EUR", "USD"]); XCTAssertNil(PaperRules.currencies("ABC"))
    }

    func testAPaperRuleIsFreeForADayAndThenWaits() throws {
        var book = try PaperRulebook(config: Data(#"{"config":null,"defaults":{"x":1}}"#.utf8), nowMs: now)
        try book.apply(.add(RuleDraft("risk_pct", value: "1").rule), nowMs: now)
        let id = try XCTUnwrap(book.rules[0]["id"] as? String)
        try book.apply(.change(id: id, RuleDraft("risk_pct", value: "2").rule), nowMs: now + 1000)
        XCTAssertTrue(book.pending.isEmpty)
        let day = now + PaperRulebook.waitMs + 1
        try book.apply(.remove(id: id), nowMs: day)
        XCTAssertEqual(book.rules.count, 1); XCTAssertEqual(book.pending.count, 1)
        XCTAssertTrue(try XCTUnwrap(book.view(nowMs: day).waiting(id)).removes)
        // Read back after the wait, it is gone, and the settings kept.
        let sent = try RawJSON.object(book.body())
        let config = try RawJSON.data(["config": ["version": 4, "settings": sent["settings"]!, "rulebook": sent["rulebook"]!] as [String: Any]])
        let again = try PaperRulebook(config: config, nowMs: day + PaperRulebook.waitMs)
        XCTAssertTrue(again.rules.isEmpty); XCTAssertTrue(again.pending.isEmpty)
        XCTAssertEqual(again.settings["x"] as? Int, 1)
        try book.apply(.keep(id: id), nowMs: day)
        XCTAssertTrue(book.pending.isEmpty)
    }
}
