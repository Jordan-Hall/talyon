import DeskKit
import Network
import SwiftUI

/// "Run a connection check": the report, and ways to send it.
struct ConnectionCheckCard: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @State private var report: String?
    @State private var running = false
    @State private var sending = false
    @State private var note: String?
    @State private var problem: String?

    var body: some View {
        Card("Connection check", note: "Finds out why an account will not connect. The report has your account number, but never a password or your email.") {
            WideButton(running ? "Checking\u{2026}" : "Run the check", .main) { run() }.disabled(running)
            if let report {
                Text(report).font(.footnote.monospaced()).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                HStack(spacing: Theme.Space.s) {
                    ShareLink(item: report) { Text("Share").textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap - 14) }.buttonStyle(.bordered)
                    WideButton("Copy") { Device.copy(report); note = "Copied." }
                }
                if hub.signedIn { WideButton(sending ? "Sending\u{2026}" : "Send to \(hub.brandName) support") { send(report) }.disabled(sending) }
            }
            if let note { Text(note).textRole(.bodyM) }
            if let problem { ProblemLine(problem) }
        }
    }

    private func run() {
        running = true; note = nil; problem = nil
        Task { report = await ConnectionProbe.run(model, hub).report; running = false }
    }

    private func send(_ text: String) {
        guard let client = hub.client else { return }
        sending = true; note = nil; problem = nil
        Task {
            do {
                try await client.sendCheck(text, device: model.installationId, model: ConnectionProbe.device, version: ConnectionProbe.version, account: model.engineState?.login ?? 0)
                note = "Sent to \(hub.brandName) support."
            } catch { problem = "Not sent. \(model.describe(error)) You can share it instead." }
            sending = false
        }
    }
}

@MainActor
enum ConnectionProbe {
    nonisolated static let limit = 4.0
    static var version: String { Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "" }
    static var device: String {
        let v = ProcessInfo.processInfo.operatingSystemVersion
        #if os(iOS)
        return "iPhone \u{00B7} iOS \(v.majorVersion).\(v.minorVersion)"
        #else
        return "Mac \u{00B7} macOS \(v.majorVersion).\(v.minorVersion)"
        #endif
    }

    static func run(_ model: AppModel, _ hub: HubModel) async -> ConnectionCheck {
        var c = ConnectionCheck()
        c.brand = hub.brandName; c.app = "\(model.brand.name) \(version)"; c.device = device
        c.time = Date().formatted(.iso8601)
        (c.network, c.online) = await network()
        c.signedIn = hub.signedIn
        let state = model.engineState, base = URL(string: hub.address.trimmingCharacters(in: .whitespacesAndNewlines))
        // The account in use, or the one that is failing to connect.
        let mt5: (login: Int64, server: String)? = state.map { ($0.login, $0.server) } ?? model.saved.first.map { ($0.login, $0.server) }
        c.account = mt5.map { "\($0.login) on \($0.server)" } ?? "none"
        c.engine = model.engineConnected ? "answering, on \(model.mode == .desk ? "your computer" : DeviceWords.this)" : "not answering"
        if let e = state?.engine {
            c.link = "\(e.transport) \u{00B7} \(e.transportUp ? "up" : "DOWN")"
            c.brokerError = e.brokerError
        }
        if c.brokerError == nil, !model.engineConnected { c.brokerError = model.lastError }
        var address = ""
        if let client = hub.client, hub.signedIn, let mt5 {
            do {
                if let found = try await client.brokerAddress(login: mt5.login, server: mt5.server) {
                    address = found
                    c.details = "received, \(ConnectionCheck.places(found).count) broker addresses"
                } else { c.details = "this account is not registered with \(c.brand) yet" }
            } catch { c.details = "FAILED (\(model.describe(error)))" }
        } else { c.details = "not tried (no account yet, or not signed in)" }

        c.hubHost = base?.host ?? ""
        if let base, let host = base.host {
            async let health = answers(base)
            async let control = tcp(host, UInt16(base.port ?? (base.scheme == "http" ? 80 : 443)))
            (c.health, c.hubOK) = await health
            c.control = await control
        } else { c.health = "no server address" }
        let places = ConnectionCheck.places(address)
        c.broker = await withTaskGroup(of: (Int, Probe).self) { group in
            for (i, p) in places.enumerated() { group.addTask { (i, await tcp(p.host, p.port)) } }
            var out: [(Int, Probe)] = []
            for await one in group { out.append(one) }
            return out.sorted { $0.0 < $1.0 }.map(\.1)
        }
        return c
    }

    private static func network() async -> (String, Bool) {
        let monitor = NWPathMonitor()
        let path: NWPath = await withCheckedContinuation { go in
            // Both only on this queue, so the first answer is the only one.
            var told = false
            let tell: (NWPath) -> Void = { path in
                guard !told else { return }
                told = true
                go.resume(returning: path)
            }
            monitor.pathUpdateHandler = { path in tell(path) }
            monitor.start(queue: DispatchQueue(label: "check.network"))
        }
        monitor.cancel()
        let known: [(NWInterface.InterfaceType, String)] = [(.wifi, "Wi-Fi"), (.cellular, "mobile data"), (.wiredEthernet, "cable"), (.other, "VPN or other")]
        let kinds: [String] = known.filter { path.usesInterfaceType($0.0) }.map { $0.1 }
        let up = path.status == .satisfied
        return ((kinds.isEmpty ? "none" : kinds.joined(separator: " + ")) + (up ? ", connected" : ", NOT connected"), up)
    }

    nonisolated private static func answers(_ base: URL) async -> (String, Bool?) {
        var r = URLRequest(url: base.appendingPathComponent("health"), cachePolicy: .reloadIgnoringLocalCacheData)
        r.timeoutInterval = limit
        let start = Date()
        do {
            let (_, response) = try await URLSession.shared.data(for: r)
            let code = (response as? HTTPURLResponse)?.statusCode ?? 0
            return ("HTTP \(code) in \(ms(start)) ms", (200..<300).contains(code))
        } catch { return ("FAILED (\(error.localizedDescription))", false) }
    }

    nonisolated private static func ms(_ start: Date) -> Int { Int(Date().timeIntervalSince(start) * 1000) }

    /// Opens a connection and closes it again: nothing is sent.
    nonisolated private static func tcp(_ host: String, _ port: UInt16) async -> Probe {
        guard let port = NWEndpoint.Port(rawValue: port) else { return Probe("\(host)  has no port", ok: false) }
        let start = Date()
        let link = NWConnection(host: NWEndpoint.Host(host), port: port, using: .tcp)
        let queue = DispatchQueue(label: "check.\(host)")
        let wrong: String? = await withCheckedContinuation { go in
            var done = false
            let end: (String?) -> Void = { why in
                guard !done else { return }
                done = true
                link.stateUpdateHandler = nil
                link.cancel()
                go.resume(returning: why)
            }
            link.stateUpdateHandler = { state in
                switch state {
                case .ready: end(nil)
                case .failed(let error), .waiting(let error): end(error.localizedDescription)
                default: break
                }
            }
            queue.asyncAfter(deadline: .now() + limit) { end("no answer in \(Int(limit)) s") }
            link.start(queue: queue)
        }
        return wrong.map { Probe("\(host):\(port.rawValue)  FAILED after \(ms(start)) ms (\($0))", ok: false) } ?? Probe("\(host):\(port.rawValue)  open, \(ms(start)) ms", ok: true)
    }
}

/// How fast it is now, and what this app and others reported to the engine.
struct EngineLogCard: View {
    @EnvironmentObject private var model: AppModel
    @State private var speed: OrderSpeed?
    @State private var reports: [EngineReport]?
    @State private var problem: String?
    @State private var level = "all"
    @State private var most = 20

    var body: some View {
        Card("Speed and reports") {
            if model.client == nil {
                Text("Connect an MT5 account to see these.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
            } else {
                speeds
                Divider()
                Text("Reported to the engine").textRole(.titleS)
                if let problem { ProblemLine(problem) }
                if let reports {
                    ChoiceBar(options: EngineReport.levels.map { (value: $0.0, label: $0.1) }, selection: $level)
                    let shown = reports.filter { level == "all" || $0.level == level }
                    if shown.isEmpty { Text("Nothing reported. That is the good outcome.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
                    ForEach(Array(shown.prefix(most).enumerated()), id: \.offset) { _, r in
                        DisclosureGroup {
                            Text([r.detail, r.client].filter { !$0.isEmpty }.joined(separator: "\n")).textRole(.bodyS).foregroundStyle(Theme.textMuted)
                                .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                        } label: {
                            VStack(alignment: .leading, spacing: 2) {
                                Text("\(r.word) \u{00B7} \(Date(timeIntervalSince1970: Double(r.timeMs) / 1000).formatted(date: .abbreviated, time: .standard))").textRole(.labelM).foregroundStyle(Theme.textMuted)
                                Text(r.message).textRole(.bodyM).lineLimit(3)
                            }
                        }
                    }
                    if shown.count > most { WideButton("Show more") { most += 50 } }
                }
            }
        }
        .task(id: model.client != nil) {
            while !Task.isCancelled { await load(); try? await Task.sleep(nanoseconds: 10_000_000_000) }
        }
    }

    @ViewBuilder private var speeds: some View {
        if let speed, speed.orders > 0 {
            Text("The last \(speed.orders) orders").textRole(.titleS)
            ForEach(Array(speed.stages.enumerated()), id: \.offset) { _, s in
                KeyValueRow(key: s.words, value: "\(OrderSpeed.words(s.usual)), slowest \(OrderSpeed.words(s.slowest))")
            }
            Text("Each time starts when the engine hands the order over. A slow first answer is the broker; a slow wait is a busy link.").textRole(.bodyS).foregroundStyle(Theme.textMuted)
        } else { Text("No orders timed yet.").textRole(.bodyM).foregroundStyle(Theme.textMuted) }
    }

    private func load() async {
        guard let client = model.client else { speed = nil; reports = nil; return }
        speed = try? await client.orderSpeed()
        do { reports = try await client.reports(); problem = nil } catch let e as DeskError where e.status == 404 {
            reports = nil; problem = "This engine keeps no reports."
        } catch { if reports == nil { problem = "The reports did not load. \(model.describe(error))" } }
    }
}
