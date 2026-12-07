import Foundation

public struct NativeProfileImport: Sendable {
    public let server: String
    public let broker: String
    private let template: Upload

    private struct Account: Decodable { let server: String }
    private struct Source: Decodable {
        let client_build: Int64
        let server_build: Int64
        let environment: String
        let account: Account?
    }
    private struct Document: Decodable {
        let server: String?
        let broker: String?
        let address: String
        let client_build: Int64?
        let server_build: Int64?
        let environment: String?
        let profile: Source?
    }
    private struct Upload: Encodable, Sendable {
        let server: String
        let broker: String
        let address: String
        let client_build: Int64
        let server_build: Int64
        let environment: String
    }

    public static func read(_ file: FileHandle) throws -> NativeProfileImport {
        var data = Data()
        while data.count <= 65536 {
            guard let chunk = try file.read(upToCount: min(4096, 65537 - data.count)), !chunk.isEmpty else { break }
            data.append(chunk)
        }
        return try parse(data)
    }

    public static func parse(_ data: Data) throws -> NativeProfileImport {
        guard (1...65536).contains(data.count), String(data: data, encoding: .utf8) != nil else {
            throw ConnectionProblem("Choose a UTF-8 JSON profile of at most 64 KiB.")
        }
        let root: [String: Any]
        let document: Document
        do {
            guard let object = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
                throw ConnectionProblem("The profile must be a JSON object.")
            }
            root = object
            document = try JSONDecoder().decode(Document.self, from: data)
        } catch { throw ConnectionProblem("Invalid profile JSON.") }
        let source: Source
        let server: String
        if root.keys.contains("profile") {
            guard let profile = document.profile, let account = profile.account else {
                throw ConnectionProblem("Invalid exported profile bundle.")
            }
            source = profile
            server = account.server
        } else {
            guard let name = document.server, let client = document.client_build,
                  let build = document.server_build, let environment = document.environment else {
                throw ConnectionProblem("Missing native profile fields.")
            }
            server = name
            source = Source(client_build: client, server_build: build, environment: environment, account: nil)
        }
        let broker = document.broker ?? ""
        if root.keys.contains("broker") && root["broker"] as? String == nil {
            throw ConnectionProblem("Invalid broker name.")
        }
        guard !server.isEmpty, server.utf16.count <= 127,
              server.unicodeScalars.allSatisfy({ !CharacterSet.controlCharacters.contains($0) }),
              source.client_build == 6182, (1...65535).contains(source.server_build),
              (1...16384).contains(source.environment.utf8.count) else {
            throw ConnectionProblem("Invalid broker server, native builds or environment.")
        }
        let address = document.address.trimmingCharacters(in: .whitespacesAndNewlines)
        let allowedHost = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-[]:")
        guard (1...1024).contains(address.utf8.count), address.split(separator: ",", omittingEmptySubsequences: false).allSatisfy({ part in
            let endpoint = String(part).trimmingCharacters(in: .whitespacesAndNewlines)
            guard let separator = endpoint.lastIndex(of: ":") else { return false }
            let host = endpoint[..<separator]
            let port = endpoint[endpoint.index(after: separator)...]
            guard !host.isEmpty, host.unicodeScalars.allSatisfy({ allowedHost.contains($0) }),
                  let number = UInt16(port), number > 0 else { return false }
            return true
        }) else { throw ConnectionProblem("Invalid broker address.") }
        return NativeProfileImport(server: server, broker: broker, template: Upload(server: server, broker: broker,
            address: address, client_build: source.client_build, server_build: source.server_build, environment: source.environment))
    }

    public func uploadPayload() throws -> Data {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        return try encoder.encode(template)
    }
}
