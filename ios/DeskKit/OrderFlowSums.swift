import Foundation

// The sums behind the footprint and the volume profile. The same rules, ties
// included, as crates/talyon-orderflow (footprint.rs and profile.rs), which
// the web runs: whole numbers throughout, so the answers match exactly.

public enum FlowSums {
    /// The multiple of `tick` at or below a price.
    public static func floor(_ price: Int, _ tick: Int) -> Int {
        let step = max(1, tick), rest = price % step
        return price - (rest < 0 ? rest + step : rest)
    }

    private static func joined(_ bars: ArraySlice<FlowBar>, _ tick: Int) -> [FlowCell] {
        var rows: [Int: (buy: Int, sell: Int)] = [:]
        for cell in bars.lazy.flatMap(\.cells) {
            let price = floor(cell.price, tick), old = rows[price] ?? (0, 0)
            rows[price] = (old.buy + cell.buy, old.sell + cell.sell)
        }
        return rows.map { FlowCell($0.key, $0.value.buy, $0.value.sell) }.sorted { $0.price < $1.price }
    }

    /// Bars in time order put together into longer ones.
    public static func merge(_ bars: [FlowBar], lasting: Int64, tick: Int) -> [FlowBar] {
        guard lasting > 0, tick > 0 else { return [] }
        func start(_ b: FlowBar) -> Int64 { Int64(floor(Int(b.t), Int(lasting))) }
        var out: [FlowBar] = [], i = 0
        while i < bars.count {
            let from = start(bars[i])
            var j = i
            while j < bars.count, start(bars[j]) == from { j += 1 }
            let group = bars[i..<j]
            i = j
            // Nothing traded in the whole of it: no bar.
            guard let open = group.first(where: { $0.open != nil })?.open, let close = group.last(where: { $0.close != nil })?.close else { continue }
            out.append(FlowBar(t: from, d: lasting, tick: tick, open: open, high: group.compactMap(\.high).max(), low: group.compactMap(\.low).min(), close: close,
                               buy: group.reduce(0) { $0 + $1.buy }, sell: group.reduce(0) { $0 + $1.sell }, running: group.last?.running ?? 0,
                               trades: group.reduce(0) { $0 + $1.trades }, final: group.allSatisfy(\.final), cells: joined(group, tick)))
        }
        return out
    }
}

/// A bar's prices with buying set against selling one price below, and the reverse.
public struct Footprint: Equatable {
    public struct Stack: Equatable {
        public var bought: Bool
        public var low: Int
        public var high: Int
        public var levels: Int
    }
    /// 1 buying outweighs, -1 selling does, 0 neither; one for each of the bar's cells.
    public var marks: [Int]
    public var stacks: [Stack]
    /// The price with the most traded, the lowest one on a tie.
    public var busiest: Int?

    /// `ratio` in percent: 300 is three to one.
    public init(_ bar: FlowBar, ratio: Int, stack: Int) {
        let tick = max(1, bar.tick), ratio = min(10_000, max(100, ratio)), least = min(50, max(1, stack)), cells = bar.cells
        func at(_ i: Int, _ price: Int) -> FlowCell? { cells.indices.contains(i) && cells[i].price == price ? cells[i] : nil }
        func outweighs(_ a: Int, _ b: Int) -> Bool { a > 0 && a > b && Double(a) * 100 >= Double(b) * Double(ratio) }
        var marks: [Int] = [], busiest: Int?, most = 0
        for (i, c) in cells.enumerated() {
            let up = outweighs(c.buy, at(i - 1, c.price - tick)?.sell ?? 0), down = outweighs(c.sell, at(i + 1, c.price + tick)?.buy ?? 0)
            marks.append(up == down ? 0 : up ? 1 : -1)
            if c.volume > most { most = c.volume; busiest = c.price }
        }
        var stacks: [Stack] = [], i = 0
        while i < cells.count {
            guard marks[i] != 0 else { i += 1; continue }
            var j = i
            while j + 1 < cells.count, marks[j + 1] == marks[i], cells[j + 1].price == cells[j].price + tick { j += 1 }
            if j - i + 1 >= least { stacks.append(Stack(bought: marks[i] > 0, low: cells[i].price, high: cells[j].price, levels: j - i + 1)) }
            i = j + 1
        }
        self.marks = marks; self.stacks = stacks; self.busiest = busiest
    }
}

/// How much traded at each price over a range of bars.
public struct FlowProfile: Equatable {
    public var tick: Int
    /// Lowest price first.
    public var rows: [FlowCell]
    public var total: Int
    public var busiest: Int?
    /// The prices around the busiest one that hold 70% of it.
    public var valueLow: Int?
    public var valueHigh: Int?
    /// The busiest price as it was after each bar.
    public var building: [(t: Int64, price: Int)]

    public init(_ bars: [FlowBar], tick: Int, area: Int = 70) {
        let tick = max(1, tick)
        self.tick = tick
        var sums: [Int: (buy: Int, sell: Int)] = [:], best: (volume: Int, price: Int)?
        building = []
        for bar in bars {
            for cell in bar.cells {
                let price = FlowSums.floor(cell.price, tick), old = sums[price] ?? (0, 0)
                let now = (buy: old.buy + cell.buy, sell: old.sell + cell.sell), volume = now.buy + now.sell
                sums[price] = now
                if let b = best, b.volume > volume || (b.volume == volume && b.price < price) { continue }
                best = (volume, price)
            }
            if let best { building.append((bar.t + bar.d, best.price)) }
        }
        rows = sums.map { FlowCell($0.key, $0.value.buy, $0.value.sell) }.sorted { $0.price < $1.price }
        total = rows.reduce(0) { $0 + $1.volume }
        guard total > 0 else { return }
        var top = 0
        for i in rows.indices where rows[i].volume > rows[top].volume { top = i }
        let target = (total * min(100, max(0, area)) + 99) / 100
        var lo = top, hi = top, held = rows[top].volume
        while held < target, lo > 0 || hi + 1 < rows.count {
            let above = rows[(hi + 1)...].prefix(2), below = rows[..<lo].suffix(2)
            func sum(_ part: ArraySlice<FlowCell>) -> Int { part.reduce(0) { $0 + $1.volume } }
            // Towards the busier two; upwards when they are the same.
            if !above.isEmpty, sum(above) >= sum(below) || lo == 0 { hi += above.count; held += sum(above) }
            else { lo -= below.count; held += sum(below) }
        }
        busiest = rows[top].price
        valueLow = rows[lo].price
        valueHigh = rows[hi].price
    }

    public static func == (a: FlowProfile, b: FlowProfile) -> Bool {
        a.tick == b.tick && a.rows == b.rows && a.busiest == b.busiest && a.valueLow == b.valueLow && a.valueHigh == b.valueHigh
            && a.building.count == b.building.count && zip(a.building, b.building).allSatisfy { $0.t == $1.t && $0.price == $1.price }
    }
}
