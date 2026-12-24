import Foundation

// The marks that explain one trade, from the engine's trade review: market
// structure, and the few levels and breaks that mattered. The same JSON as
// Android (chart/ReviewScene.kt) and the web.

/// One swing, break or order block in the window.
public struct StructureEvent: Decodable, Equatable {
    public var kind: String
    public var direction: String
    /// The candle it is drawn from.
    public var index: Int
    /// The first candle whose close made it known.
    public var knownAt: Int
    /// The swing's price, the broken level, or the order block's top.
    public var price: Double
    /// The order block's bottom.
    public var bottom: Double

    enum CodingKeys: String, CodingKey {
        case kind, direction, index, price, bottom
        case knownAt = "known_at"
    }

    public var bullish: Bool { direction == "bullish" }
    public var isBreak: Bool { kind == "bos" || kind == "choch" }
    /// Words and an arrow, never colour alone.
    public var label: String {
        let arrow = bullish ? "\u{25B2}" : "\u{25BC}"
        switch kind {
        case "swing_high": return "H"
        case "swing_low": return "L"
        case "bos": return "BOS \(arrow)"
        case "choch": return "CHoCH \(arrow)"
        case "order_block": return "OB \(arrow)"
        default: return kind
        }
    }
}

/// One of the few marks that explain the trade. Its words come from the engine.
public struct ReviewFocus: Decodable, Equatable {
    public var kind: String
    public var direction: String
    public var index: Int
    public var knownAt: Int
    /// The candle that took or broke it.
    public var until: Int?
    public var price: Double
    public var label: String
    public var caption: String

    enum CodingKeys: String, CodingKey {
        case kind, direction, index, until, price, label, caption
        case knownAt = "known_at"
    }

    public var bullish: Bool { direction == "bullish" }
    public var isBreak: Bool { kind == "bos" || kind == "choch" }
}

/// A mark on screen where the replay is. One that was swept or broken stays, faded, for a few candles.
public struct ShownFocus: Equatable {
    public var focus: ReviewFocus
    public var taken: Bool
}

public struct ReviewStructure: Equatable {
    static let most = 5, fade = 3
    public var events: [StructureEvent]
    public var focus: [ReviewFocus]

    public struct Refused: LocalizedError {
        var why: String
        public var errorDescription: String? { "Market structure refused the candles: \(why)" }
    }

    private struct Answer: Decodable {
        var ok: Bool
        var events: [StructureEvent]?
        var focus: [ReviewFocus]?
        var error: String?
    }

    /// What the engine is asked: the candles, and the trade on candles of the window.
    public static func request(_ bars: [CoreBar], buy: Bool, entryIndex: Int, exitIndex: Int?, entry: Double, digits: Int) throws -> String {
        let rows: [[String: Any]] = bars.map { b in
            ["time": b.time, "open": b.open, "high": b.high, "low": b.low, "close": b.close] as [String: Any]
        }
        var trade: [String: Any] = ["buy": buy, "entry_index": entryIndex, "entry": entry, "digits": min(8, max(0, digits))]
        if let exitIndex { trade["exit_index"] = exitIndex }
        let whole: [String: Any] = ["bars": rows, "trade": trade]
        return String(decoding: try JSONSerialization.data(withJSONObject: whole), as: UTF8.self)
    }

    public static func read(_ text: String) throws -> ReviewStructure {
        let answer = try JSONDecoder().decode(Answer.self, from: Data(text.utf8))
        guard answer.ok else { throw Refused(why: answer.error ?? "unknown") }
        return ReviewStructure(events: answer.events ?? [], focus: answer.focus ?? [])
    }

    /// The events known once this many candles have closed: nothing from later.
    public func known(_ shown: Int) -> [StructureEvent] { events.filter { $0.knownAt < shown } }

    /// The marks on screen once this many candles show, at most five. The
    /// oldest goes first: a taken one, then a past event, then a level.
    public func marks(_ shown: Int) -> [ShownFocus] {
        var live: [ShownFocus] = []
        for f in focus where f.knownAt < shown {
            if let until = f.until, until < shown {
                if shown - 1 - until < Self.fade { live.append(ShownFocus(focus: f, taken: true)) }
            } else {
                live.append(ShownFocus(focus: f, taken: false))
            }
        }
        while live.count > Self.most {
            let past = live.firstIndex { $0.taken } ?? live.firstIndex { ["sweep", "bos", "choch"].contains($0.focus.kind) }
            live.remove(at: past ?? 0)
        }
        return live
    }

    /// The mark that came in on this step: only when the replay moved on by exactly one candle.
    public func arrived(from: Int, to: Int) -> ReviewFocus? {
        to == from + 1 ? focus.last { $0.knownAt == from } : nil
    }
}
