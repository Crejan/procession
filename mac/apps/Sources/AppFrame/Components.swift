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

/// Text a daemon has already escaped: shown as it came, never escaped a second time.
public struct EscapedText: View {
    private let value: Escaped

    public init(_ value: Escaped) { self.value = value }

    public var body: some View {
        Text(verbatim: value.shown)
            .textSelection(.enabled)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// A label and what it names.
public struct FieldRow: View {
    private let label: String
    private let shown: String

    public init(_ label: String, _ value: Outside) {
        self.label = label
        shown = value.shown
    }

    public init(_ label: String, _ value: Escaped) {
        self.label = label
        shown = value.shown
    }

    public var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(verbatim: label)
                .foregroundColor(.secondary)
                .frame(width: 110, alignment: .trailing)
            Text(verbatim: shown)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

/// What a notice offers to do.
public struct NoticeAction {
    public let label: String
    public let run: () -> Void

    public init(_ label: String, run: @escaping () -> Void) {
        self.label = label
        self.run = run
    }
}

/// What the person should know above everything else. `text` holds no raw text from outside.
public struct Notice: Identifiable {
    public let id: String
    public let text: String
    public let symbol: String
    public let dismiss: (() -> Void)?
    public let action: NoticeAction?

    public init(
        _ text: String, symbol: String = "exclamationmark.triangle", action: NoticeAction? = nil,
        dismiss: (() -> Void)? = nil
    ) {
        id = text
        self.text = text
        self.symbol = symbol
        self.action = action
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
            if let action = notice.action {
                Button(action.label, action: action.run)
            }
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
