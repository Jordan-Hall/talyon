import Foundation

/// Past candles played back one at a time, with a practice trade that never
/// leaves the chart. Live prices and orders are off while it is on.
public struct ChartReplay: Equatable {
    public enum Speed: String, CaseIterable {
        case half = "0.5x", one = "1x", two = "2x"
        /// Milliseconds between candles.
        public var wait: Int { self == .half ? 850 : self == .one ? 450 : 220 }
    }
    public struct Trade: Equatable { public var buy: Bool, entry: Double }

    static let least = 10

    /// How many candles are shown.
    public private(set) var cursor: Int
    public private(set) var total: Int
    public var playing = false
    public var speed = Speed.one
    public private(set) var trade: Trade?
    /// What the closed practice trades made, in price.
    public private(set) var banked = 0.0
    public private(set) var closed = 0

    /// Nil when there are too few candles to play. Starts at three fifths of them.
    public init?(_ count: Int) {
        guard count > ChartReplay.least else { return nil }
        total = count
        cursor = min(count - 1, max(30, count * 3 / 5))
    }

    public var isAtEnd: Bool { cursor >= total }

    public mutating func step(_ n: Int) {
        cursor = min(max(cursor + n, ChartReplay.least), total)
        if isAtEnd { playing = false }
    }
    public mutating func go(to n: Int) { step(n - cursor) }

    /// Candles were added to the chart: older ones in front, newer ones at the end.
    public mutating func grew(older: Int, to count: Int) {
        cursor = min(cursor + older, count)
        total = count
    }

    public mutating func open(_ buy: Bool, at price: Double) {
        close(at: price)
        trade = Trade(buy: buy, entry: price)
    }
    public mutating func close(at price: Double) {
        guard trade != nil else { return }
        banked += open(at: price)
        closed += 1
        trade = nil
    }
    /// What the open practice trade makes at a price, in price.
    public func open(at price: Double) -> Double {
        trade.map { $0.buy ? price - $0.entry : $0.entry - price } ?? 0
    }

    public static let blocked = "Bar replay is on. Stop it to trade."
}

/// Undo and redo for the drawings on one market. It keeps what changed rather
/// than whole lists, so a drawing another device added meanwhile stays.
public struct DrawingHistory: Equatable {
    private struct Change: Equatable { var was: ChartMarking?, now: ChartMarking? }
    private var done: [[Change]] = []
    private var undone: [[Change]] = []
    static let most = 50

    public init() {}
    public var canUndo: Bool { !done.isEmpty }
    public var canRedo: Bool { !undone.isEmpty }

    public mutating func record(from was: [ChartMarking], to now: [ChartMarking]) {
        var step: [Change] = []
        for old in was {
            let new = now.first { $0.id == old.id }
            if new != old { step.append(Change(was: old, now: new)) }
        }
        for new in now where !was.contains(where: { $0.id == new.id }) { step.append(Change(was: nil, now: new)) }
        guard !step.isEmpty else { return }
        done = Array((done + [step]).suffix(DrawingHistory.most))
        undone = []
    }

    private static func put(_ step: [Change], _ list: [ChartMarking], back: Bool) -> [ChartMarking] {
        var out = list
        for change in step {
            let to = back ? change.was : change.now
            guard let id = (change.was ?? change.now)?.id else { continue }
            let at = out.firstIndex { $0.id == id }
            if let to { if let at { out[at] = to } else { out.append(to) } } else if let at { out.remove(at: at) }
        }
        return out
    }

    public mutating func undo(_ list: [ChartMarking]) -> [ChartMarking]? {
        guard let step = done.popLast() else { return nil }
        undone.append(step)
        return DrawingHistory.put(step, list, back: true)
    }
    public mutating func redo(_ list: [ChartMarking]) -> [ChartMarking]? {
        guard let step = undone.popLast() else { return nil }
        done.append(step)
        return DrawingHistory.put(step, list, back: false)
    }
}
