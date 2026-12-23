import DeskKit
import Foundation

/// What became of an order.
enum Placed: Equatable {
    case done(String)
    /// Nothing happened, and why.
    case refused(String)
    /// The answer was lost: it may be in.
    case unsure(String)

    var words: String {
        switch self {
        case let .done(w), let .refused(w), let .unsure(w): return w
        }
    }
    var isDone: Bool { if case .done = self { return true } else { return false } }
}

/// Every order placed by hand goes through `place`, whichever account it is for.
extension AppModel {
    static func otherAccount(_ meant: AccountKey) -> String {
        meant.isPaper
            ? "This order was for a paper account, and another account is in use now. Nothing was sent."
            : "This order was for an MT5 account, and another account is in use now. Nothing was sent."
    }

    /// The rule of the trader's own that asks for a stop on this market, or nil.
    func stopRule(_ symbol: String) -> String? {
        if let id = paperId, let kept = paperBook, kept.id == id,
           let own = StopRules.forSymbol(kept.book.view(nowMs: AppModel.nowMs()), symbol) { return own }
        return StopRules.forSymbol(rulebook, symbol)
    }

    /// Why no order can go now, in words, or nil.
    var tradingLocked: String? {
        guard hasAccount else { return "Add an account to trade." }
        guard connected else { return "Your account is not answering. Trading waits until it does." }
        if !onPaper, state?.engine.armed != true { return "Arm your account on Accounts to trade." }
        return nil
    }

    /// `ticket` is told the broker's number for it, when there is one.
    func place(_ draft: OrderDraft, ticket: ((Int64) -> Void)? = nil) async -> Placed {
        guard draft.account == account else { return .refused(AppModel.otherAccount(draft.account)) }
        if draft.account.isPaper { return await placePaper(draft) }
        guard case let .mt5(login, server) = draft.account, let client else { return .refused("No MT5 account is connected. Nothing was sent.") }
        let store = PendingEntryOrderStore.applicationStore()
        let id = UUID().uuidString.lowercased()
        let body: Data
        let scope: BrokerReceiptScope
        do {
            // Read again: the account may have changed since the order was drawn.
            let now = try await client.state()
            guard self.client === client, now.login == login, now.server == server else { return .refused(AppModel.otherAccount(draft.account)) }
            guard now.engine.armed else { return .refused("Arm your account on Accounts to trade. Nothing was sent.") }
            scope = BrokerReceiptScope.capture(brand: brand.id, accountMode: now.accountMode, source: hub?.historySource)
            if try waiting(login: login, server: server, scope: scope) {
                return .refused("An earlier order or change has no answer yet. Check it on Trades first. Nothing was sent.")
            }
            body = try OrderCommand.body(try ChartOrder.command(draft), id: "rn:\(id)")
            // Kept before it is sent, so a lost answer can be asked about.
            try store.remember(PendingEntryOrder(id: id, login: login, server: server, request: body, scope: scope))
        } catch { return .refused("\(describe(error)) Nothing was sent.") }
        do {
            let result = try await client.sendOrder(body)
            try store.settle(id)
            await refresh()
            if result.ok {
                if let number = result.order, number > 0 { ticket?(number) }
                return .done("\(ChartOrder.words(draft)) \(Format.volume(draft.lots)) \(marketName(draft.symbol)): \(draft.isMarket ? "filled" : "waiting at the broker").")
            }
            return .refused("The broker refused the order: \(result.error.isEmpty ? "no reason given" : result.error)")
        } catch let e as DeskError where !TradeWords.outcomeUnknown(e) {
            try? store.settle(id)
            return .refused(TradeWords.problem(e))
        } catch {
            await refresh()
            return .unsure("The answer was lost, so this order may or may not be in. Check it on Trades before you send another.")
        }
    }

    /// Two orders one after the other, linked when asked to. The first that is
    /// not in stops it, and what is in already is said, so it is never sent twice.
    func placeBoth(_ drafts: [OrderDraft], linked: Bool) async -> Placed {
        var tickets: [Int64] = [], done: [String] = []
        for draft in drafts {
            let result = await place(draft) { tickets.append($0) }
            if case let .done(words) = result { done.append(words); continue }
            if done.isEmpty { return result }
            let words = "The first order is in: \(done.joined(separator: " ")) The second is not. \(result.words)"
            // The first is in, so none of it may be sent again as it stands.
            return .unsure(words)
        }
        let all = done.joined(separator: " ")
        guard linked else { return .done(all) }
        do {
            guard tickets.count == 2, let client, let first = drafts.first, first.account == account else { throw TradeProblem("The broker gave no order numbers") }
            try await client.linkOrders(try LinkedOrders.body(symbol: first.symbol, tickets[0], tickets[1], nowMs: Int64(Date().timeIntervalSince1970 * 1000)))
            return .done("\(all) When one fills, the other is cancelled.")
        } catch {
            return .unsure("\(all) They could not be linked, so filling one will not cancel the other. Link them on Trades, under Waiting. \(describe(error))")
        }
    }

    /// Whether anything sent for this account still has no answer.
    func waiting(login: Int64, server: String, scope: BrokerReceiptScope) throws -> Bool {
        let text = String(login)
        return try !PendingEntryOrderStore.applicationStore().pending(login: login, server: server, scope: scope).isEmpty
            || !PendingTradeActionStore.applicationStore(origin: .native).pending(login: text, server: server, scope: scope).isEmpty
            || !PendingTradeActionStore.applicationStore().pending(login: text, server: server, scope: scope).isEmpty
    }

    /// Changes a trade on the account it was reviewed on, keeping the request
    /// until its answer is known. Used where one press changes a trade; the
    /// change sheet does the same with its own steps.
    func changeTrade(_ trade: ManagedTrade, _ operation: TradeOperation, on reviewed: AccountKey) async -> Placed {
        guard reviewed == account else { return .refused(AppModel.otherAccount(reviewed)) }
        if reviewed.isPaper {
            if let problem = await changePaperTrade(trade, operation) { return .refused(problem) }
            return .done("Done.")
        }
        guard case let .mt5(login, server) = reviewed, let client else { return .refused("No MT5 account is connected. Nothing was sent.") }
        let store = PendingTradeActionStore.applicationStore(origin: .native)
        let id = UUID().uuidString.lowercased()
        let body: Data
        do {
            let now = try await client.state()
            guard self.client === client, now.login == login, now.server == server else { return .refused(AppModel.otherAccount(reviewed)) }
            let scope = BrokerReceiptScope.capture(brand: brand.id, accountMode: now.accountMode, source: hub?.historySource)
            if try waiting(login: login, server: server, scope: scope) {
                return .refused("An earlier order or change has no answer yet. Check it on Trades first. Nothing was sent.")
            }
            body = try TradeActionRequest(account: MobileAccount(now), trade: trade, operation: operation, mutationId: "mobile:\(id)").json()
            try store.remember(PendingTradeAction(reviewId: id, login: String(login), server: server, request: body, scope: scope, origin: .native))
        } catch { return .refused("\(describe(error)) Nothing was sent.") }
        do {
            let result = try await client.tradeAction(body)
            try store.settle(id)
            return result.ok ? .done("Done.") : .refused("The broker refused the change: \(result.error.isEmpty ? "no reason given" : result.error)")
        } catch let e as DeskError where !TradeWords.outcomeUnknown(e) {
            try? store.settle(id)
            return .refused(TradeWords.problem(e))
        } catch {
            return .unsure("The answer was lost, so this change may or may not be in. Check it on Trades.")
        }
    }

    /// Closes a trade and opens the other way at the same size, on the account
    /// it was reviewed on. The new one has no stop unless the trader's rules need it.
    func flip(_ trade: ManagedTrade, on reviewed: AccountKey) async -> Placed {
        guard reviewed == account else { return .refused(AppModel.otherAccount(reviewed)) }
        guard !trade.pending else { return .refused("A waiting order cannot be reversed.") }
        if let locked = tradingLocked { return .refused(locked) }
        if reviewed.isPaper { return await flipPaper(trade) }
        guard case let .mt5(login, server) = reviewed, let client else { return .refused("No MT5 account is connected. Nothing was sent.") }
        do {
            let now = try await client.state()
            guard self.client === client, now.login == login, now.server == server else { return .refused(AppModel.otherAccount(reviewed)) }
            guard now.engine.armed else { return .refused("Arm your account on Accounts to trade. Nothing was sent.") }
            let scope = BrokerReceiptScope.capture(brand: brand.id, accountMode: now.accountMode, source: hub?.historySource)
            if try waiting(login: login, server: server, scope: scope) {
                return .refused("An earlier order or change has no answer yet. Check it on Trades first. Nothing was sent.")
            }
        } catch { return .refused("\(describe(error)) Nothing was sent.") }
        do {
            let answer = try FlipWords.read(try await client.flip(trade.ticket), buy: !trade.buy)
            await refresh()
            return answer.done ? .done(answer.words) : .unsure(answer.words)
        } catch let e as DeskError {
            await refresh()
            return FlipWords.mayHaveClosed(e) ? .unsure("\(FlipWords.problem(e)) Check Trades before you try again.") : .refused(FlipWords.problem(e))
        } catch {
            await refresh()
            return .unsure("The answer was lost. Your trade may be closed, reversed or as it was. Check Trades before you try again.")
        }
    }

    /// The stop to entry on every trade in profit, on the account it was
    /// reviewed on: in one request for MT5, one after another on paper.
    func moveWinners(on reviewed: AccountKey) async -> Placed {
        guard reviewed == account else { return .refused(AppModel.otherAccount(reviewed)) }
        if let locked = tradingLocked { return .refused(locked) }
        if reviewed.isPaper { return await movePaperWinners(reviewed) }
        guard case let .mt5(login, server) = reviewed, let client else { return .refused("No MT5 account is connected. Nothing was sent.") }
        do {
            let now = try await client.state()
            guard self.client === client, now.login == login, now.server == server else { return .refused(AppModel.otherAccount(reviewed)) }
            guard now.engine.armed else { return .refused("Arm your account on Accounts to trade. Nothing was sent.") }
            let scope = BrokerReceiptScope.capture(brand: brand.id, accountMode: now.accountMode, source: hub?.historySource)
            if try waiting(login: login, server: server, scope: scope) {
                return .refused("An earlier order or change has no answer yet. Check it on Trades first. Nothing was sent.")
            }
        } catch { return .refused("\(describe(error)) Nothing was sent.") }
        do {
            let result = try await client.moveWinnersToBreakeven()
            await refresh()
            return result.problems.isEmpty ? .done(result.stopWords) : .refused(result.stopWords)
        } catch let e as DeskError where !TradeWords.outcomeUnknown(e) {
            return .refused(TradeWords.problem(e))
        } catch {
            await refresh()
            // Asking again is safe: a stop already at entry is left alone.
            return .unsure("The answer was lost, so some stops may have moved. Check your trades.")
        }
    }

    private func movePaperWinners(_ reviewed: AccountKey) async -> Placed {
        var result = BatchResult(changed: 0, asked: 0)
        for p in state?.positions ?? [] where p.net > 0 {
            let trade = ManagedTrade(position: p)
            guard let spec = state?.specs[p.symbol], let quote = quotes[p.symbol] else {
                result.asked += 1
                result.problems.append("\(marketName(p.symbol)): waiting for a live price.")
                continue
            }
            let plan = TradeMath.breakeven(buy: trade.buy, entry: trade.entry, currentStop: trade.sl, bid: quote.bid, ask: quote.ask, limits: spec.tradeLimits)
            if plan.available {
                result.asked += 1
                let done = await changeTrade(trade, .breakeven(price: plan.price), on: reviewed)
                if done.isDone { result.changed += 1 } else { result.problems.append("\(marketName(p.symbol)): \(done.words)") }
            } else if trade.sl <= 0 || (plan.price - trade.sl) * (trade.buy ? 1 : -1) > 0 {
                result.asked += 1
                result.problems.append("\(marketName(p.symbol)): \(plan.explanation).")
            }
        }
        return result.problems.isEmpty ? .done(result.stopWords) : .refused(result.stopWords)
    }

    // MARK: - charts

    /// Candles for the account in use: from its broker, or the brand's prices for paper.
    func bars(_ symbol: String, _ timeframe: String, count: Int, before: Int64? = nil) async throws -> [CoreBar] {
        if !onPaper, let client { return try await client.bars(symbol: symbol, timeframe: timeframe, count: count, before: before) }
        guard let client = hub?.client else { throw TradeProblem("Add an account to see candles.") }
        return try await client.marketBars(symbol: symbol, timeframe: timeframe, count: count, before: before)
    }

    /// Closed and open trades as broker deals, for History.
    func deals(from: Int64, to: Int64) async throws -> [CoreDeal] {
        if onPaper { return (paperAccount?.deals() ?? []).filter { $0.time >= from && $0.time <= to } }
        guard let client else { throw TradeProblem("No account is connected.") }
        return try await client.deals(from: from, to: to)
    }
}
