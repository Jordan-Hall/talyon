import Foundation

/// How a person signs in to the brand (`/v1/me/security`).
public struct HubSecurity: Equatable {
    public var app = false
    public var email = false
    public var recoveryLeft = 0
    /// Whether the brand's server can send email.
    public var emailReady = false
    public var twoStep: Bool { app || email }

    public init() {}
    public static func parse(_ data: Data) throws -> HubSecurity {
        let d = try RawJSON.object(data)
        var s = HubSecurity()
        s.app = Doc.isTrue(d["totp"]); s.email = Doc.isTrue(d["email_codes"])
        s.recoveryLeft = Int(Doc.num(d["recovery_left"])); s.emailReady = Doc.isTrue(d["email_ready"])
        return s
    }

    /// "ABCD EFGH": easier to type from.
    public static func spaced(_ secret: String) -> String {
        stride(from: 0, to: secret.count, by: 4).map { String(secret.dropFirst($0).prefix(4)) }.joined(separator: " ")
    }
}

/// A new authenticator: the key to type, and the link an app opens or scans.
public struct AuthenticatorSetup: Equatable {
    public var secret: String
    public var link: String
}

/// How the brand reaches a person.
public struct HubContact: Equatable {
    public var name = ""
    public var whatsapp = ""
    public var telegram = ""
    public var telegramLinked = false
    static func read(_ data: Data) throws -> HubContact {
        let u = Doc.obj(try RawJSON.object(data)["user"])
        return HubContact(name: Doc.str(u["name"]), whatsapp: Doc.str(u["whatsapp"]), telegram: Doc.str(u["telegram"]), telegramLinked: Doc.has(u, "telegram_id"))
    }
}

/// A token given to the person's own assistant. Its secret is never sent again.
public struct AccessToken: Identifiable, Equatable {
    public var id: Int64
    public var name: String
    public var scopes: [String]
    public var ends: Int64
    public var used: Int64

    public struct Right: Identifiable { public var id: String, title: String, note: String? }
    /// Reading is always included.
    public static let rights: [Right] = [
        Right(id: "settings", title: "Change settings, strategies and channels", note: "An armed device follows these changes, so they can lead to trades."),
        Right(id: "views", title: "Save and open chart views", note: nil),
        Right(id: "alerts", title: "Add and change price alerts", note: nil),
        Right(id: "disarm", title: "Ask a device to disarm", note: "It can never arm one, or place or close a trade."),
    ]
    public static let lasts: [(days: Int, label: String)] = [(7, "1 week"), (30, "1 month"), (90, "3 months"), (365, "1 year")]

    static func list(_ data: Data) throws -> [AccessToken] {
        Doc.docs(try RawJSON.object(data)["tokens"]).map {
            AccessToken(id: Int64(Doc.num($0["id"])), name: Doc.str($0["name"]), scopes: Doc.words($0["scopes"]),
                        ends: Int64(Doc.num($0["expires_ms"])), used: Int64(Doc.num($0["last_used_ms"])))
        }
    }

    public func words(_ zone: TimeZone = .current) -> String {
        func day(_ ms: Int64) -> String {
            let f = DateFormatter()
            f.locale = Locale(identifier: "en_GB"); f.timeZone = zone; f.dateFormat = "d MMM yyyy"
            return f.string(from: Date(timeIntervalSince1970: Double(ms) / 1000))
        }
        let names = scopes.map { $0 == "views" ? "chart views" : $0 == "computer" ? "your computer\u{2019}s AI" : $0 }.joined(separator: ", ")
        let what = names.isEmpty ? "Read only" : names.prefix(1).uppercased() + names.dropFirst()
        return "\(what). Ends \(day(ends)). \(used > 0 ? "Last used \(day(used))." : "Not used yet.")"
    }
}

/// A computer of the person's own whose AI answers here.
public struct OwnComputer: Identifiable, Equatable {
    public var id: Int64
    public var name: String
    public var online: Bool
    /// Each assistant on it, and whether it is ready.
    public var tools: [(name: String, state: String)]

    public static func == (a: OwnComputer, b: OwnComputer) -> Bool {
        a.id == b.id && a.name == b.name && a.online == b.online && a.tools.map(\.name) == b.tools.map(\.name) && a.tools.map(\.state) == b.tools.map(\.state)
    }

    static func list(_ data: Data) throws -> [OwnComputer] {
        Doc.docs(try RawJSON.object(data)["computers"]).map { d in
            OwnComputer(id: Int64(Doc.num(d["id"])), name: Doc.str(d["name"]), online: Doc.isTrue(d["online"]),
                        tools: Doc.docs(d["tools"]).map { (name: Doc.str($0["name"]).isEmpty ? Doc.str($0["id"]) : Doc.str($0["name"]), state: Doc.str($0["state"])) })
        }
    }

    public var words: String {
        guard online else { return "Not connected. Turn it on and start the computer app." }
        let ready = tools.filter { $0.state == "ready" }.map(\.name)
        if !ready.isEmpty { return "Ready with \(ready.joined(separator: ", "))." }
        if tools.allSatisfy({ $0.state == "missing" }) { return "Connected. Install Claude Code, Codex, Gemini or Ollama on it." }
        if let out = tools.first(where: { $0.state == "signed_out" }) { return "Connected. Sign in to \(out.name) on it." }
        return "Connected. It could not tell whether \(tools[0].name) is signed in."
    }

    /// The one command that installs, pairs and starts the computer app.
    public static func commands(_ hub: String) -> [(system: String, command: String)] {
        [("Windows, in PowerShell", "$hub='\(hub)'; irm \"$hub/pkg/computer/install.ps1\" | iex"),
         ("Linux, in a terminal", "curl -fsSL \(hub)/pkg/computer/install.sh | sh -s -- \(hub)")]
    }
}

// The hub answers a wrong password or code with the same 401 as a lapsed
// session. None of the calls that carry one is repeated after a 401, or a
// typing mistake would end the session here.
extension HubClient {
    /// The hub's address without a slash at the end.
    public var root: String {
        let s = baseURL.absoluteString
        return s.hasSuffix("/") ? String(s.dropLast()) : s
    }
    /// Where an assistant that uses MCP connects.
    public var assistantAddress: String { root + "/v1/mcp" }

    private func secret(_ path: String, _ body: [String: Any]) async throws -> JSONDoc {
        try RawJSON.object(try await authed("POST", path, body: try RawJSON.data(body), refreshOn401: false))
    }

    public func security() async throws -> HubSecurity { try HubSecurity.parse(try await authed("GET", "/v1/me/security")) }
    public func startAuthenticator(password: String) async throws -> AuthenticatorSetup {
        let d = try await secret("/v1/me/security/totp/start", ["password": password])
        let made = AuthenticatorSetup(secret: Doc.str(d["secret"]), link: Doc.str(d["uri"]))
        guard !made.secret.isEmpty else { throw ConnectionProblem("The brand did not send a key. Try again.") }
        return made
    }
    /// Recovery codes when this is the first second step, to show once.
    public func confirmAuthenticator(code: String) async throws -> [String] {
        Doc.words(try await secret("/v1/me/security/totp/confirm", ["code": code.trimmingCharacters(in: .whitespaces)])["recovery_codes"])
    }
    public func startEmailCodes(password: String) async throws { _ = try await secret("/v1/me/security/email/start", ["password": password]) }
    public func confirmEmailCodes(code: String) async throws -> [String] {
        Doc.words(try await secret("/v1/me/security/email/confirm", ["code": code.trimmingCharacters(in: .whitespaces)])["recovery_codes"])
    }
    public func turnOffSecondStep(password: String, app: Bool) async throws {
        _ = try await secret("/v1/me/security/off", ["password": password, "method": app ? "totp" : "email"])
    }
    public func newRecoveryCodes(password: String) async throws -> [String] {
        Doc.words(try await secret("/v1/me/security/recovery-codes", ["password": password])["recovery_codes"])
    }
    /// Every other device is signed out; this one stays.
    public func changePassword(current: String, new: String) async throws { _ = try await secret("/v1/me/password", ["current": current, "new": new]) }

    public func contact() async throws -> HubContact { try HubContact.read(try await authed("GET", "/v1/me")) }
    public func saveContact(name: String?, whatsapp: String, telegram: String) async throws -> HubContact {
        var d: JSONDoc = ["whatsapp": whatsapp.trimmingCharacters(in: .whitespaces), "telegram": telegram.trimmingCharacters(in: .whitespaces)] as [String: Any]
        if let name { d["name"] = name.trimmingCharacters(in: .whitespaces) }
        return try HubContact.read(try await authed("PATCH", "/v1/me/profile", body: try RawJSON.data(d)))
    }
    /// A link, good once, that ties this login to a Telegram account.
    public func telegramLink() async throws -> URL {
        let d = try RawJSON.object(try await authed("POST", "/v1/me/telegram/link"))
        guard let url = URL(string: Doc.str(d["url"])), url.scheme == "https" || url.scheme == "tg" else { throw ConnectionProblem("The brand did not send the link.") }
        return url
    }

    /// Everything the brand holds about this person.
    public func myData() async throws -> Data { try await authed("GET", "/v1/me/data") }
    public func deleteMe(password: String, confirm: String) async throws {
        _ = try await secret("/v1/me/delete", ["password": password, "confirm": confirm.trimmingCharacters(in: .whitespaces)])
    }

    public func accessTokens() async throws -> [AccessToken] { try AccessToken.list(try await authed("GET", "/v1/me/access-tokens")) }
    /// The new token, to show once.
    public func createAccessToken(password: String, name: String, scopes: [String], days: Int) async throws -> String {
        let d = try await secret("/v1/me/access-tokens", ["password": password, "name": name, "scopes": scopes, "days": days])
        guard !Doc.str(d["token"]).isEmpty else { throw ConnectionProblem("The brand did not send the token. Delete it from the list and try again.") }
        return Doc.str(d["token"])
    }
    public func deleteAccessToken(_ id: Int64) async throws { _ = try await authed("DELETE", "/v1/me/access-tokens/\(id)") }

    public func ownComputers() async throws -> [OwnComputer] { try OwnComputer.list(try await authed("GET", "/v1/me/computers")) }
    /// Which computer shows this code, to check before saying yes.
    public func lookComputer(code: String) async throws -> String {
        let d = try RawJSON.object(try await authed("POST", "/v1/me/computers/look", body: try RawJSON.data(["code": code])))
        let name = Doc.str(d["name"]), system = Doc.str(d["os"])
        return system.isEmpty ? name : "\(name) (\(system))"
    }
    public func pairComputer(code: String, password: String) async throws { _ = try await secret("/v1/me/computers/pair", ["code": code, "password": password]) }
    public func removeComputer(_ id: Int64) async throws { _ = try await authed("DELETE", "/v1/me/computers/\(id)") }

    /// Not saved yet means yes, as the hub reads it.
    public func sharesStats() async throws -> Bool { !Doc.isFalse(try RawJSON.object(try await authed("GET", "/v1/me/stats-consent"))["share_anonymized_stats"]) }
    public func setSharesStats(_ on: Bool) async throws -> Bool {
        !Doc.isFalse(try RawJSON.object(try await authed("PUT", "/v1/me/stats-consent", body: try RawJSON.data(["share_anonymized_stats": on])))["share_anonymized_stats"])
    }
}
