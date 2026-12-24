import DeskKit
import SwiftUI

/// The markets the trader follows, with live prices. Anything they trade is
/// added by itself; the rest comes from the account's own list.
struct MarketsView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var router: Router
    var onSelectSymbol: ((String) -> Void)?

    /// Offered before an account says what it has.
    static let usual = ["XAUUSD", "EURUSD", "GBPUSD", "USDJPY", "NAS100", "BTCUSD"]
    private static let categories = ["All", "Open", "Metals", "Forex", "Indices", "Crypto", "Energy", "Other"]

    @AppStorage("gd.ios.watchlist.v1") private var stored = MarketsView.usual.joined(separator: ",")
    @State private var query = ""
    @State private var category = "All"
    @State private var adding = false
    @State private var scanning = false

    private var kept: [String] { stored.split(separator: ",").map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty } }

    private var traded: [String] {
        guard let state = model.state else { return [] }
        return Array(Set(state.positions.map(\.symbol) + state.orders.map(\.symbol))).sorted()
    }

    /// The account's own name for a market kept under the usual one: XAUUSD can be XAUUSD.r.
    private func own(_ name: String) -> String {
        if let named = model.markets.broker(name), model.state?.specs[named] != nil { return named }
        guard let specs = model.state?.specs, specs[name] == nil else { return name }
        return specs.keys.filter { $0.uppercased().hasPrefix(name.uppercased()) }.min { ($0.count, $0) < ($1.count, $1) } ?? name
    }

    /// Each market once, under the account's name for it.
    private var list: [String] {
        var out: [String] = []
        for name in kept.map(own) + traded where !out.contains(name) { out.append(name) }
        return out
    }

    private var shown: [String] {
        let q = query.trimmingCharacters(in: .whitespaces).lowercased(), open = Set(traded)
        return list.filter { name in
            if category == "Open" { guard open.contains(name) else { return false } } else if category != "All", Self.category(of: name) != category { return false }
            return q.isEmpty || matches(name, q)
        }
    }

    private func matches(_ name: String, _ q: String) -> Bool {
        "\(name) \(model.markets.label(name)) \(marketName(name)) \(Self.description(of: name)) \(Self.category(of: name))".lowercased().contains(q)
    }

    var body: some View {
        List {
            Section {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: Theme.Space.s) {
                        ForEach(Self.categories, id: \.self) { name in FilterChip(title: name, selected: category == name) { category = name } }
                    }
                }
                Button { adding = true } label: { Label("Add a market", systemImage: "plus").frame(minHeight: Theme.minTap) }
                if model.client != nil { Button { scanning = true } label: { Label("Scan these markets", systemImage: "square.grid.3x3").frame(minHeight: Theme.minTap) } }
            }
            Section {
                if shown.isEmpty {
                    Text(category == "Open" ? "Nothing is open now." : "No market here. Add one, or choose All.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
                }
                ForEach(shown, id: \.self) { name in row(name) }
            } footer: { Text("Markets you trade are added by themselves. Press one to open its chart.") }
        }
        .searchable(text: $query, prompt: "Filter markets")
        .sheet(isPresented: $adding) { catalogue.sheetRoom() }
        .sheet(isPresented: $scanning) { ScanView(symbols: list).environmentObject(model).environmentObject(router).sheetRoom() }
    }

    private func row(_ name: String) -> some View {
        let spec = model.state?.specs[name], quote = model.quotes[name]
        let digits = spec?.digits ?? (Self.category(of: name) == "Forex" ? (name.contains("JPY") ? 3 : 5) : 2)
        let bid = quote?.bid ?? 0, ask = quote?.ask ?? 0, live = bid > 0 && ask >= bid
        let open = (model.state?.positions ?? []).filter { $0.symbol == name }
        return Button { onSelectSymbol?(name) } label: {
            HStack(spacing: Theme.Space.s) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(model.markets.label(name)).textRole(.titleM).foregroundStyle(Theme.text)
                    Text(Self.description(of: name)).textRole(.bodyS).foregroundStyle(Theme.textMuted).lineLimit(1)
                    if live, let pip = spec?.pipSize, pip > 0 {
                        Text("Spread \(Format.number((ask - bid) / pip, digits: 1)) pips").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                    }
                    if !open.isEmpty {
                        HStack(spacing: Theme.Space.xs) {
                            Text("\(open.count) open").textRole(.labelM).foregroundStyle(Theme.textMuted)
                            MoneyText(value: open.reduce(0) { $0 + $1.net }, currency: model.state?.currency ?? "", role: .labelM)
                        }
                    }
                }
                Spacer(minLength: Theme.Space.xs)
                price("\u{25BC} Sell", live ? Format.number(bid, digits: digits) : "\u{2014}", Theme.down)
                price("\u{25B2} Buy", live ? Format.number(ask, digits: digits) : "\u{2014}", Theme.up)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
        .swipeActions(edge: .trailing) {
            if !traded.contains(name), list.count > 1 {
                Button("Remove") { remove(name) }.tint(Theme.down)
            }
        }
        .rightClick {
            Button("Open its chart") { onSelectSymbol?(name) }
            if !traded.contains(name), list.count > 1 { Button("Remove from this list") { remove(name) } }
        }
    }

    private func price(_ label: String, _ value: String, _ color: Color) -> some View {
        VStack(alignment: .trailing, spacing: 2) {
            Text(label).textRole(.labelS).foregroundStyle(color)
            Text(value).textRole(.titleM).foregroundStyle(Theme.text).lineLimit(1).minimumScaleFactor(0.7)
        }
        .frame(width: 84, alignment: .trailing)
    }

    private var catalogue: some View {
        MarketCatalogue(names: {
            let known = model.markets.offer(model.state?.specs.keys.sorted() ?? [])
            return known.isEmpty ? Self.usual : known
        }(), label: { model.markets.label($0) }, matches: matches, added: { list.contains($0) }, fixed: { traded.contains($0) || list.count == 1 },
                        toggle: { list.contains($0) ? remove($0) : add($0) })
    }

    private func add(_ name: String) { stored = (kept + [name]).joined(separator: ",") }
    private func remove(_ name: String) { stored = kept.filter { own($0) != name }.joined(separator: ",") }

    static func category(of symbol: String) -> String {
        let r = symbol.uppercased().split(separator: ".").first.map(String.init) ?? symbol.uppercased()
        if r.hasPrefix("XAU") || r.hasPrefix("XAG") || r.hasPrefix("GOLD") || r.hasPrefix("SILVER") { return "Metals" }
        if r.hasPrefix("USOIL") || r.hasPrefix("UKOIL") || r.hasPrefix("WTI") || r.hasPrefix("BRENT") || r.hasPrefix("XTI") || r.hasPrefix("XBR") { return "Energy" }
        if r.hasPrefix("BTC") || r.hasPrefix("ETH") || r.hasPrefix("SOL") || r.hasPrefix("XRP") { return "Crypto" }
        if r.hasPrefix("NAS100") || r.hasPrefix("USTEC") || r.hasPrefix("US30") || r.hasPrefix("SPX500") || r.hasPrefix("US500") || r.hasPrefix("GER40") || r.hasPrefix("UK100") || r.hasPrefix("DXY") { return "Indices" }
        let fx = Set(["USD", "EUR", "GBP", "JPY", "CHF", "AUD", "NZD", "CAD"])
        if r.count >= 6, fx.contains(String(r.prefix(3))), fx.contains(String(r.dropFirst(3).prefix(3))) { return "Forex" }
        return "Other"
    }

    static func description(of symbol: String) -> String {
        let r = symbol.uppercased().split(separator: ".").first.map(String.init) ?? symbol.uppercased()
        let names = ["USD": "US dollar", "EUR": "Euro", "GBP": "British pound", "JPY": "Japanese yen", "CHF": "Swiss franc", "AUD": "Australian dollar", "NZD": "New Zealand dollar", "CAD": "Canadian dollar", "XAU": "Gold", "XAG": "Silver"]
        if r.hasPrefix("NAS100") || r.hasPrefix("USTEC") { return "Nasdaq 100 index" }
        if r.hasPrefix("US30") { return "Dow Jones 30 index" }
        if r.hasPrefix("SPX500") || r.hasPrefix("US500") { return "S&P 500 index" }
        if r.hasPrefix("USOIL") || r.hasPrefix("WTI") || r.hasPrefix("XTI") { return "WTI crude oil" }
        if r.hasPrefix("BTC") { return "Bitcoin against US dollar" }
        if r.hasPrefix("ETH") { return "Ethereum against US dollar" }
        if r.count >= 6, let b = names[String(r.prefix(3))], let q = names[String(r.dropFirst(3).prefix(3))] {
            return "\(b) against \(q)"
        }
        return category(of: symbol)
    }
}

/// Every market the account has, to add or take away.
struct MarketCatalogue: View {
    @Environment(\.dismiss) private var dismiss
    var names: [String]
    var label: (String) -> String
    var matches: (String, String) -> Bool
    var added: (String) -> Bool
    /// One that cannot be taken away now.
    var fixed: (String) -> Bool
    var toggle: (String) -> Void
    @State private var query = ""

    var body: some View {
        let q = query.trimmingCharacters(in: .whitespaces).lowercased()
        let hits = names.filter { q.isEmpty || matches($0, q) }
        NavigationStack {
            List {
                if hits.isEmpty { Text("No market called \u{201C}\(query)\u{201D} on this account.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
                ForEach(hits.prefix(200), id: \.self) { name in
                    let on = added(name)
                    Button { toggle(name) } label: {
                        HStack {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(label(name)).textRole(.bodyL).foregroundStyle(Theme.text)
                                Text("\(MarketsView.description(of: name)), \(MarketsView.category(of: name).lowercased())").textRole(.bodyS).foregroundStyle(Theme.textMuted)
                            }
                            Spacer()
                            Text(on ? "\u{2713} Added" : "Add").textRole(.labelL)
                        }
                        .frame(minHeight: Theme.minTap)
                    }
                    .disabled(on && fixed(name))
                    .accessibilityHint(on ? "Takes it off your list" : "Puts it on your list")
                }
                if hits.count > 200 { Text("The first 200 are shown. Search to find the rest.").textRole(.bodyS).foregroundStyle(Theme.textMuted) }
            }
            .findField($query, prompt: "Search, such as GBPJPY, Nasdaq or oil")
            .navigationTitle("Add a market")
            .smallTitle()
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
    }
}
