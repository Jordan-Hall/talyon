import Foundation

public struct HubReviewScope: Encodable, Equatable {
    public let tenant: String
    public let memberId: String
    public let hub: String
    public let session: String

    public init(tenant: String, memberId: String, hub: String, session: String) throws {
        guard !tenant.isEmpty, tenant.utf8.count <= 128,
              !tenant.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) }),
              let member = Int64(memberId), member > 0, String(member) == memberId,
              hub.range(of: "^[a-f0-9]{64}$", options: .regularExpression) != nil,
              UUID(uuidString: session) != nil else { throw HubReviewScopeProblem.invalid }
        self.tenant = tenant; self.memberId = memberId; self.hub = hub; self.session = session
    }

    public static func parse(_ text: String) throws -> HubReviewScope {
        guard text.utf8.count <= 2048 else { throw HubReviewScopeProblem.invalid }
        struct Input: Decodable { let tenant: String; let memberId: String; let hub: String; let session: String }
        let value = try JSONDecoder().decode(Input.self, from: Data(text.utf8))
        return try HubReviewScope(tenant: value.tenant, memberId: value.memberId, hub: value.hub, session: value.session)
    }
    public static func verified(tenant: String, serverMemberId: String, source: SignalSource, session: String, brand: String) throws -> HubReviewScope {
        guard source.kind == "hub", source.tenantId == tenant, let member = source.memberId,
              serverMemberId == String(member),
              let fingerprint = BrokerReceiptScope.capture(brand: brand, accountMode: nil, source: source).hub else { throw HubReviewScopeProblem.invalid }
        return try HubReviewScope(tenant: tenant, memberId: serverMemberId, hub: fingerprint, session: session)
    }
    public func require(_ reviewed: HubReviewScope, capabilities: [String], capability: String) throws {
        guard self == reviewed, capabilities.contains(capability) else { throw HubReviewScopeProblem.invalid }
    }
    public func json() throws -> Data { try JSONEncoder().encode(self) }
}

private enum HubReviewScopeProblem: LocalizedError {
    case invalid
    var errorDescription: String? { "The reviewed Hub identity or permission changed. Refresh and review again." }
}
