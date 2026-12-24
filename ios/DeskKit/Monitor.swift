import Foundation

// The platform's health (`/v1/platform/*`; web/src/pages/monitor.tsx).

public struct ServiceState: Equatable, Identifiable {
    public var id, detail: String
    public var up: Bool
    public var seenMs, downSinceMs: Int64?
    init(_ d: JSONDoc) {
        id = Doc.str(d["service"]); detail = Doc.str(d["detail"]); up = Doc.isTrue(d["up"])
        seenMs = Doc.maybe(d["seen_ms"]).map { Int64($0) }; downSinceMs = Doc.maybe(d["down_since_ms"]).map { Int64($0) }
    }
    public var name: String { ["desk": "Desk engine", "watcher": "Telegram watcher", "strategies": "Strategy runner"][id] ?? id }
}

public struct SpeedLine: Equatable, Identifiable {
    public var kind, who: String
    public var count: Int
    /// Half were faster than this, 95 of 100 were faster, and the slowest.
    public var usual, slow, worst: Double
    public var id: String { kind + "|" + who }
    init(_ d: JSONDoc) {
        kind = Doc.str(d["kind"]); who = Doc.str(d["who"]); count = Doc.count(d["count"])
        usual = Doc.num(d["p50_ms"]); slow = Doc.num(d["p95_ms"]); worst = Doc.num(d["max_ms"])
    }
    public static func ms(_ v: Double) -> String { v >= 1000 ? "\(Format.number(v / 1000, digits: 1)) s" : "\(Int(v.rounded())) ms" }
}

public struct Reporting: Equatable {
    public var on: Bool
    public var sent, failed: Int
    public var lastError: String
    init(_ d: JSONDoc) {
        on = Doc.isTrue(d["enabled"]); sent = Doc.count(d["sent_spans"]); failed = Doc.count(d["failed_batches"]); lastError = Doc.str(d["last_error"])
    }
}

public struct HealthAccount: Equatable, Identifiable {
    public var id: Int64
    public var who, brand, login, server, session, device, version, diagnosis, lastMessage: String
    public var trading: Bool
    public var drops, loginErrors, refusals: Int
    public var lastMs: Int64?

    init(_ d: JSONDoc, hidden: Bool) {
        id = Doc.ms(d["id"]); brand = Doc.str(d["tenant_id"]); server = Doc.str(d["server"])
        who = Doc.str(d["user_name"]).isEmpty ? Doc.str(d["user_email"]) : Doc.str(d["user_name"])
        let masked = Doc.str(d["login_masked"])
        login = hidden ? (masked.isEmpty ? "\u{2022}\u{2022}\u{2022}\u{2022}" : masked) : String(Doc.ms(d["login"]))
        session = Doc.str(d["session_state"]); device = Doc.str(d["last_device"]); version = Doc.str(d["app_version"]); diagnosis = Doc.str(d["diagnosis"])
        lastMessage = Doc.str(d["last_event_message"]); trading = Doc.isTrue(d["lease_live"])
        drops = Doc.count(d["drops_window"]); loginErrors = Doc.count(d["login_errors_window"]); refusals = Doc.count(d["refusals_window"])
        lastMs = Doc.maybe(d["last_event_ms"]).map { Int64($0) }
    }
    /// A mark and a word: never the colour alone.
    public var state: String {
        if session == "revoked" { return "\u{2715} Signed out by the server" }
        if loginErrors > 0 { return "\u{2715} \(loginErrors) failed \(loginErrors == 1 ? "login" : "logins")" }
        if drops >= 3 { return "\u{25B3} \(drops) dropped connections" }
        if trading { return "\u{2713} Trading now" }
        return session == "active" ? "\u{2713} Signed in" : "\u{25CB} \(session.isEmpty ? "Not signed in" : session.replacingOccurrences(of: "_", with: " "))"
    }
}

public struct HealthEvent: Equatable, Identifiable {
    public var id: Int64
    public var who, brand, account, device, category, message, trace: String
    public var atMs: Int64
    init(_ d: JSONDoc, hidden: Bool) {
        id = Doc.ms(d["id"]); brand = Doc.str(d["tenant_id"]); device = Doc.str(d["device_model"]); category = Doc.str(d["category"]); message = Doc.str(d["message"])
        who = [Doc.str(d["user_name"]), Doc.str(d["user_email"])].first { !$0.isEmpty } ?? "User \(Doc.ms(d["user_id"]))"
        let number = Doc.ms(d["account"])
        account = hidden ? Doc.str(d["account_masked"]) : number > 0 ? String(number) : ""
        trace = Doc.str(d["trace_id"]); atMs = Doc.ms(d["at_ms"])
    }
    public var cause: String {
        ["mt5_login_error": "\u{2715} MT5 login failed", "network_lost": "\u{2715} Lost the network", "mobile_handoff": "\u{25B3} Changed network", "broker_closed": "\u{25B3} Broker closed it",
         "timeout": "\u{25B3} Timed out", "order_refused": "\u{25B3} Order refused", "reconnected": "\u{2713} Connected again", "engine_warning": "\u{25B3} Engine warning", "error": "\u{2715} Error"][category]
            ?? "\u{25CB} " + category.replacingOccurrences(of: "_", with: " ")
    }
}

public struct Diagnostics: Equatable {
    public var accounts: [HealthAccount]
    public var events: [HealthEvent]
    public var trading, loginErrors, dropped, signedOut, refused: Int
    static func parse(_ data: Data, hidden: Bool) throws -> Diagnostics {
        let d = try RawJSON.object(data), s = Doc.obj(d["summary"])
        return Diagnostics(accounts: Doc.docs(d["accounts"]).map { HealthAccount($0, hidden: hidden) }, events: Doc.docs(d["incidents"]).map { HealthEvent($0, hidden: hidden) },
                           trading: Doc.count(s["active_leases"]), loginErrors: Doc.count(s["mt5_login_errors"]), dropped: Doc.count(s["broker_disconnects"]),
                           signedOut: Doc.count(s["revoked_sessions"]), refused: Doc.count(s["order_refusals"]))
    }
    public func matching(_ text: String) -> Diagnostics {
        let q = text.trimmingCharacters(in: .whitespaces).lowercased()
        guard !q.isEmpty else { return self }
        var out = self
        out.accounts = accounts.filter { [$0.who, $0.brand, $0.login, $0.server, $0.diagnosis].contains { $0.lowercased().contains(q) } }
        out.events = events.filter { [$0.who, $0.brand, $0.account, $0.message, $0.cause].contains { $0.lowercased().contains(q) } }
        return out
    }
}

/// Everyone's closed trades added up, with nobody named: only people who said yes.
public struct PlatformResults: Equatable {
    public struct Line: Equatable, Identifiable {
        public var id: String
        public var trades: Int
        public var winRate, lots, won, lost, net, perLot: Double
        /// The currency its money is in.
        public var currency: String
    }
    public var days, trades, optedIn, optedOut, people: Int
    public var winRate, won, lost, net, factor, lots, averageLots, netTenth, netOne, averageR: Double
    public var ratedTrades: Int
    public var currencies, markets: [Line]
    public var rates: String

    static func parse(_ data: Data) throws -> PlatformResults {
        let d = try RawJSON.object(data), s = Doc.obj(d["summary"]), p = Doc.obj(d["privacy"])
        let currencies = Doc.docs(d["by_currency"]).map { c in
            Line(id: Doc.str(c["currency"]), trades: Doc.count(c["trades"]), winRate: Doc.num(c["win_rate_pct"]), lots: Doc.num(c["total_lots"]), won: Doc.num(c["gross_won"]),
                 lost: Doc.num(c["gross_lost"]), net: Doc.num(c["net_pnl"]), perLot: Doc.num(c["avg_pnl_per_lot"]), currency: Doc.str(c["currency"]))
        }
        let markets = Doc.docs(d["by_symbol"]).prefix(10).map { m in
            Line(id: Doc.str(m["symbol"]), trades: Doc.count(m["trades"]), winRate: Doc.num(m["win_rate_pct"]), lots: Doc.num(m["total_lots"]), won: Doc.num(m["gross_won_usd"]),
                 lost: Doc.num(m["gross_lost_usd"]), net: Doc.num(m["net_pnl_usd"]), perLot: Doc.num(m["avg_pnl_per_1_lot_usd"]), currency: "USD")
        }
        return PlatformResults(days: Doc.count(d["days"]), trades: Doc.count(s["trades"]), optedIn: Doc.count(p["opted_in_users"]), optedOut: Doc.count(p["opted_out_users"]),
                               people: Doc.count(p["contributing_traders"]), winRate: Doc.num(s["win_rate_pct"]), won: Doc.num(s["total_won_usd"]), lost: Doc.num(s["total_lost_usd"]),
                               net: Doc.num(s["net_pnl_usd"]), factor: Doc.num(s["profit_factor"]), lots: Doc.num(s["total_lots"]), averageLots: Doc.num(s["avg_lot_size"]),
                               netTenth: Doc.num(s["equal_weight_0_10_lot_net_usd"]), netOne: Doc.num(s["equal_weight_1_00_lot_net_usd"]), averageR: Doc.num(s["avg_r"]),
                               ratedTrades: Doc.count(s["r_tracked_trades"]), currencies: currencies, markets: Array(markets), rates: Doc.str(p["fx_rates_note"]))
    }

    /// Words to pass on: totals only.
    public func shared(_ brand: String) -> String {
        func usd(_ v: Double) -> String { Format.money(v, currency: "USD") }
        return "\(brand), everyone\u{2019}s results added up (\(days == 0 ? "all time" : "last \(days) days")): \(trades) closed trades, \(Format.number(lots)) lots, "
            + "\(Format.number(winRate, digits: 1))% won, profit factor \(Format.number(factor)). Won \(usd(won)), lost \(usd(-abs(lost))), net \(usd(net)) in US dollars. "
            + "At equal size: \(usd(netTenth)) at 0.10 lots, \(usd(netOne)) at 1.00 lot. From people who agreed, with nobody named. Past results do not promise future ones."
    }
}

extension HubClient {
    public func platformServices() async throws -> [ServiceState] { Doc.docs(try RawJSON.object(try await authed("GET", "/v1/platform/status"))["services"]).map(ServiceState.init) }
    public func platformSpeed(hours: Int) async throws -> [SpeedLine] { Doc.docs(try RawJSON.object(try await authed("GET", "/v1/platform/speed?hours=\(hours)"))["summaries"]).map(SpeedLine.init) }
    public func platformReporting() async throws -> Reporting { Reporting(try RawJSON.object(try await authed("GET", "/v1/admin/telemetry/status"))) }
    public func platformDiagnostics(hours: Int, hidden: Bool) async throws -> Diagnostics {
        try Diagnostics.parse(try await authed("GET", "/v1/platform/diagnostics?hours=\(hours)&limit=80&anonymize=\(hidden)"), hidden: hidden)
    }
    public func platformResults(days: Int, brokerOnly: Bool) async throws -> PlatformResults {
        try PlatformResults.parse(try await authed("GET", "/v1/platform/performance?days=\(days)&source=\(brokerOnly ? "trade" : "all")"))
    }
    /// The traces page on the same server.
    public var tracesURL: URL? { URL(string: baseURL.absoluteString.trimmingCharacters(in: CharacterSet(charactersIn: "/")) + "/telemetry/") }
}
