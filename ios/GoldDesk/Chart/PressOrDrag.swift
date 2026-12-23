import DeskKit
import SwiftUI

/// Buy and Sell: press it, or drag it to a price on any chart on show.
struct PressOrDrag: ViewModifier {
    @EnvironmentObject private var desk: ChartDesk
    @Environment(\.scenePhase) private var phase
    var buy: Bool
    var on: Bool
    var press: () -> Void
    /// True while a finger or the button is down. It goes back by itself when
    /// the system takes the drag away, which never ends it.
    @GestureState private var down = false

    init(buy: Bool, on: Bool, press: @escaping () -> Void) { self.buy = buy; self.on = on; self.press = press }

    #if os(iOS)
    private static let still: CGFloat = 16
    /// Over a finger, so the price is not under it.
    private static let lift: CGFloat = 44
    #else
    private static let still: CGFloat = 6, lift: CGFloat = 0
    #endif

    func body(content: Content) -> some View {
        content
            .contentShape(Rectangle())
            .opacity(down && desk.dropping == nil ? 0.8 : 1)
            .gesture(DragGesture(minimumDistance: 0, coordinateSpace: .global)
                .updating($down) { _, state, _ in state = true }
                .onChanged { value in
                    if far(value) || desk.dropping?.landed == false { desk.dropping = ChartDesk.Drop(buy: buy, at: place(value)) }
                }
                .onEnded { value in
                    if far(value) { desk.dropping = ChartDesk.Drop(buy: buy, at: place(value), landed: true) }
                    // Dragged away and brought back: a change of mind, never an order.
                    else if let drop = desk.dropping, !drop.landed { desk.dropping = nil } else { press() }
                }, including: on ? .all : .none)
            .onChange(of: down) { _, now in
                // Taken away in the middle: the line must not stay on the chart. After an
                // ordinary end it has landed already.
                if !now { Task { if desk.dropping?.landed == false { desk.dropping = nil } } }
            }
            .help(on ? "Press to \(buy ? "buy" : "sell") now, or drag it to a price on the chart" : "")
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isButton)
            .accessibilityAction { if on { press() } }
    }

    private func far(_ value: DragGesture.Value) -> Bool { hypot(value.translation.width, value.translation.height) > Self.still }
    private func place(_ value: DragGesture.Value) -> CGPoint { CGPoint(x: value.location.x, y: value.location.y - Self.lift) }
}

/// Where Buy or Sell would land on a chart, and the order it draws there.
struct OrderLanding: ViewModifier {
    @EnvironmentObject private var desk: ChartDesk
    var index: Int
    /// Where the chart is in its window.
    var frame: CGRect
    var plan: () -> ChartPlan
    /// Draws an order at a price. Nothing is sent.
    var order: (Bool, Double) -> Void

    func body(content: Content) -> some View {
        content
            .overlay(alignment: .topLeading) { landing }
            .onChange(of: desk.dropping) { _, drop in
                guard let drop, drop.landed, let p = inPlot(drop.at) else { return }
                desk.active = index
                order(drop.buy, plan().price(p.y))
            }
    }

    private func inPlot(_ point: CGPoint) -> CGPoint? {
        guard frame.contains(point) else { return nil }
        let p = CGPoint(x: point.x - frame.minX, y: point.y - frame.minY), plot = plan().frame.plot
        return p.x < plot.width && p.y < plot.height ? p : nil
    }

    /// While it is being dragged.
    @ViewBuilder private var landing: some View {
        if let drop = desk.dropping, !drop.landed, let p = inPlot(drop.at) {
            let now = plan(), color = drop.buy ? Theme.up : Theme.down
            ZStack(alignment: .topLeading) {
                Rectangle().fill(color).frame(width: now.frame.plot.width, height: 1).offset(y: p.y)
                Text("\(drop.buy ? "\u{25B2} Buy" : "\u{25BC} Sell") at \(Format.price(now.price(p.y), digits: now.digits))")
                    .textRole(.labelL).foregroundStyle(Theme.background)
                    .padding(.horizontal, Theme.Space.s).padding(.vertical, 3)
                    .background(RoundedRectangle(cornerRadius: Theme.Radius.chip).fill(color))
                    .offset(x: Theme.Space.s, y: max(0, p.y - 26))
            }
            .allowsHitTesting(false)
        }
    }
}
