import SwiftUI

@main
struct KedgeMacApp: App {
    @StateObject private var core = DeskCoreService()
    @StateObject private var updater = AutoUpdaterService(brand: DesktopBrandProfile.loadActive())
    private let brand = DesktopBrandProfile.loadActive()
    @State private var symbol = DesktopBrandProfile.loadActive().symbols.first ?? "XAUUSD"
    @State private var timeframe = "M15"
    @State private var studiesJSON = ""
    @State private var domVisible = false
    @State private var showAccounts = false

    var body: some Scene {
        WindowGroup("\(brand.name) Desktop") {
            WorkspaceRootView(
                core: core,
                updater: updater,
                brand: brand,
                symbol: $symbol,
                timeframe: $timeframe,
                studiesJSON: $studiesJSON,
                domVisible: $domVisible,
                showAccounts: $showAccounts
            )
            .tint(brand.accentColor)
            .frame(minWidth: 1080, minHeight: 680)
            .task {
                updater.startBackgroundChecks()
                await core.run { (symbol, timeframe) }
            }
            .sheet(isPresented: $showAccounts) { AccountsView(core: core) }
        }
        .commands {
            CommandGroup(after: .appInfo) {
                Button("Check for Updates...") {
                    Task { await updater.checkNow(silent: false) }
                }
            }
            CommandMenu("Account") {
                Button("MT5 Accounts...") { showAccounts = true }
                    .keyboardShortcut("a", modifiers: [.command, .shift])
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
    @Binding var symbol: String
    @Binding var timeframe: String
    @Binding var studiesJSON: String
    @Binding var domVisible: Bool
    @Binding var showAccounts: Bool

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
                if let quote = core.live?.quote {
                    Text("Sell \(quote.bid.formatted(.number.grouping(.never).precision(.significantDigits(1...9))))  Buy \(quote.ask.formatted(.number.grouping(.never).precision(.significantDigits(1...9))))")
                        .monospacedDigit()
                }
                Spacer()
                Button("Pop-out Chart") { openWindow(id: "detached-chart") }
                Button(core.accounts?.active?.name ?? "Add an MT5 account") { showAccounts = true }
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
                    accountSection
                    Section("AI Agent Harness") {
                        AiHarnessView(symbol: symbol, timeframe: timeframe)
                    }
                }
                .formStyle(.grouped)
                .frame(minWidth: 320, maxWidth: 400)
            }
        }
    }

    private var accountSection: some View {
        Section("Account") {
            if let live = core.live {
                VStack(alignment: .leading, spacing: 4) {
                    Text(live.status.title).font(.headline)
                    if let account = core.accounts?.active {
                        Text(account.detail).font(.caption).foregroundStyle(.secondary)
                    }
                    Text(live.status.detail)
                }
                if let equity = live.equity { LabeledContent("Equity", value: equity) }
                if let positions = live.positions {
                    if positions.isEmpty { Text("No open trades.").foregroundStyle(.secondary) }
                    ForEach(positions) { p in
                        LabeledContent("\(p.side) \(p.volume.formatted()) \(p.symbol)", value: p.profitWords)
                    }
                }
            } else {
                ProgressView()
            }
        }
    }
}
