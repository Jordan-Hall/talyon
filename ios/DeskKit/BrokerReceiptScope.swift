import Foundation
import CryptoKit

public extension Notification.Name {
    static let brokerReceiptsChanged = Notification.Name("DeskBrokerReceiptsChanged")
}

enum BrokerReceiptLocks {
    private static let registry = NSLock()
    private static var files: [String: NSLock] = [:]
    static func forFile(_ file: URL) -> NSLock {
        registry.lock(); defer { registry.unlock() }
        let key = file.standardizedFileURL.path
        if let existing = files[key] { return existing }
        let lock = NSLock()
        files[key] = lock
        return lock
    }
}

enum BrokerReceiptFiles {
    static let maximumBytes = 32 * 1024 * 1024
    static func read(_ file: URL) throws -> Data {
        if let size = try file.resourceValues(forKeys: [.fileSizeKey]).fileSize, size > maximumBytes { throw ReceiptFileProblem.tooLarge }
        let handle = try FileHandle(forReadingFrom: file)
        defer { try? handle.close() }
        var data = Data()
        while let chunk = try handle.read(upToCount: min(4096, maximumBytes + 1 - data.count)), !chunk.isEmpty {
            data.append(chunk)
            guard data.count <= maximumBytes else { throw ReceiptFileProblem.tooLarge }
        }
        return data
    }
    static func write(_ data: Data, to file: URL) throws {
        guard data.count <= maximumBytes else { throw ReceiptFileProblem.tooLarge }
        try data.write(to: file, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
        DispatchQueue.main.async { NotificationCenter.default.post(name: .brokerReceiptsChanged, object: nil) }
    }
    private enum ReceiptFileProblem: LocalizedError {
        case tooLarge
        var errorDescription: String? { "The saved broker requests are too large to read safely. The original file has been preserved." }
    }
}

public struct BrokerReceiptScope: Codable, Hashable {
    public let brand: String
    public let accountMode: String?
    public let hub: String?
    public let tenant: String?
    public let member: Int64?

    public init(brand: String, accountMode: String?, hub: String? = nil, tenant: String? = nil, member: Int64? = nil) {
        self.brand = brand; self.accountMode = accountMode; self.hub = hub; self.tenant = tenant; self.member = member
    }

    public static func capture(brand: String, accountMode: String?, source: SignalSource?) -> BrokerReceiptScope {
        let fingerprint = (source?.hubId).map { SHA256.hash(data: Data($0.utf8)).map { String(format: "%02x", $0) }.joined() }
        return BrokerReceiptScope(brand: brand, accountMode: accountMode, hub: fingerprint, tenant: source?.tenantId, member: source?.memberId)
    }
}
