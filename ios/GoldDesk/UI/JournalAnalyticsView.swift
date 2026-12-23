import DeskKit
import SwiftUI

/// Native iOS Trade Journal Analytics view over broker-verified `[ClosedTrade]`s:
///   - Profit Factor, Win Rate, Expectancy, Avg Win/Loss, Max Drawdown & Streaks
///   - Monthly Calendar P&L Grid with tap-to-inspect day trades
///   - Trading Session Edge Breakdown (Asia / London / Overlap / New York)
///   - Weekday & Symbol Attribution bars
struct JournalAnalyticsView: View {
    let trades: [ClosedTrade]
    let currency: String
    var days = 30

    @State private var monthOffset: Int = 0
    @State private var selectedDayKey: String?

    private struct Summary {
        let count: Int
        let wins: Int
        let losses: Int
        let net: Double
        let profitFactor: Double
        let winRatePct: Double
        let payoffRatio: Double
        let expectancy: Double
        let maxDrawdown: Double
        let maxWinStreak: Int
        let maxLossStreak: Int
    }

    private struct Bucket: Identifiable {
        let id: String
        let label: String
        let trades: Int
        let wins: Int
        let net: Double
        var winRatePct: Double { trades > 0 ? Double(wins) * 100.0 / Double(trades) : 0 }
    }

    private var summary: Summary {
        guard !trades.isEmpty else {
            return Summary(count: 0, wins: 0, losses: 0, net: 0, profitFactor: 0, winRatePct: 0, payoffRatio: 0, expectancy: 0, maxDrawdown: 0, maxWinStreak: 0, maxLossStreak: 0)
        }
        let chrono = trades.sorted { $0.closeTime < $1.closeTime }
        var wins = 0; var losses = 0
        var gw = 0.0; var gl = 0.0
        var eq = 0.0; var peak = 0.0; var maxDd = 0.0
        var ws = 0; var ls = 0; var maxWs = 0; var maxLs = 0
        for t in chrono {
            if t.net > 1e-6 {
                wins += 1; gw += t.net; ws += 1; ls = 0; maxWs = max(maxWs, ws)
            } else if t.net < -1e-6 {
                losses += 1; gl += -t.net; ls += 1; ws = 0; maxLs = max(maxLs, ls)
            } else {
                ws = 0; ls = 0
            }
            eq += t.net; peak = max(peak, eq); maxDd = max(maxDd, peak - eq)
        }
        let n = chrono.count
        let net = gw - gl
        let pf = gl > 0 ? gw / gl : (gw > 0 ? 99.9 : 0)
        let avgW = wins > 0 ? gw / Double(wins) : 0
        let avgL = losses > 0 ? gl / Double(losses) : 0
        let payoff = avgL > 0 ? avgW / avgL : (avgW > 0 ? 99.9 : 0)
        return Summary(
            count: n, wins: wins, losses: losses, net: net,
            profitFactor: pf, winRatePct: Double(wins) * 100.0 / Double(n),
            payoffRatio: payoff, expectancy: net / Double(n),
            maxDrawdown: maxDd, maxWinStreak: maxWs, maxLossStreak: maxLs
        )
    }

    private var sessions: [Bucket] {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(secondsFromGMT: 0)!
        let defs: [(String, String, (Int) -> Bool)] = [
            ("asia", "Asia (00–07 UTC)", { $0 >= 0 && $0 < 420 }),
            ("london", "London (07–16:30 UTC)", { $0 >= 420 && $0 < 990 }),
            ("overlap", "LDN/NY overlap (13–16:30)", { $0 >= 780 && $0 < 990 }),
            ("ny", "New York (13–21 UTC)", { $0 >= 780 && $0 < 1260 }),
            ("after", "Late / rollover (21–00)", { $0 >= 1260 }),
        ]
        return defs.compactMap { id, label, pred in
            let list = trades.filter { t in
                let d = Date(timeIntervalSince1970: TimeInterval(t.openTime > 0 ? t.openTime : t.closeTime))
                let mins = cal.component(.hour, from: d) * 60 + cal.component(.minute, from: d)
                return pred(mins)
            }
            guard !list.isEmpty else { return nil }
            return Bucket(id: id, label: label, trades: list.count, wins: list.filter { $0.net > 1e-6 }.count, net: list.reduce(0) { $0 + $1.net })
        }
    }

    private var symbols: [Bucket] {
        Dictionary(grouping: trades, by: { $0.symbol.isEmpty ? "Other" : $0.symbol })
            .map { sym, list in
                Bucket(id: sym, label: sym, trades: list.count, wins: list.filter { $0.net > 1e-6 }.count, net: list.reduce(0) { $0 + $1.net })
            }
            .sorted { $0.net > $1.net }
    }

    private var dayMap: [String: [ClosedTrade]] {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(secondsFromGMT: 0)!
        return Dictionary(grouping: trades) { t in
            let d = Date(timeIntervalSince1970: TimeInterval(t.closeTime))
            let y = cal.component(.year, from: d)
            let m = cal.component(.month, from: d)
            let day = cal.component(.day, from: d)
            return String(format: "%04d-%02d-%02d", y, m, day)
        }
    }

    var body: some View {
        let s = summary
        if trades.isEmpty {
            EmptyCard(title: "No closed trades in this range",
                      message: "Widen the date range to see your calendar P&L grid, session edge, and symbol breakdown.")
                .padding()
        } else {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    // KPI Scorecard
                    VStack(alignment: .leading, spacing: 10) {
                        HStack {
                            VStack(alignment: .leading, spacing: 2) {
                                Text("Net P&L").textRole(.labelS).foregroundStyle(Theme.textMuted)
                                Text("\(s.net >= 0 ? "▲ " : "▼ ")\(fmtMoney(s.net))")
                                    .font(.title2.weight(.bold)).monospacedDigit()
                                    .foregroundStyle(s.net >= 0 ? Theme.up : Theme.down)
                            }
                            Spacer()
                            Text("\(s.count)t · \(s.wins)W / \(s.losses)L")
                                .font(.caption.weight(.semibold))
                                .padding(.horizontal, 8).padding(.vertical, 4)
                                .background(Color.secondary.opacity(0.15), in: Capsule())
                        }
                        LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible()), GridItem(.flexible())], spacing: 8) {
                            kpiBox("Profit factor", String(format: "%.2f", s.profitFactor), s.profitFactor >= 1.2 ? Theme.up : (s.profitFactor < 1 ? Theme.down : .primary))
                            kpiBox("Win rate", String(format: "%.1f%%", s.winRatePct), .primary)
                            kpiBox("Expectancy", fmtMoney(s.expectancy), s.expectancy >= 0 ? Theme.up : Theme.down)
                            kpiBox("Avg W / L", String(format: "%.2fx", s.payoffRatio), .primary)
                            kpiBox("Max DD", "-\(fmtAbs(s.maxDrawdown))", Theme.down)
                            kpiBox("Streaks", "\(s.maxWinStreak)W / \(s.maxLossStreak)L", .primary)
                        }
                    }
                    .padding(14)
                    .background(Color.panelFill, in: RoundedRectangle(cornerRadius: 14))

                    // Monthly Calendar P&L Grid
                    calendarCard

                    // Session Edge
                    if !sessions.isEmpty {
                        edgeCard(title: "Trading session edge", subtitle: "UTC open time attribution", buckets: sessions)
                    }

                    // Symbol Attribution
                    if !symbols.isEmpty {
                        edgeCard(title: "Symbol attribution", subtitle: "Best & worst instruments", buckets: Array(symbols.prefix(10)))
                    }
                    InsightCards(days: days)
                }
                .padding()
            }
        }
    }

    private var calendarCard: some View {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(secondsFromGMT: 0)!
        let anchor = trades.map(\.closeTime).max().map { Date(timeIntervalSince1970: TimeInterval($0)) } ?? Date()
        let baseMonth = cal.date(byAdding: .month, value: monthOffset, to: anchor) ?? anchor
        let comps = cal.dateComponents([.year, .month], from: baseMonth)
        let year = comps.year ?? 2026
        let month = comps.month ?? 1
        let firstOfMonth = cal.date(from: DateComponents(year: year, month: month, day: 1)) ?? baseMonth
        let daysInMonth = cal.range(of: .day, in: .month, for: firstOfMonth)?.count ?? 30
        let firstDow = (cal.component(.weekday, from: firstOfMonth) + 5) % 7 // Mon=0..Sun=6
        let map = dayMap
        let monthTrades = (1...daysInMonth).flatMap { d -> [ClosedTrade] in
            map[String(format: "%04d-%02d-%02d", year, month, d)] ?? []
        }
        let monthNet = monthTrades.reduce(0) { $0 + $1.net }
        let monthName = DateFormatter().monthSymbols[max(0, min(11, month - 1))]

        return VStack(alignment: .leading, spacing: 8) {
            HStack {
                Button("‹") { monthOffset -= 1; selectedDayKey = nil }.buttonStyle(.bordered)
                Spacer()
                VStack(spacing: 2) {
                    Text("\(monthName) \(year)").font(.headline)
                    Text("\(monthTrades.count) trades · \(fmtMoney(monthNet))")
                        .font(.caption.weight(.semibold)).monospacedDigit()
                        .foregroundStyle(monthNet >= 0 ? Theme.up : Theme.down)
                }
                Spacer()
                Button("›") { monthOffset += 1; selectedDayKey = nil }.buttonStyle(.bordered)
            }

            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 4), count: 7), spacing: 4) {
                // By place: T and S are each there twice.
                ForEach(Array(["M", "T", "W", "T", "F", "S", "S"].enumerated()), id: \.offset) { _, h in
                    Text(h).font(.caption2).foregroundStyle(.secondary).frame(maxWidth: .infinity)
                }
                ForEach(0..<firstDow, id: \.self) { _ in Color.clear.frame(height: 44) }
                ForEach(1...daysInMonth, id: \.self) { d in
                    let key = String(format: "%04d-%02d-%02d", year, month, d)
                    let list = map[key]
                    let net = list?.reduce(0) { $0 + $1.net } ?? 0
                    let isSelected = selectedDayKey == key
                    Button {
                        if list != nil { selectedDayKey = isSelected ? nil : key }
                    } label: {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("\(d)").font(.system(size: 9)).foregroundStyle(.secondary)
                            Spacer(minLength: 0)
                            if let list {
                                Text(compact(net))
                                    .font(.system(size: 9, weight: .bold)).monospacedDigit().lineLimit(1)
                                    .foregroundStyle(net >= 0 ? Theme.up : Theme.down)
                                Text("\(list.count)t").font(.system(size: 8)).foregroundStyle(.secondary)
                            }
                        }
                        .padding(4)
                        .frame(maxWidth: .infinity, minHeight: 44, alignment: .topLeading)
                        .background(
                            list == nil ? Color.secondary.opacity(0.08)
                                : (net >= 0 ? Theme.up.opacity(0.18) : Theme.down.opacity(0.18)),
                            in: RoundedRectangle(cornerRadius: 6)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 6)
                                .stroke(isSelected ? Theme.accent : .clear, lineWidth: 1.5)
                        )
                    }
                    .buttonStyle(.plain)
                    .disabled(list == nil)
                }
            }

            if let key = selectedDayKey, let list = map[key] {
                Divider()
                ForEach(list) { t in
                    HStack {
                        Text("\(t.symbol) · \(t.side.uppercased()) \(String(format: "%.2f", t.volume))")
                            .font(.caption)
                        Spacer()
                        Text("\(t.net >= 0 ? "▲ " : "▼ ")\(fmtMoney(t.net))")
                            .font(.caption.weight(.semibold)).monospacedDigit()
                            .foregroundStyle(t.net >= 0 ? Theme.up : Theme.down)
                    }
                }
            }
        }
        .padding(14)
        .background(Color.panelFill, in: RoundedRectangle(cornerRadius: 14))
    }

    private func edgeCard(title: String, subtitle: String, buckets: [Bucket]) -> some View {
        let maxAbs = max(1.0, buckets.map { abs($0.net) }.max() ?? 1.0)
        return VStack(alignment: .leading, spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.subheadline.weight(.semibold))
                Text(subtitle).font(.caption).foregroundStyle(.secondary)
            }
            ForEach(buckets) { b in
                let pos = b.net >= 0
                let tint = pos ? Theme.up : Theme.down
                VStack(alignment: .leading, spacing: 4) {
                    HStack {
                        Text("\(b.label) · \(b.trades)t (\(Int(b.winRatePct.rounded()))%)").font(.caption).lineLimit(1)
                        Spacer()
                        Text("\(pos ? "▲ " : "▼ ")\(fmtMoney(b.net))")
                            .font(.caption.weight(.semibold)).monospacedDigit().foregroundStyle(tint)
                    }
                    GeometryReader { geo in
                        ZStack(alignment: .leading) {
                            Capsule().fill(Color.secondary.opacity(0.15))
                            Capsule().fill(tint).frame(width: max(6, geo.size.width * CGFloat(abs(b.net) / maxAbs)))
                        }
                    }
                    .frame(height: 6)
                }
            }
        }
        .padding(14)
        .background(Color.panelFill, in: RoundedRectangle(cornerRadius: 14))
    }

    private func kpiBox(_ label: String, _ value: String, _ color: Color) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label).font(.caption2).foregroundStyle(.secondary).lineLimit(1)
            Text(value).font(.caption.weight(.bold)).monospacedDigit().foregroundStyle(color).lineLimit(1)
        }
        .padding(8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color.tileFill, in: RoundedRectangle(cornerRadius: 8))
    }

    private func fmtMoney(_ v: Double) -> String {
        if v > 1e-6 { return "+\(fmtAbs(v))" }
        if v < -1e-6 { return "\u{2212}\(fmtAbs(abs(v)))" }
        return fmtAbs(0)
    }

    private func fmtAbs(_ v: Double) -> String {
        let sym = currency == "USD" ? "$" : currency == "GBP" ? "£" : currency == "EUR" ? "€" : ""
        let tail = sym.isEmpty && !currency.isEmpty ? " \(currency)" : ""
        return "\(sym)\(String(format: "%.2f", v))\(tail)"
    }

    private func compact(_ v: Double) -> String {
        let s = v > 1e-6 ? "+" : (v < -1e-6 ? "\u{2212}" : "")
        let a = abs(v)
        if a >= 1000 { return String(format: "%@%.1fk", s, a / 1000) }
        if a >= 100 { return String(format: "%@%.0f", s, a) }
        return String(format: "%@%.1f", s, a)
    }
}
