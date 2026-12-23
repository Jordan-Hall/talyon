import Foundation

/// Reading and changing JSON this app does not model in full. What it does not
/// know about is passed through as it came, never dropped.
public enum RawJSON {
    public static func object(_ data: Data) throws -> [String: Any] {
        guard let object = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw ConnectionProblem("The answer could not be read. Nothing was changed.")
        }
        return object
    }

    public static func data(_ value: Any) throws -> Data {
        guard JSONSerialization.isValidJSONObject(value) else {
            throw ConnectionProblem("This could not be written. Nothing was changed.")
        }
        return try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys])
    }

    /// True only for a JSON true or false, which Foundation also calls numbers.
    static func isBool(_ value: Any?) -> Bool {
        guard let number = value as? NSNumber else { return false }
        return CFGetTypeID(number) == CFBooleanGetTypeID()
    }

    public static func number(_ value: Any?) -> Double? {
        guard let number = value as? NSNumber, !isBool(number), number.doubleValue.isFinite else { return nil }
        return number.doubleValue
    }

    public static func bool(_ value: Any?) -> Bool? {
        isBool(value) ? (value as? NSNumber)?.boolValue : nil
    }

    public static func text(_ value: Any?) -> String? { value as? String }
    public static func dict(_ value: Any?) -> [String: Any] { value as? [String: Any] ?? [:] }
    public static func list(_ value: Any?) -> [Any] { value as? [Any] ?? [] }

    /// The same JSON, whatever order its keys are in.
    public static func same(_ a: Any?, _ b: Any?) -> Bool {
        func bytes(_ value: Any?) -> Data? {
            try? JSONSerialization.data(withJSONObject: [value ?? NSNull()], options: [.sortedKeys])
        }
        guard let x = bytes(a), let y = bytes(b) else { return false }
        return x == y
    }

    /// A number as JSON writes it: whole ones without a decimal point.
    public static func wire(_ value: Double) -> Any {
        value == value.rounded() && abs(value) < 1e15 ? Int(value) as Any : value as Any
    }

    /// The value at a path of keys, or nil.
    public static func value(_ object: [String: Any], _ path: [String]) -> Any? {
        guard let first = path.first else { return nil }
        if path.count == 1 { return object[first] }
        guard let next = object[first] as? [String: Any] else { return nil }
        return value(next, Array(path.dropFirst()))
    }

    /// The same object with one value changed; everything beside it is kept.
    public static func setting(_ object: [String: Any], _ path: [String], to value: Any) -> [String: Any] {
        guard let first = path.first else { return object }
        var copy = object
        copy[first] = path.count == 1 ? value : setting(dict(object[first]), Array(path.dropFirst()), to: value)
        return copy
    }
}
