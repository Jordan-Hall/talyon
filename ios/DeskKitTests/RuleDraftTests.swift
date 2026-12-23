import XCTest
@testable import DeskKit

/// The same cases as web/src/trading/rule-draft.test.ts.
final class RuleDraftTests: XCTestCase {
    private func draft(_ kind: String, _ change: (inout RuleDraft) -> Void = { _ in }) -> RuleDraft {
        var d = RuleDraft(kind: kind); change(&d); return d
    }

    func testEveryKindOpensAgainUnchanged() throws {
        XCTAssertEqual(RuleKind.all.count, 28)
        for k in RuleKind.all {
            let d = draft(k.key) {
                if k.unit != nil { $0.value = k.key == "with_trend" ? "4" : Format.volume(k.quick.first ?? 1) }
                if k.key == "outside_hours" { $0.days = [1, 2] }
            }
            XCTAssertNil(d.problem, k.key)
            var rule = d.rule
            rule["id"] = "r1"; rule["free_until_ms"] = 5
            let again = try XCTUnwrap(RuleDraft.from(rule: rule), k.key)
            XCTAssertTrue(RawJSON.same(again.rule, rule), k.key)
        }
    }

    func testPacksCanBeSavedAsTheyAre() {
        XCTAssertEqual(RulePack.all.count, 7)
        for p in RulePack.all { for d in p.rules {
            XCTAssertNil(d.problem, "\(p.name): \(d.kind)")
            XCTAssertFalse(d.words.joined(separator: " ").contains("…"))
        } }
    }

    func testALossIsSentBelowZeroAndLaterStepsDeeper() throws {
        var ladder = try XCTUnwrap(RulePack.all.first { $0.name == "Daily drawdown ladder" }?.rules.first)
        let limit = RawJSON.dict(ladder.rule["limit"])
        XCTAssertEqual(RawJSON.number(limit["value"]), -2)
        XCTAssertEqual(RawJSON.number(RawJSON.dict(ladder.rule["action"])["pause_minutes"]), 60)
        let step = RawJSON.dict(RawJSON.list(ladder.rule["then"]).first)
        XCTAssertEqual(RawJSON.number(RawJSON.dict(step["after"])["value"]), -3)
        XCTAssertEqual(step["action"] as? String, "stop_for_day")
        ladder.steps[0].value = "2"
        XCTAssertTrue(ladder.problem?.contains("more than 2%") == true)
    }

    func testWhatIsMissingIsSaidInWords() {
        XCTAssertEqual(draft("risk_pct").problem, "Type a number above 0.")
        XCTAssertEqual(draft("risk_pct") { $0.value = "99" }.problem, "Type a number up to 20.")
        XCTAssertTrue(draft("outside_hours").problem?.contains("Pick the days") == true)
        XCTAssertTrue(draft("risk_pct") { $0.value = "1"; $0.from = "08:00" }.problem?.contains("both a from and a to") == true)
        XCTAssertTrue(draft("loss_streak") { $0.value = "2"; $0.does = .pauseMinutes; $0.minutes = "0" }.problem?.contains("A pause is") == true)
    }

    func testDecimalCommaAndMarketsTypedAnyWay() {
        let rule = draft("risk_pct") { $0.value = "0,5"; $0.markets = "xauusd, btcusd" }.rule
        XCTAssertEqual(RawJSON.number(RawJSON.dict(rule["limit"])["value"]), 0.5)
        XCTAssertEqual(RawJSON.dict(rule["when"])["symbols"] as? [String], ["XAUUSD", "BTCUSD"])
    }

    func testTheSamePromiseIsKnown() {
        let one = draft("risk_pct") { $0.value = "1" }.rule
        var saved = one
        saved["id"] = "r1"; saved["created_ms"] = 5
        XCTAssertTrue(RuleDraft.same(saved, one))
        XCTAssertFalse(RuleDraft.same(one, draft("risk_pct") { $0.value = "1"; $0.markets = "XAUUSD" }.rule))
        XCTAssertFalse(RuleDraft.same(one, draft("risk_pct") { $0.value = "2" }.rule))
    }

    func testLaterStepsOnlyWhereOneCanFollow() {
        var d = draft("loss_streak") { $0.value = "2" }
        XCTAssertTrue(d.canAddStep)
        d.steps = [d.nextStep]
        XCTAssertNil(d.problem)
        d.does = .stopForDay
        d.steps = [RuleStep(on: .atOnce, value: "", does: .closeTrades, sameDay: false)]
        XCTAssertFalse(d.canAddStep)
    }

    func testWhatStillFitsIsKept() {
        let d = draft("loss_streak") {
            $0.value = "2"; $0.markets = "XAUUSD"; $0.who = "own"
            $0.steps = [RuleStep(on: .losses, value: "1", does: .stopForDay, sameDay: true)]
        }.withKind("risk_pct")
        XCTAssertEqual(d.kind, "risk_pct"); XCTAssertEqual(d.value, ""); XCTAssertEqual(d.markets, "XAUUSD")
        XCTAssertEqual(d.who, "own"); XCTAssertTrue(d.steps.isEmpty)
    }

    func testARuleItCannotShowInFullIsLeftAlone() {
        let rule = draft("risk_pct") { $0.value = "1" }.rule
        XCTAssertNil(RuleDraft.from(rule: RawJSON.setting(rule, ["limit", "metric"], to: "something_new")))
        XCTAssertNil(RuleDraft.from(rule: RawJSON.setting(rule, ["action"], to: "something_new")))
        let tokyo: [String: Any] = ["from_min": 0, "to_min": 60, "zone": "tokyo"]
        XCTAssertNil(RuleDraft.from(rule: RawJSON.setting(rule, ["when", "hours"], to: tokyo)))
    }
}

final class RulebookTests: XCTestCase {
    private let json = Data(#"""
    {"rules":[{"rule":{"id":"r1","when":{"event":"entry"},"limit":{"metric":"has_stop","op":"is","value":0}},
      "text":"Every trade carries a stop.","free_until_ms":7200000,"links":[],"progress":{"fired":1,"resets_ms":9}}],
     "pending":[{"id":"r1","effective_ms":12000000,"to":null,"text":null}],"now_ms":3600000}
    """#.utf8)

    func testRulesAndWaitsAreRead() throws {
        let book = try Rulebook.parse(json)
        let line = try XCTUnwrap(book.rules.first)
        XCTAssertEqual(line.id, "r1"); XCTAssertEqual(line.fired, 1)
        XCTAssertTrue(book.isFree(line))
        XCTAssertEqual(RuleWords.change(line, nowMs: book.nowMs), "Free to change for 1 h more")
        XCTAssertEqual(RuleWords.change(line, nowMs: 7_200_001), "Changes take 24 hours")
        let wait = try XCTUnwrap(book.waiting("r1"))
        XCTAssertEqual(RuleWords.pending(wait, nowMs: book.nowMs), "\u{25F7} Comes off in 2 h 20 min")
    }

    func testOnlyTheTradersOwnRuleAsksForAStop() throws {
        XCTAssertNil(StopRules.forSymbol(nil, "XAUUSD"))
        XCTAssertNil(StopRules.forSymbol(Rulebook(), "XAUUSD"))
        XCTAssertEqual(StopRules.forSymbol(try Rulebook.parse(json), "XAUUSD"), "Every trade carries a stop.")
        XCTAssertEqual(StopRules.ask("Every trade carries a stop."), "Add a stop. Your rule: Every trade carries a stop.")
        func book(_ when: [String: Any], value: Int = 0, metric: String = "has_stop") -> Rulebook {
            var w = when; w["event"] = "entry"
            return Rulebook(rules: [RuleLine(rule: ["when": w, "limit": ["metric": metric, "value": value] as [String: Any]], text: "")])
        }
        XCTAssertEqual(StopRules.forSymbol(book(["symbols": ["XAUUSD"]]), "xauusd+"), "Every trade carries a stop")
        XCTAssertNil(StopRules.forSymbol(book(["symbols": ["XAUUSD"]]), "EURUSD"))
        XCTAssertNil(StopRules.forSymbol(book(["who": "auto"]), "XAUUSD"))
        XCTAssertNil(StopRules.forSymbol(book([:], value: 1), "XAUUSD"))
        XCTAssertNil(StopRules.forSymbol(book([:], metric: "lots"), "XAUUSD"))
    }

    func testOnlyAnEmptyBoxMeansNone() {
        XCTAssertEqual(TypedNumber.read("  "), 0)
        XCTAssertEqual(TypedNumber.read("2381,50"), 2381.5)
        for bad in ["23.8.1", "abc", "-5", "NaN", "2,381.50"] { XCTAssertNil(TypedNumber.read(bad), bad) }
    }
}
