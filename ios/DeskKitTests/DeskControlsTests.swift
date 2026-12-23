import XCTest
@testable import DeskKit

final class DeskControlsTests: XCTestCase {
    func testAnEditKeepsWhatTheAppDoesNotKnow() {
        var m = TradeManagement(settings: ["new_thing": 7, "default_rules": ["breakeven": ["trigger": ["kind": "pips", "value": 10] as [String: Any]]]] as [String: Any])
        m.set("default_rules.breakeven.trigger.value", number: 15)
        XCTAssertEqual(m.number("default_rules.breakeven.trigger.value"), 15)
        XCTAssertEqual(m.text("default_rules.breakeven.trigger.kind", ""), "pips")
        XCTAssertEqual(m.number("new_thing"), 7)
        // Another device saved meanwhile: its change stays, and so does this one.
        let next = m.over(["new_thing": 8])
        XCTAssertEqual(next.number("new_thing"), 8)
        XCTAssertEqual(next.number("default_rules.breakeven.trigger.value"), 15)
    }

    func testChecksSayWhatIsWrong() {
        var m = TradeManagement(settings: [:])
        XCTAssertNil(m.problem)
        m.set("account_risk_cap_pct", number: 101)
        XCTAssertEqual(m.problem, "Risk cap %: use a number from 0 to 100.")
        m.set("account_risk_cap_pct", number: 2)
        m.set("default_rules.trailing.enabled", true)
        XCTAssertNotNil(m.problem)
        m.set("default_rules.trailing.distance_pips", number: 20)
        XCTAssertNil(m.problem)
    }

    func testChoosingAKindOfLayering() {
        var m = TradeManagement(settings: [:])
        m.chooseLayer(.withTrade)
        XCTAssertEqual(m.layerKind, .withTrade)
        m.setLayer("max_adds", 11)
        XCTAssertNotNil(m.problem)
        m.setLayer("max_adds", 3)
        XCTAssertNil(m.problem)
    }

    func testTheGuardianSaysItsStateInWords() throws {
        let off = try Guardian.parse(Data(#"{"rules":{"enabled":false},"status":{}}"#.utf8))
        XCTAssertEqual(off.words, "Off")
        let on = try Guardian.parse(Data(#"{"rules":{"enabled":true,"preset_name":"Firm"},"status":{"level":"blocked","blocked_reasons":["Daily loss"]}}"#.utf8))
        XCTAssertEqual(on.name, "Firm")
        XCTAssertTrue(on.words.contains("New trades are blocked"))
        XCTAssertEqual(on.reasons, ["Daily loss"])
    }

    func testAnAlertKeepsKindsThisAppCannotMake() throws {
        let data = Data(#"{"alerts":[{"id":"a","symbol":"EURUSD","status":"watching","fired_count":2,"trigger":{"type":"flow_delta","size":5}}]}"#.utf8)
        let alert = try XCTUnwrap(PriceAlert.list(data).first)
        let body = try RawJSON.object(alert.body(paused: true))
        XCTAssertEqual(body["paused"] as? Bool, true)
        XCTAssertNil(body["fired_count"])
        XCTAssertEqual((body["trigger"] as? [String: Any])?["type"] as? String, "flow_delta")
        XCTAssertThrowsError(try PriceAlert.new(symbol: "EURUSD", kind: "above", level: 0, everyTime: false, note: ""))
    }

    func testAMarketScriptIsReadAsTheBrandSendsIt() throws {
        let data = Data(#"{"scripts":[{"id":4,"name":"Trend","owner":{"name":"Sam"},"language":"pine","kind":"indicator","avg_rating":4.5,"install_count":1,"installed":true,"my_rating":null,"can_read_source":true},{"name":"no id"}]}"#.utf8)
        let list = try MarketScript.list(data)
        XCTAssertEqual(list.count, 1)
        XCTAssertEqual(list[0].about, "By Sam, Pine indicator, \u{2605} 4.5 of 5, 1 install")
        XCTAssertTrue(list[0].installed && list[0].readable && list[0].entitled)
        XCTAssertEqual(list[0].myRating, 0)
        XCTAssertNil(list[0].verified)
    }
}
