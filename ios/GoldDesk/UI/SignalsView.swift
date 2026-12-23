import DeskKit
import SwiftUI

/// Signals: what is waiting for an answer (Inbox), what became of each
/// message (Past signals), and each channel's mode (Channels).
struct SignalsView: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var hub: HubModel
    @EnvironmentObject private var router: Router
    @State private var history: [SignalRecord] = []
    @State private var lane: SignalCategory?
    @State private var error: String?
    @State private var notice: String?
    /// The signal id, or "ch-<id>" for a channel, while the engine answers.
    @State private var busy: String?
    /// The signal whose Place trade is waiting for its confirmation.
    @State private var placing: CorePending?
    /// The channel about to be set to Auto, waiting for its confirmation.
    @State private var autoFor: SignalChannel?
    @StateObject private var care = ChannelCare()
    @State private var rulesFor: SignalChannel?
    @State private var telegram = false
    @State private var traders = false

    var body: some View {
        VStack(spacing: 0) {
            pages.padding(.horizontal, Theme.Space.l).padding(.vertical, Theme.Space.s)
            // The channels are settings: they have the settings search over them.
            if router.signalsPage == .channels {
                SettingsPage(page: .channels) {
                    messages
                    channelList.setting("channels.modes")
                }
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: Theme.Space.m) {
                        messages
                        if router.signalsPage == .pastSignals { historyList } else { inbox }
                    }
                    .padding(Theme.Space.l)
                }
            }
        }
        .background(Theme.background)
        .navigationTitle("Signals")
        .refreshable { await load() }
        .task(id: model.client != nil) {
            // Signals arrive at any moment; the page keeps itself current
            // while it is on screen.
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(nanoseconds: 5_000_000_000)
            }
        }
        .sheet(item: $rulesFor) { c in ChannelRulesSheet(channel: c).environmentObject(model).sheetRoom(width: 500, height: 680) }
        .sheet(isPresented: $telegram) { TelegramLinkView().environmentObject(model).environmentObject(router).sheetRoom(width: 480, height: 640) }
        .sheet(isPresented: $traders) { TelegramTradersView().environmentObject(model).environmentObject(hub).environmentObject(router).sheetRoom(width: 500, height: 680) }
        .confirmationDialog("Place this trade?", isPresented: Binding(get: { placing != nil }, set: { if !$0 { placing = nil } }),
                            titleVisibility: .visible, presenting: placing) { p in
            Button("Place trade") { decide(p, place: true) }
            Button("Keep it waiting", role: .cancel) {}
        } message: { p in
            let offer = SignalWords.offer(p)
            Text("\(offer.head)\n\(offer.detail)")
        }
        .confirmationDialog("Set this channel to Auto?", isPresented: Binding(get: { autoFor != nil }, set: { if !$0 { autoFor = nil } }),
                            titleVisibility: .visible, presenting: autoFor) { c in
            Button("Set \(c.name) to Auto") { apply(c, .auto) }
            Button("Keep it as it is", role: .cancel) {}
        } message: { c in
            Text("Auto places each of \(c.name)'s trades without asking, and tells you after. \(c.rulesSummary).")
        }
    }

    // MARK: - pages

    private var pages: some View {
        let waiting = model.signals.pending.count
        return ChoiceBar(options: [(value: Page.signals, label: waiting > 0 ? "Inbox (\(waiting))" : "Inbox"),
                                   (value: Page.pastSignals, label: "Past"),
                                   (value: Page.channels, label: "Channels")],
                         selection: $router.signalsPage)
    }

    @ViewBuilder private var messages: some View {
        if model.onPaper && model.hasMt5 {
            Text("Channels trade your MT5 account, not the paper account you are looking at.").textRole(.bodyM).foregroundStyle(Theme.textMuted)
        }
        if let notice { Text(notice).textRole(.bodyM).foregroundStyle(Theme.text) }
        if let error { ProblemLine(error) }
        if model.signalsLoaded == false { ProblemLine("Your signals did not load. Pull to refresh.") }
    }

    @ViewBuilder private var inbox: some View {
        let pending = model.signals.pending
        if pending.isEmpty {
            EmptyCard(title: "Nothing waiting", message: "A signal from a channel set to Ask me shows here, with Decline and Place trade.")
        }
        ForEach(pending) { p in
            SignalCard(pending: p, busy: busy == p.id, enabled: model.engineConnected && busy == nil,
                       onDecline: { decide(p, place: false) }, onPlace: { placing = p })
        }
        let baskets = model.signals.baskets
        if !baskets.isEmpty {
            Text("Open signal trades").textRole(.titleS).foregroundStyle(Theme.textMuted).padding(.top, Theme.Space.s)
            ForEach(baskets) { b in
                BasketRow(basket: b, label: marketName(model.markets.label(b.symbol)))
            }
        }
        // Signals the brand's hub handed this phone, in the same cards.
        HubSignalsSection()
    }

    @ViewBuilder private var historyList: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Theme.Space.s) {
                FilterChip(title: "All", selected: lane == nil) { lane = nil }
                ForEach(SignalCategory.allCases, id: \.self) { c in
                    FilterChip(title: c.rawValue, selected: lane == c) { lane = c }
                }
            }
        }
        let shown = history.filter {
            SignalHistoryVisibility.visible($0.message, hubEnabled: !hub.address.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                current: hub.historySource, entitled: hub.historyAccess.map { Set($0.entitledChannels) })
            && (lane == nil || $0.category == lane)
        }
        if shown.isEmpty {
            EmptyCard(title: history.isEmpty ? "No messages yet" : "Nothing here",
                      message: history.isEmpty
                        ? "Every message from your channels shows here, with what was done about it."
                        : "No message in this period was \(lane?.rawValue.lowercased() ?? "handled"). Choose All to see every message.")
        }
        ForEach(shown) { r in
            SignalHistoryCard(record: r, offset: model.engineState?.serverUtcOffsetSeconds)
        }
    }

    private var channelList: some View {
        VStack(alignment: .leading, spacing: Theme.Space.m) {
        Text("Off reads and records but trades nothing. Ask me asks before each trade. Auto places it and tells you after.")
            .textRole(.bodyS).foregroundStyle(Theme.textMuted)
        if model.signals.channels.isEmpty {
            EmptyCard(title: "No channels yet",
                      message: "Link your Telegram, or follow a back-tested trader. A new channel starts Off.")
        }
        ForEach(model.signals.channels) { c in
            ChannelRow(channel: c, busy: busy == "ch-\(c.id)", enabled: model.engineConnected && busy == nil) { mode in
                choose(c, mode)
            }
            VStack(alignment: .leading, spacing: Theme.Space.s) {
                WideButton("Trading rules\u{2026}") { rulesFor = c }.disabled(!model.engineConnected)
                ChannelCareRow(care: care, channel: c.id)
            }
            .padding(.horizontal, Theme.Space.l)
        }
        if let problem = care.problem { ProblemLine(problem) }
        Card("More channels") {
            WideButton("Your Telegram") { telegram = true }
            WideButton("Back-tested traders") { traders = true }
        }
        .setting("channels.add")
        SourceScoresCard()
        }
        .task(id: model.client != nil) {
            while !Task.isCancelled { await care.read(model); try? await Task.sleep(nanoseconds: 15_000_000_000) }
        }
    }

    // MARK: - actions

    private func load() async {
        await hub.refreshHistoryAccess()
        await model.refreshSignals()
        guard let client = model.client else { return }
        if let recent = try? await client.signalHistory() { history = recent }
    }

    private func decide(_ p: CorePending, place: Bool) {
        busy = p.id
        error = nil
        notice = place ? "Placing…" : "Declining…"
        Task {
            let problem = await model.decide(p.id, place: place)
            busy = nil
            if let problem {
                notice = nil
                error = (place ? "The trade was not placed: " : "The signal was not declined: ") + problem
            } else {
                notice = place ? "Placed: \(SignalWords.offer(p).head)" : "Declined"
            }
        }
    }

    private func choose(_ c: SignalChannel, _ mode: ChannelMode) {
        guard mode != c.channelMode else { return }
        if mode == .auto { autoFor = c } else { apply(c, mode) }
    }

    private func apply(_ c: SignalChannel, _ mode: ChannelMode) {
        busy = "ch-\(c.id)"
        error = nil
        notice = "Saving…"
        Task {
            let problem = await model.setChannelMode(c.id, mode)
            busy = nil
            if let problem {
                notice = nil
                error = "\(c.name) was not changed: \(problem)"
            } else {
                notice = "\(c.name) is set to \(mode.label)"
            }
        }
    }
}

// MARK: - cards

/// A waiting signal (docs/DESIGN.md, Signal card): direction and channel, the
/// sentence, the stop, targets and risk, the channel's own words, then Decline
/// and Place trade.
struct SignalCard: View {
    var pending: CorePending
    var busy: Bool
    var enabled: Bool
    var onDecline: () -> Void
    var onPlace: () -> Void

    var body: some View {
        let offer = SignalWords.offer(pending)
        let care = SignalWords.offerNeedsCare(pending)
        VStack(alignment: .leading, spacing: Theme.Space.m) {
            HStack(spacing: Theme.Space.s) {
                DirectionTag(wire: pending.plan.side)
                Text(pending.channel).textRole(.labelL).foregroundStyle(Theme.textMuted).lineLimit(1)
            }
            Text(offer.head).textRole(.titleL)
            HStack(alignment: .top, spacing: Theme.Space.s) {
                if care {
                    ToneMark(tone: .caution, color: Theme.caution, size: 10).padding(.top, Theme.Space.xs)
                }
                Text(offer.detail).textRole(.bodyM).foregroundStyle(care ? Theme.caution : Theme.textMuted)
            }
            QuotedMessage(title: "The channel said", text: pending.text)
            HStack(spacing: Theme.Space.s) {
                Button(action: onDecline) {
                    Text("Decline").textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap)
                }
                .buttonStyle(.bordered)
                Button(action: onPlace) {
                    Text(busy ? "Placing…" : "Place trade").textRole(.labelL).frame(maxWidth: .infinity, minHeight: Theme.minTap)
                }
                .buttonStyle(.borderedProminent)
                .foregroundStyle(Theme.onAccent)
            }
            .disabled(!enabled)
        }
        .padding(Theme.Space.l)
        .background(RoundedRectangle(cornerRadius: Theme.Radius.card).fill(Theme.surface))
        .overlay(RoundedRectangle(cornerRadius: Theme.Radius.card).stroke(Theme.outline))
    }
}

/// A channel's message, quoted: the first five lines, and the rest on request.
struct QuotedMessage: View {
    var title: String
    var text: String
    @State private var expanded = false

    var body: some View {
        let message = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let long = message.split(separator: "\n", omittingEmptySubsequences: false).count > 5 || message.count > 280
        VStack(alignment: .leading, spacing: Theme.Space.xs) {
            Text(title).textRole(.labelM).foregroundStyle(Theme.textMuted)
            HStack(alignment: .top, spacing: Theme.Space.s) {
                Rectangle().fill(Theme.outline).frame(width: 3)
                Text(message.isEmpty ? "(no text)" : message)
                    .textRole(.bodyM)
                    .lineLimit(expanded ? nil : 5)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .fixedSize(horizontal: false, vertical: true)
            if long {
                Button(expanded ? "Show less" : "Show the whole message") { expanded.toggle() }
                    .textRole(.labelL)
                    .frame(minHeight: Theme.minTap)
                    .buttonStyle(.borderless)
            }
        }
    }
}

/// One open signal trade: its channel, direction and layers.
struct BasketRow: View {
    var basket: SignalBasket
    var label: String

    var body: some View {
        HStack(alignment: .center, spacing: Theme.Space.m) {
            VStack(alignment: .leading, spacing: Theme.Space.xs) {
                Text(basket.channel).textRole(.labelM).foregroundStyle(Theme.textMuted)
                HStack(spacing: Theme.Space.s) {
                    DirectionTag(wire: basket.side)
                    Text(label).textRole(.titleM)
                }
            }
            Spacer()
            VStack(alignment: .trailing, spacing: Theme.Space.xs) {
                Text("\(basket.tickets.count) \(basket.tickets.count == 1 ? "layer" : "layers")").textRole(.bodyM)
                if basket.riskFree { Text("Stop at breakeven").textRole(.bodyS).foregroundStyle(Theme.textMuted) }
            }
        }
        .padding(Theme.Space.m)
        .background(RoundedRectangle(cornerRadius: Theme.Radius.panel).fill(Theme.surface))
        .overlay(RoundedRectangle(cornerRadius: Theme.Radius.panel).stroke(Theme.outline))
        .accessibilityElement(children: .combine)
    }
}

/// What became of one message: channel and time, the outcome as a
/// mark and a word, the reason as a sentence, then the message.
struct SignalHistoryCard: View {
    var record: SignalRecord
    var offset: Int64?

    var body: some View {
        let warn = record.outcome == "failed" || record.outcome == "uncertain"
        VStack(alignment: .leading, spacing: Theme.Space.s) {
            HStack {
                Text(record.message.channel + (record.message.source == nil ? " · Source not known" : "")).textRole(.labelM).foregroundStyle(Theme.textMuted).lineLimit(1)
                Spacer()
                Text(Format.brokerTime(record.receivedMs / 1000, offsetSeconds: offset)).textRole(.labelM).foregroundStyle(Theme.textMuted)
            }
            Text(record.outcomeLabel).textRole(.titleS).foregroundStyle(warn ? Theme.caution : Theme.text)
            if let reason = record.reasonText {
                Text(reason).textRole(.bodyM).foregroundStyle(Theme.textMuted)
            }
            QuotedMessage(title: "The channel said", text: record.message.text)
        }
        .padding(Theme.Space.l)
        .background(RoundedRectangle(cornerRadius: Theme.Radius.card).fill(Theme.surface))
        .overlay(RoundedRectangle(cornerRadius: Theme.Radius.card).stroke(Theme.outline))
    }
}

/// A channel: its name, its trading rules in one line, and Off / Ask me / Auto.
struct ChannelRow: View {
    var channel: SignalChannel
    var busy: Bool
    var enabled: Bool
    var onChoose: (ChannelMode) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.s) {
            HStack {
                Text(channel.name).textRole(.titleM)
                Spacer()
                if busy { ProgressView() }
            }
            Text("Trading rules: \(channel.rulesSummary)").textRole(.bodyS).foregroundStyle(Theme.textMuted)
            ChoiceBar(options: ChannelMode.allCases.map { (value: $0, label: $0.label) },
                      selection: Binding(get: { channel.channelMode }, set: { onChoose($0) }),
                      enabled: enabled)
            Text(channel.channelMode.effect).textRole(.bodyS).foregroundStyle(Theme.textMuted)
        }
        .padding(Theme.Space.l)
        .background(RoundedRectangle(cornerRadius: Theme.Radius.card).fill(Theme.surface))
        .overlay(RoundedRectangle(cornerRadius: Theme.Radius.card).stroke(Theme.outline))
    }
}
