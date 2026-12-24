import Foundation

public struct PendingEntryPlan {
    public let symbol: String
    public let orderType: String
    public let volume: Double
    public let entry: Double
    public let stopLimit: Double
    public let stopLoss: Double
    public let takeProfit: Double
    public let expiry: Int64
    public let side: String
    public let fill: Double
    public let riskCash: Double

    public init(symbol: String, orderType: String, volume: Double, entry: Double, stopLimit: Double,
                stopLoss: Double, takeProfit: Double, expiry: Int64, spec: CoreSpec, bid: Double, ask: Double, now: Int64) throws {
        guard ["buy_limit", "sell_limit", "buy_stop", "sell_stop", "buy_stop_limit", "sell_stop_limit"].contains(orderType),
              !symbol.isEmpty, bid.isFinite, ask.isFinite, bid > 0, ask >= bid,
              spec.point.isFinite, spec.point > 0, spec.tickSize.isFinite, spec.tickSize > 0,
              spec.tickValue.isFinite, spec.tickValue > 0, spec.volumeStep.isFinite, spec.volumeStep > 0,
              spec.volumeMin.isFinite, spec.volumeMax.isFinite, spec.volumeMin > 0, spec.volumeMax >= spec.volumeMin,
              volume.isFinite, volume >= spec.volumeMin, volume <= spec.volumeMax,
              abs((volume - spec.volumeMin) / spec.volumeStep - ((volume - spec.volumeMin) / spec.volumeStep).rounded()) < 0.000001,
              entry.isFinite, entry > 0, stopLimit.isFinite, stopLimit >= 0,
              stopLoss.isFinite, stopLoss >= 0, takeProfit.isFinite, takeProfit >= 0,
              spec.stopsLevelPoints >= 0, expiry == 0 || (expiry > now && expiry <= 4102444800) else {
            throw PendingEntryProblem("Choose valid pending-order prices, expiry and broker lot limits.")
        }
        for price in [entry, stopLimit, stopLoss, takeProfit] where price > 0 { _ = try TradeMath.price(String(price), tick: spec.tickSize) }
        let buy = orderType.hasPrefix("buy_")
        let limited = orderType.hasSuffix("stop_limit")
        guard limited ? stopLimit > 0 && (buy ? stopLimit <= entry : stopLimit >= entry) : stopLimit == 0 else {
            throw PendingEntryProblem("A stop-limit needs its limit on the correct side of the trigger. Other order types keep the stop-limit at zero.")
        }
        let minimum = Double(spec.stopsLevelPoints) * spec.point
        let market = buy ? ask : bid
        let sign = buy ? 1.0 : -1.0
        let gap = orderType == "buy_limit" || orderType == "sell_limit" ? (market - entry) * sign : (entry - market) * sign
        let fill = limited ? stopLimit : entry
        guard gap > 0, gap + 1e-9 >= minimum else {
            throw PendingEntryProblem("The trigger is on the wrong side or inside the broker's minimum distance.")
        }
        for level in limited ? [entry, fill] : [entry] {
            guard stopLoss == 0 || ((level - stopLoss) * sign > 0 && (level - stopLoss) * sign + 1e-9 >= minimum),
                  takeProfit == 0 || ((takeProfit - level) * sign > 0 && (takeProfit - level) * sign + 1e-9 >= minimum) else {
            throw PendingEntryProblem("The trigger, stop or target is on the wrong side or inside the broker's minimum distance.")
            }
        }
        guard stopLoss > 0 || !limited else { throw PendingEntryProblem("A stop-limit order needs a stop.") }
        let riskEntry = limited ? (buy ? max(entry, fill) : min(entry, fill)) : entry
        // With no stop there is no set risk to state; 0 says so.
        let risk = stopLoss == 0 ? 0 : abs(riskEntry - stopLoss) / spec.tickSize * spec.tickValue * volume
        guard risk.isFinite, stopLoss == 0 || risk > 0 else { throw PendingEntryProblem("Risk could not be calculated for this pending order.") }
        self.symbol = symbol; self.orderType = orderType; self.volume = volume; self.entry = entry; self.stopLimit = stopLimit
        self.stopLoss = stopLoss; self.takeProfit = takeProfit; self.expiry = expiry
        side = buy ? "buy" : "sell"; self.fill = fill; riskCash = risk
    }

    public func command() throws -> Data {
        try JSONSerialization.data(withJSONObject: ["type": "pending", "symbol": symbol, "kind": orderType, "volume": volume,
            "price": entry, "stop_limit": stopLimit, "sl": stopLoss, "tp": takeProfit, "expiry": expiry, "comment": "rn-reviewed"] as [String: Any], options: [.sortedKeys])
    }
}

private struct PendingEntryProblem: LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}
