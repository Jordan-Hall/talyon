import DeskKit
import SwiftUI

/// The strip under the title bar of every screen but Setup (docs/DESIGN.md):
/// the desk's worst problem in one line with "+N more", or a quiet
/// all-clear. Tapping it opens Accounts, or Trades when that is where it is put right.
struct StatusStrip: View {
    @EnvironmentObject private var model: AppModel
    @EnvironmentObject private var router: Router
    var onOpen: () -> Void
    /// Notices the owner closed; shared, as every page has its own strip.
    @AppStorage("closedNotices") private var closedNotices = ""

    var body: some View {
        // A frozen feed sends nothing, so the strip keeps its own clock:
        // without it a stale price would never be called stale.
        TimelineView(.periodic(from: .now, by: 5)) { context in
            strip(issues(at: context.date))
        }
    }

    private func issues(at date: Date) -> [DeskIssue] {
        AccountIssues.now(model, at: date)
            .filter { $0.closeKey.map { !closedNotices.components(separatedBy: "\n").contains($0) } ?? true }
    }

    private func strip(_ issues: [DeskIssue]) -> some View {
        let top = issues.first
        let tone = top?.tone ?? .ok
        let quiet = tone == .ok
        let more = issues.filter { $0.tone != .ok }.count - (quiet ? 0 : 1)
        let title = top?.title ?? (model.onPaper ? "Paper account \u{00B7} pretend money at live prices" : deskAllClear(model.state))
        return HStack(spacing: 0) {
            opener(top: top, title: title, tone: tone, quiet: quiet, more: more)
            if let key = top?.closeKey {
                Button {
                    closedNotices = (closedNotices.components(separatedBy: "\n").suffix(20) + [key]).joined(separator: "\n")
                } label: {
                    Image(systemName: "xmark").frame(width: Theme.minTap, height: Theme.minTap).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .foregroundStyle(Theme.statusForeground(tone))
                .accessibilityLabel("Close this notice")
            }
        }
        .background(Theme.statusBackground(tone))
    }

    private func opener(top: DeskIssue?, title: String, tone: StatusTone, quiet: Bool, more: Int) -> some View {
        Button {
            if let top, !top.opensAccounts, router.tab != .trades { router.open(.trades) } else { onOpen() }
        } label: {
            HStack(spacing: Theme.Space.m) {
                // Armed and healthy: the dot takes the accent, the colour of
                // the Armed panel, so live trading shows from the corner of an eye.
                ToneMark(tone: tone, color: top == nil ? Theme.accent : Theme.statusForeground(tone), size: quiet ? 9 : 18)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).textRole(quiet ? .labelM : .titleS).lineLimit(1)
                    if !quiet, let top {
                        Text(top.detail).textRole(.bodyS).lineLimit(2).opacity(0.9)
                    }
                }
                Spacer(minLength: 0)
                if more > 0 {
                    Text("+\(more) more").textRole(.labelM)
                }
            }
            .foregroundStyle(Theme.statusForeground(tone))
            .padding(.horizontal, Theme.Space.l)
            .padding(.vertical, quiet ? Theme.Space.xs : Theme.Space.s)
            .frame(maxWidth: .infinity, minHeight: Theme.minTap, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel([top?.title ?? title, top?.detail ?? "", more > 0 ? "\(more) more" : ""].filter { !$0.isEmpty }.joined(separator: ". "))
        .accessibilityHint(top?.opensAccounts == false && router.tab != .trades ? "Opens Trades" : "Opens Accounts")
        .accessibilityAddTraits(.isButton)
    }
}

/// What needs attention on the account in use, worst first: the strip shows
/// the first, Home shows them all.
@MainActor
enum AccountIssues {
    static func now(_ model: AppModel, at date: Date) -> [DeskIssue] {
        if model.onPaper {
            let quiet = model.paperConnected || !model.paperLoaded && model.paperError == nil
            let paper = quiet ? [] : [DeskIssue(.caution, "Paper account not answering", model.paperError ?? "These are the last values it sent.", opensAccounts: true)]
            // With no MT5 account running there is nothing at a broker to watch. With
            // one, its trouble is said here too: its trades are still real money.
            guard model.client != nil else { return paper }
            return paper + mt5(model, at: date).filter { $0.tone != .ok }.map {
                DeskIssue($0.tone, "MT5: \($0.title)", $0.detail, closeKey: $0.closeKey, opensAccounts: true)
            }
        }
        guard model.hasMt5 else {
            return [DeskIssue(.ok, "No account yet", "\(DeviceWords.press) to add an MT5 or paper account.", opensAccounts: true)]
        }
        if let failure = model.loginFailure, !model.connecting {
            return [DeskIssue(.alarm, failure.title, failure.errorDescription ?? "", opensAccounts: true)]
        }
        return mt5(model, at: date)
    }

    /// The MT5 account's own health, whichever account is in use.
    private static func mt5(_ model: AppModel, at date: Date) -> [DeskIssue] {
        let markets = model.markets
        return deskIssues(hasEngine: model.client != nil || model.connecting, connected: model.engineConnected || model.connecting,
                          state: model.engineState, quotes: model.engineQuotes,
                          nowMs: Int64(date.timeIntervalSince1970 * 1000)) { marketName(markets.label($0)) }
    }
}

/// A dot for fine, a triangle for caution, a diamond for alarm: the shape
/// says the tone, so it never rests on colour.
struct ToneMark: View {
    var tone: StatusTone
    var color: Color
    var size: CGFloat = 12

    var body: some View {
        Group {
            switch tone {
            case .ok: Circle().fill(color)
            case .caution: TriangleShape().fill(color)
            case .alarm: DiamondShape().fill(color)
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

struct TriangleShape: Shape {
    func path(in r: CGRect) -> Path {
        var p = Path()
        p.move(to: CGPoint(x: r.midX, y: r.minY))
        p.addLine(to: CGPoint(x: r.maxX, y: r.maxY))
        p.addLine(to: CGPoint(x: r.minX, y: r.maxY))
        p.closeSubpath()
        return p
    }
}

struct DiamondShape: Shape {
    func path(in r: CGRect) -> Path {
        var p = Path()
        p.move(to: CGPoint(x: r.midX, y: r.minY))
        p.addLine(to: CGPoint(x: r.maxX, y: r.midY))
        p.addLine(to: CGPoint(x: r.midX, y: r.maxY))
        p.addLine(to: CGPoint(x: r.minX, y: r.midY))
        p.closeSubpath()
        return p
    }
}

extension View {
    /// Puts the status strip under this screen's title bar.
    func statusStrip(hidden: Bool = false, onOpen: @escaping () -> Void) -> some View {
        safeAreaInset(edge: .top, spacing: 0) { if !hidden { StatusStrip(onOpen: onOpen) } }
    }
}
