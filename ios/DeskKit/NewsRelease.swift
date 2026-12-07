import CryptoKit
import Foundation

public struct NewsRelease: Decodable {
    public let title: String
    public let currency: String
    public let importance: String
    public let actual: String
    public let forecast: String?
    public let previous: String?
    public let releaseId: String?
    public let scheduledTs: Int64?

    private enum CodingKeys: String, CodingKey {
        case title, currency, importance, actual, forecast, previous
        case releaseId = "release_id", scheduledTs = "scheduled_ts"
    }

    public init(from decoder: Decoder) throws {
        let fields = try decoder.container(keyedBy: CodingKeys.self)
        title = try fields.decode(String.self, forKey: .title)
        currency = try fields.decode(String.self, forKey: .currency)
        importance = try fields.decode(String.self, forKey: .importance)
        actual = try fields.decode(String.self, forKey: .actual)
        forecast = try fields.decodeIfPresent(String.self, forKey: .forecast)
        previous = try fields.decodeIfPresent(String.self, forKey: .previous)
        if fields.contains(.releaseId) || fields.contains(.scheduledTs) {
            let id = try fields.decode(String.self, forKey: .releaseId)
            let time = try fields.decode(Int64.self, forKey: .scheduledTs)
            guard id.utf8.count == 69, id.range(of: #"^news-[0-9a-f]{64}$"#, options: .regularExpression) != nil, time > 0 else {
                throw DecodingError.dataCorruptedError(forKey: .releaseId, in: fields, debugDescription: "Invalid news release identity")
            }
            releaseId = id; scheduledTs = time
        } else { releaseId = nil; scheduledTs = nil }
    }

    public func notification(minimum: String) -> (title: String, body: String)? {
        let levels = ["low": 0, "all": 0, "medium": 1, "medium_high": 1, "high": 2]
        guard let rank = levels[importance.lowercased()], let threshold = levels[minimum], rank >= threshold,
              !title.isEmpty, title.count <= 300, currency.count <= 12,
              let figure = Double(actual), figure.isFinite,
              !title.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) }),
              !currency.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) }) else { return nil }
        let heading = currency.isEmpty ? title : "\(currency) · \(title)"
        let comparison = forecast.flatMap { value -> String? in
            guard let number = Double(value), number.isFinite else { return nil }; return value
        }
        return (heading, comparison.map { "Actual \(actual) vs forecast \($0)" } ?? "Actual \(actual)")
    }

    public func identifier(brand: String, login: Int64, server: String, mode: String, day: Int64) -> String {
        let identity = releaseId.map { [$0] } ?? [String(day), title, currency, importance, actual, forecast ?? ""]
        let values = [brand, String(login), server, mode] + identity
        let data = (try? JSONEncoder().encode(values)) ?? Data()
        return "news-" + SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
    }
}
