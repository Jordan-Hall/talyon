import Foundation

/// The closes a market has every day and every week: a port of the Android
/// app's `MarketHours`. Holidays and crypto are never called closed.
public enum MarketHours {
    private static let newYork = TimeZone(identifier: "America/New_York")!
    private static let money = "USD|EUR|GBP|JPY|CHF|AUD|NZD|CAD"

    /// When `symbol` reopens, or nil when it should be trading at `nowMs`.
    public static func reopensAt(_ symbol: String, _ nowMs: Int64) -> Date? {
        let s = symbol.uppercased()
        func has(_ pattern: String) -> Bool { s.range(of: pattern, options: .regularExpression) != nil }
        let breaksDaily = has("^(XAU|XAG|XPT|XPD|GOLD|SILVER|NAS|USTEC|US100|US30|US500|US2000|SPX|SP500|DJ|WTI|BRENT|XTI|XBR|USOIL|USOUSD|UKOIL|CL-OIL)")
        guard breaksDaily || has("^(\(money))(\(money))([^A-Z].*)?$") else { return nil }
        let openHour = breaksDaily ? 18 : 17
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = newYork
        let now = Date(timeIntervalSince1970: Double(nowMs) / 1000)
        let hour = calendar.component(.hour, from: now)
        let days: Int
        switch calendar.component(.weekday, from: now) {
        case 7: days = 1
        case 1 where hour < openHour: days = 0
        case 6 where hour >= 17: days = 2
        case 2...5 where breaksDaily && hour == 17: days = 0
        default: return nil
        }
        guard let day = calendar.date(byAdding: .day, value: days, to: now) else { return nil }
        return calendar.date(bySettingHour: openHour, minute: 0, second: 0, of: day)
    }

    /// "23:00", or "Sunday 23:00" on another day, on this phone's clock.
    public static func clock(_ at: Date, _ nowMs: Int64) -> String {
        let format = DateFormatter()
        format.locale = Locale(identifier: "en_GB")
        let today = Calendar.current.isDate(at, inSameDayAs: Date(timeIntervalSince1970: Double(nowMs) / 1000))
        format.dateFormat = today ? "HH:mm" : "EEEE HH:mm"
        return format.string(from: at)
    }
}
