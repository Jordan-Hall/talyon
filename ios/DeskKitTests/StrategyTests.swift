import XCTest
@testable import DeskKit

final class StrategyBuilderTests: XCTestCase {
    private typealias B = StrategyBuilder
    private var fresh: JSONDoc { B.fresh(id: "s1", markets: ["XAUUSD"]) }

    func testANewOneIsOffAndReady() {
        XCTAssertEqual(B.runMode(fresh), .off)
        XCTAssertEqual(B.problems(fresh, step: 7), [])
        XCTAssertEqual(B.steps.count, 7)
        for step in 1...6 { XCTAssertFalse(StrategySteps.groups(fresh, step: step, watched: ["EURUSD"]).isEmpty, "step \(step)") }
    }

    func testWhatIsMissingIsSaidOnItsStep() {
        XCTAssertEqual(B.problems(Doc.with(fresh, "symbols", [String]()), step: 1), ["Choose at least one market."])
        XCTAssertEqual(B.problems(Doc.with(fresh, "timeframe", "M7"), step: 1), ["Choose a timeframe."])
        XCTAssertEqual(B.problems(Doc.with(fresh, "tp_r", 0), step: 4).count, 1)
        XCTAssertEqual(B.problems(Doc.with(fresh, "stop", ["mode": "atr", "multiple": 0] as JSONDoc), step: 4), ["Use an ATR multiple above 0."])
        XCTAssertEqual(B.problems(Doc.with(fresh, "risk_pct", 101), step: 6), ["Use a risk of 0 to 100% per trade."])
    }

    func testTriggersAreAddedAndTakenOff() {
        var s = fresh
        for _ in 0..<9 { s = B.addTrigger(s) }
        XCTAssertEqual(B.triggers(s).count, B.maxAlso + 1)
        s = B.setCombine(s, any: true)
        for _ in 0..<9 { s = B.removeTrigger(s, 1) }
        XCTAssertEqual(B.triggers(s).count, 1)
        XCTAssertNil(s["also"])
        XCTAssertNil(s["combine"], "nothing is left to combine")
        XCTAssertEqual(B.triggers(B.removeTrigger(s, 0)).count, 1, "the main one stays")
    }

    func testConfirmationsHaveALimit() {
        var s = fresh
        for _ in 0..<15 { s = B.addConfirmation(s) }
        XCTAssertEqual(Doc.docs(s["confirmations"]).count, B.maxConfirmations)
        XCTAssertEqual(B.problems(s, step: 3), [])
        XCTAssertEqual(Doc.docs(B.removeConfirmation(s, 0)["confirmations"]).count, B.maxConfirmations - 1)
    }

    func testModes() {
        let alert = B.setRunMode(fresh, .alert)
        XCTAssertEqual(B.runMode(alert), .alert)
        XCTAssertEqual(B.runMode(B.setRunMode(alert, .auto)), .auto)
        XCTAssertEqual(B.runMode(B.setRunMode(alert, .off)), .off)
        XCTAssertNil(B.setRunMode(fresh, .auto)["alert"], "an older one keeps none")
    }

    func testStopAndTarget() {
        for (mode, _) in B.stopModes { XCTAssertNil(B.stopProblem(B.defaultStop(mode)), mode) }
        let level = B.chooseTarget(fresh, nextLevel: true)
        XCTAssertNil(B.targetProblem(level["target"]))
        XCTAssertTrue(B.targetWords(level).hasSuffix("else no trade"))
        XCTAssertNil(B.chooseTarget(level, nextLevel: false)["target"])
        XCTAssertEqual(B.targetWords(fresh), "target 2R")
    }

    func testTheSummaryInWords() {
        let lines = B.summary(fresh)
        XCTAssertEqual(lines.first, "XAUUSD \u{00B7} M15")
        XCTAssertTrue(lines.contains("No confirmations"))
        XCTAssertTrue(lines.contains("Exits: the account\u{2019}s break-even and trailing"))
        XCTAssertTrue(lines.contains("Mon Tue Wed Thu Fri \u{00B7} all day"))
        XCTAssertEqual(lines.last, "Risk 0.5% a trade \u{00B7} up to 1 open \u{00B7} 3 candles between trades")
        XCTAssertEqual(B.clock(450), "07:30")
    }
}

final class StrategyLabTests: XCTestCase {
    private func s(_ id: String, from: String? = nil, on: Bool = false, alert: Bool = false) -> JSONDoc {
        var d: JSONDoc = ["id": id, "name": id.uppercased(), "enabled": on, "alert": alert, "symbols": ["XAUUSD"]]
        if let from { d["split_from"] = from }
        return d
    }

    func testCopiesSitUnderTheirOriginal() {
        let rows = StrategyLab.rows([s("b", from: "a"), s("a"), s("c", from: "gone")])
        XCTAssertEqual(rows.map(\.id), ["a", "b", "c"])
        XCTAssertEqual(rows.map(\.copy), [false, true, false])
    }

    func testEditsKeepEverythingElse() throws {
        let settings: JSONDoc = ["strategies": [s("a"), s("b")], "symbols": ["EURUSD"], "other": 5]
        let on = try StrategyLab.switching("a", to: .alert, in: settings)
        XCTAssertEqual(Doc.words(on["symbols"]), ["EURUSD", "XAUUSD"], "its market is watched")
        XCTAssertEqual(on["other"] as? Int, 5)
        XCTAssertThrowsError(try StrategyLab.switching("gone", to: .auto, in: settings))
        XCTAssertEqual(StrategyLab.list(StrategyLab.removing("a", from: settings)).map(StrategyLab.id), ["b"])
        XCTAssertEqual(StrategyLab.list(StrategyLab.saving(s("n"), in: settings)).count, 3)
    }

    func testACopyStartsOff() {
        let copy = StrategyLab.duplicate(s("a", from: "z", on: true), id: "n")
        XCTAssertEqual(StrategyBuilder.runMode(copy), .off)
        XCTAssertNil(copy["split_from"])
        XCTAssertEqual(copy["name"] as? String, "Copy of A")
        let hours = StrategyLab.hoursCopy(s("a", on: true), [1, 0, 33, 0, 0, 0, 0], id: "h")
        XCTAssertEqual((hours["session"] as? JSONDoc)?["uk_hours"] as? [Int], [1, 0, 1, 0, 0, 0, 0])
        XCTAssertEqual(StrategyBuilder.runMode(hours), .off)
    }

    func testStatusHasAMarkAndAWord() {
        func words(_ d: JSONDoc, _ stats: JSONDoc = [:], armed: Bool = true) -> String { StrategyLab.status(LabRow(strategy: d, stats: stats), armed: armed).text }
        XCTAssertEqual(words(s("a")), "\u{25CB} Off")
        XCTAssertEqual(words(s("a", on: true), armed: false), "\u{25B2} On, but the account is disarmed")
        XCTAssertEqual(words(s("a", on: true), ["blocked": "Unproven"]), "\u{25B2} Held by the quality gate")
        XCTAssertEqual(words(s("a", on: true), ["open": 2]), "\u{25CF} Running \u{00B7} 2 open")
        XCTAssertTrue(words(s("a", on: true, alert: true), armed: false).contains("places nothing itself"))
    }

    func testWordsAndPineAlwaysComeInSwitchedOff() {
        let answer: JSONDoc = ["strategy": s("theirs", on: true), "read_back": ["Gold", "(default) risk 0.5%"], "unread": [" "], "notes": ["ok"], "not_convertible": ["loops"]]
        let r = StrategyReading.parse(answer, pine: false)
        XCTAssertEqual(StrategyBuilder.runMode(r.strategy ?? s("x", on: true)), .off)
        XCTAssertNotEqual(r.strategy.map(StrategyLab.id), "theirs")
        XCTAssertEqual(r.read.map(\.isDefault), [false, true])
        XCTAssertTrue(r.unread.isEmpty)
        XCTAssertEqual(StrategyReading.parse(answer, pine: true).unread, ["Can\u{2019}t convert: loops"])
        XCTAssertNil(StrategyReading.parse([:], pine: true).strategy)
    }

    private var library: StrategyLibrary {
        func result(_ symbol: String, _ r: Double, _ verdict: String, proven: Bool = false, trades: Int = 40) -> JSONDoc {
            ["symbol": symbol, "timeframe": "H1", "total_r": r, "verdict": verdict, "proven": proven, "trades": trades, "profit_factor": 1 + r / 100]
        }
        let one: JSONDoc = ["id": "one", "name": "Sweep", "timeframe": "H1", "results": [result("XAUUSD", 30, "mixed")], "strategy": ["enabled": true, "timeframe": "H1"] as JSONDoc]
        let two: JSONDoc = ["id": "two", "name": "Trend", "timeframe": "H1", "results": [result("BTCUSD", 10, "proven", proven: true, trades: 90)], "strategy": ["timeframe": "H1"] as JSONDoc]
        return StrategyLibrary(["strategies": [one, two], "markets": [["symbol": "XAUUSD", "label": "Gold"]]])
    }

    func testTheLibraryFindsAndSorts() {
        var f = StrategyLibrary.Filter()
        XCTAssertEqual(library.shown(f).map(\.id), ["two", "one"], "one that passed comes first")
        f.sort = .highest
        XCTAssertEqual(library.shown(f).map(\.id), ["one", "two"])
        f.query = "gold sweep"
        XCTAssertEqual(library.shown(f).map(\.id), ["one"])
        f.query = ""; f.asset = "crypto"
        XCTAssertEqual(library.shown(f).map(\.id), ["two"])
        f.asset = ""; f.status = "unverified"
        XCTAssertEqual(library.shown(f).map(\.id), ["one"])
    }

    func testAReadyMadeOneNeverStartsOnAuto() {
        for s in library.strategies { XCTAssertEqual(StrategyBuilder.runMode(s.made(on: ["XAUUSD"], timeframe: "H1")), .alert) }
    }
}

final class StrategyTestTests: XCTestCase {
    func testVerdictsClaimNoMoreThanTheyKnow() {
        XCTAssertFalse(BacktestWords.verdict([:]).good)
        XCTAssertEqual(BacktestWords.verdict(["trades": 5, "signals": 9, "total_r": 20]).text, "Too few trades to judge")
        XCTAssertFalse(BacktestWords.verdict(["trades": 50, "total_r": -3]).good)
        XCTAssertTrue(BacktestWords.verdict(["trades": 50, "total_r": 3]).good)
        XCTAssertEqual(BacktestWords.verdict(["signals": 4, "blocked": ["Cooldown": 1, "NoStop": 3] as JSONDoc]).detail,
                       "4 signals, all skipped: no valid stop (3), still waiting after a trade (1).")
    }

    func testNumbersHaveSignsAndArrows() {
        XCTAssertEqual(BacktestWords.r(2.4), "\u{25B2} +2.40R")
        XCTAssertEqual(BacktestWords.r(-1.1), "\u{25BC} \u{2212}1.10R")
        XCTAssertEqual(BacktestWords.r(0.001), "0.00R")
    }

    func testCurves() {
        let result: JSONDoc = ["money": ["trades_sized": 3, "start_balance": 100] as JSONDoc, "sample": [["profit": 10], ["profit": -30], ["profit": 99, "outcome": "open"]] as [JSONDoc]]
        let c = BacktestWords.curves(result)
        XCTAssertEqual(c.balance, [100, 110, 80])
        XCTAssertEqual(c.drop, [0, 0, -30])
    }

    func testAStartBalance() {
        XCTAssertEqual(BacktestWords.readStart("12,500").value, 12_500)
        for bad in ["", "x", "0", "-5", "2000000000"] { XCTAssertNotNil(BacktestWords.readStart(bad).problem, bad) }
        XCTAssertEqual(BacktestWords.startBalance(nil), 10_000)
    }

    func testAGridOfSettings() {
        let grid: JSONDoc = ["x": ["values": [1, 2]] as JSONDoc, "y": ["values": [5, 6]] as JSONDoc, "best": 1,
                             "cells": [["total_r": 1.0], ["total_r": 3.0], ["total_r": -2.0], ["invalid": "too short"]] as [JSONDoc]]
        XCTAssertEqual(Sweep.cell(grid, row: 0, column: 1).text, "\u{2605} \u{25B2} +3.0")
        XCTAssertEqual(Sweep.cell(grid, row: 1, column: 0).text, "\u{25BC} \u{2212}2.0")
        XCTAssertEqual(Sweep.cell(grid, row: 1, column: 1).why, "too short")
        XCTAssertEqual(Sweep.cell(grid, row: 2, column: 0).text, "\u{2014}")
    }

    func testWalkForwardWords() {
        let failed = WalkForwardWords.lines(["passed": false, "reason": "too few trades", "holdout": ["closed": 0] as JSONDoc], currency: "GBP")
        XCTAssertTrue(failed.contains("Why: Too few trades."))
        XCTAssertTrue(failed.last?.contains("alert only") == true)
        XCTAssertEqual(WalkForwardWords.lines(["passed": true, "holdout": ["closed": 1, "wins": 1, "net": 5] as JSONDoc], currency: "GBP").first, "\u{25CF} Passed the walk-forward test")
    }
}

final class SharedChartTests: XCTestCase {
    func testTheCodeInALink() {
        XCTAssertEqual(ChartView.slug("abc-1_2"), "abc-1_2")
        XCTAssertEqual(ChartView.slug(" https://x.example/#/chart?view=abc&y=1 "), "abc")
        XCTAssertEqual(ChartView.slug("https://x.example/?view=abc#/chart"), "abc")
        for bad in ["", "a b", "https://x.example/", "https://x.example/?view="] { XCTAssertNil(ChartView.slug(bad), bad) }
    }

    func testASharedChartBecomesYourOwn() throws {
        let mine = ChartView.of(LiveChart(), name: "Theirs", symbol: "XAUUSD", timeframe: "H1", nowMs: 5)
        let got = try ChartView.shared(try RawJSON.data(["title": "Gold plan", "owner_name": "Sam", "view": mine.json] as JSONDoc), nowMs: 9)
        XCTAssertEqual(got.view.id, "v-9")
        XCTAssertEqual(got.view.name, "Gold plan")
        XCTAssertEqual(got.owner, "Sam")
        XCTAssertThrowsError(try ChartView.shared(Data(#"{"title":"x"}"#.utf8), nowMs: 9))
    }
}
