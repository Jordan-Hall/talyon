import XCTest
@testable import DeskKit

final class TrainingTests: XCTestCase {
    func testTheCourseIsRead() throws {
        let json = """
        {"tracks":[{"id":"t1","number":"01","slug":"risk","title":"Risk","lessons":[{"id":"l1","title":"One","minutes":4,"key_takeaways":["Small"]},{"id":"l2","title":"Two"}],
         "quiz_id":"q1","quiz_pass_pct":70,"quiz_questions":[{"id":"a","prompt":"Why?","options":["x","y"]}],"drill_id":"mark:xau-bos-hl"}],
         "uk_support":[{"name":"Helpline","phone":"0800","url":"https://example.org","note":""},{"name":"Odd","url":"javascript:alert(1)"}],
         "state":{"risk_status":"cleared","completed_lessons":["l1"],"quiz_scores":{"q1":{"passed":true,"best_pct":90}},"certificates":[{"id":"C1","holder":"Sam"}],"streak_days":3,"readiness_score":40}}
        """
        let course = try TrainingCourse.parse(Data(json.utf8))
        XCTAssertEqual(course.tracks.first?.lessons.map(\.minutes), [4, 6])
        XCTAssertEqual(course.tracks.first?.passPercent, 70)
        XCTAssertEqual(course.state?.gate, .cleared)
        XCTAssertEqual(course.state?.lessonsDone(course.tracks[0]), 1)
        XCTAssertEqual(course.state?.quizzes["q1"], TrainingState.QuizScore(passed: true, best: 90))
        XCTAssertEqual(course.state?.certificates.first?.title, "Trading readiness certificate")
        XCTAssertNotNil(course.support[0].url)
        XCTAssertNil(course.support[1].url, "only a web address is opened")
    }

    func testWithoutASignInThereIsNoState() throws {
        XCTAssertNil(try TrainingCourse.parse(Data(#"{"tracks":[]}"#.utf8)).state)
        XCTAssertEqual(TrainingState([:]).gate, .due)
    }

    func testTheGateSendsEveryAnswer() {
        var gate = TrainingGate()
        gate.ticked = ["is_18_or_older"]
        XCTAssertEqual(gate.json.count, 7)
        XCTAssertEqual(gate.json["is_18_or_older"] as? Bool, true)
        XCTAssertEqual(gate.json["using_borrowed_money"] as? Bool, false)
    }

    func testAQuizReplySaysWhatWasRight() throws {
        let reply = try QuizResult.parse(Data(#"{"quiz_id":"q","score_pct":50,"pass_pct":80,"passed":false,"feedback":[{"question_id":"a","correct":true,"explanation":"Yes"}],"state":{"risk_status":"cleared"}}"#.utf8))
        XCTAssertEqual(reply.answers["a"], QuizResult.Answer(correct: true, why: "Yes"))
        XCTAssertFalse(reply.passed)
    }

    // MARK: the calculators, with the website's own examples

    func testSize() {
        let gold = PositionSize.work(balance: 10_000, risk: 1, entry: 2650, stop: 2642, contract: 100)
        XCTAssertEqual(gold.lots, 0.12, accuracy: 1e-9)
        XCTAssertEqual(gold.loses, 96, accuracy: 1e-6)
        XCTAssertNil(gold.warning)
        XCTAssertTrue(PositionSize.work(balance: 10_000, risk: 4, entry: 2650, stop: 2645, contract: 100).warning?.contains("2%") == true)
        let small = PositionSize.work(balance: 200, risk: 0.5, entry: 2650, stop: 2640, contract: 100)
        XCTAssertEqual(small.lots, 0)
        XCTAssertTrue(small.warning?.contains("too far away") == true)
        XCTAssertEqual(PositionSize.work(balance: 10_000, risk: 1, entry: 0, stop: 0, contract: 100).lots, 0)
    }

    func testExpectancy() {
        let e = Expectancy.work(winRate: 45, reward: 2, risk: 0.5, trades: 100)
        XCTAssertEqual(e.each, 0.35, accuracy: 1e-9)
        XCTAssertEqual(e.breakevenWinRate, 33.33, accuracy: 0.01)
        XCTAssertEqual(e.projected, 17.5, accuracy: 1e-6)
    }

    func testMoreRiskIsMoreRuinAndTheSameEveryTime() {
        let safe = RiskOfRuin.work(winRate: 50, reward: 2, risk: 0.5, trades: 80, limit: 10, runs: 200, seed: 42)
        let wild = RiskOfRuin.work(winRate: 50, reward: 2, risk: 4, trades: 80, limit: 10, runs: 200, seed: 42)
        XCTAssertGreaterThan(wild.ruin, safe.ruin)
        XCTAssertEqual(safe, RiskOfRuin.work(winRate: 50, reward: 2, risk: 0.5, trades: 80, limit: 10, runs: 200, seed: 42))
        XCTAssertLessThanOrEqual(RiskOfRuin.work(winRate: .nan, reward: .infinity, risk: 1, trades: .nan, limit: 10).ruin, 100)
    }

    func testSessions() {
        let busy = TradingSession.all(at: Date(timeIntervalSince1970: 13.5 * 3600))
        XCTAssertTrue(busy.overlap)
        XCTAssertEqual(busy.clock, "13:30 UTC")
        XCTAssertFalse(TradingSession.all(at: Date(timeIntervalSince1970: 3 * 3600)).overlap)
    }

    // MARK: drills

    func testTheRecordedCandlesAreWhole() {
        XCTAssertEqual(TrainingDrill.all.map(\.bars.count), [45, 40])
        for drill in TrainingDrill.all {
            for (i, b) in drill.bars.enumerated() {
                XCTAssertLessThanOrEqual(b.low, min(b.open, b.close))
                XCTAssertGreaterThanOrEqual(b.high, max(b.open, b.close))
                if i > 0 { XCTAssertGreaterThan(b.time, drill.bars[i - 1].time) }
            }
        }
        let shown = TrainingDrill.all[0].bars.prefix(TrainingDrill.all[0].shown)
        XCTAssertTrue(shown.contains { $0.low == DrillCandles.higherLow })
        XCTAssertTrue(shown.contains { $0.close < DrillCandles.higherLow })
    }

    func testMarkingALevel() {
        XCTAssertTrue(DrillGrade.mark(4066.06, target: 4065.06, within: 3.5).passed)
        let miss = DrillGrade.mark(4085.06, target: 4065.06, within: 3.5)
        XCTAssertFalse(miss.passed)
        XCTAssertEqual(miss.score, 4)
        XCTAssertFalse(DrillGrade.mark(0, target: 4065.06, within: 3.5).passed)
    }

    func testATradeEndsAtItsTargetOrStop() {
        var t = DrillTrade(buy: true, openBar: 12, entry: 2642, stopAway: 6, targetAway: 12, risk: 0.5)
        t.step(CoreBar(time: 1, open: 2642, high: 2656, low: 2641, close: 2655), at: 13)
        XCTAssertEqual(t.result, 2)
        XCTAssertEqual(t.why, "target hit")
        var both = DrillTrade(buy: false, openBar: 0, entry: 100, stopAway: 2, targetAway: 4, risk: 1)
        both.step(CoreBar(time: 1, open: 100, high: 103, low: 95, close: 96), at: 1)
        XCTAssertEqual(both.result, -1, "when a candle touches both, the stop counts")
    }

    func testAStopAtEntryStillCloses() {
        var t = DrillTrade(buy: true, openBar: 0, entry: 100, stopAway: 2, targetAway: 4, risk: 1)
        t.toBreakeven()
        t.step(CoreBar(time: 1, open: 101, high: 102, low: 99, close: 99.5), at: 1)
        XCTAssertEqual(t.result, 0)
        XCTAssertEqual(t.why, "closed at breakeven")
        XCTAssertEqual(t.reward, 2, "what was risked at the start still counts")
    }

    func testASessionIsMarkedOnDiscipline() {
        var run = DrillRun(TrainingDrill.all[1])
        XCTAssertFalse(run.grade().passed)
        run.order(buy: true, stopAway: 100, targetAway: 200, risk: 2.5)
        run.order(buy: true, stopAway: 100, targetAway: 200, risk: 0.5)
        XCTAssertEqual(run.trades.count, 1, "one at a time")
        run.step(500)
        XCTAssertTrue(run.isAtEnd)
        let wild = run.grade()
        XCTAssertFalse(wild.passed)
        XCTAssertEqual(wild.mostRisk, 2.5)
        XCTAssertNil(run.open)
        var good = DrillTrade(buy: true, openBar: 0, entry: 100, stopAway: 2, targetAway: 4, risk: 0.5)
        good.end(at: 104, 3, "target hit")
        XCTAssertEqual(DrillRun.grade([good]).score, 100)
    }
}
