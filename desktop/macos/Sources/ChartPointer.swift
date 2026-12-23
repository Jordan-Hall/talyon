import AppKit
import DeskKit
import SwiftUI

/// Everything a mouse, a trackpad and a keyboard do on one chart beyond
/// pressing and dragging, which it shares with the iPhone.
struct ChartPointer: ViewModifier {
    @EnvironmentObject private var desk: ChartDesk
    @ObservedObject var feed: ChartFeed
    var index: Int
    var dragging: Bool
    var target: (CGPoint) -> ChartTarget
    var plan: () -> ChartPlan
    var reachBack: () async -> Void

    func body(content: Content) -> some View {
        content
            .onContinuousHover { phase in hover(phase) }
            .overlay { InputCatcher(scroll: scroll, press: press, menu: menu, key: key).allowsHitTesting(false).accessibilityHidden(true) }
    }

    // MARK: the pointer

    private func hover(_ phase: HoverPhase) {
        guard !dragging else { return }
        switch phase {
        case let .active(p):
            let plot = plan().frame.plot
            // A tool shows where its next point goes, with the crosshair off as well.
            let on = p.x < plot.width && p.y < plot.height && (desk.live.shows(.crosshair) || feed.tool != nil) && feed.tapped == nil
            let next = on ? p : nil
            if feed.crosshair != next { feed.crosshair = next }
            switch pointerShape(target(p)) {
            case .cross: NSCursor.crosshair.set()
            case .hand: NSCursor.openHand.set()
            case .sideways: NSCursor.resizeLeftRight.set()
            case .upDown: NSCursor.resizeUpDown.set()
            }
        case .ended:
            feed.crosshair = nil
            NSCursor.arrow.set()
        }
    }

    private func scroll(_ move: WheelMove, at p: CGPoint) {
        guard !feed.shown.isEmpty else { return }
        let now = plan()
        feed.view = now.view.wheeled(move, at: p, scale: now.scale, count: feed.shown.count)
        Task { await reachBack() }
    }

    /// Twice on a scale puts it back.
    private func press(_ p: CGPoint, clicks: Int) {
        guard clicks == 2 else { return }
        switch target(p) {
        case .priceAxis: feed.view.range = nil
        case .timeAxis: feed.view.showLatest(feed.shown.count)
        default: break
        }
    }

    /// The quick panel, at the pointer.
    private func menu(_ p: CGPoint) -> Bool {
        guard !feed.isBusy, !feed.shown.isEmpty, case .plot = target(p) else { return false }
        desk.active = index
        feed.crosshair = nil
        feed.tapped = p
        return true
    }

    // MARK: keys

    private func key(_ press: ChartKey.Press, shift: Bool) -> Bool {
        guard desk.active == index, !feed.shown.isEmpty else { return false }
        let id = feed.selected
        let box: ChartBox? = id.flatMap { $0 == "volume" ? desk.live.volumeBox ?? ChartBox.volume : desk.live.studyBoxes[$0] }
        guard let act = ChartKey.read(press, shift: shift, box: box != nil) else { return false }
        let now = plan(), count = feed.shown.count
        switch act {
        case let .step(step):
            guard let id, let box else { return false }
            let moved = box.stepped(step, plot: now.frame.plot)
            desk.change { live in if id == "volume" { live.volumeBox = moved } else { live.studyBoxes[id] = moved } }
        case let .pan(share):
            feed.view = now.view.panned(dx: Double(now.frame.plot.width) * share, dy: 0, count: count)
            Task { await reachBack() }
        case let .zoom(by): feed.view = now.view.zoomed(by: by, at: Double(now.frame.plot.width), count: count)
        case .latest: feed.view.showLatest(count)
        case .delete:
            guard feed.picked != nil else { return false }
            feed.erase(desk)
        case .putAway:
            // One thing at a time, the newest first. An order on its way is left alone.
            if feed.tapped != nil { feed.tapped = nil } else if feed.tool != nil { feed.tool = nil; feed.points = [] } else if feed.picked != nil { feed.picked = nil } else if feed.placing != nil { feed.placing = nil } else if feed.selected != nil { feed.selected = nil }
            else if !feed.sending, feed.draft != nil { feed.draft = nil } else if !feed.sending, feed.change != nil { feed.change = nil } else { return false }
        }
        return true
    }
}

/// Hears the wheel, the right button and the keys over one chart. It is never
/// in the way of a press or a drag.
private struct InputCatcher: NSViewRepresentable {
    var scroll: (WheelMove, CGPoint) -> Void
    var press: (CGPoint, Int) -> Void
    var menu: (CGPoint) -> Bool
    var key: (ChartKey.Press, Bool) -> Bool

    func makeNSView(context: Context) -> CatcherView { CatcherView() }
    func updateNSView(_ view: CatcherView, context: Context) { view.input = self }
    static func dismantleNSView(_ view: CatcherView, coordinator: ()) { view.stop() }

    final class CatcherView: NSView {
        var input: InputCatcher?
        private var monitor: Any?

        override var isFlipped: Bool { true }
        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            stop()
            guard window != nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: [.scrollWheel, .leftMouseDown, .rightMouseDown, .keyDown]) { [weak self] event in
                guard let self, self.took(event) else { return event }
                return nil
            }
        }

        func stop() {
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = nil
        }

        /// True when the event was this chart's and goes no further.
        private func took(_ event: NSEvent) -> Bool {
            guard let window, event.window === window, window.attachedSheet == nil, let input else { return false }
            if event.type == .keyDown { return key(event, window, input) }
            let p = convert(event.locationInWindow, from: nil)
            guard bounds.contains(p) else { return false }
            switch event.type {
            case .scrollWheel:
                input.scroll(WheelMove(dx: Double(event.scrollingDeltaX), dy: Double(event.scrollingDeltaY), precise: event.hasPreciseScrollingDeltas,
                                       coasting: !event.momentumPhase.isEmpty, shift: event.modifierFlags.contains(.shift)), p)
                return true
            case .leftMouseDown:
                // The arrow keys belong to the chart from now on, not to the sidebar or a field.
                window.makeFirstResponder(nil)
                input.press(p, event.clickCount)
                return false
            case .rightMouseDown: return input.menu(p)
            default: return false
            }
        }

        private func key(_ event: NSEvent, _ window: NSWindow, _ input: InputCatcher) -> Bool {
            // Typing, and moving through a list, stay where they are.
            guard window.isKeyWindow, !(window.firstResponder is NSText), !(window.firstResponder is NSTableView),
                  event.modifierFlags.intersection([.command, .option, .control]).isEmpty else { return false }
            let press: ChartKey.Press
            switch event.keyCode {
            case 123: press = .left
            case 124: press = .right
            case 125: press = .down
            case 126: press = .up
            case 115: press = .home
            case 53: press = .escape
            case 51, 117: press = .delete
            default: return false
            }
            return input.key(press, event.modifierFlags.contains(.shift))
        }
    }
}
