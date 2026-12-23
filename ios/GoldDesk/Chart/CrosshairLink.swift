import Combine
import DeskKit
import Foundation

/// The moment under the pointer on one chart, shown on the others beside it
/// and, on a Mac, in the windows it is linked with. Only charts watch it, so a
/// moving pointer draws nothing else again.
@MainActor
final class CrosshairLink: ObservableObject {
    static let shared = CrosshairLink()

    struct Spot: Equatable {
        var time: Int64
        var feed: ObjectIdentifier
        var desk: ObjectIdentifier
        var group: LinkGroup
    }
    @Published private(set) var spot: Spot?

    func tell(_ time: Int64?, _ feed: ChartFeed, _ desk: ChartDesk) {
        let from = ObjectIdentifier(feed)
        let next = time.map { Spot(time: $0, feed: from, desk: ObjectIdentifier(desk), group: desk.link) }
        // A chart the pointer has left must not clear what another one says.
        guard next != spot, next != nil || spot?.feed == from else { return }
        spot = next
    }

    func time(for feed: ChartFeed, _ desk: ChartDesk) -> Int64? {
        guard let spot, spot.feed != ObjectIdentifier(feed) else { return nil }
        return spot.desk == ObjectIdentifier(desk) || (spot.group != .none && spot.group == desk.link) ? spot.time : nil
    }
}
