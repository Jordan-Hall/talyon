import SwiftUI

@main
struct KedgeMacApp: App {
    @StateObject private var core = DeskCoreService()
    @StateObject private var updater = AutoUpdaterService(brand: DesktopBrandProfile.loadActive())
    private let brand = DesktopBrandProfile.loadActive()
    @State private var armed = false
    @State private var symbol = DesktopBrandProfile.loadActive().symbols.first ?? "XAUUSD"
    @State private var timeframe = "M15"
    @State private var studiesJSON = ""
    @State private var domVisible = false
    @State private var banner = "Account Guardian: Off · Starting Rust core..."

    var body: some Scene {
        WindowGroup("\(brand.name) Desktop") {
            WorkspaceRootView(
                core: core,
                updater: updater,
                brand: brand,
                armed: $armed,
                symbol: $symbol,
                timeframe: $timeframe,
                studiesJSON: $studiesJSON,
                domVisible: $domVisible,
                banner: $banner
            )
            .tint(brand.accentColor)
            .frame(minWidth: 1080, minHeight: 680)
            .task {
                core.bootLocalDemo()
                banner = core.statusLine
                updater.startBackgroundChecks()
                await core.loadBars(symbol: symbol, timeframe: timeframe)
            }
            .onDisappear { GDDesktopClient.shared.stopEngine() }
        }
        .commands {
            CommandGroup(after: .appInfo) {
                Button("Check for Updates...") {
                    Task { await updater.checkNow(silent: false) }
                }
            }
            CommandMenu("Trading") {
                Button("Arm Live Execution (Touch ID)") {
                    Task {
                        let (ok, msg) = await TouchIDGate.verifyForArm()
                        if ok && GDDesktopClient.shared.armWithBiometric(verified: true, reason: "touch_id") {
                            armed = true
                            banner = "ARMED via Touch ID · Single Broker Writer active"
                        } else {
                            banner = msg
                        }
                    }
                }
                .keyboardShortcut("a", modifiers: [.command, .shift])

                Button("Disarm Engine") {
                    GDDesktopClient.shared.disarm(reason: "menu")
                    armed = false
                    banner = "Disarmed · Read-only charting active"
                }

                Divider()

                Button("Emergency Flatten & Disarm") {
                    Task { await core.runBatch(kind: "emergency_flatten_and_disarm") }
                    GDDesktopClient.shared.disarm(reason: "emergency_flatten")
                    armed = false
                    banner = "EMERGENCY FLATTEN & DISARMED"
                }
                .keyboardShortcut("x", modifiers: [.control, .shift])
            }
            CommandMenu("Studies") {
                Button("SuperTrend (10, 3.0)") { studiesJSON = "[{\"kind\":\"supertrend\",\"period\":10,\"multiplier\":3.0}]" }
                Button("Ichimoku Cloud") { studiesJSON = "[{\"kind\":\"ichimoku\",\"tenkan\":9,\"kijun\":26,\"senkou_b\":52}]" }
                Button("Session Killzones") { studiesJSON = "[{\"kind\":\"killzones\"}]" }
                Toggle("DOM Scalp Ladder", isOn: $domVisible)
            }
        }

        Window("Detached Chart", id: "detached-chart") {
            MetalChartView(symbol: symbol, timeframe: timeframe, barsJSON: core.barsJSON, studiesJSON: studiesJSON, domVisible: domVisible)
                .frame(minWidth: 640, minHeight: 420)
        }
    }
}

private struct WorkspaceRootView: View {
    @Environment(\.openWindow) private var openWindow
    @ObservedObject var core: DeskCoreService
    @ObservedObject var updater: AutoUpdaterService
    let brand: DesktopBrandProfile
    @Binding var armed: Bool
    @Binding var symbol: String
    @Binding var timeframe: String
    @Binding var studiesJSON: String
    @Binding var domVisible: Bool
    @Binding var banner: String

    @State private var riskPct: Double = 1.0
    @State private var stopPips: Double = 25.0
    @State private var rrMultiple: Double = 2.0
    @State private var ocoEnabled = false
    @State private var cancelIfTpHit = true

    private var symbols: [String] { brand.symbols.isEmpty ? ["XAUUSD", "BTCUSD", "EURUSD", "US100", "GER40"] : brand.symbols }
    private let timeframes = ["S5", "S15", "M1", "M5", "M15", "H1", "H4", "D1"]

    var body: some View {
        VStack(spacing: 0) {
            if let update = updater.availableUpdate {
                HStack(spacing: 10) {
                    Text("\(update.mandatory ? "Required update" : "Update ready"): \(brand.name) v\(update.version)")
                        .font(.callout.weight(.semibold))
                    if !update.releaseNotes.isEmpty {
                        Text(update.releaseNotes).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                    Spacer()
                    Button(updater.isApplying ? "Updating..." : "Update & Relaunch") {
                        Task { await updater.downloadAndApply() }
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(updater.isApplying)
                    if !update.mandatory {
                        Button("Later") { updater.availableUpdate = nil }
                    }
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 6)
                .background(Color.accentColor.opacity(0.14))
                Divider()
            }
            HStack(spacing: 12) {
                Picker("Market", selection: $symbol) {
                    ForEach(symbols, id: \.self) { Text($0).tag($0) }
                }
                .frame(width: 140)
                .onChange(of: symbol) { _, next in
                    Task { await core.loadBars(symbol: next, timeframe: timeframe) }
                }
                Picker("TF", selection: $timeframe) {
                    ForEach(timeframes, id: \.self) { Text($0).tag($0) }
                }
                .frame(width: 96)
                .onChange(of: timeframe) { _, next in
                    Task { await core.loadBars(symbol: symbol, timeframe: next) }
                }
                Text(banner).font(.callout).foregroundStyle(.secondary).lineLimit(1)
                Spacer()
                Button("Pop-out Chart") { openWindow(id: "detached-chart") }
                Button(armed ? "Armed" : "Arm (Touch ID)") {
                    Task {
                        let (ok, msg) = await TouchIDGate.verifyForArm()
                        if ok && GDDesktopClient.shared.armWithBiometric(verified: true, reason: "touch_id") {
                            armed = true
                            banner = "ARMED via Touch ID"
                        } else {
                            banner = msg
                        }
                    }
                }
                .buttonStyle(.borderedProminent)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
            .background(.ultraThinMaterial)

            Divider()

            HSplitView {
                MetalChartView(symbol: symbol, timeframe: timeframe, barsJSON: core.barsJSON, studiesJSON: studiesJSON, domVisible: domVisible)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)

                Form {
                    Section("Order Ticket") {
                        HStack {
                            Button("Buy Market") {
                                Task {
                                    guard armed else { banner = "Arm with Touch ID first"; return }
                                    banner = await core.placeMarket(symbol: symbol, isBuy: true, lots: 0.10, sl: 0, tp: 0)
                                }
                            }.tint(.green).buttonStyle(.borderedProminent)
                            Button("Sell Market") {
                                Task {
                                    guard armed else { banner = "Arm with Touch ID first"; return }
                                    banner = await core.placeMarket(symbol: symbol, isBuy: false, lots: 0.10, sl: 0, tp: 0)
                                }
                            }.tint(.red).buttonStyle(.borderedProminent)
                        }
                        Stepper("Risk %: \(riskPct, specifier: "%.2f")%", value: $riskPct, in: 0.25...5.0, step: 0.25)
                        Stepper("Stop: \(Int(stopPips)) pips", value: $stopPips, in: 5...500, step: 5)
                        Stepper("Target: 1:\(rrMultiple, specifier: "%.1f")", value: $rrMultiple, in: 0.5...10.0, step: 0.5)
                        Toggle("OCO Straddle Pair", isOn: $ocoEnabled)
                        Toggle("Cancel pending if TP1 hit", isOn: $cancelIfTpHit)
                        Button("Move Winners → Breakeven") {
                            Task { await core.runBatch(kind: "move_winners_to_be"); banner = "Moved winners to breakeven" }
                        }
                    }
                    Section("AI Agent Harness") {
                        AiHarnessView(symbol: symbol, timeframe: timeframe)
                    }
                    Section("Hardware Hotkeys") {
                        Text("⇧B Buy · ⇧S Sell · ⇧E BE · ⇧1/2 25%/50% · ⌃⇧X Flatten")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
                .formStyle(.grouped)
                .frame(minWidth: 320, maxWidth: 400)
            }

            Divider()
            HStack {
                Text("Direct Metal MSL Instanced 120Hz/240Hz · Zero wgpu · Zero WebView · Kedge Open-Core")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                Spacer()
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 5)
        }
    }
}
