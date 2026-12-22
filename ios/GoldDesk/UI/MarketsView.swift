import DeskKit
import SwiftUI

/// Native iOS MT5/cTrader-style Quotes & Markets watchlist with automatic inclusion of
/// any pair traded on MT5 and a full categorized broker symbol catalog sheet.
struct MarketsView: View {
    @EnvironmentObject private var model: AppModel
    private let onSelectSymbol: (String) -> Void

    @AppStorage("gd.ios.watchlist.v1") private var storedWatchlist = "XAUUSD,EURUSD,GBPUSD,USDJPY,NAS100,BTCUSD"
    @State private var searchText = ""
    @State private var selectedCategory = "All"
    @State private var showCatalog = false
    @State private var catalogSearch = ""

    private let categories = ["All", "Open", "Metals", "Forex", "Indices", "Crypto", "Energy"]

    init(onSelectSymbol: @escaping (String) -> Void) { self.onSelectSymbol = onSelectSymbol }

    private var watchlist: [String] {
        let base = storedWatchlist
            .split(separator: ",")
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        let traded = tradedSymbols
        var out = base
        for sym in traded where !out.contains(where: { $0.caseInsensitiveCompare(sym) == .orderedSame }) {
            out.append(sym)
        }
        return out.isEmpty ? ["XAUUSD"] : out
    }

    private var tradedSymbols: [String] {
        guard let st = model.state else { return [] }
        let pos = st.positions.map(\.symbol)
        let ord = st.orders.map(\.symbol)
        return Array(Set(pos + ord)).sorted()
    }

    private var brokerSymbols: [String] {
        model.state?.specs.keys.sorted() ?? []
    }

    private var filteredWatchlist: [String] {
        let q = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let openSet = Set(tradedSymbols.map { $0.uppercased() })
        return watchlist.filter { sym in
            if selectedCategory == "Open" && !openSet.contains(sym.uppercased()) { return false }
            if selectedCategory != "All" && selectedCategory != "Open" && Self.category(of: sym) != selectedCategory { return false }
            if q.isEmpty { return true }
            return sym.lowercased().contains(q) || Self.description(of: sym).lowercased().contains(q)
        }
    }

    var body: some View {
        List {
            Section {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(categories, id: \.self) { cat in
                            Button {
                                selectedCategory = cat
                            } label: {
                                Text(cat)
                                    .font(.caption.weight(.semibold))
                                    .padding(.horizontal, 12)
                                    .padding(.vertical, 6)
                                    .background(selectedCategory == cat ? Theme.accent.opacity(0.22) : Color.secondary.opacity(0.12))
                                    .foregroundStyle(selectedCategory == cat ? Theme.accent : .primary)
                                    .clipShape(Capsule())
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .padding(.vertical, 2)
                }
                .listRowInsets(EdgeInsets(top: 6, leading: 16, bottom: 6, trailing: 16))
            }

            Section {
                ForEach(filteredWatchlist, id: \.self) { sym in
                    quoteRow(for: sym)
                        .contentShape(Rectangle())
                        .onTapGesture { onSelectSymbol(sym) }
                        .swipeActions(edge: .trailing) {
                            if !tradedSymbols.contains(where: { $0.caseInsensitiveCompare(sym) == .orderedSame }) && watchlist.count > 1 {
                                Button(role: .destructive) { remove(sym) } label: {
                                    Label("Remove", systemImage: "trash")
                                }
                            }
                        }
                }
            } header: {
                HStack {
                    Text("SYMBOL")
                    Spacer()
                    Text("SELL / BID").frame(width: 92, alignment: .trailing)
                    Text("BUY / ASK").frame(width: 92, alignment: .trailing)
                }
                .font(.caption2.weight(.semibold))
            } footer: {
                Text("Pairs you open on MT5 are added automatically. Tap + to browse every symbol your broker supports.")
            }
        }
        .searchable(text: $searchText, prompt: "Filter pairs")
        .navigationTitle("Quotes")
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    showCatalog = true
                } label: {
                    Label("Add pair", systemImage: "plus.circle.fill")
                }
            }
        }
        .onChange(of: tradedSymbols) { _, next in
            // Persist any newly detected MT5 traded symbols into the watchlist.
            var current = storedWatchlist
                .split(separator: ",")
                .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
                .filter { !$0.isEmpty }
            var changed = false
            for sym in next where !current.contains(where: { $0.caseInsensitiveCompare(sym) == .orderedSame }) {
                current.append(sym)
                changed = true
            }
            if changed { storedWatchlist = current.joined(separator: ",") }
        }
        .sheet(isPresented: $showCatalog) {
            NavigationStack {
                catalogSheet
            }
        }
    }

    @ViewBuilder
    private func quoteRow(for sym: String) -> some View {
        let quote = model.quotes[sym] ?? model.state?.quotes[sym]
        let spec = model.state?.specs[sym]
        let digits = spec?.digits ?? (Self.category(of: sym) == "Forex" ? (sym.contains("JPY") ? 3 : 5) : 2)
        let bid = quote?.bid ?? 0
        let ask = quote?.ask ?? 0
        let live = bid > 0 && ask >= bid
        let pos = (model.state?.positions ?? []).filter { $0.symbol.caseInsensitiveCompare(sym) == .orderedSame }
        let pnl = pos.reduce(0.0) { $0 + $1.profit }

        HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(sym).font(.headline)
                    if live {
                        let pip = spec?.pipSize ?? (digits == 5 ? 0.0001 : digits == 3 ? 0.01 : 0.1)
                        let spread = (ask - bid) / max(pip, 1e-9)
                        Text(String(format: "%.1fp", spread))
                            .font(.caption2.monospacedDigit())
                            .padding(.horizontal, 5)
                            .padding(.vertical, 1)
                            .background(Color.secondary.opacity(0.14))
                            .clipShape(RoundedRectangle(cornerRadius: 4))
                    }
                }
                Text(Self.description(of: sym))
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                if !pos.isEmpty {
                    Text("\(pos.count) open · \(pnl >= 0 ? "▲ +" : "▼ −")\(String(format: "%.2f", abs(pnl)))")
                        .font(.caption2.weight(.semibold).monospacedDigit())
                        .foregroundStyle(pnl >= 0 ? Color.green : Color.red)
                }
            }
            Spacer(minLength: 4)
            priceCell(bid, digits: digits, live: live, tint: .red)
            priceCell(ask, digits: digits, live: live, tint: .green)
        }
        .padding(.vertical, 4)
    }

    @ViewBuilder
    private func priceCell(_ price: Double, digits: Int, live: Bool, tint: Color) -> some View {
        Group {
            if !live {
                Text("—").foregroundStyle(.secondary)
            } else {
                let formatted = String(format: "%.\(digits)f", price)
                Text(formatted)
                    .font(.callout.weight(.bold).monospacedDigit())
            }
        }
        .frame(width: 88, alignment: .trailing)
        .padding(.horizontal, 6)
        .padding(.vertical, 6)
        .background(tint.opacity(live ? 0.10 : 0.04))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .stroke(tint.opacity(live ? 0.30 : 0.10), lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 8))
    }

    @ViewBuilder
    private var catalogSheet: some View {
        let pool = brokerSymbols.isEmpty
            ? ["XAUUSD", "XAGUSD", "EURUSD", "GBPUSD", "USDJPY", "GBPJPY", "AUDUSD", "USDCAD", "NAS100", "US30", "SPX500", "GER40", "BTCUSD", "ETHUSD", "USOIL", "UKOIL"]
            : brokerSymbols
        let q = catalogSearch.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let matches = pool.filter { sym in
            q.isEmpty || sym.lowercased().contains(q) || Self.description(of: sym).lowercased().contains(q) || Self.category(of: sym).lowercased().contains(q)
        }
        List(matches.prefix(100), id: \.self) { sym in
            let added = watchlist.contains(where: { $0.caseInsensitiveCompare(sym) == .orderedSame })
            Button {
                if added { remove(sym) } else { add(sym) }
            } label: {
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(sym).font(.headline).foregroundStyle(.primary)
                        Text("\(Self.description(of: sym)) · \(Self.category(of: sym))")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                    Image(systemName: added ? "checkmark.circle.fill" : "plus.circle")
                        .foregroundStyle(added ? Color.green : Theme.accent)
                }
            }
        }
        .searchable(text: $catalogSearch, prompt: "Search MT5 symbols (e.g. GBPJPY, Nasdaq, Oil)")
        .navigationTitle("MT5 Symbol Catalog")
        .toolbar {
            ToolbarItem(placement: .confirmationAction) {
                Button("Done") { showCatalog = false }
            }
        }
    }

    private func add(_ sym: String) {
        var list = watchlist
        if !list.contains(where: { $0.caseInsensitiveCompare(sym) == .orderedSame }) {
            list.append(sym)
            storedWatchlist = list.joined(separator: ",")
        }
    }

    private func remove(_ sym: String) {
        let list = watchlist.filter { $0.caseInsensitiveCompare(sym) != .orderedSame }
        if !list.isEmpty { storedWatchlist = list.joined(separator: ",") }
    }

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
        let names = ["USD": "US Dollar", "EUR": "Euro", "GBP": "British Pound", "JPY": "Japanese Yen", "CHF": "Swiss Franc", "AUD": "Australian Dollar", "NZD": "New Zealand Dollar", "CAD": "Canadian Dollar", "XAU": "Gold", "XAG": "Silver"]
        if r.hasPrefix("NAS100") || r.hasPrefix("USTEC") { return "Nasdaq 100 Index" }
        if r.hasPrefix("US30") { return "Dow Jones 30 Index" }
        if r.hasPrefix("SPX500") || r.hasPrefix("US500") { return "S&P 500 Index" }
        if r.hasPrefix("USOIL") || r.hasPrefix("WTI") || r.hasPrefix("XTI") { return "WTI Crude Oil" }
        if r.hasPrefix("BTC") { return "Bitcoin vs US Dollar" }
        if r.hasPrefix("ETH") { return "Ethereum vs US Dollar" }
        if r.count >= 6, let b = names[String(r.prefix(3))], let q = names[String(r.dropFirst(3).prefix(3))] {
            return "\(b) vs \(q)"
        }
        return category(of: symbol)
    }
}
