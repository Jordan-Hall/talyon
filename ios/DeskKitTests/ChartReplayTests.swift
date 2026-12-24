import XCTest
@testable import DeskKit

final class ChartReplayTests: XCTestCase {
    private func bars(_ n: Int, from: Int64 = 0) -> [CoreBar] {
        (0..<n).map { CoreBar(time: from + Int64($0) * 60, open: 1, high: 2, low: 0.5, close: 1.5) }
    }

    func testReplayStepsAndStops() {
        XCTAssertNil(ChartReplay(10))
        var r = ChartReplay(100)!
        XCTAssertEqual(r.cursor, 60)
        XCTAssertEqual(ChartReplay(20)?.cursor, 19)
        r.playing = true
        r.step(5)
        XCTAssertEqual(r.cursor, 65)
        XCTAssertTrue(r.playing)
        r.step(100)
        XCTAssertEqual(r.cursor, 100)
        XCTAssertFalse(r.playing)
        r.go(to: 0)
        XCTAssertEqual(r.cursor, 10)
        r.grew(older: 50, to: 151)
        XCTAssertEqual(r.cursor, 60)
        XCTAssertFalse(r.isAtEnd)
    }

    func testPracticeTrades() {
        var r = ChartReplay(100)!
        r.close(at: 5)
        XCTAssertEqual(r.closed, 0)
        r.open(true, at: 10)
        XCTAssertEqual(r.open(at: 12), 2)
        // The other way closes the first one.
        r.open(false, at: 12)
        XCTAssertEqual(r.banked, 2)
        r.close(at: 13)
        XCTAssertEqual(r.banked, 1)
        XCTAssertEqual(r.closed, 2)
        XCTAssertNil(r.trade)
    }

    func testUndoKeepsWhatAnotherDeviceAdded() {
        let a = ChartMarking(tool: .hline, points: [DrawingPoint(time: 1, price: 1)], id: "a")
        let moved = a.moving(point: 0, to: DrawingPoint(time: 1, price: 2)), other = ChartMarking(tool: .vline, points: [DrawingPoint(time: 1, price: 1)], id: "o")
        var h = DrawingHistory()
        h.record(from: [a], to: [a])
        XCTAssertFalse(h.canUndo)
        h.record(from: [], to: [a])
        h.record(from: [a], to: [moved])
        h.record(from: [moved], to: [])
        XCTAssertEqual(h.undo([other]), [other, moved])
        XCTAssertEqual(h.undo([other, moved]), [other, a])
        XCTAssertEqual(h.redo([other, a]), [other, moved])
        XCTAssertEqual(h.redo([other, moved]), [other])
        XCTAssertNil(h.redo([other]))
        // Something new after going back: there is no way forward again.
        _ = h.undo([other])
        h.record(from: [], to: [a])
        XCTAssertFalse(h.canRedo)
    }

    func testStudiesFollowTheCandles() {
        let study = DrawnStudy(id: "a", title: "A", overlay: true, lines: [DrawnLine("A", [1, 2, 3])])
        let was = bars(3, from: 120)
        XCTAssertEqual(study.aligned(from: was, to: bars(5)).lines[0].values.count, 5)
        XCTAssertEqual(study.aligned(from: was, to: bars(5)).lines[0].values.last, 3)
        XCTAssertEqual(study.aligned(from: was, to: bars(2, from: 180)).lines[0].values, [2, 3])
        XCTAssertEqual(study.aligned(from: was, to: was).lines[0].values, [1, 2, 3])
    }

    func testScriptTablesColoursAndBox() {
        let chart: [String: Any] = [
            "overlay": false, "barcolors": [["time": 60, "color": "#00ff00"]],
            "tables": [["position": "position.bottom_left", "cells": [["row": 1, "col": 1, "text": "x", "bg_color": "#000000"]]], ["position": "top_right", "cells": [[String: Any]]()]],
            "plots": [["title": "P", "points": [[60, 7.0]]]],
        ]
        // Two bricks at one time both get the value.
        let two = bars(2) + [CoreBar(time: 60, open: 1, high: 2, low: 1, close: 2)]
        let s = ScriptDrawing.read(chart, id: "script:a", title: "A", bars: two)
        XCTAssertEqual(s.paints[60]?.rgb, 0x00FF00)
        XCTAssertEqual(s.tables.count, 1)
        XCTAssertEqual(s.tables[0].across, -1)
        XCTAssertEqual(s.tables[0].down, 1)
        XCTAssertEqual(s.tables[0].rows[1][1].text, "x")
        XCTAssertEqual(s.tables[0].rows[1][1].ink?.isDark, true)
        XCTAssertTrue(s.lines[0].values[0].isNaN)
        XCTAssertEqual(Array(s.lines[0].values[1...]), [7, 7])
        var b = s
        b.id = "script:b"; b.title = "B"
        let box = DrawnStudy.together([s, b])
        XCTAssertEqual(box?.id, "pine")
        XCTAssertEqual(box?.title, "A and B")
        XCTAssertEqual(box?.lines.count, 2)
        XCTAssertNil(DrawnStudy.together([]))
    }

    func testTheCandleAtAMoment() {
        let b = [CoreBar(time: 60, open: 1, high: 1, low: 1, close: 1), CoreBar(time: 120, open: 1, high: 1, low: 1, close: 1), CoreBar(time: 600, open: 1, high: 1, low: 1, close: 1)]
        XCTAssertNil(ChartMath.bar(at: 59, b, seconds: 60))
        XCTAssertEqual(ChartMath.bar(at: 119, b, seconds: 60), 0)
        XCTAssertNil(ChartMath.bar(at: 300, b, seconds: 60))
        XCTAssertEqual(ChartMath.bar(at: 659, b, seconds: 60), 2)
        XCTAssertNil(ChartMath.bar(at: 660, b, seconds: 60))
    }

    func testPercentAxisHasRoundFigures() {
        let ticks = ScaleMode.percent.ticks(99...103, base: 100, lines: 4)
        XCTAssertFalse(ticks.isEmpty)
        for t in ticks { XCTAssertEqual((t - 100).remainder(dividingBy: 0.5), 0, accuracy: 1e-6) }
    }

    func testOnlyAWatchingAlertHasALine() {
        func alert(_ more: [String: Any]) -> PriceAlert { PriceAlert(raw: (["id": "a", "trigger": ["type": "cross", "level": 5.0]] as [String: Any]).merging(more) { $1 }) }
        XCTAssertEqual(alert(["status": "watching"]).line, 5)
        XCTAssertNil(alert(["paused": true]).line)
        XCTAssertNil(alert(["status": "fired"]).line)
        XCTAssertNil(alert(["trigger": ["type": "pct_move", "level": 5.0] as [String: Any]]).line)
    }
}
