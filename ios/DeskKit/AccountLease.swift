import Foundation

// One device trades an MT5 account at a time, and the hub holds which. A
// device takes the lease before it arms, renews it every minute while armed
// and gives it up when it disarms. The rules are Android's:
// - another device holds it: this one does not arm, and says where it is;
// - the hub cannot be asked: this one arms, with a warning;
// - another device took it: this one disarms;
// - a renew only fails: this one keeps trading and keeps trying.

/// The MT5 account a lease is for: the login and the server, never a password.
public struct LeaseAccount: Equatable {
    public var login: Int64
    public var server: String
    public init(login: Int64, server: String) { self.login = login; self.server = server.trimmingCharacters(in: .whitespacesAndNewlines) }
    public var known: Bool { login > 0 && !server.isEmpty }
    public func same(_ other: LeaseAccount?) -> Bool {
        guard let other else { return false }
        return login == other.login && server.caseInsensitiveCompare(other.server) == .orderedSame
    }
}

public enum LeaseAnswer: Equatable {
    case granted
    /// This device holds it, and the person asked from another app that it disarm.
    case disarmAsked
    case heldElsewhere(String)
    case free
    /// The hub could not be asked.
    case unknown
    case noHub

    /// The answer to taking or renewing it.
    public static func taken(_ data: Data) -> LeaseAnswer {
        guard let d = try? RawJSON.object(data), let granted = RawJSON.bool(d["granted"]) else { return .unknown }
        if granted { return Doc.isTrue(d["disarm"]) ? .disarmAsked : .granted }
        return .heldElsewhere(Doc.str(Doc.obj(d["lease"])["device_name"]))
    }

    /// The answer to asking who has it.
    public static func held(_ data: Data) -> LeaseAnswer {
        guard let d = try? RawJSON.object(data), d["lease"] != nil else { return .unknown }
        guard Doc.has(d, "lease") else { return .free }
        let lease = Doc.obj(d["lease"])
        return Doc.isTrue(lease["mine"]) ? .granted : .heldElsewhere(Doc.str(lease["device_name"]))
    }

    /// Why this device may not arm; nil when it may.
    public var refusal: String? {
        guard case let .heldElsewhere(name) = self else { return nil }
        return "Armed on \(LeaseAnswer.device(name)). Disarm it there first."
    }

    public static let couldNotCheck = "Armed, but the app could not check whether another device is trading this account."

    /// Why this device has to disarm; nil when it may go on.
    public func ending(_ login: Int64) -> String? {
        switch self {
        case .disarmAsked: return "You disarmed \(login) from another of your devices. Stops at the broker still hold."
        case let .heldElsewhere(name):
            return "\(login) is now armed on \(LeaseAnswer.device(name)), and only one device trades an account at a time, so it was disarmed here. Stops at the broker still hold."
        default: return nil
        }
    }

    static func device(_ name: String) -> String {
        let t = name.trimmingCharacters(in: .whitespacesAndNewlines)
        return t.isEmpty ? "another device" : t
    }
}

/// An account one of this person's devices trades now.
public struct ArmedDevice: Identifiable, Equatable {
    public var account: LeaseAccount
    public var device: String
    public var mine: Bool
    public var disarming: Bool
    public var id: String { "\(account.login)@\(account.server)|\(device)" }
    public var words: String { disarming ? "Waiting for \(device) to disarm" : "Armed on \(device)" }

    public static func list(_ data: Data) throws -> [ArmedDevice] {
        Doc.docs(try RawJSON.object(data)["leases"]).map {
            ArmedDevice(account: LeaseAccount(login: Int64(Doc.num($0["login"])), server: Doc.str($0["server"])),
                        device: LeaseAnswer.device(Doc.str($0["device_name"])), mine: Doc.isTrue($0["mine"]), disarming: Doc.isTrue($0["disarming"]))
        }
    }
}

extension HubClient {
    private static func lease(_ account: LeaseAccount, _ device: String, _ name: String = "") throws -> Data {
        var d: JSONDoc = ["login": account.login, "server": account.server, "device_id": device] as [String: Any]
        if !name.isEmpty { d["device_name"] = name }
        return try RawJSON.data(d)
    }
    public func takeLease(_ account: LeaseAccount, device: String, name: String) async throws -> LeaseAnswer {
        .taken(try await authed("POST", "/v1/me/account-lease/take", body: try Self.lease(account, device, String(name.prefix(60)))))
    }
    public func readLease(_ account: LeaseAccount, device: String) async throws -> LeaseAnswer {
        .held(try await authed("GET", "/v1/me/account-lease?login=\(account.login)&server=\(Self.component(account.server))&device_id=\(Self.component(device))"))
    }
    public func releaseLease(_ account: LeaseAccount, device: String) async throws {
        _ = try await authed("POST", "/v1/me/account-lease/release", body: try Self.lease(account, device))
    }
    public func armedDevices(device: String) async throws -> [ArmedDevice] {
        try ArmedDevice.list(try await authed("GET", "/v1/me/account-leases?device_id=\(Self.component(device))"))
    }
    /// Asks the device that trades it to disarm. False when none does any more.
    public func askToDisarm(_ account: LeaseAccount) async throws -> Bool {
        let d = try RawJSON.object(try await authed("POST", "/v1/me/account-lease/disarm", body: try RawJSON.data(["login": account.login, "server": account.server] as [String: Any])))
        return Doc.isTrue(d["asked"])
    }
}
