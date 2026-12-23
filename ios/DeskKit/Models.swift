import Foundation

// Wire types for gd-core, mirroring the Android app's CoreModels.kt. Field
// names are the engine's JSON contract (crates/talyon-core/src/model.rs
// and api.rs); every field the engine may omit has a default.

public struct CoreBar: Decodable, Equatable {
    public var time: Int64
    public var open: Double
    public var high: Double
    public var low: Double
    public var close: Double
    public var volume: Double

    public init(time: Int64, open: Double, high: Double, low: Double, close: Double, volume: Double = 0) {
        self.time = time; self.open = open; self.high = high; self.low = low; self.close = close; self.volume = volume
    }

    enum K: String, CodingKey { case time, open, high, low, close, volume }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        time = try c.decode(Int64.self, forKey: .time)
        open = try c.decode(Double.self, forKey: .open)
        high = try c.decode(Double.self, forKey: .high)
        low = try c.decode(Double.self, forKey: .low)
        close = try c.decode(Double.self, forKey: .close)
        volume = try c.decode(Double.self, forKey: .volume)
    }

    /// As the script engines take it.
    public var json: [String: Any] {
        ["time": time, "open": open, "high": high, "low": low, "close": close, "volume": volume]
    }
}

public struct CoreTick: Decodable, Equatable {
    public var symbol = ""
    public var timeMs: Int64 = 0
    public var bid = 0.0
    public var ask = 0.0

    public init(symbol: String = "", timeMs: Int64 = 0, bid: Double = 0, ask: Double = 0) {
        self.symbol = symbol; self.timeMs = timeMs; self.bid = bid; self.ask = ask
    }

    enum K: String, CodingKey { case symbol, time_ms, bid, ask }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        symbol = try c.value(.symbol, "")
        timeMs = try c.value(.time_ms, 0)
        bid = try c.value(.bid, 0)
        ask = try c.value(.ask, 0)
    }
}

public struct CoreSpec: Decodable, Equatable {
    public var symbol = ""
    public var digits = 2
    public var point = 0.01
    public var tickSize = 0.01
    public var tickValue = 1.0
    public var volumeMin = 0.01
    public var volumeStep = 0.01
    public var volumeMax = 100.0
    public var contractSize = 100.0
    public var stopsLevelPoints: Int64 = 0
    public var freezeLevelPoints: Int64 = 0
    public var marginPerLot = 0.0
    /// A recent price, only used to choose this instrument's pip.
    public var referencePrice = 0.0

    public init(symbol: String = "", digits: Int = 2, point: Double = 0.01, tickSize: Double = 0.01,
                tickValue: Double = 1.0, referencePrice: Double = 0) {
        self.symbol = symbol; self.digits = digits; self.point = point; self.tickSize = tickSize
        self.tickValue = tickValue; self.referencePrice = referencePrice
    }

    enum K: String, CodingKey {
        case symbol, digits, point, tick_size, tick_value, volume_min, volume_step, volume_max, contract_size
        case stops_level_points, freeze_level_points, margin_per_lot, reference_price
    }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        symbol = try c.value(.symbol, "")
        digits = try c.value(.digits, 2)
        point = try c.value(.point, 0.01)
        tickSize = try c.value(.tick_size, 0.01)
        tickValue = try c.value(.tick_value, 1.0)
        volumeMin = try c.value(.volume_min, 0.01)
        volumeStep = try c.value(.volume_step, 0.01)
        volumeMax = try c.value(.volume_max, 100.0)
        contractSize = try c.value(.contract_size, 100.0)
        stopsLevelPoints = try c.value(.stops_level_points, 0)
        freezeLevelPoints = try c.value(.freeze_level_points, 0)
        marginPerLot = try c.value(.margin_per_lot, 0)
        referencePrice = try c.value(.reference_price, 0)
    }

    /// The move a trader calls a pip here. FX uses the 3/5-digit convention;
    /// everything else is scaled to its own price, because ten points of
    /// Bitcoin is ten cents. Same rule as the Android app's CoreSpec.pipSize.
    public var pipSize: Double {
        if let named = pipByName(symbol) { return named }
        switch digits {
        case 3, 5: return point * 10
        case 0, 1: return point
        default:
            let reference = referencePrice > 0 ? referencePrice : 1000
            return reference >= 10_000 ? 1.0 : point * 10
        }
    }

    public func pipValue(volume: Double) -> Double {
        tickSize <= 0 ? 0 : tickValue * (pipSize / tickSize) * volume
    }
}

public struct CorePosition: Decodable, Equatable, Identifiable {
    public var ticket: Int64 = 0
    public var symbol = ""
    public var side = "buy"
    public var volume = 0.0
    public var priceOpen = 0.0
    public var sl = 0.0
    public var tp = 0.0
    public var profit = 0.0
    public var swap = 0.0
    public var commission = 0.0
    public var timeOpen: Int64 = 0
    public var comment = ""
    public var magic: Int64 = 0

    public var id: Int64 { ticket }
    public var isBuy: Bool { side == "buy" }
    /// What the position is worth now: profit after swap and commission.
    public var net: Double { profit + swap + commission }

    public init(ticket: Int64 = 0, symbol: String = "", side: String = "buy", volume: Double = 0, priceOpen: Double = 0,
                sl: Double = 0, tp: Double = 0, profit: Double = 0, swap: Double = 0, commission: Double = 0) {
        self.ticket = ticket; self.symbol = symbol; self.side = side; self.volume = volume; self.priceOpen = priceOpen
        self.sl = sl; self.tp = tp; self.profit = profit; self.swap = swap; self.commission = commission
    }

    enum K: String, CodingKey { case ticket, symbol, side, volume, price_open, sl, tp, profit, swap, commission, time_open, comment, magic }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        ticket = try c.value(.ticket, 0)
        symbol = try c.value(.symbol, "")
        side = try c.value(.side, "buy")
        volume = try c.value(.volume, 0)
        priceOpen = try c.value(.price_open, 0)
        sl = try c.value(.sl, 0)
        tp = try c.value(.tp, 0)
        profit = try c.value(.profit, 0)
        swap = try c.value(.swap, 0)
        commission = try c.value(.commission, 0)
        timeOpen = try c.value(.time_open, 0)
        comment = try c.value(.comment, "")
        magic = try c.value(.magic, 0)
    }
}

public struct CoreOrder: Decodable, Equatable, Identifiable {
    public var ticket: Int64 = 0
    public var symbol = ""
    public var kind = "buy_limit"
    public var volume = 0.0
    public var price = 0.0
    public var sl = 0.0
    public var tp = 0.0
    public var timeSetup: Int64 = 0
    /// Limit price of a stop-limit order; 0 for every other kind.
    public var stopLimit = 0.0
    /// Unix seconds the broker cancels it at; 0 = good till cancelled.
    public var expiry: Int64 = 0
    public var comment = ""

    public var id: Int64 { ticket }
    public var isBuy: Bool { kind.hasPrefix("buy") }

    public init(ticket: Int64, symbol: String, kind: String, volume: Double, price: Double, sl: Double = 0, tp: Double = 0,
                timeSetup: Int64 = 0, comment: String = "") {
        self.ticket = ticket; self.symbol = symbol; self.kind = kind; self.volume = volume; self.price = price
        self.sl = sl; self.tp = tp; self.timeSetup = timeSetup; self.comment = comment
    }

    enum K: String, CodingKey { case ticket, symbol, kind, volume, price, sl, tp, time_setup, stop_limit, expiry, comment }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        ticket = try c.value(.ticket, 0)
        symbol = try c.value(.symbol, "")
        kind = try c.value(.kind, "buy_limit")
        volume = try c.value(.volume, 0)
        price = try c.value(.price, 0)
        sl = try c.value(.sl, 0)
        tp = try c.value(.tp, 0)
        timeSetup = try c.value(.time_setup, 0)
        stopLimit = try c.value(.stop_limit, 0)
        expiry = try c.value(.expiry, 0)
        comment = try c.value(.comment, "")
    }
}

public struct CoreDeal: Decodable, Equatable, Identifiable {
    public var ticket: Int64 = 0
    public var order: Int64 = 0
    public var positionId: Int64 = 0
    public var symbol = ""
    public var side = "buy"
    /// "in", "out", "in_out" or "out_by".
    public var entry = "in"
    public var volume = 0.0
    public var price = 0.0
    public var profit = 0.0
    public var swap = 0.0
    public var commission = 0.0
    public var time: Int64 = 0
    public var comment = ""

    public var id: Int64 { ticket }
    public var net: Double { profit + swap + commission }

    public init(ticket: Int64, positionId: Int64, symbol: String, side: String, entry: String, volume: Double,
                price: Double, profit: Double = 0, swap: Double = 0, commission: Double = 0, time: Int64, comment: String = "") {
        self.ticket = ticket; self.positionId = positionId; self.symbol = symbol; self.side = side; self.entry = entry
        self.volume = volume; self.price = price; self.profit = profit; self.swap = swap; self.commission = commission
        self.time = time; self.comment = comment
    }

    enum K: String, CodingKey { case ticket, order, position_id, symbol, side, entry, volume, price, profit, swap, commission, time, comment }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        ticket = try c.value(.ticket, 0)
        order = try c.value(.order, 0)
        positionId = try c.value(.position_id, 0)
        symbol = try c.value(.symbol, "")
        side = try c.value(.side, "buy")
        entry = try c.value(.entry, "in")
        volume = try c.value(.volume, 0)
        price = try c.value(.price, 0)
        profit = try c.value(.profit, 0)
        swap = try c.value(.swap, 0)
        commission = try c.value(.commission, 0)
        time = try c.value(.time, 0)
        comment = try c.value(.comment, "")
    }
}

public struct LeaseInfo: Decodable, Equatable {
    public var engineId = ""
    public var acquiredMs: Int64 = 0
    public var heartbeatMs: Int64 = 0
    public var expiresMs: Int64 = 0

    enum K: String, CodingKey { case engine_id, acquired_ms, heartbeat_ms, expires_ms }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        engineId = try c.value(.engine_id, "")
        acquiredMs = try c.value(.acquired_ms, 0)
        heartbeatMs = try c.value(.heartbeat_ms, 0)
        expiresMs = try c.value(.expires_ms, 0)
    }
}

public struct Capabilities: Decodable, Equatable {
    public var ticks = false
    public var history = false
    public var deals = false
    public var orders = false

    public init() {}
    enum K: String, CodingKey { case ticks, history, deals, orders }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        ticks = try c.value(.ticks, false)
        history = try c.value(.history, false)
        deals = try c.value(.deals, false)
        orders = try c.value(.orders, false)
    }
}

public struct EngineStatus: Decodable, Equatable {
    public var engineId = ""
    public var armed = false
    public var lease: LeaseInfo?
    public var leaseMine = false
    public var transport = ""
    public var capabilities = Capabilities()
    public var transportUp = false
    public var staleMs: Int64?
    /// Commands sent but not yet confirmed by the broker.
    public var uncertain: [String] = []
    public var version = ""
    /// Set for a while after the desk undid a connection switch: what happened.
    public var transportNotice: String?
    /// Why the broker link is down, in the engine's words; nil while it is up.
    public var brokerError: String?

    public init() {}
    enum K: String, CodingKey { case engine_id, armed, lease, lease_mine, transport, capabilities, transport_up, stale_ms, uncertain, version, transport_notice, broker_error }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        engineId = try c.value(.engine_id, "")
        armed = try c.value(.armed, false)
        lease = try c.optional(.lease)
        leaseMine = try c.value(.lease_mine, false)
        transport = try c.value(.transport, "")
        capabilities = try c.value(.capabilities, Capabilities())
        transportUp = try c.value(.transport_up, false)
        staleMs = try c.optional(.stale_ms)
        uncertain = try c.value(.uncertain, [])
        version = try c.value(.version, "")
        transportNotice = try c.optional(.transport_notice)
        brokerError = try c.optional(.broker_error)
    }
}

/// The day's progress towards the target, as the engine sees it.
public struct DailyTargetState: Decodable, Equatable {
    public var day = ""
    public var startEquity = 0.0
    public var gainPct = 0.0
    public var targetPct = 0.0
    public var hit = false
    /// "stop" | "reduce" | "continue"
    public var mode = "stop"

    enum K: String, CodingKey { case day, start_equity, gain_pct, target_pct, hit, mode }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        day = try c.value(.day, "")
        startEquity = try c.value(.start_equity, 0)
        gainPct = try c.value(.gain_pct, 0)
        targetPct = try c.value(.target_pct, 0)
        hit = try c.value(.hit, false)
        mode = try c.value(.mode, "stop")
    }
}

/// `/state`: the account snapshot flattened with an `engine` block.
public struct CoreState: Decodable, Equatable {
    public var login: Int64 = 0
    /// "demo" | "contest" | "real" | "sim" from the broker; nil when unknown.
    public var accountMode: String?
    /// Broker clock minus UTC, in seconds; all other times here are UTC.
    public var serverUtcOffsetSeconds: Int64?
    public var server = ""
    public var currency = ""
    public var balance = 0.0
    public var equity = 0.0
    public var margin = 0.0
    public var marginFree = 0.0
    public var marginLevel = 0.0
    public var positions: [CorePosition] = []
    public var orders: [CoreOrder] = []
    public var specs: [String: CoreSpec] = [:]
    public var quotes: [String: CoreTick] = [:]
    public var timestampMs: Int64 = 0
    public var engine = EngineStatus()
    /// Null when the daily-target rule is off.
    public var dailyTarget: DailyTargetState?
    /// Tickets the trader merged to act as one. A label: the broker keeps them apart.
    public var tradeGroups: [[Int64]] = []

    public init() {}
    enum K: String, CodingKey {
        case login, account_mode, server_utc_offset_seconds, server, currency, balance, equity, margin, margin_free
        case margin_level, positions, orders, specs, quotes, timestamp_ms, engine, daily_target, trade_groups
    }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        login = try c.value(.login, 0)
        accountMode = try c.optional(.account_mode)
        serverUtcOffsetSeconds = try c.optional(.server_utc_offset_seconds)
        server = try c.value(.server, "")
        currency = try c.value(.currency, "")
        balance = try c.value(.balance, 0)
        equity = try c.value(.equity, 0)
        margin = try c.value(.margin, 0)
        marginFree = try c.value(.margin_free, 0)
        marginLevel = try c.value(.margin_level, 0)
        positions = try c.value(.positions, [])
        orders = try c.value(.orders, [])
        specs = try c.value(.specs, [:])
        quotes = try c.value(.quotes, [:])
        timestampMs = try c.value(.timestamp_ms, 0)
        engine = try c.value(.engine, EngineStatus())
        dailyTarget = try c.optional(.daily_target)
        tradeGroups = try c.value(.trade_groups, [])
    }

    /// Only a broker that says demo, contest or sim is not real money.
    public var looksReal: Bool { !["demo", "contest", "sim"].contains(accountMode ?? "") }
}

public struct ArmAck: Encodable {
    public var warningRead: Bool
    public var realAccount: Bool
    public init(warningRead: Bool, realAccount: Bool) { self.warningRead = warningRead; self.realAccount = realAccount }
    enum CodingKeys: String, CodingKey { case warningRead = "warning_read", realAccount = "real_account" }
}

/// `/health`: reachable without the broker, so it is what "Test connection" asks.
public struct Health: Decodable, Equatable {
    public var ok = false
    public var version = ""
    public var engineId = ""
    public var armed = false
    public var transport = ""
    public var transportUp = false

    enum K: String, CodingKey { case ok, version, engine_id, armed, transport, transport_up }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        ok = try c.value(.ok, false)
        version = try c.value(.version, "")
        engineId = try c.value(.engine_id, "")
        armed = try c.value(.armed, false)
        transport = try c.value(.transport, "")
        transportUp = try c.value(.transport_up, false)
    }
}

/// `/app/latest`: what build the desk offers. On iOS it is read, never
/// installed: updates come through TestFlight or the App Store.
public struct AppRelease: Decodable, Equatable {
    public var available = false
    public var versionCode: Int64 = 0
    public var versionName = ""
    public var size: Int64 = 0

    enum K: String, CodingKey { case available, version_code, version_name, size }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        available = try c.value(.available, false)
        versionCode = try c.value(.version_code, 0)
        versionName = try c.value(.version_name, "")
        size = try c.value(.size, 0)
    }
}

/// The engine's pip_by_name: indices 1, gold 0.1 (also at three decimals),
/// silver 0.01, Bitcoin 1. Nil for FX and everything else, which go by digits.
public func pipByName(_ symbol: String) -> Double? {
    let s = String(symbol.uppercased().unicodeScalars.filter { CharacterSet.alphanumerics.contains($0) && $0.isASCII })
    if ["SP500", "US500", "NAS100", "US100", "USTEC", "GER40", "GER30"].contains(where: { s.hasPrefix($0) }) { return 1 }
    if s.hasPrefix("XAU") || s.hasPrefix("GOLD") { return 0.1 }
    if s.hasPrefix("XAG") || s.hasPrefix("SILVER") { return 0.01 }
    if s.hasPrefix("BTC") || s.hasPrefix("XBT") || s.hasPrefix("BITCOIN") { return 1 }
    return nil
}
