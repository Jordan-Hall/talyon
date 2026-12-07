import Foundation
public struct JournalScreenshot: Sendable {
    public let bytes: Data
    public let mime: String
    public static let maximumBytes = 2 * 1024 * 1024
    public init(bytes: Data, declared: String = "") throws {
        guard !bytes.isEmpty, bytes.count <= Self.maximumBytes else { throw HubError(status: 400, message: "Choose an image up to 2 MB.") }
        let value = [UInt8](bytes.prefix(13))
        let mime: String
        if value.starts(with: [137,80,78,71,13,10,26,10]) { mime = "image/png" }
        else if value.starts(with: [255,216,255]) { mime = "image/jpeg" }
        else if bytes.count > 12, String(bytes: value.prefix(4), encoding: .ascii) == "RIFF", String(bytes: value.dropFirst(8).prefix(4), encoding: .ascii) == "WEBP" { mime = "image/webp" }
        else { throw HubError(status: 400, message: "Choose a PNG, JPEG or WebP image.") }
        var actual = declared.split(separator: ";").first.map(String.init)?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() ?? ""
        if actual == "image/jpg" { actual = "image/jpeg" }
        guard actual.isEmpty || actual == "application/octet-stream" || actual == mime else { throw HubError(status: 400, message: "The selected file type does not match its image bytes.") }
        self.bytes = bytes; self.mime = mime
    }
    public static func read(_ file: FileHandle, declared: String = "") throws -> JournalScreenshot {
        var bytes = Data()
        while bytes.count <= maximumBytes {
            guard let part = try file.read(upToCount: min(16384, maximumBytes + 1 - bytes.count)), !part.isEmpty else { break }
            bytes.append(part)
        }
        return try JournalScreenshot(bytes: bytes, declared: declared)
    }
}
