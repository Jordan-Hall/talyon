#if os(iOS)
import DeskKit
import LocalAuthentication
import SwiftUI
import UIKit

/// Asks for Face ID, Touch ID or the phone's passcode before the app is shown.
/// The lock has a window of its own, above every sheet and page.
@MainActor
final class AppLock: ObservableObject {
    static let on = "appLock.on", wait = "appLock.wait"

    @Published private(set) var locked: Bool
    @Published private(set) var problem: String?
    /// The phone has no passcode, so there is nothing to ask for.
    @Published private(set) var cannot = false
    private var window: UIWindow?
    private var left: Date?
    private var asking = false
    /// Asked by itself once for each lock; after that the button asks.
    private var asked = false

    private var enabled: Bool { UserDefaults.standard.bool(forKey: Self.on) }

    init() { locked = UserDefaults.standard.bool(forKey: AppLock.on) }

    /// Before the first screen shows. It asks once the app is in front.
    func start() { if locked { cover() } }

    func phase(_ phase: ScenePhase) {
        switch phase {
        case .background:
            guard enabled else { return }
            left = Date()
            // The app switcher keeps a picture of what is on the screen.
            cover()
        case .active:
            if enabled, !locked, AppLockRule.locks(away: left.map { Date().timeIntervalSince($0) }, wait: UserDefaults.standard.double(forKey: Self.wait)) {
                locked = true; asked = false; problem = nil
            }
            left = nil
            guard locked else { uncover(); return }
            cover()
            if !asked { ask() }
        default: break
        }
    }

    func ask() {
        guard locked, !asking else { return }
        asking = true; asked = true; problem = nil
        Task {
            switch await Self.confirm("Open your trading") {
            case .yes: locked = false; uncover()
            case .no: problem = "Not unlocked. Try again."
            case .unavailable: cannot = true
            }
            asking = false
        }
    }

    /// Only when the phone itself has no passcode any more.
    func turnOff() {
        guard cannot else { return }
        UserDefaults.standard.set(false, forKey: Self.on)
        cannot = false; locked = false
        uncover()
    }

    enum Answer { case yes, no, unavailable }
    static func confirm(_ why: String) async -> Answer {
        let context = LAContext()
        var error: NSError?
        guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) else {
            return (error as? LAError)?.code == .passcodeNotSet ? .unavailable : .no
        }
        return (try? await context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: why)) == true ? .yes : .no
    }

    private func cover() {
        guard window == nil, let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first else { return }
        let new = UIWindow(windowScene: scene)
        new.windowLevel = .alert + 1
        new.rootViewController = UIHostingController(rootView: AppLockView(lock: self))
        new.isHidden = false
        window = new
    }

    private func uncover() { window?.isHidden = true; window = nil }
}

private struct AppLockView: View {
    @ObservedObject var lock: AppLock
    @AppStorage(Appearance.key) private var appearance = Appearance.system.rawValue

    var body: some View {
        VStack(spacing: Theme.Space.l) {
            Image(systemName: "lock.fill").font(.largeTitle).foregroundStyle(Theme.textMuted).accessibilityHidden(true)
            Text(lock.locked ? "\(Theme.brand.name) is locked" : Theme.brand.name).textRole(.titleL)
            if let problem = lock.problem { ProblemLine(problem) }
            if lock.cannot {
                Text("This phone has no passcode, so there is nothing to unlock with. Set one in iOS Settings to keep the lock.").textRole(.bodyM).multilineTextAlignment(.center)
                WideButton("Turn the lock off") { lock.turnOff() }
            } else if lock.locked { WideButton("Unlock", .main) { lock.ask() } }
        }
        .padding(Theme.Space.xl)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Theme.background.ignoresSafeArea())
        .preferredColorScheme(Appearance(rawValue: appearance)?.scheme)
    }
}

/// The switch for it, on Appearance. Turning it on or off asks who you are.
struct AppLockCard: View {
    @AppStorage(AppLock.on) private var on = false
    @AppStorage(AppLock.wait) private var wait = 0.0
    @State private var busy = false
    @State private var problem: String?

    var body: some View {
        Card("App lock", note: "Asks for Face ID, Touch ID or your passcode when the app opens. Alerts still arrive while it is locked.") {
            SwitchRow("Lock this app", isOn: Binding(get: { on }, set: { change($0) })).disabled(busy)
            if on {
                Text("Lock again after leaving for").textRole(.bodyM)
                ChoiceList(options: AppLockRule.waits.map { (value: $0.0, label: $0.1) }, selection: $wait)
            }
            if let problem { ProblemLine(problem) }
        }
    }

    private func change(_ want: Bool) {
        busy = true; problem = nil
        Task {
            switch await AppLock.confirm(want ? "Lock this app" : "Stop locking this app") {
            case .yes: on = want
            case .no: problem = "Not changed: this phone did not confirm it is you."
            case .unavailable: if want { problem = "Set a passcode in iOS Settings first." } else { on = false }
            }
            busy = false
        }
    }
}
#endif
