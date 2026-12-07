import Foundation

/// The broker's limits for changing one symbol's trades.
public struct TradeLimits: Equatable {
    public var tick: Double
    public var minimum: Double
    public var step: Double
    public var maximum: Double
    /// The closest a stop may sit to price, in price.
    public var stopsDistance: Double
    /// Inside this distance of price the broker refuses changes, in price.
    public var freezeDistance: Double

    public init(tick: Double, minimum: Double, step: Double, maximum: Double, stopsDistance: Double = 0, freezeDistance: Double = 0) {
        self.tick = tick
        self.minimum = minimum
        self.step = step
        self.maximum = maximum
        self.stopsDistance = stopsDistance
        self.freezeDistance = freezeDistance
    }
}

extension CoreSpec {
    public var tradeLimits: TradeLimits {
        TradeLimits(tick: tickSize, minimum: volumeMin, step: volumeStep, maximum: volumeMax,
                    stopsDistance: Double(max(stopsLevelPoints, 0)) * point,
                    freezeDistance: Double(max(freezeLevelPoints, 0)) * point)
    }
}

/// Why a proposed change cannot be sent, in the owner's words.
public struct TradeProblem: Error, LocalizedError, Equatable {
    public var message: String
    public init(_ message: String) { self.message = message }
    public var errorDescription: String? { message }
}

/// The checks behind the trade sheet, a port of the Android TradeMath: what
/// a typed price or volume means, whether it sits on the broker's grid, how a
/// partial close splits, and where breakeven is.
public enum TradeMath {
    public struct Split: Equatable {
        public var close: Double
        public var remaining: Double
        public var actualPercent: Double
    }

    public struct Breakeven: Equatable {
        public var price: Double
        public var available: Bool
        public var explanation: String
    }

    public static func valid(_ l: TradeLimits) -> Bool {
        [l.tick, l.minimum, l.step, l.maximum].allSatisfy { $0.isFinite && $0 > 0 } && l.maximum >= l.minimum
            && [l.stopsDistance, l.freezeDistance].allSatisfy { $0.isFinite && $0 >= 0 }
    }

    /// The value as the nearest 8-place decimal, so arithmetic on lots and
    /// prices does not leave binary noise (0.04 − 0.02 is 0.02, not 0.019999…).
    public static func tidy(_ value: Double) -> Double { (value * 1e8).rounded() / 1e8 }

    /// "0.02", "2354.1": no trailing zeros.
    public static func format(_ value: Double) -> String { Format.volume(value) }

    /// A typed number: digits with one optional point or comma. Blank is not zero.
    public static func parse(_ text: String, allowZero: Bool = false) throws -> Double {
        let raw = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let parts = raw.split(separator: ".", omittingEmptySubsequences: false).flatMap {
            $0.split(separator: ",", omittingEmptySubsequences: false)
        }
        let digitsOnly = parts.allSatisfy { part in !part.isEmpty && part.allSatisfy { $0.isASCII && $0.isNumber } }
        guard !raw.isEmpty, parts.count <= 2, digitsOnly else { throw TradeProblem("Enter a number, such as 2350.50") }
        guard let value = Double(raw.replacingOccurrences(of: ",", with: ".")), value.isFinite,
              allowZero ? value >= 0 : value > 0 else { throw TradeProblem("Enter a number above zero") }
        return value
    }

    public static func onGrid(_ value: Double, _ step: Double) -> Bool {
        guard value.isFinite, step.isFinite, step > 0 else { return false }
        let units = value / step
        return units.isFinite && abs(units - units.rounded()) < 1e-7
    }

    /// A typed price on the broker's tick grid.
    public static func price(_ text: String, tick: Double) throws -> Double {
        let value = try parse(text)
        guard onGrid(value, tick) else { throw TradeProblem("Use steps of \(format(tick)) for this market") }
        return value
    }

    /// Closing `requested` of `volume` lots: both parts must meet the broker's minimum and step.
    public static func split(_ volume: Double, _ requested: Double, _ limits: TradeLimits) throws -> Split {
        guard valid(limits), volume.isFinite, volume > 0, requested.isFinite else {
            throw TradeProblem("The broker's lot sizes have not loaded yet")
        }
        let remaining = tidy(volume - requested)
        guard requested >= limits.minimum - 1e-9, requested <= limits.maximum + 1e-9 else {
            throw TradeProblem("Close at least \(format(limits.minimum)) lots")
        }
        guard remaining >= limits.minimum - 1e-9 else {
            throw TradeProblem("Leave at least \(format(limits.minimum)) lots; to close all of it, use Close")
        }
        guard onGrid(requested, limits.step), onGrid(remaining, limits.step) else {
            throw TradeProblem("Both parts must be in steps of \(format(limits.step)) lots")
        }
        return Split(close: requested, remaining: remaining, actualPercent: requested / volume * 100)
    }

    /// `percent` of the position, rounded down to the broker's step, or nil
    /// when that cannot be split.
    public static func fraction(_ volume: Double, _ percent: Int, _ limits: TradeLimits) -> Split? {
        guard valid(limits), volume.isFinite, volume > 0, (1...99).contains(percent) else { return nil }
        let steps = (volume * Double(percent) / 100 / limits.step + 1e-9).rounded(.down)
        return try? split(volume, tidy(steps * limits.step), limits)
    }

    /// Where the stop goes to sit at entry, and whether the broker would take it now.
    public static func breakeven(buy: Bool, entry: Double, currentStop: Double, bid: Double, ask: Double, limits: TradeLimits) -> Breakeven {
        guard valid(limits), entry.isFinite, entry > 0, currentStop.isFinite else {
            return Breakeven(price: 0, available: false, explanation: "The broker's price limits have not loaded yet")
        }
        // On the tick grid, rounding away from the loss; a quotient a hair off
        // a whole number of ticks is that number (as the engine does).
        let units = entry / limits.tick
        let nearest = units.rounded()
        let steps = abs(units - nearest) < 1e-7 ? nearest : (buy ? units.rounded(.up) : units.rounded(.down))
        let price = tidy(steps * limits.tick)
        let sign: Double = buy ? 1 : -1
        if currentStop > 0 && (price - currentStop) * sign <= 0 {
            return Breakeven(price: price, available: false, explanation: "The stop is already at or beyond entry")
        }
        guard bid.isFinite, ask.isFinite, bid > 0, ask >= bid else {
            return Breakeven(price: price, available: false, explanation: "Waiting for a live price")
        }
        let exit = buy ? bid : ask
        let gap = (exit - price) * sign
        if gap <= 0 || gap + 1e-9 < limits.stopsDistance || (limits.freezeDistance > 0 && gap <= limits.freezeDistance + 1e-9) {
            return Breakeven(price: price, available: false, explanation: "Price must move past entry by the broker's stop distance first")
        }
        if limits.freezeDistance > 0 && currentStop > 0 && abs(exit - currentStop) <= limits.freezeDistance + 1e-9 {
            return Breakeven(price: price, available: false, explanation: "The stop is inside the broker's freeze distance")
        }
        return Breakeven(price: price, available: true, explanation: "The stop moves to entry. Fees, financing and slippage are not covered.")
    }

    /// Whether a quote stamped `quoteTimeMs` is live at `nowMs`.
    public static func fresh(nowMs: Int64, quoteTimeMs: Int64, maximumAgeMs: Int64) -> Bool {
        guard quoteTimeMs > 0, maximumAgeMs > 0 else { return false }
        let difference = nowMs.subtractingReportingOverflow(quoteTimeMs)
        guard !difference.overflow else { return false }
        return difference.partialValue >= -5000 && difference.partialValue <= maximumAgeMs
    }
}
