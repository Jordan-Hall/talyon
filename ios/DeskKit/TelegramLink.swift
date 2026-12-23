import Foundation

/// The engine's own Telegram reader (`/telegram`), and what it needs next.
public struct TelegramStatus: Equatable {
    public struct Chat: Equatable, Identifiable { public var id: Int64, title: String }
    public var running = false
    public var step = "stopped"
    public var connection = ""
    public var error: String?
    /// `tg://login?token=…` while it waits for another device to confirm.
    public var qr: String?
    public var pending = false
    public var waitUntilMs: Int64 = 0
    public var received = 0
    public var user = ""
    public var chats: [Chat] = []
    public init() {}

    public static func parse(_ data: Data) throws -> TelegramStatus {
        let d = try RawJSON.object(data)
        var s = TelegramStatus()
        s.running = Doc.isTrue(d["running"]); s.pending = Doc.isTrue(d["request_pending"])
        s.step = Doc.has(d, "authorization") ? Doc.str(d["authorization"]) : "stopped"
        s.connection = Doc.str(d["connection"]); s.user = Doc.str(d["user_name"])
        s.error = Doc.str(d["error"]).isEmpty ? nil : Doc.str(d["error"])
        s.qr = Doc.str(d["qr_link"]).isEmpty ? nil : Doc.str(d["qr_link"])
        s.waitUntilMs = Int64(Doc.num(d["retry_after_ms"])); s.received = Int(Doc.num(d["received"]))
        s.chats = Doc.docs(d["chats"]).map { Chat(id: ($0["id"] as? NSNumber)?.int64Value ?? 0, title: Doc.str($0["title"])) }.filter { $0.id != 0 }
        return s
    }

    public var signedIn: Bool { running && step == "authorizationStateReady" }
    public var live: Bool { signedIn && connection == "connectionStateReady" }

    public var title: String {
        guard running else { return "\u{25CB} Not connected" }
        switch step {
        case "authorizationStateReady": return live ? "\u{25CF} Connected" : "\u{25CB} Signed in, waiting for the connection"
        case "authorizationStateWaitOtherDeviceConfirmation": return "\u{25CB} Confirm in Telegram"
        case "authorizationStateWaitPhoneNumber": return "\u{25CB} Enter your phone number"
        case "authorizationStateWaitCode": return "\u{25CB} Enter the code"
        case "authorizationStateWaitPassword": return "\u{25CB} Enter your two-step password"
        case "authorizationStateWaitEmailAddress": return "\u{25CB} Telegram needs your email"
        case "authorizationStateWaitEmailCode": return "\u{25CB} Check your email for a code"
        case "authorizationStateClosing", "authorizationStateClosed", "authorizationStateLoggingOut": return "\u{25CB} Disconnecting\u{2026}"
        case "starting", "authorizationStateWaitTdlibParameters": return "\u{25CB} Connecting\u{2026}"
        default: return "\u{25CB} Another sign-in step is needed"
        }
    }

    /// What Telegram asks for now.
    public struct Ask: Equatable {
        public var action: String, label: String, help: String, button: String
        public var secret = false
        public var digits = false
        public func ready(_ typed: String) -> Bool {
            let t = typed.trimmingCharacters(in: .whitespaces)
            switch action {
            case "phone": return t.hasPrefix("+") && t.filter(\.isNumber).count >= 6
            case "email": return t.contains("@") && !t.contains(" ")
            default: return !t.isEmpty
            }
        }
        /// A password is sent exactly as typed.
        public func clean(_ typed: String) -> String {
            digits ? typed.filter(\.isNumber) : secret ? typed : typed.trimmingCharacters(in: .whitespaces)
        }
    }
    public var ask: Ask? {
        guard running else { return nil }
        switch step {
        case "authorizationStateWaitPhoneNumber":
            return Ask(action: "phone", label: "Phone number, like +44 7700 900123", help: "The number of your Telegram account, with its country code. Telegram then sends a code to your Telegram app.", button: "Send me the code")
        case "authorizationStateWaitCode":
            return Ask(action: "code", label: "Code from Telegram", help: "Open the message from Telegram in your Telegram app and type its code.", button: "Continue", digits: true)
        case "authorizationStateWaitPassword":
            return Ask(action: "password", label: "Telegram password", help: "The two-step password you set in Telegram.", button: "Sign in", secret: true)
        case "authorizationStateWaitEmailAddress":
            return Ask(action: "email", label: "Email address", help: "Telegram asks for an email address for this sign-in. Use one you can open now.", button: "Continue")
        case "authorizationStateWaitEmailCode":
            return Ask(action: "email_code", label: "Code from the email", help: "Open your email and type the code from Telegram. Look in spam if it has not come.", button: "Continue", digits: true)
        default: return nil
        }
    }

    public static func problem(_ detail: String) -> String {
        let d = detail.lowercased()
        if d.contains("api credentials") { return "This computer has no Telegram API keys. Enter yours below." }
        if d.contains("engine token") { return "Pair this app with the computer securely before linking Telegram." }
        if d.contains("tdlib") || d.contains("libtdjson") { return "The computer has no Telegram reader installed." }
        if d.contains("storage is not configured") { return "Telegram storage is not set up on the computer." }
        if d.contains("wait") || d.contains("429") { return "Telegram asked for a wait. Let that time pass before trying again." }
        if d.contains("pending") { return "Telegram is still working on the last step. Wait a moment." }
        if d.contains("401") || d.contains("406") { return "Telegram did not accept this sign-in. Check your account in the Telegram app first." }
        if d.contains("400") { return "Telegram did not accept that. Check what you typed and try again." }
        return "Telegram could not finish that step: \(detail)"
    }
}

extension DeskClient {
    public func telegram() async throws -> TelegramStatus { try TelegramStatus.parse(try await call(request("/telegram"))) }
    /// "start", "stop", "chats", "qr", or an answer to `TelegramStatus.ask`. Never logged or kept here.
    public func telegram(_ action: String, value: String? = nil, apiId: Int? = nil, apiHash: String? = nil) async throws -> TelegramStatus {
        var d: JSONDoc = ["action": action]
        d["value"] = value
        if let apiId, let apiHash { d["api_id"] = apiId; d["api_hash"] = apiHash }
        return try TelegramStatus.parse(try await call(request("/telegram", method: "POST", body: try RawJSON.data(d))))
    }
}

/// One back-tested Telegram trader, as the brand serves it.
public struct TelegramTrader: Identifiable, Equatable {
    public struct Result: Equatable {
        public var filled = 0
        public var winPct = 0.0, sumR = 0.0, avgR = 0.0, worstR = 0.0, firstR = 0.0, secondR = 0.0
        /// Nil when nothing lost.
        public var factor: Double?
        init(_ d: JSONDoc) {
            filled = Int(Doc.num(d["filled"])); winPct = Doc.num(d["win_pct"]); sumR = Doc.num(d["sum_r"]); avgR = Doc.num(d["avg_r"])
            worstR = Doc.num(d["max_drawdown_r"]); firstR = Doc.num(d["first_half_r"]); secondR = Doc.num(d["second_half_r"]); factor = RawJSON.number(d["profit_factor"])
        }
    }
    public struct Setting: Equatable {
        public var entry: String, exit: String, follows: Bool
        public var trades: Int?, sumR: Double?, factor: Double?, firstR: Double?, secondR: Double?, secondTrades: Int?
        init(_ d: JSONDoc) {
            entry = Doc.str(d["entry"]); exit = Doc.str(d["exit"]); follows = Doc.isTrue(d["follow_management"])
            trades = RawJSON.number(d["trades"]).map { Int($0) }; sumR = RawJSON.number(d["sum_r"]); factor = RawJSON.number(d["profit_factor"])
            firstR = RawJSON.number(d["first_half_r"]); secondR = RawJSON.number(d["second_half_r"]); secondTrades = RawJSON.number(d["second_half_trades"]).map { Int($0) }
        }
        public var words: String {
            let a = ["edge", "near_edge"].contains(entry) ? "Limit at the near edge of the zone" : ["far", "far_edge"].contains(entry) ? "Limit at the far edge of the zone" : "Limit at the middle of the zone"
            let b: String
            switch exit {
            case "tp1": b = "out at TP1"
            case "half_tp1_be_tp3": b = "half off at TP1 with the stop to entry, the rest out at TP3"
            case "be_tp1_last": b = "stop to entry at TP1, out at the last target"
            default: b = "stop to entry at TP1, out at TP2"
            }
            return "\(a), \(b). The trader\u{2019}s replies are \(follows ? "followed" : "ignored")."
        }
    }

    public var channelId: Int64
    public var channel: String
    /// The trader's tag where several post; nil for a channel with one.
    public var source: String?
    public var name: String
    public var archived: Bool
    public var from: Int64, to: Int64
    public var signals: Int
    /// The profile that really runs, when there is one.
    public var live: Bool
    public var result: Result
    public var baseline: Setting
    public var best: Setting?
    public var verdict: String
    /// The tag its own rules are kept under.
    public var rulesTag: String?
    public var id: String { "\(channelId)/\((source ?? rulesTag ?? "").lowercased())" }

    init(_ d: JSONDoc) {
        channelId = (d["channel_id"] as? NSNumber)?.int64Value ?? 0; channel = Doc.str(d["channel"]); name = Doc.str(d["name"])
        source = Doc.str(d["source"]).isEmpty ? nil : Doc.str(d["source"]); rulesTag = source
        archived = Doc.isTrue(d["archived"]); from = Int64(Doc.num(d["from"])); to = Int64(Doc.num(d["to"])); signals = Int(Doc.num(d["signals"]))
        live = Doc.has(d, "profile"); result = Result(live ? Doc.obj(d["profile"]) : d)
        baseline = Setting(Doc.obj(d["baseline"])); best = Doc.has(d, "best") ? Setting(Doc.obj(d["best"])) : nil
        verdict = Doc.has(d, "verdict") ? Doc.str(d["verdict"]) : "skip"
    }

    /// The traders, and the brand's note about the test. Current ones first,
    /// then Follow, Watch, Skip, then the most R.
    public static func list(_ data: Data) throws -> (traders: [TelegramTrader], note: String) {
        let d = try RawJSON.object(data)
        func rank(_ v: String) -> Int { v == "follow" ? 0 : v == "watch" ? 1 : 2 }
        let all = Doc.docs(d["traders"]).map { TelegramTrader($0) }.filter { $0.channelId != 0 }
        return (all.sorted { a, b in
            if a.archived != b.archived { return !a.archived }
            if rank(a.verdict) != rank(b.verdict) { return rank(a.verdict) < rank(b.verdict) }
            return a.result.sumR > b.result.sumR
        }, Doc.str(d["note"]))
    }

    /// A forum's trader whose topic is a channel of its own on this engine is
    /// that channel's only trader, so its switch works the row that reads it.
    public func placed(_ follows: [Int64: ChannelFollow]) -> TelegramTrader {
        guard let tag = source, let key = follows.first(where: { id, f in
            id != channelId && TelegramTrader.group(of: id) == channelId && f.sources.count == 1 && f.sources[0].lowercased() == tag.lowercased()
        })?.key else { return self }
        var t = self
        t.channelId = key; t.source = nil; t.rulesTag = tag
        return t
    }

    /// The forum a topic's id belongs to, as the engine makes them; else itself.
    static func group(of id: Int64) -> Int64 {
        let base: Int64 = 1_000_000_000_000_000, place: Int64 = 10_000_000_000, supergroup: Int64 = 1_000_000_000_000
        guard id < 0, id != .min else { return id }
        let m = -id
        guard m >= base + 2 * place, m < base + 800_000 * place else { return id }
        return -(supergroup + (m - base) % place)
    }

    /// A mark and a word, never a colour alone.
    public var verdictWords: String { verdict == "follow" ? "\u{2713} Follow" : verdict == "watch" ? "\u{25B2} Watch" : "\u{2715} Skip" }
    public var verdictMeaning: String {
        switch verdict {
        case "follow": return "It made money in both halves of the test, with a profit factor of 1.2 or more over 30 trades or more."
        case "watch": return "It made money overall, but one half of the test lost or there were fewer than 30 trades. Watch it on Ask me before money follows it."
        default: return "It lost money in the test, or made too few trades to tell."
        }
    }
    /// "+13.2R", "\u{2212}1.7R", "0.0R".
    public static func r(_ v: Double) -> String {
        let body = String(format: "%.1f", abs(v))
        return body == "0.0" ? "0.0R" : (v > 0 ? "+" : "\u{2212}") + body + "R"
    }
    public static func factor(_ v: Double?) -> String { v.map { String(format: "%.2f", abs($0)) } ?? "no losing trades" }
    public var period: String {
        guard from > 0, to > 0 else { return "Not known" }
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_GB"); f.timeZone = TimeZone(identifier: "UTC"); f.dateFormat = "d MMM yyyy"
        return "\(f.string(from: Date(timeIntervalSince1970: Double(from)))) \u{2013} \(f.string(from: Date(timeIntervalSince1970: Double(to))))"
    }
    public var line: String { "\(TelegramTrader.r(result.sumR)) \u{00B7} profit factor \(TelegramTrader.factor(result.factor)) \u{00B7} \(Int(result.winPct.rounded()))% won" }
}

extension HubClient {
    public func telegramTraders() async throws -> (traders: [TelegramTrader], note: String) { try TelegramTrader.list(try await authed("GET", "/v1/telegram-traders")) }
}
