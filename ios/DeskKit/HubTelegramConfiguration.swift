import Foundation

public enum HubTelegramConfiguration {
    private struct Response: Decodable {
        let username: String?
        let groups: [Group]
        let version: String
    }
    private struct Group: Codable {
        let chat_id: String
        let title: String
        let invite_link: String
    }

    public static func response(_ data: Data, after expectedVersion: String? = nil) throws -> Data {
        let value = try JSONDecoder().decode(Response.self, from: data)
        let groups: [[String: Any]] = try value.groups.map { group in
            guard let id = Int64(group.chat_id), id != 0, String(id) == group.chat_id else { throw invalid() }
            return ["chat_id": group.chat_id, "title": group.title, "invite_link": group.invite_link]
        }
        guard let version = Int64(value.version), version >= 0, String(version) == value.version else { throw invalid() }
        if let expectedVersion {
            guard let expected = Int64(expectedVersion), expected >= 0, String(expected) == expectedVersion,
                  version > expected else { throw HubError(status: 502, message: "The Telegram save is unconfirmed. Refresh before reviewing again.") }
        }
        return try JSONSerialization.data(withJSONObject: ["username": value.username as Any? ?? NSNull(), "groups": groups, "version": value.version] as [String: Any], options: [.sortedKeys])
    }

    public static func request(tokenAction: String, token: String, groups: String) throws -> Data {
        guard groups.utf8.count <= 2 * 1024 * 1024 else { throw invalid() }
        let reviewed = try JSONDecoder().decode([Group].self, from: Data(groups.utf8))
        guard reviewed.count <= 100 else { throw invalid() }
        var ids = Set<Int64>()
        let normalized = try reviewed.map { row -> Group in
            guard let id = Int64(row.chat_id), id != 0, String(id) == row.chat_id, ids.insert(id).inserted,
                  row.title.unicodeScalars.count <= 200, row.invite_link.utf8.count <= 2048,
                  !row.title.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) }),
                  !row.invite_link.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) }) else { throw invalid() }
            if !row.invite_link.isEmpty {
                guard let link = URLComponents(string: row.invite_link), link.scheme == "https",
                      ["t.me", "telegram.me"].contains(link.host?.lowercased() ?? ""),
                      link.user == nil, link.password == nil, link.port == nil, link.fragment == nil else { throw invalid() }
            }
            return Group(chat_id: String(id), title: row.title, invite_link: row.invite_link)
        }
        let secret = token.trimmingCharacters(in: .whitespacesAndNewlines)
        guard secret.utf8.count <= 512, !secret.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) || CharacterSet.whitespacesAndNewlines.contains($0) }) else { throw invalid() }
        var body: [String: Any] = ["groups": try JSONSerialization.jsonObject(with: JSONEncoder().encode(normalized)), "token_action": tokenAction]
        switch tokenAction {
        case "preserve": guard secret.isEmpty else { throw invalid() }
        case "change": guard !secret.isEmpty else { throw invalid() }; body["bot_token"] = secret
        case "clear": guard secret.isEmpty, normalized.isEmpty else { throw invalid() }
        default: throw invalid()
        }
        return try JSONSerialization.data(withJSONObject: body, options: [.sortedKeys])
    }

    private static func invalid() -> HubError { HubError(status: 400, message: "Choose unique Telegram group IDs, valid invite links and a valid bot token.") }
}
