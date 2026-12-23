import CoreGraphics
import XCTest
@testable import DeskKit

final class ChartBoxTests: XCTestCase {
    private let plot = CGSize(width: 1000, height: 500)
    private let box = ChartBox(x: 0.3, y: 0.3, w: 0.4, h: 0.4)

    private func same(_ a: ChartBox, _ b: (Double, Double, Double, Double), line: UInt = #line) {
        XCTAssertEqual(a.x, b.0, accuracy: 1e-3, line: line); XCTAssertEqual(a.y, b.1, accuracy: 1e-3, line: line)
        XCTAssertEqual(a.w, b.2, accuracy: 1e-3, line: line); XCTAssertEqual(a.h, b.3, accuracy: 1e-3, line: line)
    }

    func testDraggingMovesAndSticksToAnEdge() {
        same(box.dragged(.move, dx: 100, dy: -50, plot: plot), (0.4, 0.2, 0.4, 0.4))
        XCTAssertEqual(box.dragged(.move, dx: -290, dy: 0, plot: plot).x, 0)
        same(ChartBox.volume.dragged(.move, dx: 0, dy: -205, plot: plot), (0, 0.41, 1, 0.18))
        same(box.dragged(.west, dx: 100, dy: 99, plot: plot), (0.4, 0.3, 0.3, 0.4))
        same(box.dragged(BoxGrip(east: true, south: true), dx: 100, dy: 50, plot: plot), (0.3, 0.3, 0.5, 0.5))
    }

    func testNeverSmallerThanCanBeRead() {
        let small = box.dragged(BoxGrip(east: true, south: true), dx: -900, dy: -900, plot: plot)
        XCTAssertEqual(small.w * 1000, 70, accuracy: 0.2)
        XCTAssertEqual(small.h * 500, 40, accuracy: 0.2)
    }

    func testStepsWithoutDragging() {
        XCTAssertEqual(ChartBox.volume.stepped(.up, plot: plot).y, 0.77, accuracy: 1e-3)
        same(ChartBox.volume.stepped(.taller, plot: plot), (0, 0.77, 1, 0.23))
        same(ChartBox.volume.stepped(.shorter, plot: plot), (0, 0.87, 1, 0.13))
        XCTAssertEqual(ChartBox.volume.stepped(.narrower, plot: plot).w, 0.95, accuracy: 1e-3)
        let corner = ChartBox(x: 0.6, y: 0.6, w: 0.4, h: 0.4)
        same(corner.stepped(.wider, plot: plot), (0.55, 0.6, 0.45, 0.4))
        same(corner.stepped(.narrower, plot: plot), (0.65, 0.6, 0.35, 0.4))
    }

    func testReadsOnlyBoxesThatFit() {
        XCTAssertNil(ChartBox.parse(["x": 0.9, "y": 0, "w": 0.5, "h": 0.2] as [String: Any]))
        XCTAssertNil(ChartBox.parse(["x": "0", "y": 0, "w": 0.5, "h": 0.2] as [String: Any]))
        XCTAssertNil(ChartBox.parse(["x": 0, "y": 0, "w": 0, "h": 0.2] as [String: Any]))
        XCTAssertEqual(ChartBox.parse(ChartBox.volume.json), .volume)
        XCTAssertEqual(ChartBox.first(0).words, "30% across, 6% down, 68% wide, 24% tall")
        same(ChartBox.first(5), (0.3, 0.24, 0.68, 0.24))
    }

    func testAFingerHoldsAnEdgeOrTheMiddle() {
        let place = StudyPlace(id: "rsi", rect: CGRect(x: 300, y: 150, width: 400, height: 200), handle: CGRect(x: 300, y: 150, width: 80, height: 44))
        func grip(_ x: CGFloat, _ y: CGFloat, _ selected: String? = "rsi") -> BoxGrip? {
            boxGrab(at: CGPoint(x: x, y: y), places: [place], selected: selected, chart: CGSize(width: 1060, height: 520), target: 48)?.grip
        }
        XCTAssertEqual(grip(300, 150), BoxGrip(west: true, north: true))
        XCTAssertEqual(grip(700, 150), BoxGrip(north: true, east: true))
        XCTAssertEqual(grip(715, 365), BoxGrip(east: true, south: true))
        XCTAssertEqual(grip(500, 140), .north)
        XCTAssertEqual(grip(285, 250), .west)
        XCTAssertEqual(grip(500, 250), .move)
        XCTAssertNil(grip(500, 60))
        XCTAssertNil(grip(800, 250))
        XCTAssertNil(grip(500, 250, nil), "candles under a box still pan")
        XCTAssertEqual(grip(320, 160, nil), .move)
    }
}

final class LiveChartTests: XCTestCase {
    private func same(_ a: Any?, _ b: [String: Any], line: UInt = #line) { XCTAssertTrue(RawJSON.same(a, b), "\(a ?? "nil") is not \(b)", line: line) }

    func testReadsWhatTheAndroidAppWrote() {
        let c = LiveChart.read(["indicators": "ema:21,ema:50,bb:20", "sub_charts": "volume:14,macd:14", "volume_placement": "off", "rust_studies": ["supertrend"]])
        XCTAssertEqual(c.overlays, ["ema50", "bollinger", "supertrend", "levels"])
        XCTAssertEqual(c.pane, "macd")
        XCTAssertEqual(c.volume, "off")
    }

    func testStandardChartSurvivesTheFirstChange() {
        XCTAssertEqual(LiveChart.read([:]), LiveChart())
        var on = LiveChart()
        on.overlays.insert("vwap")
        XCTAssertEqual(on.write(over: [:], from: LiveChart())["indicators"] as? String, "ema:20,vwap:1")
    }

    func testWritesOnlyWhatChanged() {
        var after = LiveChart()
        after.pane = "rsi"
        after.overlays.remove("ema20")
        same(after.write(over: ["indicators": "ema:20,ema:9", "sub_charts": "volume:14", "chart_split": "x", "chart_scale": "log"], from: LiveChart()),
             ["indicators": "ema:9", "sub_charts": "rsi:14,volume:14", "chart_split": "x", "chart_scale": "log"])
    }

    func testMovesOneStudyAndLeavesTheRest() {
        var after = LiveChart()
        after.studyBoxes["rsi"] = ChartBox(x: 0.1, y: 0.1, w: 0.4, h: 0.2)
        let phone: [String: Any] = ["stoch": ["x": 0, "y": 0, "w": 1, "h": 0.3], "future": ["odd": true]]
        let out = after.write(over: ["chart_study_boxes": phone], from: LiveChart())
        XCTAssertEqual(Set(RawJSON.dict(out["chart_study_boxes"]).keys), ["stoch", "future", "rsi"])
        let was = LiveChart.read(out)
        var back = was
        back.studyBoxes["rsi"] = nil
        same(back.write(over: out, from: was)["chart_study_boxes"], phone)
    }

    func testHidesWithoutUndoingAnotherDevice() {
        let before = LiveChart.read(["chart_hidden": ["rsi", "later"], "chart_show": ["grid": false, "future": 1]])
        XCTAssertFalse(before.shows(.grid))
        var after = before
        after.hidden = ["ema20", "later"]
        after.off.insert(.trades)
        let out = after.write(over: ["chart_hidden": ["rsi", "later", "macd"], "chart_show": ["grid": true, "future": 1]], from: before)
        XCTAssertEqual(out["chart_hidden"] as? [String], ["later", "macd", "ema20"])
        same(out["chart_show"], ["grid": true, "future": 1, "trades": false])
    }

    func testPlacesAreReadBack() {
        var placed = LiveChart()
        placed.volume = "bottom"; placed.volumeBox = ChartBox(x: 0.25, y: 0.1, w: 0.5, h: 0.3); placed.tradeBar = .chart
        let out = placed.write(over: [:], from: LiveChart())
        XCTAssertEqual(LiveChart.read(out), placed)
        XCTAssertEqual(LiveChart.read(LiveChart().write(over: out, from: placed)), LiveChart())
    }

    func testEngineStudiesGoWhereEveryAppLooks() {
        var after = LiveChart()
        after.studies = ["adx", "cci"]
        let out = after.write(over: ["rust_studies": ["tpo"]], from: LiveChart())
        XCTAssertEqual(out["rust_studies"] as? [String], ["tpo", "cci"])
        XCTAssertEqual(out["sub_charts"] as? String, "adx:14")
        XCTAssertEqual(LiveChart.read(out).studies, ["adx", "cci"])
    }

    func testScriptsKeepTheirInputsAndAreNeverInBothLists() {
        let saved: [String: Any] = ["pine_scripts": [["id": "a", "title": "A", "source": "s", "inputs": ["len": 5], "enabled": true, "overlay": true, "later": 1]]]
        let before = LiveChart.read(saved)
        var after = before
        after.takeOff(script: "a")
        let other: [Any] = [["id": "b", "title": "B", "source": "t"]]
        let meanwhile: [String: Any] = ["pine_scripts": RawJSON.list(saved["pine_scripts"]) + other]
        let out = after.write(over: meanwhile, from: before)
        XCTAssertEqual(LiveChart.read(out).scripts.map(\.id), ["b"])
        XCTAssertEqual(LiveChart.read(out).shelf.map(\.id), ["a"])
        same(RawJSON.dict(RawJSON.list(out["pine_off"]).first)["inputs"], ["len": 5])
        XCTAssertEqual(RawJSON.number(RawJSON.dict(RawJSON.list(out["pine_off"]).first)["later"]), 1)
        let off = LiveChart.read(out)
        var on = off
        on.putOn(off.shelf[0])
        let back = LiveChart.read(on.write(over: out, from: off))
        XCTAssertEqual(back.scripts.map(\.id), ["b", "a"])
        XCTAssertEqual(back.shelf, [])
    }

    func testStyleScaleAndComparedMarket() {
        XCTAssertEqual(LiveChart.read(["line_chart": true]).style, .line)
        XCTAssertEqual(LiveChart.read(["line_chart": true, "chart_style": "area"]).style, .area)
        XCTAssertEqual(LiveChart.read(["line_chart": false, "chart_style": "area"]).style, .candles)
        var after = LiveChart()
        after.style = .area; after.scale = .log; after.compare = "US500"
        same(after.write(over: ["later": 1], from: LiveChart()), ["later": 1, "chart_style": "area", "line_chart": true, "chart_scale": "log", "chart_compare": "US500"])
    }

    func testDrawingsOfTwoDevicesAreBothKept() {
        func line(_ id: String, _ more: [String: Any] = [:]) -> [String: Any] {
            (["id": id, "tool": "hline", "color": "#ffffff", "points": [["time": 60, "price": 5]]] as [String: Any]).merging(more) { $1 }
        }
        let before = LiveChart.read(["drawings": ["XAUUSD": [line("a", ["alert": true]), line("b")]]])
        XCTAssertEqual(before.drawn(on: "XAUUSDm").map(\.id), ["a", "b"])
        var after = before
        after.setDrawings(after.drawn(on: "XAUUSD").filter { $0.id != "b" }.map { $0.moving(point: 0, to: DrawingPoint(time: 60, price: 7)) }, on: "XAUUSD")
        after.draw(ChartMarking(tool: .hray, points: [DrawingPoint(time: 1, price: 2)], id: "mine"), on: "XAUUSD+")
        let out = after.write(over: ["drawings": ["XAUUSD": [line("a", ["alert": false]), line("b"), line("other"), ["odd": 1]], "BTCUSD": [line("z")]]], from: before)
        let list = RawJSON.list(RawJSON.dict(out["drawings"])["XAUUSD"]).map(RawJSON.dict)
        XCTAssertEqual(list.map { $0["id"] as? String }, ["a", "other", nil, "mine"])
        XCTAssertEqual(LiveChart.read(out).drawn(on: "XAUUSD")[0].points[0].price, 7)
        XCTAssertEqual(RawJSON.list(RawJSON.dict(out["drawings"])["BTCUSD"]).count, 1)
        // Back to standard is about places and switches, never about work.
        var plain = after
        plain.backToStandard()
        XCTAssertEqual(plain.drawings, after.drawings)
    }

    func testAViewBringsBackTheChartItWasSavedFrom() {
        var c = LiveChart()
        c.style = .renko; c.pane = "macd"; c.overlays = ["vwap"]; c.studies = ["adx"]; c.hidden = ["vwap"]; c.scale = .percent
        c.settings = StudySettings(["macd": ["fast": 8]])
        c.scripts = [ChartScript(id: "s", title: "S", source: "x")]
        c.draw(ChartMarking(tool: .hline, points: [DrawingPoint(time: 1, price: 2)], id: "d"), on: "XAUUSD")
        let view = ChartView.of(c, name: "Mine", symbol: "XAUUSD", timeframe: "H1", nowMs: 5)
        XCTAssertEqual(view.about, "VWAP, MACD 8, 26, 9, 1 study, 1 script, 1 drawing")
        var other = LiveChart()
        other.scripts = [ChartScript(id: "t", title: "T", source: "y")]
        let back = view.opened(over: other)
        XCTAssertEqual(back.style, .renko)
        XCTAssertEqual(back.settings, c.settings)
        XCTAssertEqual(back.scripts.map(\.id), ["s"])
        XCTAssertEqual(back.shelf.map(\.id), ["t"])
        XCTAssertEqual(back.drawn(on: "XAUUSD").map(\.id), ["d"])
        XCTAssertEqual(back.viewId, "v-5")
        // Saved and read again it is the same, with what another app added.
        var kept = LiveChart()
        kept.views = [view]; kept.viewId = view.id
        let w = kept.write(over: [:], from: LiveChart())
        XCTAssertEqual(LiveChart.read(w).views, [view])
        let read = LiveChart.read(["views": [view.json.merging(["windows": [1]]) { $1 }]])
        var renamed = read
        renamed.views[0].name = "Other"
        XCTAssertNotNil(RawJSON.dict(RawJSON.list(renamed.write(over: w, from: read)["views"]).first)["windows"])
    }

    func testAConflictIsMadeAgainOnTheLatest() async throws {
        var after = LiveChart()
        after.overlays.insert("vwap")
        var puts = 0
        let saved = try await ChartWorkspace.save(from: LiveChart(), to: after, over: ChartWorkspace(version: 1), get: {
            try RawJSON.data(["workspace": ["version": 7, "workspace": ["later": true]] as [String: Any]])
        }, put: { data in
            puts += 1
            if puts == 1 { throw HubError(status: 409, message: "changed") }
            let sent = try RawJSON.object(data)
            XCTAssertEqual(RawJSON.number(sent["base_version"]), 7)
            return try RawJSON.data(["workspace": ["version": 8, "workspace": RawJSON.dict(sent["workspace"])] as [String: Any]])
        })
        XCTAssertEqual(puts, 2)
        XCTAssertEqual(saved.version, 8)
        XCTAssertEqual(RawJSON.bool(saved.body["later"]), true)
        XCTAssertEqual(saved.body["indicators"] as? String, "ema:20,vwap:1")
    }
}

final class StudySettingsTests: XCTestCase {
    func testKeepsOnlyWhatIsUnusual() {
        let long = StudySettings().setting("ema20", "period", to: 34)
        XCTAssertEqual(long?.values, ["ema20": ["period": 34]])
        XCTAssertEqual(long?.name("ema20"), "EMA 34")
        XCTAssertEqual(long?.setting("ema20", "period", to: 20)?.values, [:])
        XCTAssertNil(StudySettings().setting("ema20", "period", to: 1.5))
        XCTAssertNil(StudySettings().setting("ema20", "period", to: 501))
        XCTAssertNil(StudySettings().setting("ema20", "other", to: 5))
        XCTAssertEqual(StudySettings().setting("bollinger", "deviations", to: 2.5)?.name("bollinger"), "Bollinger 20, 2.5")
        XCTAssertEqual(StudySettings().name("macd"), "MACD 12, 26, 9")
    }

    func testWordsAndOnOff() {
        let usual: [String: SettingValue] = ["mode": "classic", "weekly": false, "period": 5]
        let fields = StudySettings().fields("pivots", usual: usual)
        XCTAssertEqual(fields.map(\.name), ["mode", "period", "weekly"])
        XCTAssertEqual(fields[0].options, ["classic", "fibonacci", "camarilla"])
        let next = StudySettings().setting("pivots", "mode", to: "camarilla", usual: usual)?.setting("pivots", "weekly", to: true, usual: usual)
        XCTAssertEqual(next?.values, ["pivots": ["mode": "camarilla", "weekly": true]])
        XCTAssertNil(StudySettings().setting("pivots", "mode", to: "other", usual: usual))
        XCTAssertNil(StudySettings().setting("pivots", "weekly", to: 1, usual: usual))
        let study = EngineStudy(key: "pivots", name: "Pivots", about: "", group: "", overlay: true, spec: ["kind": "pivots", "mode": "classic", "weekly": false], listed: true)
        let spec = RawJSON.dict(RawJSON.list(EngineStudies.request(study, next ?? StudySettings(), bars: [])["specs"]).first)
        XCTAssertEqual(spec["mode"] as? String, "camarilla")
        XCTAssertEqual(RawJSON.bool(spec["weekly"]), true)
        XCTAssertEqual(next?.reset("pivots", usual: usual).values, [:])
    }

    func testLengthsThatCannotGoTogether() {
        XCTAssertNotNil(StudySettings(["macd": ["fast": 30]]).clash("macd", on: []))
        XCTAssertNotNil(StudySettings(["ema20": ["period": 50]]).clash("ema20", on: ["ema20", "ema50"]))
        XCTAssertNil(StudySettings(["ema20": ["period": 50]]).clash("ema20", on: ["ema20"]))
    }

    func testAnotherAppsTextSettingStays() {
        let w: [String: Any] = ["chart_study_settings": ["ema20": ["source": "hl2"], "odd": ["period": 3]]]
        let before = LiveChart.read(w)
        var after = before
        after.settings = before.settings.setting("ema20", "period", to: 34) ?? before.settings
        let out = after.write(over: w, from: before)
        XCTAssertTrue(RawJSON.same(out["chart_study_settings"], ["ema20": ["source": "hl2", "period": 34], "odd": ["period": 3]] as [String: Any]))
        XCTAssertEqual(out["indicators"] as? String, "ema:34")
    }
}

final class ChartMathTests: XCTestCase {
    func testAverages() {
        let v: [Double] = [1, 2, 3, 4, 5]
        XCTAssertTrue(ChartMath.sma(v, 3)[1].isNaN)
        XCTAssertEqual(Array(ChartMath.sma(v, 3)[2...]), [2, 3, 4])
        XCTAssertEqual(Array(ChartMath.ema(v, 3)[2...]), [2, 3, 4])
        XCTAssertEqual(ChartMath.rsi(v, 2).last, 100)
        XCTAssertEqual(ChartMath.bollinger([1, 3], 2, 2).map { $0[1] }, [2, 4, 0])
        XCTAssertTrue(ChartMath.ema([1], 3)[0].isNaN)
    }

    func testRoundSteps() {
        XCTAssertEqual(ChartMath.niceStep(10, 5), 2)
        XCTAssertEqual(ChartMath.niceStep(11, 5), 2.5)
        XCTAssertEqual(ChartMath.priceTicks(low: 0.5, high: 4.2, lines: 4), [1, 2, 3, 4])
        XCTAssertEqual(ChartMath.niceTimeStep(1000, bar: 60), 1800)
        XCTAssertEqual(ChartMath.niceTimeStep(1, bar: 3600), 3600)
    }

    func testALivePriceMovesTheLastCandleOrStartsOne() {
        let bars = [CoreBar(time: 3600, open: 1, high: 2, low: 1, close: 1.5)]
        let moved = ChartMath.live(bars, price: 3, timeMs: 3_700_000, seconds: 3600)
        XCTAssertEqual(moved, [CoreBar(time: 3600, open: 1, high: 3, low: 1, close: 3)])
        let next = ChartMath.live(bars, price: 3, timeMs: 7_300_000, seconds: 3600)
        XCTAssertEqual(next.map(\.time), [3600, 7200])
        XCTAssertEqual(ChartMath.live(bars, price: 3, timeMs: 1_000, seconds: 3600), bars, "an old price changes nothing")
    }

    func testAScaleSetByHandSurvivesNewPrices() {
        let bars = (0..<50).map { CoreBar(time: Int64($0) * 60, open: 10, high: 11, low: 9, close: 10) }
        var v = ChartViewport(plot: CGSize(width: 300, height: 200))
        v.showLatest(bars.count)
        let auto = v.scale(bars)
        v = v.stretchedPrice(dy: 50, from: auto)
        let hand = v.scale(bars)
        XCTAssertGreaterThan(hand.upperBound - hand.lowerBound, auto.upperBound - auto.lowerBound)
        let spike = bars + [CoreBar(time: 3000, open: 10, high: 99, low: 9, close: 98)]
        XCTAssertEqual(v.grown(older: 0, newer: 1, countBefore: 50).scale(spike), hand)
    }

    func testPriceAndPlaceAgree() {
        let v = ChartViewport(plot: CGSize(width: 300, height: 200))
        XCTAssertEqual(v.price(atY: v.y(7, 0...10), 0...10), 7, accuracy: 1e-9)
        XCTAssertEqual(v.y(10, 0...10), 0)
    }

    func testZoomKeepsTheCandleUnderTheFinger() {
        var v = ChartViewport(plot: CGSize(width: 300, height: 200), barWidth: 6)
        v.showLatest(500)
        let was = v.index(atX: 120.5)
        XCTAssertEqual(v.zoomed(by: 2, at: 120.5, count: 500).index(atX: 120.5), was)
        XCTAssertEqual(v.zoomed(by: 1000, at: 0, count: 500).barWidth, 60)
    }

    func testOlderCandlesDoNotMoveTheView() {
        let v = ChartViewport(plot: CGSize(width: 300, height: 200), right: 40)
        let more = v.grown(older: 100, newer: 0, countBefore: 50)
        XCTAssertEqual(more.x(110), v.x(10))
    }

    func testOnlyAsManyChartsAsFit() {
        let phone = CGSize(width: 390, height: 560)
        XCTAssertTrue(ChartGrid.four.fits(phone))
        XCTAssertEqual(ChartGrid.four.fitted(CGSize(width: 300, height: 400)), .down)
        XCTAssertEqual(ChartGrid.four.fitted(CGSize(width: 300, height: 200)), .one)
        XCTAssertEqual(ChartGrid.allCases.map { $0.rows.reduce(0, +) }, ChartGrid.allCases.map(\.count))
    }
}

final class ChartSwitchTests: XCTestCase {
    func testASwitchGoesOffAndOnAgain() {
        var chart = LiveChart()
        chart.flip(.grid)
        XCTAssertFalse(chart.shows(.grid))
        chart.flip(.grid)
        XCTAssertTrue(chart.shows(.grid))
    }

    func testVolumeComesBackWhereItWas() {
        var chart = LiveChart()
        chart.volume = "left"
        chart.flipVolume()
        XCTAssertFalse(chart.volumeShown)
        chart.flipVolume()
        XCTAssertTrue(chart.volumeShown)
        XCTAssertEqual(chart.volume, "left")
        chart.volume = "off"
        XCTAssertFalse(chart.volumeShown)
        chart.flipVolume()
        XCTAssertEqual(chart.volume, "right")
        XCTAssertTrue(chart.volumeShown)
    }
}
