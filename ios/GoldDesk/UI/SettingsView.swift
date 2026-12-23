import DeskKit
import SwiftUI

/// The one way into Settings: named groups of rows, each saying what it is set
/// to now, with the search over every setting at the top.
struct SettingsHomeView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var desk: ChartDesk
    @EnvironmentObject private var router: Router
    @AppStorage(Theme.colourBlindKey) private var colourBlind = false
    @AppStorage(Appearance.key) private var appearance = Appearance.system.rawValue
    @AppStorage(NewsReleaseAlerts.enabledKey) private var newsAlerts = false
    @AppStorage(NewsReleaseAlerts.importanceKey) private var newsImportance = "high"

    var body: some View {
        SettingsPage(page: .settings) {
            ForEach(SettingsHome.groups) { group in
                VStack(alignment: .leading, spacing: Theme.Space.s) {
                    Heading(group.title)
                    VStack(spacing: 0) {
                        ForEach(Array(group.rows.enumerated()), id: \.element.id) { i, row in
                            if i > 0 { Divider().padding(.leading, 28 + Theme.Space.m) }
                            MenuRow(icon: row.icon, title: row.title, line: now(row)) { open(row) }
                        }
                    }
                    .padding(.horizontal, Theme.Space.l)
                    .background(RoundedRectangle(cornerRadius: Theme.Radius.card).fill(Theme.surface))
                    .overlay(RoundedRectangle(cornerRadius: Theme.Radius.card).stroke(Theme.outline))
                }
            }
        }
        .task { await desk.load() }
    }

    private func open(_ row: SettingsRow) {
        switch row.target {
        case let .page(page): router.push(page)
        case let .setting(id): if let setting = SettingsIndex.setting(id) { router.push(setting) }
        }
    }

    /// What it is set to now, or else what it is for.
    private func now(_ row: SettingsRow) -> String {
        switch row.target {
        case .setting("accounts.arm"): return SettingsWords.arming(armed: model.engineState?.engine.armed, paper: model.onPaper, any: model.hasAccount)
        case .setting("accounts.add"): return "MT5, demo or real, or paper"
        case .setting("profile.password"): return hub.signedIn ? "Change it, or reset a forgotten one" : "Forgotten it? Choose a new one"
        case .setting("engine.check"): return "Find out why an account will not connect"
        case .setting("appearance.lock"): return UserDefaults.standard.bool(forKey: "appLock.on") ? "On" : "Off"
        case .setting("profile.twostep"): return "Add a second step when you sign in"
        case .setting("profile.tokens"): return "Access tokens and your own computers"
        case .setting("profile.data"): return "Download a copy, or delete your account"
        case .page(.accounts): return model.hasAccount ? "\(model.accountName) in use \u{00B7} \(SettingsWords.accounts(mt5: model.saved.count, paper: model.paper.count))" : SettingsWords.accounts(mt5: model.saved.count, paper: model.paper.count)
        case .page(.profile): return SettingsWords.signIn(hub.signedIn ? hub.email : nil)
        case .page(.chartSettings): return SettingsWords.chart(oneClick: desk.oneClick(model.account), bar: desk.live.tradeBar ?? .bottom)
        case .page(.notifications): return SettingsWords.news(on: newsAlerts, importance: NewsReleaseAlerts.normalizedImportance(newsImportance))
        case .page(.appearance): return SettingsWords.appearance(theme: (Appearance(rawValue: appearance) ?? .system).label, colourBlind: colourBlind)
        case .page(.about): return "\(model.brand.name) \(Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "")"
        case let .page(page): return AppMap.line(page)
        case .setting: return ""
        }
    }
}

struct AppearanceView: View {
    @AppStorage(Theme.colourBlindKey) private var colourBlind = false
    @AppStorage(Appearance.key) private var appearance = Appearance.system.rawValue

    var body: some View {
        SettingsPage(page: .appearance) {
            Card("Theme") {
                ChoiceBar(options: Appearance.allCases.map { (value: $0.rawValue, label: $0.label) }, selection: $appearance)
            }
            .setting("appearance.theme")
            Card("Colours for profit and loss") {
                SwitchRow("Colour-blind palette", note: "Blue and orange instead of green and red, with a light yellow for caution and magenta for alarms.", isOn: $colourBlind)
                HStack(spacing: Theme.Space.l) {
                    MoneyText(value: 12.5, currency: "", role: .titleM)
                    MoneyText(value: -12.5, currency: "", role: .titleM)
                    DirectionTag(wire: "buy")
                    DirectionTag(wire: "sell")
                }
                Text("Every figure also has its sign and arrow, whichever you choose.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
            .setting("appearance.colours")
            #if os(iOS)
            AppLockCard().setting("appearance.lock")
            #endif
        }
    }
}

struct NotificationsView: View {
    @EnvironmentObject private var model: AppModel
    @AppStorage(NewsReleaseAlerts.enabledKey) private var newsAlerts = false
    @AppStorage(NewsReleaseAlerts.importanceKey) private var newsImportance = "high"

    var body: some View {
        SettingsPage(page: .notifications) {
            Card("News release alerts", note: "Shows the figure that came out beside the forecast, when your MT5 account\u{2019}s connection reports a release. \(Device.newsWords)") {
                SwitchRow("News release alerts", isOn: Binding(get: { newsAlerts }, set: { on in
                    Task { await model.setNewsAlertPreferences(enabled: on, importance: NewsReleaseAlerts.importance) }
                }))
                if let problem = model.newsAlertProblem { ProblemLine(problem) }
            }
            .setting("notifications.news")
            Card("Which releases") {
                ChoiceList(options: [(value: "high", label: "High only"), (value: "medium_high", label: "Medium and high"), (value: "all", label: "All releases")],
                           selection: Binding(get: { NewsReleaseAlerts.normalizedImportance(newsImportance) }, set: { importance in
                    Task { await model.setNewsAlertPreferences(enabled: newsAlerts, importance: importance) }
                }))
                .disabled(!newsAlerts)
                if !newsAlerts { Text("Turn on news release alerts to choose.").textRole(.bodyS).foregroundStyle(Theme.textMuted) }
            }
            .setting("notifications.importance")
        }
    }
}

struct AboutView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var updater: AppUpdater
    @State private var desk: AppRelease?
    @State private var checked: String?
    @State private var checking = false

    var body: some View {
        let info = Bundle.main.infoDictionary ?? [:]
        SettingsPage(page: .about) {
            Card("Version and updates") {
                KeyValueRow(key: "App", value: model.brand.name)
                KeyValueRow(key: "Version", value: "\(info["CFBundleShortVersionString"] as? String ?? "?") (\(info["CFBundleVersion"] as? String ?? "?"))")
                if !model.brand.symbols.isEmpty { KeyValueRow(key: "Markets", value: model.brand.symbols.joined(separator: ", ")) }
                if let desk, desk.available, !model.brand.customerApp {
                    KeyValueRow(key: "Android build on your computer", value: desk.versionName.isEmpty ? String(desk.versionCode) : desk.versionName)
                }
                WideButton(checking ? "Checking…" : "Check for an update") {
                    checking = true
                    Task {
                        await updater.check(force: true)
                        checking = false
                        checked = updater.found.map { "Version \($0) is ready. See the top of the app." } ?? updater.nothingFound
                    }
                }
                .disabled(checking)
                if let checked { Text(checked).textRole(.bodyM) }
                Text(Device.updateWords).textRole(.bodyS).foregroundStyle(Theme.textMuted)
            }
            .setting("about.version")
            Card("Risk notice") { RiskDisclaimerText(brand: model.brand.name) }.setting("about.risk")
        }
        .task {
            guard model.mode == .desk, let client = model.client else { return }
            desk = try? await client.appLatest()
        }
    }
}

/// The chart's settings: the same ones its Layout sheet has.
struct ChartSettingsView: View {
    @EnvironmentObject private var desk: ChartDesk

    var body: some View {
        SettingsPage(page: .chartSettings) {
            ChartLayoutSettings(desk: desk, marked: true)
        }
        .task { await desk.load() }
    }
}
