import Foundation

// The member's journal on the brand's server: their notes on trades, and trades
// logged by hand (android hub/Community.kt).

/// The journal's identities arrive as text, so that no digit is lost.
private func whole(_ value: Any?) -> Int64? {
    if let text = value as? String { return Int64(text) }
    return RawJSON.number(value).flatMap { Int64(exactly: $0) }
}
private func moment(_ value: Any?) -> Int64? { RawJSON.number(value).flatMap { Int64(exactly: $0.rounded()) } }

public struct JournalPicture: Equatable, Identifiable { public var id: Int64 }

public struct JournalEntry: Equatable, Identifiable {
    public var id: Int64
    /// Logged by hand, so its numbers can be changed. Any other came from an account.
    public var manual: Bool
    public var account: Int64?
    public var ticket: Int64?
    public var symbol: String
    public var side: String
    public var lots: Double
    public var openPrice, closePrice, stop, target: Double?
    public var openedMs: Int64
    public var closedMs: Int64?
    /// After costs.
    public var profit: Double?
    public var origin, openComment, setup, result, notes: String
    /// The member chose the result; else it follows the money.
    public var resultSet: Bool
    public var before, after: Int?
    public var feelings, tags: [String]
    public var pictures: [JournalPicture]
    var deals: [JSONDoc] = []

    public static func == (a: JournalEntry, b: JournalEntry) -> Bool {
        a.id == b.id && a.symbol == b.symbol && a.closedMs == b.closedMs && a.profit == b.profit && a.notes == b.notes && a.tags == b.tags && a.pictures == b.pictures
            && a.setup == b.setup && a.result == b.result && a.lots == b.lots && a.openPrice == b.openPrice && a.closePrice == b.closePrice
    }

    init?(_ d: JSONDoc) {
        guard let id = whole(d["id"]), id > 0 else { return nil }
        self.id = id
        manual = Doc.str(d["source"]) == "manual"
        account = whole(d["account"]); ticket = whole(d["ticket"])
        symbol = Doc.str(d["symbol"]); side = Doc.str(d["side"]) == "sell" ? "sell" : "buy"; lots = Doc.num(d["lots"])
        openPrice = RawJSON.number(d["open_price"]); closePrice = RawJSON.number(d["close_price"])
        stop = RawJSON.number(d["stop_loss"]); target = RawJSON.number(d["take_profit"])
        openedMs = moment(d["opened_ms"]) ?? 0; closedMs = moment(d["closed_ms"]); profit = RawJSON.number(d["profit"])
        origin = Doc.str(d["origin"]); setup = Doc.str(d["setup"]); result = Doc.str(d["result"]); notes = Doc.str(d["notes"])
        let opening = Doc.str(d["open_comment"])
        openComment = opening.isEmpty ? Doc.str(d["comment"]) : opening
        resultSet = Doc.isTrue(d["result_set"])
        before = Doc.maybe(d["mindset_before"]); after = Doc.maybe(d["mindset_after"])
        feelings = Doc.words(d["emotions"]); tags = Doc.words(d["tags"])
        pictures = Doc.docs(d["images"]).compactMap { whole($0["id"]).map { JournalPicture(id: $0) } }
        deals = Doc.docs(d["deals"])
    }

    /// "▲ Buy XAUUSD 0.1"
    public var line: String { "\(Format.directionTag(side)) \(symbol)\(lots > 0 ? " \(Format.volume(lots))" : "")" }
    public var resultWords: String {
        switch result {
        case "win": return "\u{25B2} Win"
        case "loss": return "\u{25BC} Loss"
        case "breakeven": return "Break even"
        case "open": return "Open"
        default: return ""
        }
    }

    /// The trade on its chart, from the deals the server keeps, else from its two prices.
    public var review: TradeReview? {
        guard let openPrice, openPrice > 0, openedMs > 0 else { return nil }
        let close = closedMs.map { $0 / 1000 }
        var marks: [TradeReview.Mark] = deals.compactMap { d in
            guard let time = moment(d["time_ms"]), let price = RawJSON.number(d["price"]) else { return nil }
            let type = Doc.str(d["type"])
            return TradeReview.Mark(kind: type == "in" ? .entry : type == "partial" ? .partial : .exit, time: time / 1000, price: price, volume: Doc.num(d["volume"]))
        }
        if marks.isEmpty {
            marks = [TradeReview.Mark(kind: .entry, time: openedMs / 1000, price: openPrice, volume: lots)]
            if let close, let closePrice { marks.append(TradeReview.Mark(kind: .exit, time: close, price: closePrice, volume: lots)) }
        }
        return TradeReview(symbol: symbol, isBuy: side == "buy", openTime: openedMs / 1000, closeTime: close ?? openedMs / 1000, entry: openPrice,
                           exit: close == nil ? nil : closePrice, stop: stop, targets: target.map { [$0] } ?? [], marks: marks, net: profit)
    }

    /// The journal's numbers as a closed trade, with the money already after costs.
    public var asTrade: ClosedTrade {
        ClosedTrade(positionId: ticket ?? 0, symbol: symbol, side: side, openTime: openedMs / 1000, closeTime: (closedMs ?? openedMs) / 1000,
                    entry: openPrice ?? 0, exit: closePrice ?? 0, volume: lots, profit: profit ?? 0, swap: 0, commission: 0, closeReason: "", openComment: openComment)
    }
}

/// What the member writes about a trade.
public struct JournalNotes: Equatable {
    public var setup = "", result = "", notes = ""
    public var before: Int?
    public var after: Int?
    public var feelings = "", tags = ""
    public init() {}
    public init(_ e: JournalEntry) {
        setup = e.setup; result = e.resultSet ? e.result : ""; notes = e.notes; before = e.before; after = e.after
        feelings = e.feelings.joined(separator: ", "); tags = e.tags.joined(separator: ", ")
    }
    public static let results = [FieldChoice("", "From the money"), FieldChoice("win", "Win"), FieldChoice("loss", "Loss"), FieldChoice("breakeven", "Break even")]

    /// "calm, rushed" as a list with each word once.
    static func list(_ text: String, most: Int) -> [String] {
        var seen = Set<String>()
        let words = text.split(whereSeparator: { $0 == "," || $0.isNewline }).map { $0.trimmingCharacters(in: .whitespaces) }
        return Array(words.filter { !$0.isEmpty && seen.insert($0.lowercased()).inserted }.prefix(most))
    }
    var doc: JSONDoc {
        ["setup": String(setup.trimmingCharacters(in: .whitespacesAndNewlines).prefix(60)), "result": result, "notes": String(notes.prefix(8000)),
         "mindset_before": Doc.orNull(before), "mindset_after": Doc.orNull(after),
         "emotions": JournalNotes.list(feelings, most: 10), "tags": JournalNotes.list(tags, most: 20)] as JSONDoc
    }
}

/// A hand-logged trade as it is typed. Every number may be left empty.
public struct TypedTrade: Equatable {
    public var symbol = "", side = "buy", account = "", lots = "", open = "", close = "", stop = "", target = "", profit = ""
    public var opened: Date
    public var isClosed = true
    public var closed: Date
    public init(now: Date) { opened = now; closed = now }
    public init(_ e: JournalEntry, now: Date) {
        func n(_ v: Double?) -> String { v.map { Format.volume($0) } ?? "" }
        symbol = e.symbol; side = e.side; account = e.account.map(String.init) ?? ""; lots = e.lots > 0 ? n(e.lots) : ""
        open = n(e.openPrice); close = n(e.closePrice); stop = n(e.stop); target = n(e.target); profit = n(e.profit)
        opened = DayWords.date(e.openedMs); isClosed = e.closedMs != nil; closed = e.closedMs.map { DayWords.date($0) } ?? now
    }

    /// The numbers to send, or what to put right.
    public func fields() -> Result<[String: Any], TradeProblem> {
        let market = symbol.trimmingCharacters(in: .whitespacesAndNewlines).uppercased()
        guard !market.isEmpty else { return .failure(TradeProblem("Type the market, like XAUUSD.")) }
        if isClosed, closed < opened { return .failure(TradeProblem("It cannot close before it opened.")) }
        var doc: [String: Any] = ["symbol": market, "side": side, "opened_ms": NSNumber(value: DayWords.ms(opened)),
                                  "closed_ms": isClosed ? NSNumber(value: DayWords.ms(closed)) : NSNull()]
        let login = account.trimmingCharacters(in: .whitespaces)
        if login.isEmpty { doc["account"] = NSNull() }
        else if let n = Int64(login), n > 0 { doc["account"] = NSNumber(value: n) }
        else { return .failure(TradeProblem("The account is the MT5 login number.")) }
        for (key, text, what) in [("lots", lots, "Lots"), ("open_price", open, "The open price"), ("close_price", close, "The close price"),
                                  ("stop_loss", stop, "The stop"), ("take_profit", target, "The target"), ("profit", profit, "The result in money")] {
            let raw = text.trimmingCharacters(in: .whitespacesAndNewlines)
            if raw.isEmpty { doc[key] = NSNull(); continue }
            let minus = key == "profit" && (raw.hasPrefix("-") || raw.hasPrefix("\u{2212}"))
            let digits = minus ? String(raw.dropFirst()) : raw
            guard !digits.isEmpty, let n = TypedNumber.read(digits) else { return .failure(TradeProblem("\(what) is not a number.")) }
            doc[key] = NSNumber(value: minus ? -n : n)
        }
        return .success(doc)
    }

    /// A new entry leaves out what was not filled in.
    static func new(_ fields: [String: Any], _ notes: JournalNotes) -> [String: Any] {
        var all = fields.merging(notes.doc) { a, _ in a }.filter { _, v in
            if v is NSNull { return false }
            if let text = v as? String { return !text.isEmpty }
            if let list = v as? [String] { return !list.isEmpty }
            return true
        }
        all["origin"] = "manual"
        return all
    }
}

public struct JournalBalance: Equatable, Identifiable {
    public var account: Int64
    public var amount: Double
    public var currency: String
    public init(account: Int64, amount: Double, currency: String) { self.account = account; self.amount = amount; self.currency = currency }
    public var id: Int64 { account }
}

public struct JournalPerson: Equatable, Identifiable, Hashable {
    public var id: Int64
    public var name: String
    public init(id: Int64, name: String) { self.id = id; self.name = name }
    public var label: String { name.isEmpty ? "Member #\(id)" : name }
    static func list(_ value: Any?) -> [JournalPerson] {
        Doc.docs(value).compactMap { d in whole(d["id"]).map { JournalPerson(id: $0, name: Doc.str(d["name"])) } }
    }
}

public struct JournalShares: Equatable { public var readers, toMe: [JournalPerson] }

public struct SharedJournal {
    public var owner: JournalPerson
    public var entries: [JournalEntry]
    public var trades, wins, losses: Int
    public var net: Double
    /// One currency, or "" when there are several or none is known.
    public var currency: String
}

extension HubClient {
    /// Entries closed since `sinceMs`, newest first. A few pages at most.
    public func journal(login: Int64?, everyAccount: Bool, sinceMs: Int64) async throws -> [JournalEntry] {
        guard let login, login > 0, !everyAccount else { return try await journalPages("", sinceMs) }
        async let synced = journalPages("&account=\(login)&source=trade", sinceMs)
        async let logged = journalPages("&source=manual", sinceMs)
        return try await synced + logged
    }
    private func journalPages(_ filter: String, _ sinceMs: Int64) async throws -> [JournalEntry] {
        var out: [JournalEntry] = [], next = ""
        for _ in 0..<6 {
            let d = try RawJSON.object(try await readJournalJSON("list", id: "", query: "limit=500&by=closed\(filter)\(next)"))
            let page = Doc.docs(d["entries"]).compactMap { JournalEntry($0) }
            out += page
            let more = Doc.obj(d["next"])
            guard let ms = moment(more["before_ms"]), let id = whole(more["before_id"]), let last = page.last, (last.closedMs ?? last.openedMs) >= sinceMs else { break }
            next = "&before_ms=\(ms)&before_id=\(id)"
        }
        return out
    }
    public func journalEntry(_ id: Int64) async throws -> JournalEntry { try entry(try await readJournalJSON("entry", id: String(id), query: "")) }
    private func entry(_ data: Data) throws -> JournalEntry {
        guard let e = JournalEntry(Doc.obj(try RawJSON.object(data)["entry"])) else { throw HubError(status: 0, message: "The journal entry could not be read.") }
        return e
    }
    public func logTrade(_ fields: [String: Any], _ notes: JournalNotes) async throws -> JournalEntry {
        try entry(try await writeJournalJSON("create", id: "", payload: try RawJSON.data(TypedTrade.new(fields, notes))))
    }
    /// `fields` only for a trade logged by hand: the server refuses other numbers.
    public func saveJournal(_ e: JournalEntry, _ notes: JournalNotes, fields: [String: Any]?) async throws -> JournalEntry {
        let doc = e.manual ? notes.doc.merging(fields ?? [:]) { _, b in b } : notes.doc
        return try entry(try await writeJournalJSON("edit", id: String(e.id), payload: try RawJSON.data(doc)))
    }
    public func deleteJournal(_ id: Int64) async throws { _ = try await writeJournalJSON("delete", id: String(id), payload: Data("{}".utf8)) }
    public func removeJournalPicture(_ id: Int64) async throws { _ = try await writeJournalJSON("removeImage", id: String(id), payload: Data("{}".utf8)) }

    public func journalBalances() async throws -> [JournalBalance] {
        Doc.docs(try RawJSON.object(try await readJournalJSON("accounts", id: "", query: ""))["accounts"]).compactMap { d in
            whole(d["account"]).map { JournalBalance(account: $0, amount: Doc.num(d["starting_balance"]), currency: Doc.str(d["currency"])) }
        }
    }
    public func setJournalBalance(_ b: JournalBalance) async throws {
        _ = try await writeJournalJSON("balance", id: String(b.account), payload: try RawJSON.data(["starting_balance": NSNumber(value: b.amount), "currency": b.currency] as [String: Any]))
    }
    public func removeJournalBalance(_ account: Int64) async throws { _ = try await writeJournalJSON("removeBalance", id: String(account), payload: Data("{}".utf8)) }

    public func journalShares() async throws -> JournalShares {
        let d = try RawJSON.object(try await readJournalJSON("shares", id: "", query: ""))
        return JournalShares(readers: JournalPerson.list(d["shared_with"]), toMe: JournalPerson.list(d["shared_to_me"]))
    }
    public func shareJournal(_ id: Int64, on: Bool) async throws { _ = try await writeJournalJSON(on ? "share" : "unshare", id: String(id), payload: Data("{}".utf8)) }
    /// Who a journal can be shared with: the brand's traders and chart providers.
    public func journalReaders() async throws -> [JournalPerson] {
        let traders = (try? await self.traders())?.map { JournalPerson(id: $0.id, name: $0.name) } ?? []
        let providers = JournalPerson.list(try RawJSON.object(try await authed("GET", "/v1/providers"))["providers"])
        var seen = Set<Int64>()
        return (traders + providers).filter { seen.insert($0.id).inserted }
    }
    public func sharedJournal(_ owner: JournalPerson, tzMinutes: Int) async throws -> SharedJournal {
        let d = try RawJSON.object(try await readJournalJSON("shared", id: String(owner.id), query: "tz=\(tzMinutes)&limit=100")), s = Doc.obj(d["summary"])
        let kinds = Doc.words(s["currencies"])
        return SharedJournal(owner: owner, entries: Doc.docs(d["entries"]).compactMap { JournalEntry($0) }, trades: Doc.count(s["trades"]), wins: Doc.count(s["wins"]),
                             losses: Doc.count(s["losses"]), net: Doc.num(s["net"]), currency: kinds.count == 1 ? kinds[0] : "")
    }

    /// The journal's entry for one of the account's own trades. When it has none
    /// yet, that one trade is sent first, as the background sync on Android sends it.
    public func journalEntry(for t: ClosedTrade, deals: [CoreDeal], login: Int64, channels: [ChannelRef]) async throws -> JournalEntry? {
        guard login > 0, let trade = JournalSend.trade(t, deals: deals, channels: channels) else { return nil }
        _ = try await authed("POST", "/v1/me/journal/sync", body: try RawJSON.data(["account": NSNumber(value: login), "trades": [trade]] as [String: Any]), refreshOn401: false)
        let query = "account=\(login)&source=trade&before_ms=\(t.closeTime * 1000 + 1)&before_id=\(Int64.max)&limit=50&by=closed"
        let entries = Doc.docs(try RawJSON.object(try await readJournalJSON("list", id: "", query: query))["entries"]).compactMap { JournalEntry($0) }
        guard let found = entries.first(where: { $0.ticket == t.positionId && !$0.manual }) else { return nil }
        return try await journalEntry(found.id)
    }
}

/// One closed trade as the journal takes it (android hub/JournalSync.kt).
public enum JournalSend {
    /// Text the server accepts: no control or text-turning characters.
    static func clean(_ text: String, _ most: Int) -> String {
        let kept = text.unicodeScalars.filter { ![.control, .format].contains($0.properties.generalCategory) }
        return String(String(String.UnicodeScalarView(kept)).trimmingCharacters(in: .whitespacesAndNewlines).prefix(most)).trimmingCharacters(in: .whitespacesAndNewlines)
    }
    static func origin(_ comment: String, _ channels: [ChannelRef]) -> String {
        switch TradeOrigin.sourceOf(comment, channels: channels) {
        case .signals: return TradeOrigin.channelOf(comment, channels: channels)?.name ?? ""
        case .auto: return "auto"
        case .manual: return "manual"
        case .other: return ""
        }
    }
    public static func trade(_ t: ClosedTrade, deals: [CoreDeal], channels: [ChannelRef]) -> [String: Any]? {
        guard t.positionId > 0, !t.symbol.isEmpty, t.openTime > 0, t.side == "buy" || t.side == "sell" else { return nil }
        var out: [String: Any] = ["ticket": NSNumber(value: t.positionId), "symbol": t.symbol.uppercased(), "side": t.side, "lots": NSNumber(value: t.volume),
                                  "opened_ms": NSNumber(value: t.openTime * 1000), "closed_ms": NSNumber(value: t.closeTime * 1000),
                                  "profit": NSNumber(value: (t.net * 100).rounded() / 100), "comment": clean(t.openComment, 200),
                                  "origin": clean(origin(t.openComment, channels), 60), "open_comment": clean(t.openComment, 200)]
        if t.entry > 0 { out["open_price"] = NSNumber(value: t.entry) }
        if t.exit > 0 { out["close_price"] = NSNumber(value: t.exit) }
        if let level = t.closeLevel, level > 0 {
            if t.closeReason == "sl" { out["stop_loss"] = NSNumber(value: level) }
            if t.closeReason == "tp" { out["take_profit"] = NSNumber(value: level) }
        }
        let closing: Set<String> = ["out", "in_out", "out_by"]
        let rows = deals.filter { $0.positionId == t.positionId && $0.time >= 946_684_800 && $0.price > 0 && $0.volume >= 0 && ($0.entry == "in" || closing.contains($0.entry)) }.sorted { $0.time < $1.time }
        let last = rows.lastIndex { closing.contains($0.entry) }
        let all: [[String: Any]] = rows.enumerated().map { i, d in
            ["time_ms": NSNumber(value: d.time * 1000), "volume": NSNumber(value: min(d.volume, 10_000)), "price": NSNumber(value: d.price),
             "type": d.entry == "in" ? "in" : i == last ? "out" : "partial", "comment": clean(d.comment, 200)] as [String: Any]
        }
        out["deals"] = all.count <= 200 ? all : Array(all.prefix(199)) + [all[all.count - 1]]
        return out
    }
}
