import DeskKit
import SwiftUI

/// Scripts other people share: find one, install it, rate it.
struct MarketplaceView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var desk: ChartDesk
    @EnvironmentObject private var router: Router
    @State private var query = ""
    @State private var sort = "trending"
    @State private var verified = false
    @State private var scripts: [MarketScript]?
    @State private var problem: String?
    @State private var note: String?
    @State private var busy: Int64?
    @State private var leaving: MarketScript?

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: Theme.Space.l) {
                if hub.signedIn { content } else {
                    Card("Sign in first", note: "The marketplace belongs to your \(hub.brandName) sign-in.") {
                        WideButton("Sign in", .main) { router.open(.profile) }
                    }
                }
            }
            .padding(Theme.Space.l)
        }
        .background(Theme.background)
        .searchable(text: $query, prompt: "Search scripts")
        .refreshable { await load() }
        .task(id: "\(query)|\(sort)|\(verified)|\(hub.signedIn)") {
            // Waits for the typing to stop.
            try? await Task.sleep(nanoseconds: 350_000_000)
            if !Task.isCancelled { await load() }
        }
        .confirmationDialog("Uninstall this script?", isPresented: Binding(get: { leaving != nil }, set: { if !$0 { leaving = nil } }), titleVisibility: .visible, presenting: leaving) { s in
            Button("Uninstall", role: .destructive) { install(s, false) }
            Button("Keep it", role: .cancel) {}
        } message: { Text("\($0.name) comes off your charts. You can install it again.") }
    }

    @ViewBuilder private var content: some View {
        Card {
            HStack {
                Text("Order").textRole(.bodyL)
                Spacer()
                Picker("Order", selection: $sort) {
                    Text("Trending").tag("trending")
                    Text("Top rated").tag("top_rated")
                    Text("Verified").tag("verified")
                    Text("Most installed").tag("most_installed")
                }
            }
            .frame(minHeight: Theme.minTap)
            SwitchRow("Verified backtest only", isOn: $verified)
        }
        if let problem { ProblemLine(problem) }
        if let note { Text(note).textRole(.bodyM) }
        if let scripts {
            if scripts.isEmpty { EmptyCard(title: "No scripts found", message: "Try another word, or turn off Verified backtest only.") }
            ForEach(scripts) { card($0) }
        } else if problem == nil { ProgressView().frame(maxWidth: .infinity) }
    }

    private func card(_ s: MarketScript) -> some View {
        Card(s.name) {
            Text(s.about).textRole(.bodyS).foregroundStyle(Theme.textMuted)
            if !s.description.isEmpty { Text(s.description).textRole(.bodyM) }
            Text(s.verified ?? "\u{25B2} Backtest not verified").textRole(.bodyM)
            HStack(spacing: Theme.Space.s) {
                if s.installed { WideButton("Uninstall\u{2026}") { leaving = s } } else {
                    WideButton(!s.entitled && s.trialDays > 0 ? "Start \(s.trialDays) day trial" : "Install", .main) { install(s, true) }
                }
                if s.readable { WideButton("Open the code") { open(s) } }
            }
            .disabled(busy != nil)
            if !s.mine { rating(s).disabled(busy != nil) }
        }
    }

    private func rating(_ s: MarketScript) -> some View {
        HStack(spacing: 0) {
            Text(s.myRating > 0 ? "Your rating" : "Rate it").textRole(.bodyM)
            Spacer()
            ForEach(1...5, id: \.self) { n in
                Button { rate(s, s.myRating == n ? nil : n) } label: {
                    Image(systemName: n <= s.myRating ? "star.fill" : "star").frame(width: Theme.minTap, height: Theme.minTap)
                }
                .buttonStyle(.plain)
                .foregroundStyle(Theme.accent)
                .accessibilityLabel(s.myRating == n ? "Take back your \(n) star rating" : "\(n) star\(n == 1 ? "" : "s")")
            }
        }
    }

    // MARK: - actions

    private func load() async {
        guard hub.signedIn, let client = hub.client else { scripts = nil; return }
        do {
            let found = try MarketScript.list(try await client.scriptMarketplaceJSON(query: query, sort: sort, verifiedOnly: verified))
            guard !Task.isCancelled else { return }
            scripts = found
            problem = nil
        } catch { if !Task.isCancelled { problem = model.describe(error) } }
    }

    private func install(_ s: MarketScript, _ on: Bool) {
        busy = s.id; note = nil; problem = nil
        Task {
            let wrong = await desk.install(s.id, on: on)
            await load()
            if let wrong { problem = wrong } else { note = on ? "\(s.name) is installed and on your chart." : "\(s.name) is uninstalled." }
            busy = nil
        }
    }

    private func rate(_ s: MarketScript, _ stars: Int?) {
        guard let client = hub.client else { return }
        busy = s.id; problem = nil
        Task {
            var wrong: String?
            do { try await client.rateScript(s.id, stars: stars) } catch { wrong = model.describe(error) }
            await load()
            if let wrong { problem = wrong }
            busy = nil
        }
    }

    private func open(_ s: MarketScript) {
        guard let client = hub.client else { return }
        busy = s.id; problem = nil
        Task {
            defer { busy = nil }
            do {
                let root = try RawJSON.object(try await client.scriptDetailJSON(s.id))
                guard let source = RawJSON.text(root["source"]) ?? RawJSON.text(RawJSON.dict(root["script"])["source"]) else {
                    problem = "The owner keeps this script\u{2019}s code private."
                    return
                }
                desk.toEdit = ChartScript(title: s.name, source: source)
                router.open(.pine)
            } catch { problem = model.describe(error) }
        }
    }
}
