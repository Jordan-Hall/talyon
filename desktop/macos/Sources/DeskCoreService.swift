import Foundation

/// What the screens know about MT5 accounts. The Rust library decides all of it
/// (`crates/talyon-desktop-ffi/src/accounts.rs`); no password is ever in here.
struct AccountsState: Decodable, Sendable {
    struct Member: Decodable, Sendable {
        let email: String
        let name: String
    }

    struct Saved: Decodable, Sendable, Identifiable {
        let id: String
        let name: String
        let login: Int64
        let server: String
        let active: Bool
        let detail: String
    }

    struct Registered: Decodable, Sendable, Identifiable {
        let login: Int64
        let server: String
        let broker: String
        let detail: String
        var id: String { "\(login) \(server)" }
    }

    let brand: String
    let needsServer: Bool
    let ownServer: Bool
    let member: Member?
    let ended: String?
    let codeMethods: [String]?
    let accounts: [Saved]
    let registered: [Registered]
    let connected: Bool
    let note: String?

    var active: Saved? { accounts.first(where: \.active) }
}

struct LiveAccount: Decodable, Sendable {
    struct Status: Decodable, Sendable {
        let link: String
        let title: String
        let detail: String
    }

    struct Quote: Decodable, Sendable {
        let bid: Double
        let ask: Double
    }

    struct Position: Decodable, Sendable, Identifiable {
        let ticket: Int64
        let symbol: String
        let side: String
        let volume: Double
        let profitWords: String
        var id: Int64 { ticket }
    }

    let status: Status
    let equity: String?
    let quote: Quote?
    let positions: [Position]?
}

struct BrokerSearch: Decodable, Sendable {
    struct Server: Decodable, Sendable, Identifiable {
        let name: String
        let company: String
        let demo: Bool
        let reachable: Bool
        var id: String { "\(name) \(company)" }
        var kind: String { reachable ? (demo ? "Demo" : "Real money") : "Not reachable" }
    }

    struct Broker: Decodable, Sendable, Identifiable {
        let name: String
        let query: String
        var id: String { name }
    }

    let servers: [Server]
    let suggested: [Broker]
    let truncated: Bool
}

struct ChartBar: Codable, Sendable {
    let time: Int64
    let open: Double
    let high: Double
    let low: Double
    let close: Double
    let volume: Double
}

struct Nothing: Decodable, Sendable {}

struct Reply<Result: Decodable & Sendable>: Decodable, Sendable {
    let ok: Bool
    let error: String?
    let result: Result?
    let state: AccountsState?
}

/// Asks the Rust library, which may wait on the network: every request runs on
/// a background queue, never on the main thread or an async one.
@MainActor
final class DeskCoreService: ObservableObject {
    @Published private(set) var accounts: AccountsState?
    @Published private(set) var live: LiveAccount?
    @Published private(set) var barsJSON = "[]"

    private var drawn = ""

    func ask<R: Decodable & Sendable>(_ op: String, _ fields: [String: Any] = [:], as _: R.Type = Nothing.self) async -> Reply<R> {
        var request = fields
        request["op"] = op
        let failed = Reply<R>(ok: false, error: "Something went wrong. Try again.", result: nil, state: nil)
        guard let data = try? JSONSerialization.data(withJSONObject: request),
              let json = String(data: data, encoding: .utf8)
        else { return failed }
        let answer: String = await withCheckedContinuation { done in
            DispatchQueue.global(qos: .userInitiated).async {
                done.resume(returning: GDDesktopClient.shared.accountsCall(json))
            }
        }
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        guard let reply = try? decoder.decode(Reply<R>.self, from: Data(answer.utf8)) else { return failed }
        if let state = reply.state { accounts = state }
        return reply
    }

    /// Runs while the window is open. Starting twice does nothing the second time.
    func run(chart: @escaping @MainActor () -> (symbol: String, timeframe: String)) async {
        _ = await ask("start")
        var turn = 0
        while !Task.isCancelled {
            let (symbol, timeframe) = chart()
            await refresh(symbol: symbol)
            if turn % 5 == 0 || drawn != key(symbol, timeframe) {
                await loadBars(symbol: symbol, timeframe: timeframe)
            }
            turn += 1
            try? await Task.sleep(for: .seconds(1))
        }
    }

    func refresh(symbol: String) async {
        if let next = await ask("live", ["symbol": symbol], as: LiveAccount.self).result {
            live = next
        }
    }

    private func key(_ symbol: String, _ timeframe: String) -> String {
        "\(accounts?.active?.id ?? "")|\(symbol)|\(timeframe)"
    }

    func loadBars(symbol: String, timeframe: String) async {
        let mine = key(symbol, timeframe)
        if drawn != mine {
            // Never one market's candles under another's name.
            drawn = mine
            barsJSON = "[]"
        }
        let reply = await ask("bars", ["symbol": symbol, "timeframe": timeframe, "count": 300], as: [ChartBar].self)
        guard drawn == mine, let bars = reply.result,
              let data = try? JSONEncoder().encode(bars),
              let json = String(data: data, encoding: .utf8)
        else { return }
        if json != barsJSON { barsJSON = json }
    }
}
