import Foundation

// "Mark the chart" and "Play the trade": recorded candles, and the marking of
// what was done with them (web/src/training/drill-grader.ts). Practice only.

public struct TrainingDrill: Equatable, Identifiable {
    public enum Mode: Equatable { case mark(price: Double, within: Double), replay }
    public var id, title, prompt: String
    public var mode: Mode
    /// Candles shown at the start.
    public var shown: Int
    public var bars: [CoreBar]

    public static let all: [TrainingDrill] = [
        TrainingDrill(id: "mark:xau-bos-hl", title: "Mark the chart: where the trend broke",
                      prompt: "Real gold candles, 1 hour each, 24 to 28 July 2026. Press the last higher low, the level whose break ended the uptrend.",
                      mode: .mark(price: DrillCandles.higherLow, within: 3.5), shown: 36, bars: DrillCandles.goldH1),
        TrainingDrill(id: "replay:graduation-challenge", title: "Play the trade: London session",
                      prompt: "Real gold candles, 15 minutes each, 14 July 2026. Step forward and take at least one practice trade. To pass, each needs a stop, a target at least 1.5 times as far, and 1% risk or less.",
                      mode: .replay, shown: 14, bars: DrillCandles.goldM15),
    ]
}

public struct DrillGrade: Equatable {
    public var passed: Bool
    public var score: Double
    public var words: String
    /// The most risked on one trade, in percent.
    public var mostRisk: Double

    public init(passed: Bool, score: Double, words: String, mostRisk: Double = 0) {
        self.passed = passed; self.score = score; self.words = words; self.mostRisk = mostRisk
    }

    public static func mark(_ price: Double, target: Double, within: Double) -> DrillGrade {
        guard price.isFinite, price > 0 else { return DrillGrade(passed: false, score: 0, words: "Mark a price on the chart first.") }
        let off = abs(price - target)
        func p(_ v: Double) -> String { Format.price(v, digits: 2) }
        if off <= within {
            return DrillGrade(passed: true, score: min(100, max(80, (100 - off / within * 20).rounded())), words: "That is it. \(p(price)) is within \(p(off)) of the last higher low, \(p(target)).")
        }
        return DrillGrade(passed: false, score: max(0, (70 - (off - within) * 4).rounded()),
                          words: "\(p(off)) away. Look for the low between the highest high, \(p(DrillCandles.higherHigh)), and the lower high, \(p(DrillCandles.lowerHigh)), near \(p(target)).")
    }
}

public struct DrillTrade: Equatable, Identifiable {
    public var id = UUID()
    public var buy: Bool
    public var openBar: Int
    public var entry, stop, target, risk: Double
    /// How far the first stop was: moving the stop does not change what was risked.
    public var firstRisk: Double
    public var closeBar: Int?
    /// What it made, in units of what it risked.
    public var result: Double?
    public var why = ""
    public var best = 0.0, worst = 0.0

    public init(buy: Bool, openBar: Int, entry: Double, stopAway: Double, targetAway: Double, risk: Double) {
        self.buy = buy; self.openBar = openBar; self.entry = entry; self.risk = risk; firstRisk = stopAway
        stop = buy ? entry - stopAway : entry + stopAway
        target = buy ? entry + targetAway : entry - targetAway
    }
    public var isOpen: Bool { closeBar == nil }
    public var atEntry: Bool { stop == entry }
    /// How far the target is for each unit of risk.
    public var reward: Double { firstRisk > 0 ? abs(target - entry) / firstRisk : 0 }

    private func made(_ price: Double) -> Double { firstRisk > 0 ? ((buy ? price - entry : entry - price) / firstRisk * 100).rounded() / 100 : 0 }

    /// One more candle. When it touches both, the stop counts.
    public mutating func step(_ bar: CoreBar, at index: Int) {
        guard isOpen else { return }
        best = max(best, made(buy ? bar.high : bar.low)); worst = max(worst, -made(buy ? bar.low : bar.high))
        if buy ? bar.low <= stop : bar.high >= stop { end(at: stop, index, atEntry ? "closed at breakeven" : "stop hit") }
        else if buy ? bar.high >= target : bar.low <= target { end(at: target, index, "target hit") }
    }
    public mutating func end(at price: Double, _ index: Int, _ why: String) {
        guard isOpen else { return }
        closeBar = index; result = made(price); self.why = why
    }
    public mutating func toBreakeven() { stop = entry }
}

/// A run through the replay: the candles shown and the practice trades taken.
public struct DrillRun: Equatable {
    public var drill: TrainingDrill
    public private(set) var shown: Int
    public private(set) var trades: [DrillTrade] = []

    public init(_ drill: TrainingDrill) { self.drill = drill; shown = min(drill.shown, drill.bars.count) }

    public var bars: [CoreBar] { Array(drill.bars.prefix(shown)) }
    public var isAtEnd: Bool { shown >= drill.bars.count }
    public var now: Double { shown > 0 ? drill.bars[shown - 1].close : 0 }
    public var open: DrillTrade? { trades.first(where: \.isOpen) }

    public mutating func step(_ n: Int) {
        for _ in 0..<n where !isAtEnd {
            for i in trades.indices { trades[i].step(drill.bars[shown], at: shown) }
            shown += 1
        }
    }
    public mutating func order(buy: Bool, stopAway: Double, targetAway: Double, risk: Double) {
        guard open == nil, !isAtEnd, stopAway > 0, targetAway > 0, now > 0 else { return }
        trades.append(DrillTrade(buy: buy, openBar: shown - 1, entry: now, stopAway: stopAway, targetAway: targetAway, risk: risk))
    }
    public mutating func toBreakeven() { if let i = trades.firstIndex(where: \.isOpen) { trades[i].toBreakeven() } }
    public mutating func close(_ why: String = "closed by you") { if let i = trades.firstIndex(where: \.isOpen) { trades[i].end(at: now, shown - 1, why) } }

    /// Closes what is open and marks the session.
    public mutating func grade() -> DrillGrade {
        close("closed at the end")
        return DrillRun.grade(trades)
    }

    public static func grade(_ trades: [DrillTrade]) -> DrillGrade {
        guard !trades.isEmpty else { return DrillGrade(passed: false, score: 0, words: "Take at least one practice trade first.") }
        let most = trades.map(\.risk).max() ?? 0, total = trades.reduce(0) { $0 + ($1.result ?? 0) }
        let planned = trades.allSatisfy { $0.reward >= 1.45 }
        let score = 40.0 + (most <= 1 ? 30 : 0) + (planned ? 20 : 0) + (total > 0 ? 10 : total >= -1 ? 5 : 0)
        let passed = most <= 1 && planned && total >= -1
        var words = "\(trades.count) \(trades.count == 1 ? "trade" : "trades"), \(Format.signed(total, digits: 2)) times the risk, at most \(Format.volume(most))% on one."
        if !passed {
            if most > 1 { words += " Keep the risk at 1% or less." }
            if !planned { words += " Put each target at least 1.5 times as far as the stop." }
            if total < -1 { words += " The losses came to more than one full risk." }
        }
        return DrillGrade(passed: passed, score: score, words: words, mostRisk: most)
    }
}

public struct PineExercise: Equatable, Identifiable {
    public var id, title, goal, source: String

    /// The drill the course marks as done once a script has run.
    public static let drill = "pine:strategy-lab"
    public static let all: [PineExercise] = [
        PineExercise(id: "pine:ema-overlay", title: "Two averages on the candles",
                     goal: "Run a 9 and 21 average over the gold candles, and see where they cross.",
                     source: """
                     //@version=6
                     indicator("Training EMA 9/21", overlay=true)
                     fast = ta.ema(close, 9)
                     slow = ta.ema(close, 21)
                     plot(fast, "Fast EMA", color=color.blue, linewidth=2)
                     plot(slow, "Slow EMA", color=color.orange, linewidth=2)
                     """),
        PineExercise(id: "pine:rsi-oscillator", title: "RSI under the candles",
                     goal: "Run an RSI in a pane of its own, with lines at 70 and 30.",
                     source: """
                     //@version=6
                     indicator("Training RSI 14", overlay=false)
                     r = ta.rsi(close, 14)
                     plot(r, "RSI 14", color=color.purple, linewidth=2)
                     hline(70, "Overbought", color=color.red)
                     hline(30, "Oversold", color=color.green)
                     """),
    ]
}
