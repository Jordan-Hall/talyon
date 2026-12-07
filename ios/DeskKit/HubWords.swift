import Foundation

/// The hub's facts in the app's words. The Android app's HubWords says the
/// same things in the same words; a change here is a change there.
public enum HubWords {
    // MARK: - accounts

    /// An MT5 account's kind in words: its broker and whether it is real money.
    public static func accountKind(_ account: HubAccount) -> String {
        let kind: String
        switch account.mode {
        case "demo": kind = "demo"
        case "contest": kind = "contest"
        default: kind = "real money"
        }
        return [account.broker, kind].filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")
    }

    // MARK: - signals

    /// A hub signal as a sentence and a line under it, the way a desk signal
    /// card reads ("Buy Gold at 4390.00" / "Stop 4380.00 · TP1 4400.00").
    public static func signal(_ s: HubSignal) -> (head: String, detail: String) {
        let channel = channelName(s.channel)
        let words: (head: String, detail: String)
        switch s.kind {
        case "call":
            if let call = s.call {
                words = (callHead(call), callDetail(call))
            } else {
                words = ("\(channel) posted a signal", firstLine(s.text))
            }
        case "management":
            let said = s.actions.map { action($0) }
            words = ("\(channel) changed a trade", said.isEmpty ? firstLine(s.text) : said.joined(separator: " \u{00B7} "))
        case "cancel":
            words = ("\(channel) cancelled a signal", "Cancel unfilled orders")
        default:
            words = ("\(channel) posted a message", firstLine(s.text))
        }
        return (s.edited ? "Edited: \(words.head)" : words.head, words.detail)
    }

    /// The line over a hub signal card, naming where it came from.
    public static func source(_ s: HubSignal, brand: String) -> String {
        "\(channelName(s.channel)) \u{00B7} from \(brand)"
    }

    /// A signal's notification: the channel, then the sentence and its line.
    public static func notification(_ s: HubSignal) -> (title: String, body: String) {
        let w = signal(s)
        return (channelName(s.channel), w.head + "\n" + w.detail)
    }

    static func channelName(_ channel: String) -> String {
        let c = channel.trimmingCharacters(in: .whitespacesAndNewlines)
        return c.isEmpty ? "A channel" : c
    }

    static func callHead(_ c: HubCall) -> String {
        let market = marketName(c.symbol)
        guard let side = c.side?.lowercased(), side == "buy" || side == "sell" else {
            return "\(market), direction not given"
        }
        let verb = side == "sell" ? "Sell" : "Buy"
        let at: String
        if c.market || c.entries.isEmpty {
            at = "at market"
        } else if c.entryIsRange, c.entries.count >= 2, let first = c.entries.first, let last = c.entries.last {
            at = "at \(price(first))\u{2013}\(price(last))"
        } else if c.entries.count > 1 {
            at = "at \(price(c.entries[0])), \(c.entries.count) entries"
        } else {
            at = "at \(price(c.entries[0]))"
        }
        return "\(verb) \(market) \(at)"
    }

    static func callDetail(_ c: HubCall) -> String {
        let stop = c.stop.map { "Stop \(price($0))" } ?? "No stop given"
        let targets = c.targets.prefix(3).enumerated().map { "TP\($0.offset + 1) \(price($0.element))" }.joined(separator: ", ")
        return targets.isEmpty ? stop : "\(stop) \u{00B7} \(targets)"
    }

    /// One management action (gd-hub's `ManageAction`) in words.
    public static func action(_ a: JSONValue) -> String {
        let type = a["type"]?.text ?? ""
        func number(_ key: String) -> Double? {
            if case .number(let n)? = a[key] { return n }
            return nil
        }
        func count(_ key: String) -> String { trimmed(number(key) ?? 0) }
        switch type {
        case "set_stop": return "Stop to \(price(number("price") ?? 0))"
        case "stop_pips": return "Stop \(count("pips")) pips from entry"
        case "stop_to_target": return "Stop to TP\(count("target"))"
        case "breakeven": return "Stop to breakeven"
        case "close_at":
            return String(format: "Close at %02d:%02d", Int(number("hour") ?? 0), Int(number("minute") ?? 0))
        case "trail": return "Trail by \(count("pips")) pips"
        case "set_targets":
            var list: [String] = []
            if case .array(let items)? = a["targets"] {
                for case .number(let n) in items { list.append(price(n)) }
            }
            return "Targets \(list.joined(separator: ", "))"
        case "partial_close": return "Close \(Int(((number("fraction") ?? 0) * 100).rounded()))%"
        case "close_all": return "Close everything"
        case "cancel": return "Cancel the order"
        case "cancel_at_candle_close": return "Cancel if not filled by the \(count("minutes"))-minute close"
        case "entry_missed": return "Entry missed; order cancelled"
        case "target_hit": return "TP\(count("target")) reached"
        case "stop_on_close": return "Stop if a \(count("minutes"))-minute candle closes past \(price(number("level") ?? 0))"
        case "cancel_pending": return "Cancel unfilled orders"
        default: return type.replacingOccurrences(of: "_", with: " ")
        }
    }

    static func firstLine(_ text: String) -> String {
        text.split(whereSeparator: \.isNewline).first.map { $0.trimmingCharacters(in: .whitespaces) } ?? ""
    }

    static let ukLocale = Locale(identifier: "en_GB")

    static func price(_ v: Double) -> String { String(format: "%.2f", locale: ukLocale, v) }

    /// 30 → "30", 12.5 → "12.5".
    static func trimmed(_ v: Double) -> String {
        v == v.rounded() && abs(v) < 1e15 ? String(Int64(v)) : String(format: "%g", locale: ukLocale, v)
    }

    // MARK: - problems

    /// A failed hub call in the app's voice: what failed, not a transport error.
    public static func problem(_ error: Error, brand: String) -> String {
        guard let e = error as? HubError else {
            if error is URLError { return "Cannot reach \(brand). Check your connection, or the server address in Settings." }
            return sentence(error.localizedDescription)
        }
        switch e.status {
        case 0: return "Cannot reach \(brand). Check your connection, or the server address in Settings."
        case 403: return "Not allowed: \(sentence(e.message))"
        default: return sentence(e.message)
        }
    }

    /// Capitalised, with one full stop at the end.
    static func sentence(_ text: String) -> String {
        var t = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let first = t.first else { return "" }
        t = first.uppercased() + t.dropFirst()
        while t.hasSuffix(".") { t.removeLast() }
        return t + "."
    }
}

/// The admin screens, each shown only to a role that holds its capability
/// (`GET /v1/me/capabilities`). The hub checks again on every call.
public enum HubAdminSection: String, CaseIterable, Identifiable {
    case users, accounts, channels, audit, branding

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .users: return "Users"
        case .accounts: return "MT5 accounts"
        case .channels: return "Channel access"
        case .audit: return "Audit log"
        case .branding: return "Branding"
        }
    }

    public var capability: String {
        switch self {
        case .users: return "users.view"
        case .accounts: return "accounts.view"
        case .channels: return "channels.grant"
        case .audit: return "audit.view"
        case .branding: return "branding.manage"
        }
    }

    public static func visible(_ capabilities: [String]) -> [HubAdminSection] {
        let held = Set(capabilities)
        return allCases.filter { held.contains($0.capability) }
    }
}

/// What the signed-in role may do inside a section.
public struct HubPermissions: Equatable {
    public var capabilities: Set<String>

    public init(_ capabilities: [String]) { self.capabilities = Set(capabilities) }

    public var sections: [HubAdminSection] { HubAdminSection.visible(Array(capabilities)) }
    public var changesRoles: Bool { capabilities.contains("users.promote") }
    public var grantsChannels: Bool { capabilities.contains("channels.grant") }
    public var hasAdmin: Bool { !sections.isEmpty }

    /// The roles this person may hand out: the hub marks them editable_by_you.
    public func assignable(_ roles: [HubRole]) -> [HubRole] {
        changesRoles ? roles.filter(\.editableByYou) : []
    }
}
