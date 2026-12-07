import AppKit
import Foundation

struct AvailableMacUpdate: Equatable {
    let version: String
    let mandatory: Bool
    let releaseNotes: String
    let installerType: String
    let manifestJSON: String
}

@MainActor
final class AutoUpdaterService: ObservableObject {
    @Published var availableUpdate: AvailableMacUpdate?
    @Published var statusNote: String?
    @Published var isApplying = false

    private let feedURL: String
    private let currentVersion: String
    private let currentVersionCode: UInt64
    private let downloadDir: String
    private var periodicTask: Task<Void, Never>?

    init(brand: DesktopBrandProfile) {
        if let explicit = brand.updateFeedUrl, !explicit.isEmpty {
            self.feedURL = explicit
        } else if !brand.hubUrl.isEmpty {
            self.feedURL = "\(brand.hubUrl.trimmingCharacters(in: CharacterSet(charactersIn: "/")))/pkg/macos/latest.json"
        } else {
            self.feedURL = ""
        }
        self.currentVersion = (Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String)
            ?? brand.appVersion
            ?? "1.0.0"
        self.currentVersionCode = brand.appVersionCode ?? 10000
        let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSTemporaryDirectory())
        self.downloadDir = caches.appendingPathComponent("\(brand.id)-updates", isDirectory: true).path
    }

    func startBackgroundChecks() {
        guard !feedURL.isEmpty else { return }
        periodicTask?.cancel()
        periodicTask = Task {
            try? await Task.sleep(nanoseconds: 4_000_000_000)
            while !Task.isCancelled {
                await checkNow(silent: true)
                try? await Task.sleep(nanoseconds: 6 * 3600 * 1_000_000_000)
            }
        }
    }

    func checkNow(silent: Bool = false) async {
        guard !feedURL.isEmpty else { return }
        let url = feedURL
        let ver = currentVersion
        let code = currentVersionCode
        let raw = await Task.detached(priority: .utility) {
            GDDesktopClient.shared.checkUpdateJSON(feedURL: url, currentVersion: ver, currentVersionCode: code)
        }.value

        guard let data = raw.data(using: .utf8),
              let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              (obj["update_available"] as? Bool) == true,
              let manifest = obj["manifest"] as? [String: Any],
              let manifestData = try? JSONSerialization.data(withJSONObject: manifest),
              let manifestJSON = String(data: manifestData, encoding: .utf8)
        else {
            if !silent { statusNote = "Up to date (v\(currentVersion))" }
            return
        }

        let version = manifest["version"] as? String ?? ""
        let mandatory = obj["mandatory"] as? Bool ?? false
        let notes = manifest["release_notes"] as? String ?? ""
        let kind = manifest["installer_type"] as? String ?? "macos_zip"
        availableUpdate = AvailableMacUpdate(
            version: version,
            mandatory: mandatory,
            releaseNotes: notes,
            installerType: kind,
            manifestJSON: manifestJSON
        )
    }

    func downloadAndApply() async {
        guard let update = availableUpdate, !isApplying else { return }
        isApplying = true
        statusNote = "Downloading & verifying v\(update.version)..."
        let dir = downloadDir
        let result: (Bool, String) = await Task.detached(priority: .userInitiated) {
            let dlRaw = GDDesktopClient.shared.downloadUpdateJSON(manifestJSON: update.manifestJSON, destDir: dir)
            guard let data = dlRaw.data(using: .utf8),
                  let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let path = obj["path"] as? String, !path.isEmpty
            else {
                return (false, "Download failed: \(GDDesktopClient.shared.lastError())")
            }
            let kind = obj["installer_type"] as? String ?? update.installerType
            let ok = GDDesktopClient.shared.applyUpdate(filePath: path, installerType: kind)
            return ok
                ? (true, "Installing v\(update.version) and relaunching...")
                : (false, "Update failed: \(GDDesktopClient.shared.lastError())")
        }.value

        statusNote = result.1
        isApplying = false
        if result.0 {
            NSApplication.shared.terminate(nil)
        }
    }
}
