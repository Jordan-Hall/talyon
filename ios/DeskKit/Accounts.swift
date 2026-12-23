import Foundation

/// An MT5 account this phone has signed in to. Its password and connection
/// profile are in the Keychain, never here.
public struct SavedMt5: Codable, Equatable, Identifiable {
    public var login: Int64
    public var server: String
    public init(login: Int64, server: String) { self.login = login; self.server = server }

    public var id: String { SavedMt5.id(login, server) }
    public var key: AccountKey { .mt5(login: login, server: server) }
    /// What its secrets and its refused login are filed under.
    public static func id(_ login: Int64, _ server: String) -> String {
        "\(login)@\(server.trimmingCharacters(in: .whitespaces).lowercased())"
    }

    /// By the broker's own naming. Anything that does not say so is real money.
    public static func looksReal(_ server: String) -> Bool {
        !["demo", "trial", "contest"].contains { server.lowercased().contains($0) }
    }
}

/// One line of the account list, MT5 and paper alike.
public struct AccountLine: Equatable, Identifiable {
    public var key: AccountKey
    public var name: String
    public var detail: String
    public var inUse: Bool
    /// This phone holds what it needs to connect; otherwise it asks for the password.
    public var ready: Bool
    /// The brand's record of it, for removing it there too.
    public var hubId: Int64?
    public var id: String { key.text }
}

public enum AccountList {
    public static func lines(saved: [SavedMt5], hub: [HubAccount], paper: [PaperAccount], used: AccountKey?) -> [AccountLine] {
        func isUsed(_ login: Int64, _ server: String) -> Bool {
            guard case let .mt5(l, s)? = used else { return false }
            return SavedMt5.id(l, s) == SavedMt5.id(login, server)
        }
        func kind(_ server: String) -> String { SavedMt5.looksReal(server) ? "Real money" : "Demo" }
        var out: [AccountLine] = saved.map { a in
            AccountLine(key: a.key, name: "MT5 \(a.login)", detail: "\(a.server) \u{00B7} \(kind(a.server))", inUse: isUsed(a.login, a.server), ready: true,
                        hubId: hub.first { SavedMt5.id($0.login, $0.server) == a.id }?.id)
        }
        let known = Set(saved.map(\.id))
        for a in hub where !known.contains(SavedMt5.id(a.login, a.server)) {
            out.append(AccountLine(key: .mt5(login: a.login, server: a.server), name: "MT5 \(a.login)",
                                   detail: "\(a.server) \u{00B7} \(kind(a.server))", inUse: isUsed(a.login, a.server), ready: false, hubId: a.id))
        }
        for p in paper {
            out.append(AccountLine(key: p.key, name: p.name, detail: "Paper \u{00B7} \(Format.number(p.balance)) \(p.currency) \u{00B7} \(p.statusWords)",
                                   inUse: used == p.key, ready: true, hubId: nil))
        }
        return out
    }
}

/// Why an MT5 account did not connect. Each says what happened, and only a
/// refused login is about the password.
public enum LoginFailure: Error, Equatable, LocalizedError {
    case noAnswer(server: String)
    case refused
    case notRead(server: String)
    case unknownServer(server: String)
    /// Something the broker or the engine said that is none of the above, in its own words.
    case other(String)

    public var title: String {
        switch self {
        case .noAnswer: return "No answer"
        case .refused: return "Login refused"
        case .notRead: return "Account not read"
        case .unknownServer: return "Server not found"
        case .other: return "Not connected"
        }
    }

    public var errorDescription: String? {
        switch self {
        case let .noAnswer(server): return "\(server) did not answer. The broker may be down for maintenance. Try again in a few minutes."
        case .refused: return "The login was refused. Check the account number, the password and the server, then connect again. It is not tried again by itself: repeated wrong tries can lock an account."
        case let .notRead(server): return "\(server) accepted the login, but the account could not be read. Try again later."
        case let .unknownServer(server): return "No MT5 server called \(server) was found. Pick it from the broker\u{2019}s list."
        case let .other(words): return words
        }
    }

    /// What the engine's own error means (crates/talyon-core/src/transport/mt5_native/worker.rs).
    public static func of(_ text: String, server: String) -> LoginFailure {
        let t = text.lowercased()
        if t.contains("login refused") { return .refused }
        if t.contains("another login for this account yet") {
            return .other("The broker is not taking another login for this account yet. Wait a few minutes, then try again.")
        }
        if t.contains("mt5 version the app cannot connect to") { return .other("This broker runs an MT5 version the app cannot connect to.") }
        if t.contains("needs a certificate") { return .other("This account needs a certificate to log in, which the app does not support.") }
        if t.contains("does not match this account") { return .other("The server does not match this account. Pick it from the broker\u{2019}s list again.") }
        if ["cannot reach", "dropped", "went silent", "timeout", "timed out", "deadline"].contains(where: t.contains) { return .noAnswer(server: server) }
        return .notRead(server: server)
    }
}

/// Watching the first login of an MT5 account, one reading at a time.
public enum LoginWatch: Equatable {
    case waiting, ready, failed(LoginFailure)

    /// How long a broker gets to answer.
    public static let patience: TimeInterval = 45

    public static func look(_ state: CoreState?, login: Int64, server: String, after seconds: TimeInterval) -> LoginWatch {
        let engine = state?.engine
        if engine?.transportUp == true, state?.login == login { return .ready }
        if let error = engine?.brokerError, !error.isEmpty {
            let failure = LoginFailure.of(error, server: server)
            // One dropped try is not an answer; a refusal is, at once.
            switch failure {
            case .noAnswer, .notRead: break
            default: return .failed(failure)
            }
            if seconds >= patience { return .failed(failure) }
        }
        guard seconds >= patience else { return .waiting }
        return .failed(engine?.transportUp == true ? .notRead(server: server) : .noAnswer(server: server))
    }
}
