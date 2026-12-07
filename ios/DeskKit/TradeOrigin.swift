import Foundation

/// A signal channel as the history needs it: its id and the name it trades under.
public struct ChannelRef: Equatable {
    public var id: Int64
    public var name: String

    public init(id: Int64, name: String) {
        self.id = id
        self.name = name
    }
}

/// Where a closed trade came from, read from the comment its opening deal was
/// placed with. The raw values are the History filter's labels.
public enum TradeSource: String, CaseIterable {
    case signals = "Signals"
    case auto = "Auto"
    case manual = "Manual"
    case other = "Other"
}

/// A port of the Android app's TradeOrigin (and its tests): a trade counts as
/// a signal only when its comment names a channel the desk knows, so another
/// EA, a broker tag or a removed channel no longer inflates the Signals count.
public enum TradeOrigin {
    /// Shortest comment accepted as a broker-shortened channel tag.
    private static let minCut = 8

    /// The name shown for a signal trade whose channel the desk no longer
    /// knows. A display name, not a filter label.
    public static let telegram = "Telegram"

    /// The short name a channel's orders are tagged with. A port of gd-core's
    /// `channel_tag`: drop the "2:0" / "signals" / "&" decoration, keep
    /// letters, digits, spaces and hyphens, and fall back to the whole cleaned
    /// name when fewer than four letters or digits are left.
    public static func channelTag(_ channel: String) -> String {
        let name = channel.trimmingCharacters(in: .whitespacesAndNewlines)
        let words = name.split(whereSeparator: { $0.isWhitespace }).map(String.init).filter { word in
            var lower = word.lowercased()
            while lower.hasSuffix(":") { lower.removeLast() }
            return !["2:0", "signals", "signal", "&"].contains(lower)
        }
        let stripped = clean(words.joined(separator: " "))
        return alnumCount(stripped) >= 4 ? stripped : clean(name)
    }

    /// The channel a comment belongs to, the way the engine attributes a deal
    /// whose basket it no longer holds: "bkt-<channel id>", or a comment that
    /// starts with the channel's tag (the longest tag wins). MT5 cuts a comment
    /// to fit and appends "#…", which can leave only the front of the tag, so a
    /// comment that is itself the start of a tag also counts when it is long
    /// enough not to match by accident. A comment in the engine's own signal
    /// shape that names no known channel (one that has since gone) comes back
    /// as `telegram`, so past trades still show where they came from.
    public static func channelOf(_ comment: String, channels: [ChannelRef]) -> ChannelRef? {
        let core = substringBefore(comment, "#").trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !core.isEmpty else { return nil }
        let basket: Int64? = core.hasPrefix("bkt-") ? Int64(core.dropFirst(4).prefix { isAsciiDigit($0) }) : nil
        if let id = basket, let hit = channels.first(where: { $0.id.magnitude == id.magnitude }) { return hit }
        if let hit = knownChannel(core, channels: channels) { return hit }
        return signalShaped(comment) ? ChannelRef(id: basket ?? 0, name: telegram) : nil
    }

    /// The channel whose tag the lowercased comment starts with, or the start of whose tag it is.
    private static func knownChannel(_ core: String, channels: [ChannelRef]) -> ChannelRef? {
        let tagged = channels.map { (channel: $0, tag: channelTag($0.name).lowercased()) }.filter { $0.tag.count >= 4 }
        if let best = tagged.filter({ core.hasPrefix($0.tag) }).max(by: { $0.tag.count < $1.tag.count }) {
            return best.channel
        }
        // Cut short by the broker: "gold scalps zon" for "gold scalps zones".
        if core.count >= minCut {
            let before = substringBeforeLast(core, " ")
            let head = substringAfterLast(core, " ").allSatisfy(isAsciiDigit) && before.count >= minCut ? before : core
            if let best = tagged.filter({ $0.tag.hasPrefix(head) }).max(by: { $0.tag.count < $1.tag.count }) {
                return best.channel
            }
        }
        return nil
    }

    /// Signals when the comment names one of the channels the desk knows, or
    /// is in the engine's own signal shape (see `signalShaped`); the
    /// strategy's "AUTO …" / "st:…" is Auto; by hand ("mobile", "manual",
    /// one-click, an adopted "re-…" order or no comment) is Manual.
    /// Anything else is Other.
    public static func sourceOf(_ comment: String, channels: [ChannelRef]) -> TradeSource {
        let c = comment.trimmingCharacters(in: .whitespacesAndNewlines)
        let lower = c.lowercased()
        if isStrategy(lower) { return .auto }
        if isManual(c, lower) { return .manual }
        return channelOf(c, channels: channels) != nil ? .signals : .other
    }

    /// A comment the engine puts on a signal's orders, whether or not its
    /// channel is still known: "bkt-<digits>…" (a basket id), or gd-core's
    /// order_comment "<tag> <message id>", a tag of letters, digits, spaces
    /// and hyphens with at least four letters or digits, one space, then only
    /// digits. The "#…" MT5 appends is dropped first. Strategy and by-hand
    /// comments never count.
    public static func signalShaped(_ comment: String) -> Bool {
        let c = comment.trimmingCharacters(in: .whitespacesAndNewlines)
        let lower = c.lowercased()
        if isStrategy(lower) || isManual(c, lower) { return false }
        let core = substringBefore(c, "#").trimmingCharacters(in: .whitespacesAndNewlines)
        if core.lowercased().hasPrefix("bkt-") { return core.dropFirst(4).first.map(isAsciiDigit) ?? false }
        guard let space = core.lastIndex(of: " ") else { return false }
        let tag = String(core[..<space])
        let id = String(core[core.index(after: space)...])
        return !tag.isEmpty && !tag.hasSuffix(" ") && !id.isEmpty && id.allSatisfy(isAsciiDigit)
            && tag.allSatisfy { isAsciiAlnum($0) || $0 == " " || $0 == "-" } && alnumCount(tag) >= 4
    }

    private static func isStrategy(_ lower: String) -> Bool { lower.hasPrefix("auto") || lower.hasPrefix("st:") }

    private static func isManual(_ c: String, _ lower: String) -> Bool {
        c.isEmpty || lower.hasPrefix("mobile") || lower.hasPrefix("manual") || lower.hasPrefix("oneclick") || lower.hasPrefix("re-")
    }

    // MARK: - text helpers with Kotlin's meaning

    private static func isAsciiDigit(_ c: Character) -> Bool {
        guard let a = c.asciiValue else { return false }
        return a >= 48 && a <= 57
    }

    private static func isAsciiAlnum(_ c: Character) -> Bool {
        guard let a = c.asciiValue else { return false }
        return (a >= 48 && a <= 57) || (a >= 65 && a <= 90) || (a >= 97 && a <= 122)
    }

    private static func alnumCount(_ text: String) -> Int { text.filter(isAsciiAlnum).count }

    /// Letters, digits, spaces and hyphens, with runs of spaces closed up.
    private static func clean(_ text: String) -> String {
        let kept = text.filter { isAsciiAlnum($0) || $0 == " " || $0 == "-" }
        return kept.split(separator: " ").joined(separator: " ")
    }

    /// Everything before the first `c`, or the whole string when there is none.
    private static func substringBefore(_ s: String, _ c: Character) -> String {
        guard let i = s.firstIndex(of: c) else { return s }
        return String(s[..<i])
    }

    /// Everything before the last `c`, or the whole string when there is none.
    private static func substringBeforeLast(_ s: String, _ c: Character) -> String {
        guard let i = s.lastIndex(of: c) else { return s }
        return String(s[..<i])
    }

    /// Everything after the last `c`, or the whole string when there is none.
    private static func substringAfterLast(_ s: String, _ c: Character) -> String {
        guard let i = s.lastIndex(of: c) else { return s }
        return String(s[s.index(after: i)...])
    }
}
