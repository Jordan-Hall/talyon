import Combine
import DeskKit
import Foundation

/// One market's live order flow, an hour of what came before it, and a replay
/// of any other time. Nothing here can send an order.
@MainActor
final class OrderFlowFeed: ObservableObject {
    /// Goes up when there is something new to draw, a few times a second at most.
    @Published private(set) var drawn = 0
    /// Why the brand's server will not send this market.
    @Published private(set) var refused: FlowRefusal?
    /// One line while it is not live.
    @Published private(set) var line = "Connecting order flow\u{2026}"
    @Published var replay: FlowReplay?

    private(set) var live = FlowStore()
    private(set) var aligner = FlowAligner()
    private var changed = false
    private var filling = false

    var store: FlowStore { replay?.store ?? live }
    static var now: Double { Date().timeIntervalSince1970 }
    var offset: Double? { aligner.offset(Self.now) }

    /// What it is joined to. Joining again starts afresh.
    struct Key: Equatable { var member: String, sym: String, venues: [Int], ask: Int }

    func run(_ client: HubClient, _ key: Key) async {
        live.reset(); aligner.clear(); replay = nil; refused = nil; line = "Connecting order flow\u{2026}"; changed = true
        var wait = 1.0
        while !Task.isCancelled {
            var pause: Double? = wait
            do {
                for try await message in try await client.flow(key.sym, venues: key.venues) {
                    if Task.isCancelled { return }
                    switch message {
                    case .reauth:
                        await client.renewForFlow()
                        pause = 0
                    case .refused(let why):
                        refused = why
                        pause = why.retryAfter
                    case .frame(let sym, let frame) where sym == key.sym:
                        wait = 1; pause = 1
                        if !line.isEmpty { line = "" }
                        if refused != nil { refused = nil }
                        // A new start sends its hour again: what the last one left goes.
                        if case .meta = frame, live.meta != nil { live.reset() }
                        if case .gap = frame { fill(client, key, since: live.newest) }
                        live.push(frame)
                        changed = true
                    case .frame: break
                    }
                    if case .reauth = message { break }
                    if refused != nil { break }
                }
            } catch {
                if Task.isCancelled { return }
                if (error as? HubError)?.status == 401 { await client.renewForFlow() }
            }
            guard let rest = pause else { line = ""; return }
            if refused == nil { line = rest < 1 ? "Reconnecting order flow\u{2026}" : "Reconnecting order flow in \(Int(rest.rounded(.up))) s\u{2026}" }
            try? await Task.sleep(nanoseconds: UInt64(max(0.2, rest) * 1_000_000_000))
            wait = min(30, wait * 2)
        }
    }

    /// Lines prices up with the chart and redraws, four times a second.
    func beat(_ chart: () -> Double?) async {
        var last = Self.now
        while !Task.isCancelled {
            try? await Task.sleep(nanoseconds: 250_000_000)
            if Task.isCancelled { return }
            let now = Self.now
            if let chart = chart(), let flow = live.mid { aligner.add(at: now, chart: chart, flow: flow) }
            if replay?.playing == true { replay?.step(Int64((now - last) * 1000)); changed = true }
            last = now
            if changed { changed = false; drawn += 1 }
        }
    }

    func seek(_ part: Double) {
        guard let r = replay else { return }
        replay?.seek(r.from + Int64(part * Double(r.to - r.from)))
        changed = true
    }

    /// The server dropped some of it: ask for that part again.
    private func fill(_ client: HubClient, _ key: Key, since: Int64) {
        guard !filling else { return }
        filling = true
        Task {
            defer { filling = false }
            let to = Int64(Self.now * 1000), from = since > 0 ? since : to - 900_000
            // It stays empty if this fails; live goes on.
            guard let past = try? await client.flowPast(key.sym, from: from, to: to, venues: key.venues, res: Int(live.meta?.heatMs ?? 1000)),
                  live.meta?.sym == key.sym else { return }
            live.merge(past.frames)
            changed = true
        }
    }
}
