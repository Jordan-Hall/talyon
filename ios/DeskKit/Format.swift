import Foundation

/// Whether a figure is a gain, a loss or neither. Screens colour by this, but
/// never only by this: every figure also carries its sign (and money an
/// arrow) and every direction is worded, so nothing depends on telling red
/// from green.
public enum Tone: Equatable {
    case gain, loss, neutral

    /// The tone of `value` as it is shown to `digits` places: a figure that
    /// rounds to zero is neutral, because its text carries no sign.
    public init(_ value: Double, digits: Int = 2) {
        let scale = pow(10, Double(min(max(digits, 0), 8)))
        if !value.isFinite || (abs(value) * scale).rounded() == 0 {
            self = .neutral
        } else {
            self = value > 0 ? .gain : .loss
        }
    }
}

/// Number formatting shared by every screen. UK conventions (a point for
/// decimals, no grouping), fixed regardless of the phone's region, to match
/// the Android app and keep tests deterministic.
public enum Format {
    /// Dates in British words.
    private static let uk = Locale(identifier: "en_GB")
    /// Numbers. A region's locale, British included, groups thousands
    /// ("2,650.50"), and a price put in a text box that way cannot be read back.
    static let plain = Locale(identifier: "en_US_POSIX")

    /// `value` to `digits` places; an em dash when it is not a number.
    public static func number(_ value: Double, digits: Int = 2) -> String {
        guard value.isFinite else { return "—" }
        let d = min(max(digits, 0), 8)
        let text = String(format: "%.\(d)f", locale: plain, value)
        // "-0.00" is not a loss.
        return text.hasPrefix("-") && Double(text) == 0 ? String(text.dropFirst()) : text
    }

    /// Always signed, with a true minus (U+2212) for a loss and no sign for
    /// zero: "+12.40", "−3.10", "0.00".
    public static func signed(_ value: Double, digits: Int = 2) -> String {
        guard value.isFinite else { return "—" }
        let body = number(abs(value), digits: digits)
        if Tone(value, digits: digits) == .neutral { return body }
        return (value > 0 ? "+" : Tokens.Glyph.minus) + body
    }

    /// "▲ +24.57 GBP", "▼ −2.13 GBP", "0.00 GBP": sign, arrow and currency,
    /// so a loss never rests on its colour.
    public static func money(_ value: Double, currency: String) -> String {
        let arrow: String
        switch Tone(value) {
        case .gain: arrow = Tokens.Glyph.up + " "
        case .loss: arrow = Tokens.Glyph.down + " "
        case .neutral: arrow = ""
        }
        let text = arrow + signed(value)
        return currency.isEmpty ? text : "\(text) \(currency)"
    }

    /// "+15.3 pips", "−1.0 pips", "0.0 pips". Signed, with no arrow.
    public static func pips(_ value: Double) -> String {
        guard value.isFinite else { return "— pips" }
        return "\(signed(value, digits: 1)) pips"
    }

    /// A broker price, or "Not set" for the broker's zero.
    public static func price(_ value: Double, digits: Int) -> String {
        value > 0 ? number(value, digits: digits) : "Not set"
    }

    /// Lots without trailing zeros: 0.1, 1, 0.25.
    public static func volume(_ value: Double) -> String {
        guard value.isFinite else { return "—" }
        var text = number(value, digits: 8)
        while text.contains(".") && (text.hasSuffix("0") || text.hasSuffix(".")) { text.removeLast() }
        return text
    }

    /// "Buy", "Sell limit", "Buy stop limit": a direction in words, in sentence case.
    public static func direction(_ wire: String) -> String {
        let words = wire.replacingOccurrences(of: "_", with: " ").lowercased()
        return words.prefix(1).uppercased() + words.dropFirst()
    }

    /// Whether a wire direction ("buy", "sell_limit", …) buys.
    public static func isBuy(_ wire: String) -> Bool { wire.lowercased().hasPrefix("buy") }

    /// "▲ Buy", "▼ Sell limit": direction by shape and word; colour only repeats it.
    public static func directionTag(_ wire: String) -> String {
        (isBuy(wire) ? Tokens.Glyph.up : Tokens.Glyph.down) + " " + direction(wire)
    }

    /// A time on the broker's clock, which is how the desk and the Android app show trades.
    public static func brokerTime(_ unixSeconds: Int64, offsetSeconds: Int64?, pattern: String = "d MMM HH:mm") -> String {
        let f = DateFormatter()
        f.locale = uk
        f.timeZone = TimeZone(secondsFromGMT: Int(offsetSeconds ?? 0)) ?? TimeZone(identifier: "UTC")!
        f.dateFormat = pattern
        return f.string(from: Date(timeIntervalSince1970: TimeInterval(unixSeconds)))
    }
}

/// Distance in pips between an entry and where the position would close now:
/// the bid for a buy, the ask for a sell. Positive is in the trade's favour.
/// Nil when the quote or the symbol's specification is missing.
public func openPips(_ position: CorePosition, quote: CoreTick?, spec: CoreSpec?) -> Double? {
    guard let quote, let spec, spec.pipSize > 0, position.priceOpen > 0 else { return nil }
    let exit = position.isBuy ? quote.bid : quote.ask
    guard exit > 0 else { return nil }
    let sign: Double = position.isBuy ? 1 : -1
    return (exit - position.priceOpen) * sign / spec.pipSize
}

/// Pips a closed trade made, from its average entry and exit.
public func closedPips(buy: Bool, entry: Double, exit: Double, spec: CoreSpec?) -> Double? {
    guard let spec, spec.pipSize > 0, entry > 0, exit > 0 else { return nil }
    return (exit - entry) * (buy ? 1 : -1) / spec.pipSize
}
