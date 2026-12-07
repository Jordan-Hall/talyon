import Foundation

/// The markets a brand shows, and the broker's name for each. A port of the
/// Android app's BrandSymbols: brokers disagree about names (Vantage lists the
/// dollar index as `USDX`, others as `DXY`, `DX`, `USDIDX` or `DXY.cash`), so
/// each display name is resolved against the symbols the broker reports.
public enum BrandSymbols {
    /// Broker names tried for each display name, best first.
    public static let aliases: [String: [String]] = [
        "XAUUSD": ["XAUUSD", "GOLD"],
        "BTCUSD": ["BTCUSD", "BITCOIN"],
        "DXY": ["DXY", "USDX", "DX", "USDIDX", "USDINDEX", "DOLLARINDEX"],
    ]

    // Broker suffixes follow a separator, or are Exness's lowercase "m".
    private static let separators: Set<Character> = [".", "_", "-", "+", "#"]

    public static func parse(_ csv: String) -> [String] {
        var seen = Set<String>()
        return csv.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty && seen.insert($0).inserted }
    }

    /// The broker's name for `display`, or nil when this broker does not list it.
    /// Exact names win over suffixed ones (`XAUUSD` before `XAUUSD.r`).
    public static func resolve(_ display: String, broker: [String]) -> String? {
        var names = [display]
        for a in aliases[display] ?? [] where !names.contains(a) { names.append(a) }
        for alias in names {
            if let hit = broker.first(where: { $0.caseInsensitiveCompare(alias) == .orderedSame }) { return hit }
        }
        for alias in names {
            let hits = broker.filter { suffixed($0, alias) }
            if let best = hits.min(by: { ($0.count, $0) < ($1.count, $1) }) { return best }
        }
        return nil
    }

    private static func suffixed(_ name: String, _ alias: String) -> Bool {
        guard name.count > alias.count, name.lowercased().hasPrefix(alias.lowercased()) else { return false }
        let rest = name.dropFirst(alias.count)
        return separators.contains(rest.first!) || rest == "m"
    }

    public static func markets(broker: [String], allowed: [String]) -> Markets {
        var map: [String: String] = [:]
        for d in allowed { if let b = resolve(d, broker: broker) { map[d] = b } }
        return Markets(allowed: allowed, brokerByDisplay: map)
    }
}

/// One broker's names for a brand's markets.
public struct Markets: Equatable {
    public let allowed: [String]
    private let brokerByDisplay: [String: String]
    private let displayByBroker: [String: String]

    public init(allowed: [String], brokerByDisplay: [String: String]) {
        self.allowed = allowed
        self.brokerByDisplay = brokerByDisplay
        self.displayByBroker = Dictionary(brokerByDisplay.map { ($1, $0) }, uniquingKeysWith: { a, _ in a })
    }

    /// No limit and no renaming: every market under the broker's name.
    public static let all = Markets(allowed: [], brokerByDisplay: [:])

    public var restricted: Bool { !allowed.isEmpty }

    /// Broker names of the brand markets this broker lists, in brand order.
    public var symbols: [String] { allowed.compactMap { brokerByDisplay[$0] } }

    public func allows(_ broker: String) -> Bool { !restricted || displayByBroker[broker] != nil }

    /// `names` cut down to what may be offered, brand markets in brand order.
    public func offer(_ names: [String]) -> [String] {
        guard restricted else { return names }
        let order = symbols
        return names.filter(allows).sorted { (order.firstIndex(of: $0) ?? 0) < (order.firstIndex(of: $1) ?? 0) }
    }

    /// What the user reads for a broker symbol: `DXY` for Vantage's `USDX`.
    public func label(_ broker: String) -> String { displayByBroker[broker] ?? broker }

    /// The broker's name for a display name, if this broker lists it.
    public func broker(_ display: String) -> String? { restricted ? brokerByDisplay[display] : display }
}
