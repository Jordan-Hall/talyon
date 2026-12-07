import DeskKit
import SwiftUI

/// Native iOS Pine Script & Strategy Marketplace.
struct MarketplaceView: View {
    @EnvironmentObject private var hub: HubModel
    var onOpenSource: ((String) -> Void)?

    @State private var query = ""
    @State private var sort = "trending"
    @State private var verifiedOnly = false
    @State private var loading = false
    @State private var error: String?
    @State private var scripts: [MarketplaceScript] = []

    struct MarketplaceScript: Identifiable {
        let id: Int64
        let name: String
        let description: String
        let owner: String
        let language: String
        let kind: String
        let accessTier: String
        let boosts: Int
        let avgRating: Double
        let installs: Int
        let verifiedBadge: String?
    }

    var body: some View {
        List {
            if !hub.signedIn {
                Section {
                    Text("Sign in to your brand account to browse, boost, and install marketplace Pine scripts.")
                        .font(.footnote).foregroundStyle(Theme.textMuted)
                }
            } else {
                Section {
                    TextField("Search scripts & strategies…", text: $query)
                    Picker("Sort", selection: $sort) {
                        Text("Trending").tag("trending")
                        Text("Top rated").tag("top_rated")
                        Text("Verified").tag("verified")
                        Text("Most installed").tag("most_installed")
                    }.pickerStyle(.segmented)
                    Toggle("Verified backtest only", isOn: $verifiedOnly)
                }
                if let error {
                    Section { Text("▲ \(error)").foregroundStyle(Theme.down).font(.footnote) }
                }
                Section("Marketplace (\(scripts.count))") {
                    if loading { ProgressView() }
                    ForEach(scripts) { item in
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                Text(item.name).font(.headline)
                                Spacer()
                                Text(String(format: "★ %.1f (%d)", item.avgRating, item.boosts))
                                    .font(.caption).foregroundStyle(Theme.accent)
                            }
                            Text("by \(item.owner) · \(item.language.uppercased()) \(item.kind) · \(item.accessTier)")
                                .font(.caption).foregroundStyle(Theme.textMuted)
                            if !item.description.isEmpty {
                                Text(item.description).font(.footnote)
                            }
                            if let badge = item.verifiedBadge {
                                Text("● \(badge)").font(.caption2).foregroundStyle(Theme.up)
                            }
                        }
                        .padding(.vertical, 4)
                    }
                }
            }
        }
        .navigationTitle("Marketplace")
        .task(id: "\(query)|\(sort)|\(verifiedOnly)|\(hub.signedIn)") { await load() }
    }

    @MainActor private func load() async {
        guard hub.signedIn, let client = hub.client else { return }
        loading = true; error = nil
        defer { loading = false }
        var comps = URLComponents(url: client.baseURL.appendingPathComponent("/v1/scripts/marketplace"), resolvingAgainstBaseURL: false)
        var qItems = [URLQueryItem(name: "sort", value: sort)]
        if !query.trimmingCharacters(in: .whitespaces).isEmpty { qItems.append(URLQueryItem(name: "q", value: query)) }
        if verifiedOnly { qItems.append(URLQueryItem(name: "verified_only", value: "true")) }
        comps?.queryItems = qItems
        guard let url = comps?.url else { return }
        do {
            var req = URLRequest(url: url)
            req.httpMethod = "GET"
            let (data, resp) = try await URLSession.shared.data(for: req)
            if let http = resp as? HTTPURLResponse, http.statusCode >= 400 {
                error = "Sign in to load marketplace (\(http.statusCode))"
                return
            }
            if let root = try JSONSerialization.jsonObject(with: data) as? [String: Any],
               let arr = root["scripts"] as? [[String: Any]] {
                scripts = arr.compactMap { o in
                    guard let id = (o["id"] as? NSNumber)?.int64Value else { return nil }
                    let badge = (o["verified_backtest"] as? [String: Any]).map { b in
                        let pf = (b["profit_factor"] as? NSNumber)?.doubleValue ?? 0
                        let dd = (b["max_drawdown_pct"] as? NSNumber)?.doubleValue ?? 0
                        let nr = (b["non_repainting"] as? Bool) == true ? "Non-repainting" : "Repaint warning"
                        return String(format: "Verified PF %.2f · DD %.1f%% · %@", pf, dd, nr)
                    }
                    return MarketplaceScript(
                        id: id,
                        name: o["name"] as? String ?? "Script",
                        description: o["description"] as? String ?? "",
                        owner: (o["owner"] as? [String: Any])?["name"] as? String ?? "",
                        language: o["language"] as? String ?? "pine",
                        kind: o["kind"] as? String ?? "indicator",
                        accessTier: o["access_tier"] as? String ?? "open",
                        boosts: (o["boosts"] as? NSNumber)?.intValue ?? 0,
                        avgRating: (o["avg_rating"] as? NSNumber)?.doubleValue ?? 0,
                        installs: (o["install_count"] as? NSNumber)?.intValue ?? 0,
                        verifiedBadge: badge
                    )
                }
            }
        } catch {
            self.error = error.localizedDescription
        }
    }
}
