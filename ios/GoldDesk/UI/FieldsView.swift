import DeskKit
import SwiftUI

/// Draws a form described as data. Every change hands back the whole document.
struct FieldsView: View {
    var fields: [DocField]
    var change: (JSONDoc) -> Void

    var body: some View {
        ForEach(fields) { field in FieldRow(field: field, change: change) }
    }
}

struct FieldRow: View {
    var field: DocField
    var change: (JSONDoc) -> Void

    private func set(_ value: Any) { change(field.change(value)) }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            control
            if let note = field.note, !isSwitch { Text(note).textRole(.bodyS).foregroundStyle(Theme.textMuted).fixedSize(horizontal: false, vertical: true) }
        }
    }

    private var isSwitch: Bool { if case .on = field.kind { return true } else { return false } }

    @ViewBuilder private var control: some View {
        switch field.kind {
        case let .number(value, low, high, whole):
            NumberRow(label: field.label, value: value) { typed in set(typed) }
            // Said beside the field, as well as in the step's list of problems.
            if value < low || value > (high ?? .infinity) || (whole && value != value.rounded()) {
                Text(high.map { "Use \(Format.volume(low)) to \(Format.volume($0))\(whole ? ", a whole number" : "")." } ?? "Use \(Format.volume(low)) or more\(whole ? ", a whole number" : "").")
                    .textRole(.bodyS).foregroundStyle(Theme.caution)
            }
        case let .text(value): TextRow(label: field.label, value: value, lines: false) { set($0) }
        case let .lines(value): TextRow(label: field.label, value: value, lines: true) { set($0) }
        case let .secret(value):
            SecureField(field.label, text: Binding(get: { value }, set: { set($0) })).fieldBox()
        case let .on(value): SwitchRow(field.label, note: field.note, isOn: Binding(get: { value }, set: { set($0) }))
        case let .choice(value, options):
            HStack {
                Text(field.label).textRole(.bodyM)
                Spacer(minLength: Theme.Space.s)
                Picker(field.label, selection: Binding(get: { value }, set: { set($0) })) {
                    ForEach(options) { Text($0.label).tag($0.value) }
                }
                .pickerStyle(.menu)
                .labelsHidden()
            }
            .frame(minHeight: Theme.minTap)
        case let .many(picked, options):
            VStack(alignment: .leading, spacing: Theme.Space.xs) {
                Text(field.label).textRole(.bodyM)
                Chips(options: options.map { (value: $0.value, label: $0.label) }, picked: { picked.contains($0) }) { set(DocField.toggled(picked, $0)) }
            }
        case let .time(value):
            DatePicker(field.label, selection: Binding(get: { Date(timeIntervalSince1970: value) }, set: { set($0.timeIntervalSince1970) }))
                .textRole(.bodyM).frame(minHeight: Theme.minTap)
        case .words: Text(field.label).textRole(.bodyS).foregroundStyle(Theme.textMuted).fixedSize(horizontal: false, vertical: true)
        }
    }
}

private struct TextRow: View {
    var label: String
    var value: String
    var lines: Bool
    var set: (String) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label).textRole(.bodyM)
            TextField(label, text: Binding(get: { value }, set: { set($0) }), axis: lines ? .vertical : .horizontal)
                .lineLimit(lines ? 3...12 : 1...1)
                .labelsHidden()
                .fieldBox()
        }
    }
}

/// Filter chips that wrap onto as many lines as they need.
struct Chips<Value: Hashable>: View {
    var options: [(value: Value, label: String)]
    var picked: (Value) -> Bool
    var tap: (Value) -> Void

    var body: some View {
        Wrap(spacing: Theme.Space.s) {
            ForEach(Array(options.enumerated()), id: \.offset) { _, o in FilterChip(title: o.label, selected: picked(o.value)) { tap(o.value) } }
        }
    }
}

/// Lays views out left to right, starting a new line when one is full.
struct Wrap: Layout {
    var spacing: CGFloat

    private func places(_ width: CGFloat, _ views: Subviews) -> (points: [CGPoint], sizes: [CGSize], size: CGSize) {
        var points: [CGPoint] = [], sizes: [CGSize] = []
        var x: CGFloat = 0, y: CGFloat = 0, line: CGFloat = 0, widest: CGFloat = 0
        for view in views {
            var size = view.sizeThatFits(.unspecified)
            if size.width > width { size = view.sizeThatFits(ProposedViewSize(width: width, height: nil)) }
            if x > 0, x + size.width > width { x = 0; y += line + spacing; line = 0 }
            points.append(CGPoint(x: x, y: y))
            sizes.append(size)
            x += size.width + spacing
            line = max(line, size.height)
            widest = max(widest, x - spacing)
        }
        return (points, sizes, CGSize(width: widest, height: y + line))
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        places(proposal.width ?? .infinity, subviews).size
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let all = places(bounds.width, subviews)
        for (i, view) in subviews.enumerated() {
            view.place(at: CGPoint(x: bounds.minX + all.points[i].x, y: bounds.minY + all.points[i].y), proposal: ProposedViewSize(all.sizes[i]))
        }
    }
}

/// A small line through values, with a line at zero when they cross it.
struct CurveLine: View {
    var values: [Double]
    var label: String
    var color: Color = Theme.accent

    var body: some View {
        if values.count > 1, let low = values.min(), let high = values.max() {
            let span = high > low ? high - low : 1
            GeometryReader { box in
                let y: (Double) -> CGFloat = { 2 + CGFloat((high - $0) / span) * max(0, box.size.height - 4) }
                if low < 0, high > 0 {
                    Path { p in p.move(to: CGPoint(x: 0, y: y(0))); p.addLine(to: CGPoint(x: box.size.width, y: y(0))) }.stroke(Theme.outline)
                }
                Path { p in
                    for (i, v) in values.enumerated() {
                        let point = CGPoint(x: box.size.width * CGFloat(i) / CGFloat(values.count - 1), y: y(v))
                        if i == 0 { p.move(to: point) } else { p.addLine(to: point) }
                    }
                }
                .stroke(color, lineWidth: 1.5)
            }
            .frame(height: 56)
            .accessibilityElement()
            .accessibilityLabel(label)
        }
    }
}
