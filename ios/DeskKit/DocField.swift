import Foundation

// A form described as data: what each field is called, what it may be, and
// what the document becomes when it changes. The rules stay here, where they
// can be tested; one view draws every form.

public typealias JSONDoc = [String: Any]

/// Reading a loosely typed document the way the web does.
enum Doc {
    static func obj(_ value: Any?) -> JSONDoc { RawJSON.dict(value) }
    static func docs(_ value: Any?) -> [JSONDoc] { RawJSON.list(value).map { RawJSON.dict($0) } }
    static func num(_ value: Any?, _ fallback: Double = 0) -> Double { RawJSON.number(value) ?? fallback }
    static func str(_ value: Any?) -> String { RawJSON.text(value) ?? "" }
    static func words(_ value: Any?) -> [String] { RawJSON.list(value).compactMap { $0 as? String } }
    static func has(_ doc: JSONDoc, _ key: String) -> Bool { doc[key] != nil && !(doc[key] is NSNull) }
    static func isTrue(_ value: Any?) -> Bool { RawJSON.bool(value) == true }
    static func isFalse(_ value: Any?) -> Bool { RawJSON.bool(value) == false }
    static func whole(_ value: Double) -> Bool { value.isFinite && value == value.rounded() }

    static func with(_ doc: JSONDoc, _ key: String, _ value: Any) -> JSONDoc {
        var copy = doc
        copy[key] = value
        return copy
    }
    static func without(_ doc: JSONDoc, _ keys: String...) -> JSONDoc {
        var copy = doc
        for key in keys { copy.removeValue(forKey: key) }
        return copy
    }
    /// "2", "0.5": a number as people write it.
    static func plain(_ value: Double) -> String { Format.volume(value) }
}

public struct FieldChoice: Equatable, Identifiable {
    public var value: String
    public var label: String
    public var id: String { value }
    public init(_ value: String, _ label: String) { self.value = value; self.label = label }
    init(_ pair: (String, String)) { value = pair.0; label = pair.1 }
}

public struct DocField: Identifiable {
    public enum Kind {
        case number(Double, min: Double, max: Double?, whole: Bool)
        case text(String)
        /// Several lines.
        case lines(String)
        case secret(String)
        case on(Bool)
        case choice(String, [FieldChoice])
        case many([String], [FieldChoice])
        /// Seconds since 1970.
        case time(Double)
        case words
    }

    public var id: String
    public var label: String
    public var note: String?
    public var kind: Kind
    /// The document with the new value: a Double, String, Bool or [String], as the kind says.
    public var change: (Any) -> JSONDoc

    public static func number(_ id: String, _ label: String, _ value: Double, min: Double = 0, max: Double? = nil, whole: Bool = false,
                              note: String? = nil, _ set: @escaping (Any) -> JSONDoc) -> DocField {
        DocField(id: id, label: label, note: note, kind: .number(value, min: min, max: max, whole: whole)) { set(RawJSON.wire(($0 as? Double) ?? value)) }
    }
    public static func on(_ id: String, _ label: String, _ value: Bool, note: String? = nil, _ set: @escaping (Bool) -> JSONDoc) -> DocField {
        DocField(id: id, label: label, note: note, kind: .on(value)) { set(($0 as? Bool) ?? value) }
    }
    public static func text(_ id: String, _ label: String, _ value: String, lines: Bool = false, note: String? = nil,
                            _ set: @escaping (String) -> JSONDoc) -> DocField {
        DocField(id: id, label: label, note: note, kind: lines ? .lines(value) : .text(value)) { set(($0 as? String) ?? value) }
    }
    /// A value not on the list is added to it, so what is saved is always shown.
    public static func choice(_ id: String, _ label: String, _ value: String, _ options: [(String, String)], note: String? = nil,
                              _ set: @escaping (String) -> JSONDoc) -> DocField {
        var all = options.map { FieldChoice($0) }
        if !all.contains(where: { $0.value == value }) { all.append(FieldChoice(value, value.isEmpty ? "Not set" : value)) }
        return DocField(id: id, label: label, note: note, kind: .choice(value, all)) { set(($0 as? String) ?? value) }
    }
    public static func many(_ id: String, _ label: String, _ picked: [String], _ options: [(String, String)], note: String? = nil,
                            _ set: @escaping ([String]) -> JSONDoc) -> DocField {
        DocField(id: id, label: label, note: note, kind: .many(picked, options.map { FieldChoice($0) })) { set(($0 as? [String]) ?? picked) }
    }
    public static func words(_ id: String, _ text: String) -> DocField {
        DocField(id: id, label: text, note: nil, kind: .words) { _ in [:] }
    }

    /// Ticks or unticks one of many, in the order they were ticked.
    public static func toggled(_ picked: [String], _ value: String) -> [String] {
        picked.contains(value) ? picked.filter { $0 != value } : picked + [value]
    }
}
