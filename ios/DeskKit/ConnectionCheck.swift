import Foundation

/// One try at reaching somewhere: a line to show, and whether it worked.
public struct Probe: Equatable {
    public var line: String
    public var ok: Bool
    public init(_ line: String, ok: Bool) { self.line = line; self.ok = ok }
}

/// "Why will my MT5 account not connect?": what this device, its network, the
/// brand's server and the broker's own address each say, as plain text that is
/// safe to send. Never a password, a token or an email address.
public struct ConnectionCheck: Equatable {
    public struct Place: Equatable { public var host: String, port: UInt16 }

    public var app = "", time = "", device = "", network = ""
    public var online = true
    public var brand = ""
    public var hubHost = "", health = ""
    /// Nil when it was not tried.
    public var hubOK: Bool?
    public var signedIn = false
    public var account = "", details = "", engine = "", link: String?
    public var broker: [Probe] = []
    public var control: Probe?
    public var brokerError: String?
    public init() {}

    /// `host:port,host:port` as the broker lists them, at most eight.
    public static func places(_ address: String) -> [Place] {
        Array(address.split(separator: ",").compactMap { part -> Place? in
            let text = part.trimmingCharacters(in: .whitespaces)
            guard let colon = text.lastIndex(of: ":"), let port = UInt16(text[text.index(after: colon)...]), port > 0 else { return nil }
            let host = text[..<colon].trimmingCharacters(in: CharacterSet(charactersIn: " []"))
            return host.isEmpty ? nil : Place(host: host, port: port)
        }.prefix(8))
    }

    /// What it means, most useful first.
    public var meaning: [String] {
        var out: [String] = []
        if !online { out.append("\(DeviceWords.capital) has no working internet connection. Connect it and run the check again.") }
        else if hubOK == false { out.append("\(DeviceWords.capital) cannot reach the \(brand) server. Check the connection, a VPN or an ad blocker, and try again.") }
        if !signedIn { out.append("You are not signed in to \(brand). Sign in again, then connect the MT5 account.") }
        if !broker.isEmpty {
            let open = broker.filter(\.ok).count
            if open == 0 && control?.ok == true {
                out.append("The broker did not answer although normal internet works: this network or a VPN may be blocking it. Try another network, or turn the VPN off.")
            } else if open == 0 { out.append("The broker did not answer at any address.") }
            else if open < broker.count { out.append("The broker answers at \(open) of \(broker.count) addresses. That can still connect.") }
            else { out.append("The broker can be reached from here. If it still will not connect, check the account number, the server name, and that this is the trading password, not the investor one.") }
        }
        if let brokerError, !brokerError.isEmpty { out.append("The MT5 link last reported: \(brokerError)") }
        return out.isEmpty ? ["Nothing is obviously wrong from \(DeviceWords.this). Send this report so it can be checked on the server."] : out
    }

    public var report: String {
        var out = ["Connection check \u{00B7} \(app)", "Time: \(time)", "Device: \(device)", "Network: \(network)",
                   "\(brand) server: \(hubHost.isEmpty ? "none set" : hubHost) \u{00B7} \(health)", "\(brand) sign-in: \(signedIn ? "signed in" : "NOT signed in")",
                   "MT5 account: \(account)", "Connection details from \(brand): \(details)", "Engine: \(engine)"]
        if let link { out.append("Broker link: \(link)") }
        out.append("Can the broker be reached:")
        out += broker.isEmpty ? ["  no broker address known yet"] : broker.map { "  \($0.line)" }
        if let control { out += ["Normal internet, for comparison:", "  \(control.line)"] }
        out.append("What this means:")
        return (out + meaning.map { "  \u{2022} \($0)" }).joined(separator: "\n")
    }
}

/// One line another device or this one reported to the engine.
public struct EngineReport: Equatable {
    public var level: String, message: String, detail: String, client: String
    public var timeMs: Int64
    public static let levels: [(String, String)] = [("all", "All"), ("crash", "Crashes"), ("error", "Errors"), ("warn", "Warnings")]
    /// A word, never a colour alone.
    public var word: String { level == "crash" ? "Crash" : level == "error" ? "Error" : level == "warn" ? "Warning" : "Note" }

    /// Newest first.
    static func list(_ data: Data) throws -> [EngineReport] {
        guard let rows = try JSONSerialization.jsonObject(with: data) as? [Any] else { throw ConnectionProblem("The engine\u{2019}s log could not be read.") }
        return rows.reversed().map { row in
            let d = Doc.obj(row)
            return EngineReport(level: Doc.str(d["level"]), message: Doc.str(d["message"]), detail: Doc.str(d["detail"]), client: Doc.str(d["client"]), timeMs: Int64(Doc.num(d["time_ms"])))
        }
    }
}

/// Where an order's time goes, as the engine measured it.
public struct OrderSpeed: Equatable {
    public struct Stage: Equatable { public var words: String; public var usual: Double; public var slowest: Double }
    public var orders = 0
    public var stages: [Stage] = []
    private static let names = [("queue", "Waiting for the broker link"), ("link_check", "Link check"), ("send", "Sending"), ("broker_ack", "Broker\u{2019}s first answer"),
                                ("to_result", "First answer to final result"), ("total", "Total")]

    static func parse(_ data: Data) throws -> OrderSpeed {
        let d = try RawJSON.object(data), summary = Doc.obj(d["summary"])
        var s = OrderSpeed()
        s.orders = RawJSON.list(d["orders"]).count
        s.stages = names.compactMap { key, words in
            let one = Doc.obj(summary[key])
            guard let usual = RawJSON.number(one["median"]) else { return nil }
            return Stage(words: words, usual: usual, slowest: Doc.num(one["max"], usual))
        }
        return s
    }
    public static func words(_ ms: Double) -> String { ms < 1000 ? "\(Int(max(0, ms))) ms" : String(format: "%.1f s", ms / 1000) }
}

extension DeskClient {
    public func reports() async throws -> [EngineReport] { try EngineReport.list(try await call(request("/log?limit=200"))) }
    public func orderSpeed() async throws -> OrderSpeed { try OrderSpeed.parse(try await call(request("/diagnostics/orders"))) }
}

extension HubClient {
    /// The broker addresses the brand gives for an account; nil when it is not registered.
    public func brokerAddress(login: Int64, server: String) async throws -> String? {
        guard let account = try await accounts().first(where: { $0.login == login && $0.server.lowercased() == server.lowercased() }) else { return nil }
        return Doc.str(try RawJSON.object(try await nativeProfile(account.id))["address"])
    }

    /// Sends a connection check to the brand's support log.
    public func sendCheck(_ report: String, device: String, model: String, version: String, account: Int64) async throws {
        let row: JSONDoc = ["id": UUID().uuidString.lowercased(), "at_ms": Int64(Date().timeIntervalSince1970 * 1000), "level": "warning", "kind": "diagnostic",
                            "message": String(report.prefix(2000)), "detail": ["report": String(report.prefix(5000))] as JSONDoc, "account": account, "currency": ""]
        let body: JSONDoc = ["device": ["id": device, "model": model, "app_version": version] as JSONDoc, "logs": [row]]
        _ = try await authed("POST", "/v1/me/device-logs", body: try RawJSON.data(body))
    }
}

/// When the app asks who you are again.
public enum AppLockRule {
    public static let waits: [(Double, String)] = [(0, "At once"), (60, "1 minute"), (300, "5 minutes"), (900, "15 minutes")]
    /// `away` is how long the app was left. A clock set back asks too.
    public static func locks(away: Double?, wait: Double) -> Bool {
        guard let away else { return false }
        return away < 0 || away >= max(0, wait)
    }
}
