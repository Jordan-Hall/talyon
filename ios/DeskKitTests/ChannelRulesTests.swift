import XCTest
@testable import DeskKit

final class ChannelRulesTests: XCTestCase {
    private func settings() throws -> JSONDoc {
        try RawJSON.object(Data(#"{"other":1,"signal_channels":[{"id":-1001,"name":"Gold","mode":"notify","risk_pct":1,"mystery":"kept","exit":{"broker_target":3,"stagger_targets":false,"mystery":2},"source_rules":{"Bob":{"max_stop_pips":50}}},{"id":-1002,"name":"B"}]}"#.utf8))
    }
    private func channel(_ s: JSONDoc, _ i: Int = 0) -> JSONDoc { Doc.docs(s["signal_channels"])[i] }

    func testSavingKeepsWhatThisAppDoesNotKnow() throws {
        let s = try settings()
        var rules = ChannelRules(channel(s))
        rules.brokerTarget = 0; rules.byRisk = true; rules.riskPct = 2; rules.hours = nil
        let saved = channel(try SettingsJSON.saving(rules, to: -1001, in: s))
        XCTAssertEqual(saved["mystery"] as? String, "kept")
        XCTAssertEqual(RawJSON.number(Doc.obj(saved["exit"])["mystery"]), 2)
        XCTAssertEqual(RawJSON.number(Doc.obj(saved["exit"])["broker_target"]), 0)
        XCTAssertEqual(RawJSON.number(saved["risk_pct"]), 2)
        XCTAssertEqual(saved["mode"] as? String, "notify")
        XCTAssertNil(saved["min_stop_pips"], "no stop is written that nobody asked for")
        XCTAssertThrowsError(try SettingsJSON.saving(rules, to: 5, in: s))
    }

    func testNothingChangedIsTheSame() throws {
        let raw = channel(try settings())
        var rules = ChannelRules(raw)
        XCTAssertEqual(rules, ChannelRules(raw))
        XCTAssertNil(rules.problem)
        rules.maxLayers = 9
        XCTAssertNotEqual(rules, ChannelRules(raw))
    }

    func testProblems() {
        var r = ChannelRules([:])
        r.plan = [TakeProfitStep(target: 2, closePct: 50, stopAfter: "keep"), TakeProfitStep(target: 1, closePct: 20, stopAfter: "keep")]
        XCTAssertNotNil(r.problem)
        r.plan = [TakeProfitStep(target: 1, closePct: 80, stopAfter: "keep"), TakeProfitStep(target: 2, closePct: 30, stopAfter: "keep")]
        XCTAssertNotNil(r.problem)
        r.plan = [TakeProfitStep(target: 1, closePct: 50, stopAfter: "breakeven")]
        XCTAssertNil(r.problem)
        r.afterBreakeven = "trail"; r.trailPips = 0
        XCTAssertNotNil(r.problem)
    }

    func testHours() {
        XCTAssertNil(UKHours.saved(UKHours.shown(nil)))
        var only = Array(repeating: 0, count: 7)
        only[0] = 1
        XCTAssertNil(UKHours.flipped(only, day: 0, block: 0), "the last block cannot go")
        let less = UKHours.flipped(UKHours.shown(nil), day: 2, block: 4)
        XCTAssertEqual(less?[2], 0b1111)
        XCTAssertEqual(UKHours.words(less), "34 of 35 blocks, UK time")
    }

    func testATradersRules() throws {
        let s = try settings()
        var r = TraderRules()
        XCTAssertTrue(r.isEmpty)
        r.restLosses = 2
        XCTAssertEqual(r.restHours, 3)
        r.runner = "trail"; r.trailPips = 20; r.runner = "ladder"
        XCTAssertEqual(r.trailPips, 0)
        r.session = (from: 7, to: 7)
        XCTAssertNotNil(r.problem)
        r.session = nil
        let saved = channel(try SettingsJSON.saving(r, of: "bob", to: -1001, in: s))
        XCTAssertEqual(Array(Doc.obj(saved["source_rules"]).keys), ["Bob"])
        XCTAssertNil(channel(try SettingsJSON.saving(nil, of: "BOB", to: -1001, in: s))["source_rules"])
    }

    func testFollowingNeverWritesAnEmptyList() {
        let everyone = ChannelFollow(mode: "auto")
        XCTAssertEqual(everyone.turning("A", on: false, known: ["A", "B", "b"]), .follow(["B"]))
        XCTAssertEqual(everyone.turning("A", on: false, known: ["A"]), .off)
        XCTAssertEqual(everyone.turning("A", on: true, known: ["A"]), ChannelFollow.Change.none)
        XCTAssertEqual(ChannelFollow(mode: "off", sources: ["B"]).turning("A", on: true, known: []), .choose(["A"]))
        XCTAssertEqual(ChannelFollow(mode: "notify", sources: ["B"]).turning("A", on: true, known: []), .follow(["B", "A"]))
        XCTAssertEqual(ChannelFollow(mode: "notify", sources: ["b"]).turning("B", on: false, known: []), .off)
        XCTAssertEqual(ChannelFollow().turning(nil, on: true, known: []), .choose(nil))
    }

    func testANewChannelStartsOff() throws {
        let s = SettingsJSON.adding(channel: -1003, name: "New", to: try settings())
        XCTAssertEqual(channel(s, 2)["mode"] as? String, "off")
        XCTAssertEqual(Doc.docs(SettingsJSON.adding(channel: -1001, name: "Again", to: s)["signal_channels"]).count, 3)
    }
}

final class TelegramTests: XCTestCase {
    func testStatus() throws {
        let s = try TelegramStatus.parse(Data(#"{"running":true,"authorization":"authorizationStateWaitCode","chats":[{"id":-1001,"title":"Gold"}],"retry_after_ms":5}"#.utf8))
        XCTAssertEqual(s.ask?.action, "code")
        XCTAssertEqual(s.ask?.clean("12 3-45"), "12345")
        XCTAssertEqual(s.chats.first?.id, -1001)
        XCTAssertFalse(s.live)
        var p = s
        p.step = "authorizationStateWaitPassword"
        XCTAssertEqual(p.ask?.clean(" a b "), " a b ")
        p.step = "authorizationStateWaitPhoneNumber"
        XCTAssertEqual(p.ask?.ready("07700900123"), false)
        XCTAssertEqual(p.ask?.ready("+44 7700 900123"), true)
        p.running = false
        XCTAssertNil(p.ask)
    }

    func testTraders() throws {
        let text = #"{"note":"n","traders":[{"channel_id":-1000000000042,"channel":"G","source":"A","name":"A","verdict":"skip","sum_r":9},{"channel_id":-1000000000042,"channel":"G","source":"B","name":"B","verdict":"follow","sum_r":1,"profit_factor":null},{"channel_id":-5,"channel":"C","name":"C","verdict":"follow","sum_r":30,"archived":true}]}"#
        let (all, note) = try TelegramTrader.list(Data(text.utf8))
        XCTAssertEqual(note, "n")
        XCTAssertEqual(all.map(\.name), ["B", "A", "C"])
        XCTAssertEqual(TelegramTrader.factor(all[0].result.factor), "no losing trades")
        XCTAssertEqual(TelegramTrader.r(-0.01), "0.0R")
        XCTAssertEqual(TelegramTrader.r(-1.7), "\u{2212}1.7R")

        // A topic of that forum with a channel of its own here.
        let topic: Int64 = -(1_000_000_000_000_000 + 7 * 10_000_000_000 + 42)
        XCTAssertEqual(TelegramTrader.group(of: topic), -1_000_000_000_042)
        XCTAssertEqual(TelegramTrader.group(of: -5), -5)
        let placed = all[0].placed([topic: ChannelFollow(mode: "auto", sources: ["b"])])
        XCTAssertEqual(placed.channelId, topic)
        XCTAssertNil(placed.source)
        XCTAssertEqual(placed.rulesTag, "B")
        XCTAssertEqual(all[1].placed([topic: ChannelFollow(mode: "auto", sources: ["b"])]).channelId, all[1].channelId)
    }
}
