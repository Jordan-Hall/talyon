import Combine
import DeskKit
import Foundation

/// What is on the charts, shared by the Chart tab, its settings page and Pine
/// Studio. Signed in, it is the one document every Talyon app reads and
/// writes; otherwise it is kept on this phone.
@MainActor
final class ChartDesk: ObservableObject {
    struct Cell: Codable, Equatable {
        var market: String
        var timeframe: String
    }

    /// A script from the marketplace. The brand's server runs it.
    struct Installed: Identifiable {
        var number: Int64
        var title: String
        var inputs: [String: Any]
        var id: String { "hub-\(number)" }
    }

    static let timeframes = ["M1", "M5", "M15", "M30", "H1", "H4", "D1", "W1"]

    @Published private(set) var live = LiveChart()
    @Published private(set) var loaded = false
    /// Why the settings could not be read or saved.
    @Published private(set) var problem: String?
    @Published private(set) var installed: [Installed] = []
    @Published private(set) var catalogue: [LocalPineEngine.StudyCatalogItem] = []
    @Published var grid: ChartGrid { didSet { defaults.set(grid.rawValue, forKey: "chartGrid" + window) } }
    @Published var cells: [Cell] { didSet { defaults.set(try? JSONEncoder().encode(cells), forKey: "chartCells" + window) } }
    /// The windows this one follows, on a Mac.
    @Published var link = LinkGroup.none
    /// The chart the orders and pickers are for.
    @Published var active = 0
    /// A script on its way to Pine Studio.
    @Published var toEdit: ChartScript?
    /// The colour the next drawing gets, and whether its points are pulled to the candles.
    @Published var ink: String { didSet { defaults.set(ink, forKey: "drawingInk") } }
    @Published var magnet: Magnet { didSet { defaults.set(magnet.rawValue, forKey: "drawingMagnet") } }
    /// The member's price alerts, for the lines on the chart.
    @Published private(set) var alerts: [PriceAlert] = []
    /// Buy or Sell being dragged onto a chart, in the window's own points.
    @Published var dropping: Drop?
    struct Drop: Equatable { var buy: Bool, at: CGPoint, landed = false }
    /// Accounts where Buy and Sell are sent without asking. Kept for each
    /// account, so turning it on for paper never turns it on for real money.
    @Published private var oneClickFor: Set<String> { didSet { defaults.set(Array(oneClickFor).sorted(), forKey: OneClickWords.key) } }

    weak var hub: HubModel?
    /// The desk that reads and saves for every window. Nil for that one itself.
    private let main: ChartDesk?
    private let window: String
    private let defaults = UserDefaults.standard
    /// What the saved document says, and the document itself.
    private var synced = LiveChart()
    private var workspace: ChartWorkspace?
    /// The member the document belongs to; nil while it is this phone's own.
    private var member: String?
    private var saver: Task<Void, Never>?
    private var alertsRead = Date.distantPast
    private static let localKey = "chartWorkspace"
    private static let oldScriptsKey = "gd.pine_chart_scripts_v1"

    init() {
        main = nil
        window = ""
        let d = UserDefaults.standard
        grid = ChartGrid(rawValue: d.string(forKey: "chartGrid") ?? "") ?? .one
        cells = d.data(forKey: "chartCells").flatMap { try? JSONDecoder().decode([Cell].self, from: $0) } ?? []
        oneClickFor = Set(d.stringArray(forKey: OneClickWords.key) ?? [])
        ink = d.string(forKey: "drawingInk") ?? ChartMarking.colours[0].hex
        magnet = Magnet(rawValue: d.string(forKey: "drawingMagnet") ?? "") ?? .off
    }

    /// A window with charts of its own. Studies, scripts and 1-click are the
    /// same in every window, and only `main` saves them.
    init(window: String, of main: ChartDesk) {
        self.main = main
        self.window = "." + window
        hub = main.hub
        let d = UserDefaults.standard
        grid = ChartGrid(rawValue: d.string(forKey: "chartGrid." + window) ?? "") ?? .one
        cells = d.data(forKey: "chartCells." + window).flatMap { try? JSONDecoder().decode([Cell].self, from: $0) } ?? []
        oneClickFor = []
        ink = main.ink
        magnet = main.magnet
        main.$alerts.assign(to: &$alerts)
        main.$live.assign(to: &$live)
        main.$loaded.assign(to: &$loaded)
        main.$problem.assign(to: &$problem)
        main.$installed.assign(to: &$installed)
        main.$catalogue.assign(to: &$catalogue)
        main.$oneClickFor.assign(to: &$oneClickFor)
    }

    // MARK: - 1-click

    func oneClick(_ account: AccountKey?) -> Bool { account.map { oneClickFor.contains($0.text) } ?? false }
    func setOneClick(_ on: Bool, _ account: AccountKey?) {
        if let main { main.setOneClick(on, account); return }
        guard let account else { return }
        if on { oneClickFor.insert(account.text) } else { oneClickFor.remove(account.text) }
    }

    // MARK: - reading

    func load() async {
        if let main { hub = main.hub; await main.load(); return }
        if catalogue.isEmpty { catalogue = await LocalPineEngine.studyCatalog() }
        guard let hub, hub.signedIn, let client = hub.client else {
            if member != nil || !loaded { useLocal() }
            return
        }
        // Changes on their way out are newer than what the server has.
        guard saver == nil else { return }
        if member == hub.email, live != synced { save(); return }
        do {
            let fresh = try ChartWorkspace.parse(try await client.chartWorkspace())
            guard hub.signedIn, hub.client === client, saver == nil else { return }
            workspace = fresh
            synced = LiveChart.read(fresh.body)
            live = synced
            member = hub.email
            loaded = true
            problem = nil
            bringOldScripts()
            await readInstalled()
        } catch {
            if !loaded { useLocal() }
            problem = "Your saved chart settings could not be read. Changes you make now stay on \(DeviceWords.this) until they can."
        }
    }

    private var localBody: [String: Any] {
        defaults.data(forKey: Self.localKey).flatMap { try? RawJSON.object($0) } ?? [:]
    }

    private func useLocal() {
        member = nil
        workspace = nil
        installed = []
        synced = LiveChart.read(localBody)
        live = synced
        loaded = true
        problem = nil
        bringOldScripts()
    }

    /// Scripts an older version kept by themselves, and ones added while
    /// signed out, go onto the shared chart. None is lost.
    private func bringOldScripts() {
        var also = false
        if member != nil {
            // Drawings and views made while signed out, each one once.
            let own = LiveChart.read(localBody)
            var next = live
            for (market, list) in own.drawings {
                let have = Set(next.drawn(on: market).map(\.id))
                for d in list where !have.contains(d.id) && next.drawn(on: market).count < LiveChart.mostDrawings { next.draw(d, on: market) }
            }
            let views = Set(next.views.map(\.id))
            next.views += own.views.filter { !views.contains($0.id) }
            also = next.drawings != live.drawings || next.views != live.views
            if also { change { $0.drawings = next.drawings; $0.views = next.views } }
        }
        var bring = LocalPineEngine.PineChartScriptStore.load().map {
            ChartScript(id: $0.id, title: $0.title, source: $0.source, enabled: $0.enabled, overlay: $0.overlay)
        }
        if member != nil {
            let own = LiveChart.read(localBody)
            bring += own.scripts + own.shelf.map { script in
                var off = script
                off.enabled = false
                return off
            }
        }
        let have = Set((live.scripts + live.shelf).map(\.id)), sources = Set((live.scripts + live.shelf).map(\.source))
        let new = bring.filter { !have.contains($0.id) && !sources.contains($0.source) }
        if !new.isEmpty {
            change { chart in
                for script in new { if script.enabled { chart.putOn(script) } else { chart.shelf.append(script) } }
            }
        }
        // On the brand's server only once it says so: until then this phone keeps its copy.
        if member == nil || new.isEmpty { defaults.removeObject(forKey: Self.oldScriptsKey) }
        if member != nil, new.isEmpty, !also { defaults.removeObject(forKey: Self.localKey) }
    }

    // MARK: - changing

    func flip(_ what: ChartShown) { change { $0.flip(what) } }

    /// Hides Buy and Sell, or puts them back where they were.
    func flipBar() {
        let key = "tradeBarBefore"
        if live.tradeBar == .hidden {
            let was = TradeBarPlace(rawValue: defaults.string(forKey: key) ?? "")
            change { $0.tradeBar = was == .hidden ? nil : was }
        } else {
            defaults.set(live.tradeBar?.rawValue, forKey: key)
            change { $0.tradeBar = .hidden }
        }
    }

    func change(_ edit: (inout LiveChart) -> Void) {
        if let main { main.change(edit); return }
        var next = live
        edit(&next)
        guard next != live else { return }
        live = next
        if member == nil { keepLocal() } else { save() }
    }

    private func keepLocal() {
        let body = live.write(over: localBody, from: synced)
        guard let data = try? RawJSON.data(body) else { return }
        defaults.set(data, forKey: Self.localKey)
        synced = live
    }

    /// Saves a moment after the last change, one at a time.
    private func save() {
        guard saver == nil else { return }
        saver = Task { [weak self] in
            var tries = 0
            while let self, self.live != self.synced {
                try? await Task.sleep(nanoseconds: tries == 0 ? 600_000_000 : 5_000_000_000)
                guard let hub = self.hub, hub.signedIn, hub.email == self.member, let client = hub.client else { break }
                let after = self.live
                do {
                    let saved = try await ChartWorkspace.save(from: self.synced, to: after, over: self.workspace,
                                                              get: { try await client.chartWorkspace() }, put: { try await client.saveChartWorkspace($0) })
                    self.workspace = saved
                    // What another device changed meanwhile comes in too, unless more was changed here.
                    if self.live == after { self.live = LiveChart.read(saved.body); self.synced = self.live } else { self.synced = after }
                    self.problem = nil
                    tries = 0
                } catch {
                    tries += 1
                    self.problem = "Your chart settings are not saved yet. They are sent again when the brand answers."
                    if tries >= 5 { break }
                }
            }
            self?.saver = nil
        }
    }

    // MARK: - price alerts

    /// Asked for by every chart, and read at most once a minute.
    func readAlerts(now: Bool = false) async {
        if let main { await main.readAlerts(now: now); return }
        guard let hub, hub.signedIn, let client = hub.client else { alerts = []; alertsRead = .distantPast; return }
        guard now || Date().timeIntervalSince(alertsRead) > 55 else { return }
        alertsRead = Date()
        guard let data = try? await client.memberAlertsJSON(), let list = try? PriceAlert.list(data), hub.client === client else { return }
        alerts = list
    }

    // MARK: - marketplace scripts

    func readInstalled() async {
        if let main { await main.readInstalled(); return }
        guard let hub, hub.signedIn, let client = hub.client else { installed = []; return }
        guard let data = try? await client.scriptCatalogueJSON(scope: "installed", query: ""), let root = try? RawJSON.object(data) else { return }
        var list: [Installed] = []
        for item in RawJSON.list(root["scripts"]) {
            let o = RawJSON.dict(item)
            guard let id = (o["id"] as? NSNumber)?.int64Value else { continue }
            let detail = (try? await client.scriptDetailJSON(id)).flatMap { try? RawJSON.object($0) }
            list.append(Installed(number: id, title: RawJSON.text(o["name"]) ?? "Script", inputs: RawJSON.dict(detail?["install"])))
        }
        guard hub.client === client else { return }
        installed = list
    }

    /// Installs one, starting its free days when it is paid for. Returns the problem.
    func install(_ id: Int64, on: Bool) async -> String? {
        if let main { return await main.install(id, on: on) }
        guard let client = hub?.client, hub?.signedIn == true else { return "Sign in first." }
        do {
            if on {
                let script = RawJSON.dict(try RawJSON.object(try await client.scriptDetailJSON(id))["script"])
                if RawJSON.bool(script["entitled"]) == false, (RawJSON.number(script["trial_days"]) ?? 0) > 0 { try await client.startScriptTrial(id) }
                _ = try await client.installScriptJSON(id, payload: try RawJSON.data(["inputs": [String: Any]()] as [String: Any]))
            } else {
                _ = try await client.uninstallScriptJSON(id)
                change { $0.hidden.remove("script:hub-\(id)") }
            }
            await readInstalled()
            return nil
        } catch { return ConnectionWords.of(error) }
    }

    func setInputs(_ script: Installed, _ inputs: [String: Any]) async -> String? {
        if let main { return await main.setInputs(script, inputs) }
        guard let client = hub?.client else { return "Sign in first." }
        do {
            _ = try await client.installScriptJSON(script.number, payload: try RawJSON.data(["inputs": inputs] as [String: Any]))
            if let i = installed.firstIndex(where: { $0.number == script.number }) { installed[i].inputs = inputs }
            return nil
        } catch { return ConnectionWords.of(error) }
    }
}

enum ConnectionWords {
    static func of(_ error: Error) -> String {
        if let e = error as? HubError { return e.message.isEmpty ? "The brand did not accept that." : e.message }
        if let e = error as? TradeProblem { return e.message }
        if error is URLError { return "The brand did not answer. Check your connection and try again." }
        return error.localizedDescription
    }
}
