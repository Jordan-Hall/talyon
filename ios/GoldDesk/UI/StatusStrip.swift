import DeskKit
import SwiftUI

/// The strip under the title bar of every screen but Setup (docs/DESIGN.md):
/// the desk's worst problem in one line with "+N more", or a quiet
/// all-clear. Tapping it opens the Engine page.
struct StatusStrip: View {
    @EnvironmentObject private var model: AppModel
    var onOpenEngine: () -> Void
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
        let markets = model.markets
        return deskIssues(hasEngine: model.client != nil || model.connecting, connected: model.connected,
                          state: model.state, quotes: model.quotes,
                          nowMs: Int64(date.timeIntervalSince1970 * 1000)) { marketName(markets.label($0)) }
            .filter { $0.closeKey.map { !closedNotices.components(separatedBy: "\n").contains($0) } ?? true }
    }

    private func strip(_ issues: [DeskIssue]) -> some View {
        let top = issues.first
        let tone = top?.tone ?? .ok
        let quiet = tone == .ok
        let more = issues.filter { $0.tone != .ok }.count - (quiet ? 0 : 1)
        let title = top?.title ?? deskAllClear(model.state)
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
        Button(action: onOpenEngine) {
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
        .accessibilityHint("Opens the Engine page")
        .accessibilityAddTraits(.isButton)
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
    func statusStrip(onOpenEngine: @escaping () -> Void) -> some View {
        safeAreaInset(edge: .top, spacing: 0) { StatusStrip(onOpenEngine: onOpenEngine) }
    }
}
