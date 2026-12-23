import AppKit
import DeskKit
import SwiftUI

/// What About asks, whichever app it is in.
typealias AppUpdater = AutoUpdaterService

/// Looks for a newer version when the app opens and every six hours after.
@MainActor
final class AutoUpdaterService: ObservableObject {
    struct Offer {
        var version: String
        var notes: String
        var mandatory: Bool
        var manifest: [String: Any]
    }

    @Published private(set) var offer: Offer?
    @Published private(set) var installing = false
    /// Why the last try to install did not work.
    @Published var problem: String?

    private let profile: DesktopBrandProfile
    private var checkFailed: String?
    private var timer: Task<Void, Never>?

    init(_ profile: DesktopBrandProfile) { self.profile = profile }

    var found: String? { offer?.version }
    var nothingFound: String {
        if profile.updateFeed.isEmpty { return "This build has no address to look for updates at." }
        return checkFailed.map { "The update check did not work: \($0)" } ?? "No newer version was found."
    }

    func start() {
        guard timer == nil, !profile.updateFeed.isEmpty else { return }
        timer = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 4_000_000_000)
            while !Task.isCancelled {
                await self?.check()
                try? await Task.sleep(nanoseconds: 6 * 3600 * 1_000_000_000)
            }
        }
    }

    func check(force: Bool = false) async {
        guard !profile.updateFeed.isEmpty, !installing else { return }
        do {
            let answer = try await DesktopEngine.checkUpdate(feed: profile.updateFeed, version: profile.version, code: profile.versionCode)
            checkFailed = nil
            guard RawJSON.bool(answer["update_available"]) == true, let manifest = answer["manifest"] as? [String: Any] else { offer = nil; return }
            offer = Offer(version: manifest["version"] as? String ?? "", notes: manifest["release_notes"] as? String ?? "",
                          mandatory: RawJSON.bool(answer["mandatory"]) ?? false, manifest: manifest)
        } catch { checkFailed = error.localizedDescription }
    }

    func later() { if offer?.mandatory == false { offer = nil } }

    func install() async {
        guard let offer, !installing else { return }
        installing = true
        problem = nil
        let folder = (FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first ?? FileManager.default.temporaryDirectory)
            .appendingPathComponent("\(profile.brand.id)-updates", isDirectory: true)
        do {
            try await DesktopEngine.installUpdate(offer.manifest, into: folder.path)
            // `installing` stays on, so quitting does not ask again.
            // Asked for from outside this task: while quitting waits for the engine, nothing queued behind a running task would get its turn.
            NSApp.perform(#selector(NSApplication.terminate(_:)), with: nil, afterDelay: 0)
        } catch {
            problem = "The update was not installed: \(error.localizedDescription)"
            installing = false
        }
    }
}

struct MacUpdateBanner: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var updater: AppUpdater
    @State private var asking = false

    var body: some View {
        if let offer = updater.offer {
            VStack(alignment: .leading, spacing: Theme.Space.xs) {
                HStack(spacing: Theme.Space.s) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("\(offer.mandatory ? "Required update" : "Update available"): \(offer.version)").textRole(.titleS)
                        if !offer.notes.isEmpty { Text(offer.notes).textRole(.bodyS).foregroundStyle(Theme.textMuted).lineLimit(2) }
                    }
                    Spacer(minLength: 0)
                    Button(updater.installing ? "Updating\u{2026}" : "Update") {
                        if model.localEngineRunning { asking = true } else { Task { await updater.install() } }
                    }
                    .buttonStyle(.borderedProminent).foregroundStyle(Theme.onAccent).disabled(updater.installing)
                    if !offer.mandatory { Button("Later") { updater.later() }.disabled(updater.installing) }
                }
                if let problem = updater.problem { ProblemLine(problem) }
            }
            .padding(.horizontal, Theme.Space.m)
            .padding(.vertical, Theme.Space.s)
            .background(Theme.surfaceRaised)
            .confirmationDialog("Update now?", isPresented: $asking, titleVisibility: .visible) {
                Button("Update and open again") { Task { await updater.install() } }
                Button("Not now", role: .cancel) {}
            } message: {
                Text("The app closes to update, and trading is disarmed. Stops and targets stay at your broker. Arm again when it has opened.")
            }
        }
    }
}
