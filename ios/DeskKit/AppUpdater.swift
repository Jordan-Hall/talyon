import Foundation

/// Release feed record served at `<hub>/pkg/ios/latest.json` so native iOS apps
/// (App Store & TestFlight builds) notify users automatically when a newer release
/// or mandatory upgrade ships.
public struct IOSReleaseManifest: Codable, Equatable, Sendable {
    public let brand: String
    public let version: String
    public let buildNumber: Int
    public let mandatory: Bool
    public let minSupportedBuild: Int
    public let releaseNotes: String
    public let updateURL: String

    enum CodingKeys: String, CodingKey {
        case brand, version, mandatory
        case buildNumber = "build_number"
        case minSupportedBuild = "min_supported_build"
        case releaseNotes = "release_notes"
        case updateURL = "update_url"
    }

    public init(
        brand: String,
        version: String,
        buildNumber: Int,
        mandatory: Bool = false,
        minSupportedBuild: Int = 0,
        releaseNotes: String = "",
        updateURL: String
    ) {
        self.brand = brand
        self.version = version
        self.buildNumber = buildNumber
        self.mandatory = mandatory
        self.minSupportedBuild = minSupportedBuild
        self.releaseNotes = releaseNotes
        self.updateURL = updateURL
    }
}

public struct IOSUpdateOffer: Equatable, Sendable {
    public let manifest: IOSReleaseManifest
    public let mandatory: Bool

    public var destinationURL: URL? {
        guard let url = URL(string: manifest.updateURL),
              url.scheme?.lowercased() == "https"
        else { return nil }
        return url
    }
}

public enum IOSAppUpdateChecker {
    /// Returns true if `remoteVersion` (dot-separated integers) is strictly newer than `currentVersion`.
    public static func isNewer(
        currentVersion: String,
        currentBuild: Int,
        manifest: IOSReleaseManifest
    ) -> Bool {
        if manifest.buildNumber > 0 && currentBuild > 0 && manifest.buildNumber != currentBuild {
            return manifest.buildNumber > currentBuild
        }
        let cur = currentVersion.split(separator: ".").compactMap { Int($0) }
        let rem = manifest.version.split(separator: ".").compactMap { Int($0) }
        let n = max(cur.count, rem.count)
        for i in 0..<n {
            let a = i < cur.count ? cur[i] : 0
            let b = i < rem.count ? rem[i] : 0
            if a != b { return b > a }
        }
        return false
    }

    public static func check(
        feedURL: URL,
        currentVersion: String,
        currentBuild: Int,
        session: URLSession = .shared
    ) async -> IOSUpdateOffer? {
        guard feedURL.scheme?.lowercased() == "https" else { return nil }
        var req = URLRequest(url: feedURL)
        req.cachePolicy = .reloadIgnoringLocalCacheData
        req.timeoutInterval = 12
        guard let (data, resp) = try? await session.data(for: req),
              let http = resp as? HTTPURLResponse,
              (200..<300).contains(http.statusCode),
              let manifest = try? JSONDecoder().decode(IOSReleaseManifest.self, from: data)
        else { return nil }

        guard isNewer(currentVersion: currentVersion, currentBuild: currentBuild, manifest: manifest) else {
            return nil
        }
        let must = manifest.mandatory || (manifest.minSupportedBuild > 0 && currentBuild > 0 && currentBuild < manifest.minSupportedBuild)
        return IOSUpdateOffer(manifest: manifest, mandatory: must)
    }
}
