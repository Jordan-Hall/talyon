import DeskKit
import LocalAuthentication
import SwiftUI

/// How the connection is doing, and pairing with the owner's own computer.
/// Accounts, arming and everything else has its own page.
struct EnginePage: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var router: Router
    @State private var uncertainOpen = false
    @State private var address = ""
    @State private var token = ""
    @State private var busy = false
    @State private var problem: String?
    @State private var confirmLeave = false

    var body: some View {
        SettingsPage(page: .engine) {
            health
            computer
            ConnectionCheckCard().setting("engine.check")
            EngineLogCard().setting("engine.log")
        }
        .refreshable { await model.refresh() }
        .onAppear { if address.isEmpty { address = model.deskURL } }
        .confirmationDialog("Stop using your computer?", isPresented: $confirmLeave, titleVisibility: .visible) {
            Button("Stop using it", role: .destructive) { Task { await model.leaveDesk() } }
            Button("Keep it", role: .cancel) {}
        } message: {
            Text("\(DeviceWords.capital) forgets it. The computer itself carries on as it is: if it is armed, it keeps trading.")
        }
    }

    @ViewBuilder private var health: some View {
        let state = model.engineState
        Card("Health") {
            if !model.hasMt5 {
                Text("No MT5 account is connected on \(DeviceWords.this).").textRole(.bodyM).foregroundStyle(Theme.textMuted)
                WideButton("Accounts") { router.open(.accounts) }
            } else {
                HealthRow(tone: model.engineConnected ? .ok : .alarm, title: "Engine",
                          value: model.engineConnected ? (model.mode == .desk ? "Answering, on your computer" : "Answering, on \(DeviceWords.this)")
                            : model.lastError ?? (model.connecting ? "Connecting…" : "Not answering"))
                if let state {
                    HealthRow(tone: state.engine.transportUp ? .ok : .alarm, title: "Broker link", value: EngineText.brokerLink(state.engine))
                    HealthRow(tone: .ok, title: "Account", value: "\(state.login) \u{00B7} \(state.server) \u{00B7} \(EngineText.accountKind(state))")
                    HealthRow(tone: .ok, title: "Trading", value: state.engine.armed ? "Armed" : "Disarmed")
                    if !state.engine.version.isEmpty { KeyValueRow(key: "Engine version", value: state.engine.version) }
                    if let summary = EngineText.uncertainSummary(state.engine.uncertain) {
                        Button { uncertainOpen.toggle() } label: { ProblemLine(summary).frame(minHeight: Theme.minTap) }.buttonStyle(.plain)
                        if uncertainOpen {
                            ForEach(state.engine.uncertain, id: \.self) { Text($0).textRole(.bodyS).foregroundStyle(Theme.textMuted) }
                        }
                    }
                }
                if model.mode == .inApp {
                    Text(Device.engineWords)
                        .textRole(.bodyS).foregroundStyle(Theme.textMuted)
                }
                WideButton(model.connecting ? "Connecting…" : "Connect again") { Task { await model.connect() } }.disabled(model.connecting)
            }
        }
        .setting("engine.health")
    }

    @ViewBuilder private var computer: some View {
        Card("Your own computer", note: "If Talyon already runs on a computer of yours, \(DeviceWords.this) can show and control that one instead. Most people do not need this.") {
            if model.mode == .desk && model.configured {
                KeyValueRow(key: "Paired with", value: model.deskURL)
                WideButton("Stop using it\u{2026}", .danger) { confirmLeave = true }
            } else {
                TextField("Address, such as 100.64.0.1:8791", text: $address)
                    .keys(.address).asTyped().autocorrectionDisabled().fieldBox()
                SecureField("Pairing token", text: $token).fieldBox()
                WideButton(busy ? "Connecting…" : "Pair", .main) {
                    busy = true
                    Task {
                        problem = await model.pairDesk(url: address, token: token)
                        busy = false
                        if problem == nil { token = "" }
                    }
                }
                .disabled(busy || model.connecting || address.isEmpty || (token.isEmpty && model.deskToken.isEmpty))
                Text("Both are shown on the computer. \(DeviceWords.capital) must be able to reach it, for example over Tailscale.")
                    .textRole(.bodyS).foregroundStyle(Theme.textMuted)
                if let problem { ProblemLine(problem) }
            }
        }
        .setting("engine.desk")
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
    /// Why the Mac did not confirm who is arming.
    @State private var refused: String?
    @State private var busy = false

    var body: some View {
        let state = model.engineState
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
                        Text(busy ? "Arming…" : "Arm").textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap)
                    }
                    .buttonStyle(.borderedProminent)
                    .foregroundStyle(Theme.onAccent)
                    .disabled(busy || !read || (looksReal && !real))
                    if let error = refused ?? model.lastError { Text(error).textRole(.bodyS).foregroundStyle(Theme.caution) }
                }
            }
            .navigationTitle("Arm this account?")
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Keep it disarmed") { dismiss() } } }
        }
    }

    /// Face ID, Touch ID or the passcode before arming: on a lost phone the
    /// desk connection alone must not be enough to let money move.
    private func confirmIdentity(_ run: @escaping () -> Void, failed: @escaping () -> Void) {
        #if os(macOS)
        Task { @MainActor in
            let answer = await TouchIDGate.verifyForArm()
            refused = answer.problem
            if answer.ok { run() } else { failed() }
        }
        #else
        let context = LAContext()
        var error: NSError?
        guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) else {
            // No passcode on the device: nothing to confirm with.
            run()
            return
        }
        context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: "Arm") { ok, _ in
            DispatchQueue.main.async { ok ? run() : failed() }
        }
        #endif
    }
}
