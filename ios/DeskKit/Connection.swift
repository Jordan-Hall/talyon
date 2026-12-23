import Foundation

/// Where the app's engine is.
public enum ConnectionMode: String, Codable, CaseIterable {
    /// The owner's desk runs the engine; this app is a window onto it.
    case desk
    /// The engine runs inside this app, and only while the app is open.
    case inApp
}

/// How an in-app engine reaches the broker: one of these, chosen by the owner.
/// Native MT5 and the MT5 web terminal are separate choices; neither ever
/// stands in for the other.
public enum BrokerKind: String, CaseIterable {
    case native
    case webterm
    case bridge

    public var label: String {
        switch self {
        case .native: return "Native MT5"
        case .webterm: return "MT5 web terminal"
        case .bridge: return "MT5 bridge"
        }
    }

    /// One line on what the choice means.
    public var explanation: String {
        switch self {
        case .native: return "Connects the way the MT5 desktop terminal does, straight to the broker's servers. Needs this account's connection profile."
        case .webterm: return "Signs in through the broker's MT5 web terminal, the service the browser version uses. Needs only login, server and password."
        case .bridge: return "Goes through the MT5 terminal on your computer, which must stay on."
        }
    }

    /// A saved choice this build can honour, or nil: never another kind in its place.
    public static func saved(_ raw: String?, bridgeAllowed: Bool) -> BrokerKind? {
        guard let kind = raw.flatMap(BrokerKind.init(rawValue:)) else { return nil }
        return kind == .bridge ? nil : kind
    }
}

/// How an in-app engine reaches the broker.
public enum BrokerLink: Equatable {
    /// An MT5 terminal bridge (Talyon only).
    case bridge(url: String, token: String)
    /// The MT5 web terminal: account, server and password alone.
    case webTerminal(login: Int64, server: String, password: String)
    /// Native MT5: the broker's own servers, with this account's connection
    /// profile written to `profilePath`.
    case native(address: String, login: Int64, server: String, password: String, clientBuild: Int, profilePath: String)
}

/// The JSON host config for gd_start, shaped like the one the Android app
/// builds (ConnectionConfig.host): loopback on a random port, a per-launch
/// token, and never armed on start.
public func inAppHostConfig(engineId: String, token: String, dataDir: String, link: BrokerLink) throws -> Data {
    var transport: [String: Any]
    switch link {
    case .bridge:
        throw ConnectionProblem("The MT5 terminal bridge is retired. Choose native MT5 or the MT5 web terminal.")
    case let .webTerminal(login, server, password):
        guard login > 0, !server.trimmingCharacters(in: .whitespaces).isEmpty, !password.isEmpty else {
            throw ConnectionProblem("Enter your MT5 login, server and password")
        }
        transport = ["kind": "web_term", "login": login, "server": server.trimmingCharacters(in: .whitespaces), "password": password]
    case let .native(address, login, server, password, clientBuild, profilePath):
        guard !address.trimmingCharacters(in: .whitespaces).isEmpty, !profilePath.isEmpty, login > 0,
              !server.trimmingCharacters(in: .whitespaces).isEmpty else {
            throw ConnectionProblem("Native MT5 needs this account's connection profile. Use it on \(DeviceWords.this) from your hub account first.")
        }
        guard !password.isEmpty else { throw ConnectionProblem("Enter this account's MT5 password") }
        transport = ["kind": "mt5_native", "address": address.trimmingCharacters(in: .whitespaces), "login": login,
                     "server": server.trimmingCharacters(in: .whitespaces), "password": password,
                     "client_build": clientBuild, "login_profile_path": profilePath]
    }
    let config: [String: Any] = [
        "engine_id": engineId,
        "bind": "127.0.0.1:0",
        "token": token,
        "data_dir": dataDir,
        "require_fresh_arm": true,
        "transport": transport,
    ]
    return try JSONSerialization.data(withJSONObject: config, options: [.sortedKeys])
}

/// A native connection bundle, as the hub serves it for a registered account
/// and as the Android app imports it: the broker address and a login profile
/// bound to one account and server.
public struct NativeBundle: Equatable {
    public var address: String
    public var login: Int64
    public var server: String
    public var clientBuild: Int
    /// The profile object, exactly as gd-core reads it from a file.
    public var profile: Data

    /// The only client build the native engine computes login answers for.
    public static let supportedBuild = 6182

    /// Checks the bundle the way the Android app does and refuses anything
    /// the engine would not accept.
    public static func parse(_ data: Data) throws -> NativeBundle {
        let hint = "ask for this server's profile again"
        guard data.count <= 64 * 1024 else { throw ConnectionProblem("The connection profile is too large") }
        guard let bundle = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let profile = bundle["profile"] as? [String: Any] else {
            throw ConnectionProblem("This is not a native connection profile; \(hint)")
        }
        let address = (bundle["address"] as? String)?.trimmingCharacters(in: .whitespaces) ?? ""
        guard !address.isEmpty else { throw ConnectionProblem("The profile has no broker address; \(hint)") }
        let obsolete = Set(profile.keys).intersection(["f28", "f35", "f28_hash", "f35_hash"])
        guard obsolete.isEmpty else { throw ConnectionProblem("This profile is from an older version; \(hint)") }
        guard Set(profile.keys) == ["client_build", "server_build", "environment", "account"] else {
            throw ConnectionProblem("The profile's fields are not the ones this app supports; \(hint)")
        }
        guard let build = (profile["client_build"] as? NSNumber)?.intValue, build == supportedBuild else {
            throw ConnectionProblem("This app supports native client build \(supportedBuild); the profile is for another")
        }
        guard let account = profile["account"] as? [String: Any],
              let login = (account["login"] as? NSNumber)?.int64Value, login > 0,
              let server = account["server"] as? String, !server.isEmpty else {
            throw ConnectionProblem("The profile has no account identity; \(hint)")
        }
        let body = try JSONSerialization.data(withJSONObject: profile, options: [.sortedKeys])
        return NativeBundle(address: address, login: login, server: server, clientBuild: build, profile: body)
    }
}

public struct ConnectionProblem: Error, LocalizedError, Equatable {
    public var message: String
    public init(_ message: String) { self.message = message }
    public var errorDescription: String? { message }
}

/// Secrets live in the Keychain; the app supplies the real store and tests a fake.
public protocol SecretStore {
    func read(_ key: String) -> String?
    func write(_ key: String, _ value: String?)
}
