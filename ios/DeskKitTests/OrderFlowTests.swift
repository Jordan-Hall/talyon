import XCTest
@testable import DeskKit

final class OrderFlowTests: XCTestCase {
    private let meta = FlowMeta(sym: "BTCUSD", source: "Bitcoin order flow", pd: 2, qd: 8, lot: 1_000_000)

    private func frame(_ json: String) -> FlowFrame? {
        if case .frame(_, let f)? = FlowMessage.parse(Data("{\"type\":\"orderflow\",\"v\":1,\"sym\":\"BTCUSD\",\(json)}".utf8)) { return f }
        return nil
    }

    func testFramesAreRead() {
        XCTAssertEqual(frame("\"k\":\"heat\",\"t\":1000,\"d\":1000,\"tick\":100,\"p0\":500,\"q\":[0,3,9],\"bb\":600,\"ba\":700,\"bd\":4,\"ad\":5,\"lo\":1,\"hi\":9"),
                       .heat(FlowHeat(t: 1000, d: 1000, tick: 100, p0: 500, q: [0, 3, 9], bid: 600, ask: 700, bidDepth: 4, askDepth: 5, lo: 1, hi: 9)))
        XCTAssertEqual(frame("\"k\":\"tape\",\"p\":[[5,1,-1,700,3,2,2,600,700]]"), .tape([FlowPrint(ms: 5, venue: 1, bought: false, price: 700, lots: 3, fills: 2, levels: 2, low: 600, high: 700)]))
        XCTAssertEqual(frame("\"k\":\"status\",\"venues\":[{\"id\":0,\"state\":\"live\"},{\"id\":1,\"state\":\"stale\"}]"), .status([0: .live, 1: .stale]))
        XCTAssertEqual(frame("\"k\":\"backlog_end\""), .caughtUp)
        // A broken frame, a later kind and a later version are left alone.
        XCTAssertNil(frame("\"k\":\"heat\",\"t\":1000,\"d\":0,\"tick\":100,\"p0\":500,\"q\":[1]"))
        XCTAssertNil(frame("\"k\":\"heat\",\"t\":1000,\"d\":1000,\"tick\":100,\"p0\":500,\"q\":[-1]"))
        XCTAssertNil(frame("\"k\":\"later\""))
        XCTAssertNil(FlowMessage.parse(Data("{\"type\":\"orderflow\",\"v\":2,\"sym\":\"BTCUSD\",\"k\":\"backlog_end\"}".utf8)))
        XCTAssertEqual(FlowMessage.parse(Data("{\"type\":\"orderflow_refused\",\"sym\":\"X\",\"reason\":\"certify\"}".utf8)), .refused(.certify))
        XCTAssertEqual(FlowMessage.parse(Data("{\"type\":\"orderflow_refused\",\"sym\":\"X\",\"reason\":\"new\"}".utf8)), .refused(.other))
        XCTAssertEqual(FlowMessage.parse(Data("{\"type\":\"reauth\"}".utf8)), .reauth)
        XCTAssertEqual(FlowRefusal.notRunning.retryAfter, 30)
        XCTAssertNil(FlowRefusal.off.retryAfter)
    }

    func testStoreKeepsOrderWithoutDoubles() {
        var s = FlowStore(limits: FlowStore.Limits(cells: 1000, bars: 3, marks: 2, prints: 8))
        s.push(.heat(FlowHeat(t: 2, d: 1, tick: 1, p0: 1, q: [7])))
        s.push(.heat(FlowHeat(t: 1, d: 1, tick: 1, p0: 1, q: [1])))
        s.merge([.heat(FlowHeat(t: 2, d: 1, tick: 1, p0: 1, q: [5])), .heat(FlowHeat(t: 3, d: 1, tick: 1, p0: 1, q: [2]))])
        XCTAssertEqual(s.heat.map(\.t), [1, 2, 3])
        XCTAssertEqual(s.heat[1].q, [7], "what came live wins over history")
        s.push(.bar(FlowBar(t: 60, d: 60, tick: 1, cells: [FlowCell(1, 5, 0)])))
        s.push(.bar(FlowBar(t: 60, d: 60, tick: 1, final: false, cells: [])))
        XCTAssertEqual(s.bars.first?.buy, 5, "a finished bar is kept")
        for t in 2...5 { s.push(.bar(FlowBar(t: Int64(t) * 60, d: 60, tick: 1, cells: []))) }
        XCTAssertEqual(s.bars.map(\.t), [180, 240, 300])
        let m = FlowMark(kind: .sweep, t: 5, price: 1, lots: 1)
        s.push(.mark(m)); s.push(.mark(m))
        XCTAssertEqual(s.marks.count, 1)
        let p = FlowPrint(ms: 5, venue: 0, bought: true, price: 1, lots: 1)
        s.push(.tape([p]))
        s.merge([.tape([p, FlowPrint(ms: 4, venue: 0, bought: true, price: 1, lots: 1)])])
        XCTAssertEqual(s.prints.map(\.ms), [4, 5])
        s.push(.heat(FlowHeat(t: 9, d: 1, tick: 1, p0: 1, q: [Int32](repeating: 1, count: 998))))
        XCTAssertLessThan(s.heat.count, 4, "the oldest goes when it is full")
        s.reset()
        XCTAssertTrue(s.heat.isEmpty && s.bars.isEmpty && s.marks.isEmpty)
    }

    func testFootprintMarksDiagonalsAndStacks() {
        // Buying at each price is 3 times the selling one below.
        let bar = FlowBar(t: 0, d: 60_000, tick: 10, cells: [FlowCell(100, 9, 2), FlowCell(110, 6, 1), FlowCell(120, 3, 0), FlowCell(140, 0, 4)])
        let f = Footprint(bar, ratio: 300, stack: 3)
        XCTAssertEqual(f.marks, [1, 1, 1, -1])
        XCTAssertEqual(f.stacks, [Footprint.Stack(bought: true, low: 100, high: 120, levels: 3)])
        XCTAssertEqual(f.busiest, 100)
        XCTAssertEqual(Footprint(bar, ratio: 400, stack: 3).marks[1], 0)
        // Outweighing both ways is neither.
        XCTAssertEqual(Footprint(FlowBar(t: 0, d: 1, tick: 1, cells: [FlowCell(5, 9, 9)]), ratio: 300, stack: 1).marks, [0])
    }

    func testMergeAndProfile() {
        let a = FlowBar(t: 60_000, d: 60_000, tick: 10, open: 100, high: 119, low: 95, close: 110, running: 4, trades: 2, cells: [FlowCell(100, 5, 1), FlowCell(110, 1, 1)])
        let b = FlowBar(t: 120_000, d: 60_000, tick: 10, open: 110, high: 130, low: 105, close: 121, running: 9, trades: 3, final: false, cells: [FlowCell(110, 6, 1), FlowCell(120, 0, 3)])
        let merged = FlowSums.merge([a, b, FlowBar(t: 300_000, d: 60_000, tick: 10, cells: [])], lasting: 300_000, tick: 10)
        XCTAssertEqual(merged, [FlowBar(t: 0, d: 300_000, tick: 10, open: 100, high: 130, low: 95, close: 121, running: 9, trades: 5, final: false,
                                        cells: [FlowCell(100, 5, 1), FlowCell(110, 7, 2), FlowCell(120, 0, 3)])])
        XCTAssertEqual(FlowSums.floor(-5, 10), -10)
        let p = FlowProfile([a, b], tick: 10)
        XCTAssertEqual(p.total, 18)
        XCTAssertEqual(p.busiest, 110)
        // 9 at the middle, then the two sides tie on rows above and below: 13 is needed.
        XCTAssertEqual(p.valueLow, 100)
        XCTAssertEqual(p.valueHigh, 110)
        XCTAssertEqual(p.building.map(\.price), [100, 110])
        XCTAssertNil(FlowProfile([], tick: 10).busiest)
        XCTAssertEqual(FlowProfile([FlowBar(t: 0, d: 1, tick: 1, cells: [FlowCell(2, 1, 0), FlowCell(1, 1, 0)].sorted { $0.price < $1.price })], tick: 1).busiest, 1, "the lowest on a tie")
    }

    func testAlignment() {
        var a = FlowAligner()
        XCTAssertFalse(a.add(at: 0, chart: 100, flow: 200), "another market")
        for i in 0..<5 { XCTAssertTrue(a.add(at: Double(i), chart: 101, flow: 100)) }
        XCTAssertFalse(a.add(at: 4.5, chart: 101, flow: 100), "once a second")
        XCTAssertTrue(a.ready(5))
        XCTAssertEqual(a.offset(5) ?? 0, 1, accuracy: 1e-9)
        XCTAssertFalse(a.ready(120))
        XCTAssertNil(a.offset(120))
        XCTAssertEqual(FlowWords.aligned("Bitcoin order flow", -12.4, decimals: 2), "Aligned to your chart: \u{2212}$12.40")
        XCTAssertEqual(FlowWords.aligned("CME euro futures order flow", 0.00215, decimals: 5), "CME euro futures order flow, aligned to your chart by +0.00215")
    }

    func testLadderDrawsOnlyWaitingOrders() {
        func price(_ p: Int, _ buy: Bool) -> Result<Double, ConnectionProblem> { FlowLadder.price(p, buy: buy, meta, offset: -12.4, step: 0.5, digits: 2, bid: 100, ask: 101) }
        XCTAssertEqual(try? price(11_000, true).get(), 97.5)
        XCTAssertEqual(try? price(11_500, false).get(), 102.5)
        XCTAssertThrowsError(try price(11_400, true).get(), "a buy limit must be under the ask")
        XCTAssertThrowsError(try price(11_200, false).get())
        XCTAssertThrowsError(try price(100, true).get(), "below nothing")
        var g = FlowGate(connected: true, aligned: true, quoteAge: 2, venuesLive: true, replaying: false)
        XCTAssertNil(g.reason)
        g.quoteAge = 11; XCTAssertNotNil(g.reason)
        g.quoteAge = nil; XCTAssertNotNil(g.reason)
        g.quoteAge = 1; g.replaying = true; XCTAssertNotNil(g.reason)
        XCTAssertEqual(FlowLadder.market("BTCUSD", ["XAUUSD", "BTCUSD.r"]), "BTCUSD.r")
        XCTAssertEqual(FlowLadder.market("GCZ6", ["XAUUSDm"]), "XAUUSDm")
        XCTAssertNil(FlowLadder.market("US30", ["US300"]))
    }

    func testWordsAndSettings() {
        XCTAssertEqual(FlowWords.unit("BTCUSD"), "BTC")
        XCTAssertEqual(FlowWords.unit("GCZ6"), "contracts")
        XCTAssertEqual(FlowWords.unit("XAUUSD"), "lots")
        XCTAssertEqual(FlowWords.size(250, meta), "2.5")
        XCTAssertEqual(FlowWords.signed(-40, meta), "\u{2212}0.4")
        XCTAssertEqual(meta.lots(0.001), 1)
        XCTAssertEqual(FlowWords.decimals(tick: 100, pd: 2), 0)
        XCTAssertEqual(FlowWords.price(84830, 2), "84,830.00")
        XCTAssertEqual(FlowSettings.read(nil), FlowSettings())
        var s = FlowSettings()
        s.venues = [7]; s.fixedLo = 9; s.fixedHi = 3; s.barMinutes = 15
        let back = FlowSettings.read(try? JSONEncoder().encode(s))
        XCTAssertEqual(back.venues, [0, 1, 2])
        XCTAssertLessThan(back.fixedLo, back.fixedHi)
        XCTAssertEqual(back.barMinutes, 15)
        s.tapeMin = 0.05; s.tapeSide = .buy; s.tapeVenue = -1
        let prints = [FlowPrint(ms: 1, venue: 0, bought: true, price: 1, lots: 9), FlowPrint(ms: 2, venue: 0, bought: false, price: 1, lots: 9), FlowPrint(ms: 3, venue: 0, bought: true, price: 1, lots: 1)]
        XCTAssertEqual(s.tape(prints, meta).map(\.ms), [1])
    }

    func testHeatPicture() {
        var w = FlowWindow()
        w.size = CGSize(width: 10, height: 10); w.span = 1000; w.end = 1000; w.tall = 0.1
        let heat = [FlowHeat(t: 500, d: 500, tick: 100, p0: 10_000, q: [100], lo: 1, hi: 100)]
        let dots = FlowHeatScale.picture(heat, meta, FlowSettings(), w, newest: 1000, centre: 100, offset: 0)
        XCTAssertEqual(dots.count, 100)
        // One unit of price, just above the middle, in the later half.
        XCTAssertNotEqual(dots[4 * 10 + 7], 0)
        XCTAssertEqual(dots[4 * 10 + 2], 0)
        XCTAssertEqual(dots[9 * 10 + 7], 0)
        w.move(CGSize(width: 5, height: 0), from: w, newest: 1000, centre: 100)
        XCTAssertEqual(w.end, 500)
        XCTAssertNil(w.middle)
        w.move(CGSize(width: -50, height: 0), from: w, newest: 1000, centre: 100)
        XCTAssertNil(w.end, "back at the newest it follows again")
    }

    func testReplay() {
        let frames: [FlowFrame] = [.trades(FlowTrades(t: 3000, d: 100, tick: 1, cells: [])), .trades(FlowTrades(t: 1000, d: 100, tick: 1, cells: []))]
        var r = FlowReplay(frames, meta, from: 1000, to: 5000)
        XCTAssertEqual(r.store.trades.map(\.t), [1000])
        r.step(500)
        XCTAssertEqual(r.at, 1000, "not playing")
        r.speed = 2; r.play(); r.step(1000)
        XCTAssertEqual(r.store.trades.map(\.t), [1000, 3000])
        r.step(9000)
        XCTAssertEqual(r.at, 5000, "a long pause counts as a second")
        XCTAssertFalse(r.playing)
        r.play()
        XCTAssertEqual(r.at, 1000)
        XCTAssertEqual(r.store.trades.count, 1)
    }

    func testSwitches() throws {
        let s = try BrandSwitches.parse(Data("{\"tenant\":{\"switches\":{\"orderflow\":true,\"journal\":false,\"live_calls\":1}}}".utf8))
        XCTAssertEqual(s.on, ["orderflow"])
        XCTAssertEqual(HubClient.flowStreamPath("BTCUSD", venues: [0, 2]), "/v1/stream/sse?orderflow=BTCUSD&venues=0,2&kinds=heat,trades,bar,dom,tape,mark,status&back_s=3600")
    }
}
