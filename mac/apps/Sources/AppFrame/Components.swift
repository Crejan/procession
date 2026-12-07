import SocketClient
import SwiftUI

/// Text from outside: escaped, never read as markdown or as the key of a translation, never cut.
public struct OutsideText: View {
    private let value: Outside

    public init(_ value: Outside) { self.value = value }

    public var body: some View {
        Text(verbatim: value.shown)
            .textSelection(.enabled)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// A label and what it names.
public struct FieldRow: View {
    private let label: String
    private let value: Outside

    public init(_ label: String, _ value: Outside) {
        self.label = label
        self.value = value
    }

    public var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(verbatim: label)
                .foregroundColor(.secondary)
                .frame(width: 110, alignment: .trailing)
            OutsideText(value)
        }
    }
}

/// What the person should know above everything else. `text` holds no raw text from outside.
public struct Notice: Identifiable {
    public let id: String
    public let text: String
    public let symbol: String
    public let dismiss: (() -> Void)?

    public init(_ text: String, symbol: String = "exclamationmark.triangle", dismiss: (() -> Void)? = nil) {
        id = text
        self.text = text
        self.symbol = symbol
        self.dismiss = dismiss
    }
}

struct NoticeBar: View {
    let notice: Notice

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: notice.symbol)
            Text(verbatim: notice.text)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            Spacer()
            if let dismiss = notice.dismiss {
                Button("Close", action: dismiss)
            }
        }
        .padding(8)
        .background(Color.yellow.opacity(0.15))
    }
}

/// In the place of a list that has nothing to show.
public struct EmptyNote: View {
    private let text: String

    public init(_ text: String) { self.text = text }

    public var body: some View {
        Text(verbatim: text)
            .foregroundColor(.secondary)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
