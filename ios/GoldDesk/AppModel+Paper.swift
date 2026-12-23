import DeskKit
import Foundation

/// Paper accounts: pretend money the brand's server holds and fills at live
/// prices. Read every few seconds while one is in use. The server does not
/// know the trader's own rules, so the app checks them before it sends.
extension AppModel {
    private var paperHub: HubClient? { hub?.signedIn == true ? hub?.client : nil }
    static func nowMs() -> Int64 { Int64(Date().timeIntervalSince1970 * 1000) }

    // MARK: - reading

    func startPaper() {
        guard paperPoller == nil, onPaper else { return }
        paperPoller = Task { [weak self] in
            while !Task.isCancelled {
                guard let self else { return }
                await self.refreshPaper()
                await self.keepHoldingRules()
                try? await Task.sleep(nanoseconds: 4_000_000_000)
            }
        }
    }

    func stopPaper() {
        paperPoller?.cancel()
        paperPoller = nil
    }

    func refreshPaper() async {
        guard let client = paperHub else {
            paperConnected = false
            paperError = "Sign in to \(hub?.brandName ?? brand.name) to use paper accounts."
            return
        }
        do {
            let list = try await client.paperAccounts()
            guard hub?.client === client else { return }
            paperQuotes = list.symbols
            paper = list.accounts
            paperLoaded = true
            paperConnected = true
            paperError = nil
            // Removed on another device: nothing is left to show.
            if let id = paperId, !list.accounts.contains(where: { String($0.id) == id }) { choosePaper(nil) }
            buildPaperState()
        } catch {
            if Task.isCancelled { return }
            paperConnected = false
            paperError = describe(error)
        }
    }

    func buildPaperState() {
        paperState = paperAccount?.state(quotes: paperQuotes, nowMs: AppModel.nowMs())
    }

    /// Runs one change to the list of paper accounts and reads it again. Returns the problem.
    func changePaper(_ run: (HubClient) async throws -> Void) async -> String? {
        guard let client = paperHub else { return "Sign in to \(hub?.brandName ?? brand.name) first." }
        do {
            try await run(client)
            await refreshPaper()
            return nil
        } catch { return describe(error) }
    }

    /// Makes a paper account and goes over to it.
    func addPaper(_ form: PaperForm) async -> String? {
        let before = Set(paper.map(\.id))
        if let problem = form.problem { return problem }
        if let problem = await changePaper({ try await $0.addPaperAccount(form) }) { return problem }
        if let made = paper.first(where: { !before.contains($0.id) }) { choosePaper(String(made.id)) }
        return nil
    }

    // MARK: - the trader's own rules

    func paperRulebook(fresh: Bool = false) async throws -> PaperRulebook {
        guard let id = paperId, let client = paperHub else { throw TradeProblem("No paper account is in use.") }
        if !fresh, let kept = paperBook, kept.id == id, Date().timeIntervalSince(kept.at) < 30 { return kept.book }
        let book = try PaperRulebook(config: try await client.paperConfig(id), nowMs: AppModel.nowMs())
        guard paperId == id else { throw TradeProblem("The account changed. Try again.") }
        paperBook = (id, book, Date())
        return book
    }

    /// Changes this account's own rules. Another device may have saved
    /// meanwhile: then the change is made again on what it saved.
    func changePaperRule(_ change: PaperRulebook.Change) async throws -> Rulebook {
        guard let id = paperId, let client = paperHub else { throw TradeProblem("No paper account is in use.") }
        var tries = 0
        while true {
            var book = try await paperRulebook(fresh: true)
            try book.apply(change, nowMs: AppModel.nowMs())
            do {
                try await client.savePaperConfig(id, try book.body())
                return try await paperRulebook(fresh: true).view(nowMs: AppModel.nowMs())
            } catch let e as HubError where e.status == 409 && tries < 2 {
                tries += 1
            }
        }
    }

    private var mt5Rules: [[String: Any]] {
        if let rulebook { return rulebook.rules.map(\.rule) }
        guard let data = defaults.data(forKey: "mt5Rules") else { return [] }
        return ((try? JSONSerialization.jsonObject(with: data)) as? [[String: Any]]) ?? []
    }

    private func standingKey(_ id: String) -> String { "paperStanding:\(id)" }
    private func standing(_ id: String) -> RuleStanding {
        defaults.data(forKey: standingKey(id)).flatMap { try? JSONDecoder().decode(RuleStanding.self, from: $0) } ?? RuleStanding()
    }
    private func keep(_ standing: RuleStanding, _ id: String) {
        defaults.set(try? JSONEncoder().encode(standing), forKey: standingKey(id))
    }

    /// Everything the rules look at, read now. Throws when the rules themselves cannot be read.
    private func rules(for symbol: String, account: PaperAccount) async throws -> PaperRules {
        let own: [[String: Any]]
        do { own = try await paperRulebook().rules } catch {
            throw TradeProblem("Your own rules could not be read, so nothing was sent. Check your connection and try again.")
        }
        let all = own + mt5Rules
        var sources = RuleSources()
        if PaperRules.newsNeeded(all) { sources.news = await releases() }
        for hours in PaperRules.trendsNeeded(all) {
            let tf = hours == 24 ? "D1" : "H\(hours)"
            guard let bars = try? await paperHub?.marketBars(symbol: symbol, timeframe: tf, count: 120) else { continue }
            if let up = PaperRules.trendUp(bars.map(\.close)) { sources.trends[hours] = up }
        }
        return PaperRules(rules: all, account: account, quotes: paperQuotes, sources: sources,
                          standing: standing(String(account.id)), nowMs: AppModel.nowMs())
    }

    private func releases() async -> [NewsEvent]? {
        guard let calendar = try? await readCalendar(), calendar.problem == nil else { return nil }
        return calendar.rows.map(\.event)
    }

    /// The release calendar, from the MT5 account's engine or the brand.
    func readCalendar() async throws -> NewsCalendar {
        if let client, engineConnected { return try await client.calendar() }
        guard let client = paperHub else { throw TradeProblem("Connect an account or sign in to see the calendar.") }
        return try await client.calendar()
    }

    /// Closes what a rule about holding says to close now, once each.
    private func keepHoldingRules() async {
        guard let account = paperAccount, !account.positions.isEmpty, let client = paperHub, paperConnected,
              let own = try? await paperRulebook().rules else { return }
        let checked = PaperRules(rules: own + mt5Rules, account: account, quotes: paperQuotes, sources: RuleSources(),
                                 standing: standing(String(account.id)), nowMs: AppModel.nowMs())
        for (id, why) in checked.toClose() where !paperClosing.contains(id) {
            paperClosing.insert(id)
            do {
                try await client.closePaperPosition(String(account.id), position: id, percent: 100, reason: "Your own rule")
                paperNote = "A trade was closed by your own rule. \(why)"
            } catch { paperClosing.remove(id) }
        }
    }

    // MARK: - orders

    func placePaper(_ draft: OrderDraft) async -> Placed {
        guard let id = draft.account.paperId, id == paperId, let client = paperHub else { return .refused(AppModel.otherAccount(draft.account)) }
        await refreshPaper()
        guard paperConnected, let account = paperAccount, String(account.id) == id else { return .refused("The paper account is not answering. Nothing was sent.") }
        do {
            var checked = try await rules(for: draft.symbol, account: account)
            let why = checked.entry(draft)
            keep(checked.standing, id)
            if let why { return .refused(why) }
            guard paperId == id else { return .refused(AppModel.otherAccount(draft.account)) }
            let body = try PaperOrders.body(draft, id: UUID().uuidString.lowercased())
            try await PaperOrders.placeOnce(body) { try await client.placePaperOrder(id, body: $0) }
            await refreshPaper()
            return .done("\(ChartOrder.words(draft)) \(Format.volume(draft.lots)) \(marketName(draft.symbol)): \(draft.isMarket ? "filled" : "waiting") on \(account.name).")
        } catch {
            await refreshPaper()
            let words = PaperOrders.problem(error)
            return error is TradeProblem || PaperOrders.saidNo(error) ? .refused(words) : .unsure(words)
        }
    }

    /// Closes a paper trade and opens the other way. The trader's rules are
    /// checked for the new trade before anything is closed.
    func flipPaper(_ trade: ManagedTrade) async -> Placed {
        guard let id = paperId, let key = account else { return .refused("No paper account is in use. Nothing was sent.") }
        await refreshPaper()
        guard paperConnected, var after = paperAccount, String(after.id) == id else { return .refused("The paper account is not answering. Nothing was sent.") }
        guard after.positions.contains(where: { $0.id == trade.ticket }) else { return .refused("This trade is already closed.") }
        guard let quote = quotes[trade.symbol], quote.bid > 0, quote.ask > 0 else { return .refused("Waiting for a live price. Nothing was sent.") }
        after.positions.removeAll { $0.id == trade.ticket }
        let buy = !trade.buy, entry = buy ? quote.ask : quote.bid, way: Double = buy ? 1 : -1
        let digits = state?.specs[trade.symbol]?.digits ?? 2
        let bare = OrderDraft(symbol: trade.symbol, buy: buy, kind: "market", entry: entry, lots: trade.volume, account: key)
        var withStop = bare
        if trade.sl > 0 { withStop.sl = ChartOrder.at(entry - way * abs(trade.entry - trade.sl), digits) }
        var withBoth = withStop
        if trade.tp > 0 { withBoth.tp = ChartOrder.at(entry + way * abs(trade.tp - trade.entry), digits) }
        var fits: OrderDraft?, first: String?
        do {
            // Only as much is carried over as the trader's own rules ask for.
            for draft in [bare, withStop, withBoth] where fits == nil {
                var checked = try await rules(for: trade.symbol, account: after)
                if let why = checked.entry(draft) { first = first ?? why } else { fits = draft }
            }
        } catch { return .refused("\(PaperOrders.problem(error)) Nothing was closed.") }
        guard let chosen = fits else { return .refused("Not reversed, and nothing was closed: \(first ?? "your rules would refuse the new trade").") }
        if let problem = await changePaperTrade(trade, .close) { return .refused("Not reversed. \(problem)") }
        let opened = await placePaper(chosen)
        guard opened.isDone else { return .unsure("Your trade was closed, but the other way was not opened: \(opened.words)") }
        return .done(FlipWords.done(buy: buy, stop: chosen.sl > 0, target: chosen.tp > 0))
    }

    /// Changes a paper trade or waiting order. Returns the problem, or nil when it is done.
    func changePaperTrade(_ trade: ManagedTrade, _ operation: TradeOperation) async -> String? {
        guard let id = paperId, let account = paperAccount, let client = paperHub else { return "This paper account is not in use now. Nothing was sent." }
        let order = trade.ticket - PaperAccount.orderOffset
        do {
            switch operation {
            case .cancel:
                try await client.cancelPaperOrder(id, order: order)
            case .close:
                try await client.closePaperPosition(id, position: trade.ticket, percent: 100)
            case let .partial(volume):
                guard trade.volume > 0 else { return "Enter the size to close." }
                try await client.closePaperPosition(id, position: trade.ticket, percent: min(100, volume / trade.volume * 100))
            case let .breakeven(price):
                try await client.changePaperPosition(id, position: trade.ticket, sl: price, tp: trade.tp)
            case let .edit(sl, tp, entry):
                let checked = try await rules(for: trade.symbol, account: account)
                if trade.pending {
                    let price = entry ?? trade.entry
                    let draft = OrderDraft(symbol: trade.symbol, buy: trade.buy, kind: trade.direction.hasSuffix("stop") ? "stop" : "limit",
                                           entry: price, lots: trade.volume, sl: sl, tp: tp, account: .paper(id: id))
                    if let why = checked.moved(draft) { return why }
                    try await client.changePaperOrder(id, order: order, price: price, sl: sl, tp: tp)
                } else {
                    if let p = account.positions.first(where: { $0.id == trade.ticket }), let why = checked.stopChange(p, to: sl) { return why }
                    try await client.changePaperPosition(id, position: trade.ticket, sl: sl, tp: tp)
                }
            }
            await refreshPaper()
            return nil
        } catch {
            await refreshPaper()
            if error is TradeProblem || PaperOrders.saidNo(error) { return PaperOrders.problem(error) }
            return "The paper account did not answer. Look at the trade before you try again."
        }
    }
}
