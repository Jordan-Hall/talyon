import Foundation

public final class NativeProfileImportReviews {
    private struct Entry {
        let token: String
        let profile: NativeProfileImport
        let member: Int64
        let tenant: String
        let session: AnyObject
        let created: Int64
    }
    private let lock = NSLock()
    private var pending: Entry?
    private static let ttlMs: Int64 = 300000

    public init() {}

    public func review(_ profile: NativeProfileImport, member: Int64, tenant: String, session: AnyObject, elapsedMs: Int64) throws -> Data {
        lock.lock(); defer { lock.unlock() }
        guard member > 0, !tenant.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              elapsedMs >= 0, elapsedMs <= Int64.max - Self.ttlMs else {
            throw ConnectionProblem("Invalid import review identity or time.")
        }
        let entry = Entry(token: UUID().uuidString.lowercased(), profile: profile, member: member,
                          tenant: tenant, session: session, created: elapsedMs)
        let metadata = try JSONSerialization.data(withJSONObject: ["token": entry.token,
            "server": profile.server, "broker": profile.broker, "tenant": tenant, "expires_in_ms": Self.ttlMs] as [String: Any])
        pending = entry
        return metadata
    }

    public func consume(_ token: String, member: Int64, tenant: String, session: AnyObject, elapsedMs: Int64) throws -> NativeProfileImport {
        lock.lock(); defer { lock.unlock() }
        guard let entry = pending else { throw ConnectionProblem("Choose and review a profile again.") }
        guard entry.token == token else { throw ConnectionProblem("The import review changed.") }
        pending = nil
        guard entry.member == member, entry.tenant == tenant, entry.session === session else {
            throw ConnectionProblem("The reviewed member or Hub brand changed.")
        }
        guard elapsedMs >= entry.created, elapsedMs - entry.created < Self.ttlMs else {
            throw ConnectionProblem("The import review expired.")
        }
        return entry.profile
    }

    public func clear() {
        lock.lock(); defer { lock.unlock() }
        pending = nil
    }
}
