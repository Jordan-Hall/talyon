import DeskKit
import SwiftUI

/// Whether the platform is working: services, speed, connections and results.
/// Each part shows only to a role that may see it.
struct MonitorView: View {
    @EnvironmentObject private var hub: HubModel
    @Environment(\.openURL) private var openURL
    @State private var hours = 24
    @State private var days = 30
    @State private var brokerOnly = true
    @State private var hidden = true
    @State private var find = ""
    @State private var services: [ServiceState]?
    @State private var speed: [SpeedLine]?
    @State private var reporting: Reporting?
    @State private var health: Diagnostics?
    @State private var results: PlatformResults?
    @State private var problems: [String] = []
    @State private var readAt: Date?

    private var runs: Bool { hub.permissions.can("channels.manage") }
    private var sees: Bool { hub.permissions.can("audit.view_all") }

    var body: some View {
        MemberPage(why: "Monitoring is for the platform\u{2019}s own team.") {
            if !runs && !sees {
                EmptyCard(title: "Nothing to show", message: "Your role does not include the platform\u{2019}s health.")
            } else {
                head
                ForEach(problems, id: \.self) { ProblemLine($0) }
                if let services { servicesCard(services) }
                if let health { healthCards(health) }
                if let results { resultsCard(results) }
                if let speed { speedCard(speed) }
                if let reporting { reportingCard(reporting) }
                if runs, let url = hub.client?.tracesURL { WideButton("Open the traces") { openURL(url) } }
            }
        }
        .refreshable { await load() }
        .task(id: "\(hub.signedIn)|\(hours)|\(days)|\(brokerOnly)|\(hidden)|\(runs)|\(sees)") {
            // Kept up to date while the page is open.
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(nanoseconds: 30_000_000_000)
            }
        }
    }

    private var head: some View {
        VStack(alignment: .leading, spacing: Theme.Space.s) {
            ChoiceBar(options: [(value: 1, label: "1 hour"), (value: 6, label: "6 hours"), (value: 24, label: "Day"), (value: 168, label: "Week")], selection: $hours)
            if sees { SwitchRow("Hide who people are", note: "Names, emails and MT5 logins.", isOn: $hidden) }
            if let readAt { Text("Read at \(DayWords.time(DayWords.ms(readAt))). It reads again every 30 seconds.").textRole(.bodyS).foregroundStyle(Theme.textMuted) }
        }
    }

    private func servicesCard(_ list: [ServiceState]) -> some View {
        let down = list.filter { !$0.up }.count
        return Card("Services", note: list.isEmpty ? "No services are being watched." : down == 0 ? "\u{2713} All working." : "\u{2715} \(down) not working.") {
            ForEach(list) { s in
                VStack(alignment: .leading, spacing: 2) {
                    Text("\(s.up ? "\u{2713}" : "\u{2715}") \(s.name)").textRole(.titleS)
                    Text(s.detail + (s.up ? s.seenMs.map { ", seen \(DayWords.when($0))" } ?? "" : s.downSinceMs.map { ", down since \(DayWords.when($0))" } ?? "")).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                }
            }
        }
    }

    @ViewBuilder private func healthCards(_ all: Diagnostics) -> some View {
        let h = all.matching(find)
        Card("Connections") {
            HStack { Metric(label: "Trading now", value: "\(all.trading)"); Metric(label: "Failed logins", value: "\(all.loginErrors)"); Metric(label: "Dropped", value: "\(all.dropped)") }
            HStack { Metric(label: "Signed out", value: "\(all.signedOut)"); Metric(label: "Orders refused", value: "\(all.refused)"); Metric(label: "Accounts", value: "\(all.accounts.count)") }
            TextField("Find a person, brand, login or error", text: $find).asTyped().autocorrectionDisabled().fieldBox()
            if h.accounts.isEmpty { Text("No MT5 accounts match.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
            ForEach(h.accounts) { a in
                VStack(alignment: .leading, spacing: 2) {
                    Text("\(a.who) (\(a.brand)), MT5 \(a.login)").textRole(.titleS)
                    Text(a.state).textRole(.bodyM)
                    Text([a.server, a.diagnosis, a.device + (a.version.isEmpty ? "" : " \(a.version)"), a.lastMs.map { "last heard \(DayWords.when($0))" } ?? ""].filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty }.joined(separator: " \u{00B7} "))
                        .textRole(.bodyS).foregroundStyle(Theme.textMuted)
                }
            }
        }
        Card("What went wrong lately") {
            if h.events.isEmpty { Text("Nothing in this time.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
            ForEach(h.events) { e in
                VStack(alignment: .leading, spacing: 2) {
                    Text("\(e.cause) \u{00B7} \(DayWords.when(e.atMs))").textRole(.titleS)
                    Text(e.message).textRole(.bodyM).fixedSize(horizontal: false, vertical: true)
                    Text(["\(e.who) (\(e.brand))", e.account.isEmpty ? "" : "MT5 \(e.account)", e.device].filter { !$0.isEmpty }.joined(separator: " \u{00B7} ")).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    if !e.trace.isEmpty, let url = hub.client?.tracesURL?.appendingPathComponent("trace/\(e.trace)") {
                        Button("Open its trace") { openURL(url) }.buttonStyle(.borderless).frame(minHeight: Theme.minTap)
                    }
                }
            }
        }
    }

    private func resultsCard(_ r: PlatformResults) -> some View {
        Card("Everyone\u{2019}s results", note: "Added up with nobody named, from people who agreed: \(r.optedIn) said yes, \(r.optedOut) said no, \(r.people) have trades here. Money is in US dollars.") {
            ChoiceBar(options: [(value: 7, label: "7 days"), (value: 30, label: "30 days"), (value: 90, label: "90 days"), (value: 0, label: "All")], selection: $days)
            ChoiceBar(options: [(value: true, label: "Broker trades"), (value: false, label: "All in the journal")], selection: $brokerOnly)
            HStack { Metric(label: "Trades", value: "\(r.trades)"); Metric(label: "Won", value: "\(Format.number(r.winRate, digits: 1))%"); Metric(label: "Profit factor", value: Format.number(r.factor)) }
            KeyValueRow(key: "Won", value: Format.money(r.won, currency: "USD"))
            KeyValueRow(key: "Lost", value: Format.money(-abs(r.lost), currency: "USD"))
            KeyValueRow(key: "Net", value: Format.money(r.net, currency: "USD"))
            KeyValueRow(key: "Lots", value: "\(Format.number(r.lots)), \(Format.number(r.averageLots)) on average")
            KeyValueRow(key: "Net if every trade were 0.10 lots", value: Format.money(r.netTenth, currency: "USD"))
            KeyValueRow(key: "Net if every trade were 1.00 lot", value: Format.money(r.netOne, currency: "USD"))
            if r.ratedTrades > 0 { KeyValueRow(key: "Average for each 1 risked", value: Format.signed(r.averageR)) }
            lines("By account currency", r.currencies)
            lines("By market", r.markets)
            ShareLink(item: r.shared(hub.brandName)) { Label("Share these totals", systemImage: "square.and.arrow.up").frame(maxWidth: .infinity, minHeight: Theme.minTap) }.buttonStyle(.bordered)
            if !r.rates.isEmpty { Text(r.rates).textRole(.bodyS).foregroundStyle(Theme.textMuted) }
        }
    }

    @ViewBuilder private func lines(_ title: String, _ list: [PlatformResults.Line]) -> some View {
        if !list.isEmpty {
            DisclosureGroup(title) {
                ForEach(list) { l in
                    VStack(alignment: .leading, spacing: 2) {
                        KeyValueRow(key: l.id, value: Format.money(l.net, currency: l.currency))
                        Text("\(l.trades) trades, \(Format.number(l.winRate, digits: 1))% won, \(Format.number(l.lots)) lots, \(Format.money(l.perLot, currency: l.currency)) for each lot").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
    }

    private func speedCard(_ list: [SpeedLine]) -> some View {
        Card("Speed", note: "How long each step takes: the usual time, the slow end (1 in 20 is slower) and the slowest.") {
            if list.isEmpty { Text("Nothing was timed in this period.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
            ForEach(list) { s in
                VStack(alignment: .leading, spacing: 2) {
                    Text(s.kind.replacingOccurrences(of: "_", with: " ") + (s.who.isEmpty ? "" : ", \(s.who)")).textRole(.titleS)
                    Text("\(SpeedLine.ms(s.usual)) usual, \(SpeedLine.ms(s.slow)) slow, \(SpeedLine.ms(s.worst)) slowest, \(s.count) timed").textRole(.bodyS).figures().foregroundStyle(Theme.textMuted)
                }
            }
        }
    }

    private func reportingCard(_ r: Reporting) -> some View {
        Card("Reporting", note: !r.on ? "\u{25CB} The server is not sending traces." : r.failed == 0 ? "\u{2713} On." : "\u{25B3} On, but \(r.failed) reports failed to send.") {
            KeyValueRow(key: "Trace steps sent", value: "\(r.sent)")
            if !r.lastError.isEmpty { Text("Last problem: \(r.lastError)").textRole(.bodyM).fixedSize(horizontal: false, vertical: true) }
        }
    }

    private func load() async {
        guard hub.signedIn, runs || sees else { return }
        let window = hours, span = days, broker = brokerOnly, hide = hidden
        var found: [String] = []
        func keep<T>(_ got: (T?, String?)) -> T? { if let why = got.1, !found.contains(why) { found.append(why) }; return got.0 }
        if runs {
            if let v = keep(await hubLoad(hub) { try await $0.platformServices() }) { services = v }
            if let v = keep(await hubLoad(hub) { try await $0.platformSpeed(hours: window) }) { speed = v }
        }
        if hub.permissions.can("users.view"), let v = keep(await hubLoad(hub) { try await $0.platformReporting() }) { reporting = v }
        if sees {
            if let v = keep(await hubLoad(hub) { try await $0.platformDiagnostics(hours: window, hidden: hide) }) { health = v }
            if let v = keep(await hubLoad(hub) { try await $0.platformResults(days: span, brokerOnly: broker) }) { results = v }
        }
        guard !Task.isCancelled else { return }
        problems = found
        readAt = Date()
    }
}
