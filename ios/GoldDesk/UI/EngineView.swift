import DeskKit
import LocalAuthentication
import SwiftUI

/// What the engine is connected to, whether it is armed, and where it runs.
/// Arming is the one action that lets money move on its own, so it is the
/// page's single bold control, behind a warning read every time and Face ID.
struct EngineView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @State private var armDialog = false
    @State private var uncertainOpen = false
    @AppStorage(Theme.colourBlindKey) private var colourBlind = false
    @AppStorage(Appearance.key) private var appearance = Appearance.system.rawValue
    @AppStorage(NewsReleaseAlerts.enabledKey) private var newsAlerts = false
    @AppStorage(NewsReleaseAlerts.importanceKey) private var newsImportance = "high"

    var body: some View {
        let state = model.state
        let engine = state?.engine
        let armed = engine?.armed == true
        List {
            Section {
                ArmedPanel(armed: armed, hint: EngineText.armHint(engine))
                    .listRowInsets(EdgeInsets())
                    .listRowBackground(Color.clear)
                if armed {
                    Button { Task { await model.disarm() } } label: {
                        Text("Disarm").textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap)
                    }
                    .buttonStyle(.bordered)
                } else {
                    Button { armDialog = true } label: {
                        Text("Arm the engine…").textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap)
                    }
                    .buttonStyle(.borderedProminent)
                    .foregroundStyle(Theme.onAccent)
                    .disabled(!model.connected)
                }
                if let summary = EngineText.uncertainSummary(engine?.uncertain ?? []) {
                    Button { uncertainOpen.toggle() } label: {
                        HStack(spacing: Theme.Space.s) {
                            ToneMark(tone: .caution, color: Theme.caution, size: 12)
                            Text(summary).textRole(.bodyM).foregroundStyle(Theme.text)
                        }
                        .frame(minHeight: Theme.minTap)
                    }
                    .buttonStyle(.plain)
                    if uncertainOpen {
                        ForEach(engine?.uncertain ?? [], id: \.self) { Text($0).textRole(.bodyS).foregroundStyle(Theme.textMuted) }
                    }
                }
            }
            .listRowSeparator(.hidden)

            Section {
                HealthRow(tone: model.connected ? .ok : .alarm, title: "Engine",
                          value: model.connected
                            ? "\(engine?.engineId ?? "connected")\(model.mode == .inApp ? " on this phone" : "")"
                            : "not answering\(model.lastError.map { ": \($0)" } ?? "")")
                if let state {
                    HealthRow(tone: state.engine.transportUp ? .ok : .alarm, title: "Broker link", value: EngineText.brokerLink(state.engine))
                    HealthRow(tone: .ok, title: "Account", value: "\(state.login) · \(state.server) · \(EngineText.accountKind(state))")
                    KeyValueRow(key: "Balance", value: "\(Format.number(state.balance)) \(state.currency)")
                    KeyValueRow(key: "Equity", value: "\(Format.number(state.equity)) \(state.currency)")
                    if let target = state.dailyTarget {
                        KeyValueRow(key: "Daily target", value: "\(Format.signed(target.gainPct)) % of \(Format.number(target.targetPct)) %\(target.hit ? " · reached" : "")")
                    }
                }
            } header: {
                Text("Health")
            }

            Section {
                KeyValueRow(key: "Engine runs on", value: model.mode == .desk ? "My desk" : "This phone")
                if model.mode == .desk {
                    KeyValueRow(key: "Desk", value: model.deskURL)
                } else {
                    KeyValueRow(key: "Engine", value: model.localEngineRunning ? "Runs while the app is open" : "Stopped")
                }
                Button("Reconnect") { Task { await model.connect() } }.disabled(model.connecting)
                Button("Change connection", role: .destructive) { Task { await model.disconnect() } }
            } header: {
                Text("Connection")
            }

            Section {
                Toggle("News release alerts", isOn: Binding(get: { newsAlerts }, set: { enabled in
                    Task { await model.setNewsAlertPreferences(enabled: enabled, importance: NewsReleaseAlerts.importance) }
                }))
                    .frame(minHeight: Theme.minTap)
                if newsAlerts {
                    Picker("Importance", selection: Binding(get: { NewsReleaseAlerts.normalizedImportance(newsImportance) }, set: { importance in
                        Task { await model.setNewsAlertPreferences(enabled: newsAlerts, importance: importance) }
                    })) {
                        Text("High only").tag("high")
                        Text("Medium and high").tag("medium_high")
                        Text("All releases").tag("all")
                    }
                }
            } header: { Text("News") } footer: {
                Text(model.newsAlertProblem ?? "Alerts show the published actual figure and forecast when the connected engine reports a release. The app needs a live connection; iOS may pause it in the background.")
            }

            Section {
                ChoiceBar(options: Appearance.allCases.map { (value: $0.rawValue, label: $0.label) }, selection: $appearance)
                    .listRowInsets(EdgeInsets(top: Theme.Space.s, leading: Theme.Space.l, bottom: Theme.Space.s, trailing: Theme.Space.l))
                Toggle("Colour-blind palette", isOn: $colourBlind)
                    .frame(minHeight: Theme.minTap)
            } header: {
                Text("Display")
            } footer: {
                Text("Colour-blind: blue and orange instead of green and red, a light yellow caution and a magenta alarm. Every figure is signed and every direction worded either way.")
            }

            Section {
                NavigationLink {
                    HubAccountView()
                } label: {
                    SettingsLinkLabel(title: "\(hub.brandName) account",
                                      summary: !hub.enabled ? "Not set up: the app works with your own desk only"
                                        : hub.signedIn ? "Signed in as \(hub.email)" : "Not signed in")
                }
            } header: {
                Text("Brand account")
            }

            AppSection()
        }
        .navigationTitle("Engine")
        .refreshable { await model.refresh() }
        .sheet(isPresented: $armDialog) { ArmSheet().presentationDetents([.medium, .large]) }
    }
}

/// The page's one bold statement: a filled accent panel with a solid disc when
/// armed, an outlined panel with a ring when not (docs/DESIGN.md, Armed panel).
struct ArmedPanel: View {
    var armed: Bool
    var hint: String

    var body: some View {
        HStack(alignment: .top, spacing: Theme.Space.m) {
            ZStack {
                if armed {
                    Circle().fill(Theme.onAccent)
                } else {
                    Circle().stroke(Theme.text, lineWidth: 2)
                }
            }
            .frame(width: 20, height: 20)
            .padding(.top, Theme.Space.xs)
            .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Theme.Space.xs) {
                Text(armed ? "Armed" : "Disarmed").textRole(.headline)
                Text(hint).textRole(.bodyM)
            }
            Spacer(minLength: 0)
        }
        .foregroundStyle(armed ? Theme.onAccent : Theme.text)
        .padding(Theme.Space.l)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: Theme.Radius.panel).fill(armed ? Theme.accent : Theme.surface))
        .overlay(RoundedRectangle(cornerRadius: Theme.Radius.panel).stroke(armed ? Color.clear : Theme.outline))
        .accessibilityElement(children: .combine)
    }
}

/// One line of desk health: its shape, what it is, and how it is.
struct HealthRow: View {
    var tone: StatusTone
    var title: String
    var value: String

    var body: some View {
        HStack(alignment: .center, spacing: Theme.Space.s) {
            ToneMark(tone: tone, color: tone == .ok ? Theme.textMuted : Theme.statusBackground(tone), size: 10)
            Text(title).foregroundStyle(Theme.textMuted)
            Spacer()
            Text(value).multilineTextAlignment(.trailing)
        }
        .textRole(.bodyL)
        .frame(minHeight: Theme.minTap)
        .accessibilityElement(children: .combine)
    }
}

/// The arm warning, as on Android, with its two acknowledgements.
struct ArmSheet: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var read = false
    @State private var real = false
    @State private var busy = false

    var body: some View {
        let state = model.state
        let looksReal = state?.looksReal ?? true
        NavigationStack {
            Form {
                Section {
                    Text(EngineText.armWarning).textRole(.bodyL)
                    Text("Account \(state.map { String($0.login) } ?? "unknown") on \(state?.server ?? "an unknown server"): \(state.map(EngineText.accountKind) ?? "real money")")
                        .textRole(.titleM)
                    Toggle("I have read this", isOn: $read).frame(minHeight: Theme.minTap)
                    if looksReal { Toggle("This is, or may be, real money", isOn: $real).frame(minHeight: Theme.minTap) }
                }
                Section {
                    Button {
                        busy = true
                        confirmIdentity {
                            Task {
                                if await model.arm(ArmAck(warningRead: read, realAccount: real)) { dismiss() }
                                busy = false
                            }
                        } failed: { busy = false }
                    } label: {
                        Text(busy ? "Arming…" : "Arm the engine").textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap)
                    }
                    .buttonStyle(.borderedProminent)
                    .foregroundStyle(Theme.onAccent)
                    .disabled(busy || !read || (looksReal && !real))
                    if let error = model.lastError { Text(error).textRole(.bodyS).foregroundStyle(Theme.caution) }
                }
            }
            .navigationTitle("Arm the engine?")
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Keep it disarmed") { dismiss() } } }
        }
    }

    /// Face ID, Touch ID or the passcode before arming: on a lost phone the
    /// desk connection alone must not be enough to let money move.
    private func confirmIdentity(_ run: @escaping () -> Void, failed: @escaping () -> Void) {
        let context = LAContext()
        var error: NSError?
        guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) else {
            // No passcode on the device: nothing to confirm with.
            run()
            return
        }
        context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: "Arm the engine") { ok, _ in
            DispatchQueue.main.async { ok ? run() : failed() }
        }
    }
}

/// The brand, the build and where updates come from.
struct AppSection: View {
    @EnvironmentObject private var model: AppModel
    @State private var desk: AppRelease?

    var body: some View {
        let info = Bundle.main.infoDictionary ?? [:]
        Section {
            KeyValueRow(key: "App", value: model.brand.name)
            KeyValueRow(key: "Version", value: "\(info["CFBundleShortVersionString"] as? String ?? "?") (\(info["CFBundleVersion"] as? String ?? "?"))")
            KeyValueRow(key: "Markets", value: model.brand.symbols.joined(separator: ", "))
            if let desk, desk.available, !model.brand.customerApp {
                KeyValueRow(key: "Desk Android build", value: desk.versionName.isEmpty ? String(desk.versionCode) : desk.versionName)
            }
            RiskDisclaimerText(brand: model.brand.name).padding(.vertical, 8)
        } header: {
            Text("App")
        } footer: {
            Text("Updates for this app come through TestFlight or the App Store.")
        }
        .task(id: model.client != nil) {
            guard model.mode == .desk, let client = model.client else { return }
            desk = try? await client.appLatest()
        }
    }
}
