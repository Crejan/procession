import AppFrame
import PledgeModel
import SocketClient
import SwiftUI

struct RecordPane: View {
    @ObservedObject var model: PledgeViewModel

    private var book: RecordBook { model.snapshot.record }

    var body: some View {
        if !model.snapshot.can("record") {
            EmptyNote("This pledge does not offer the record to the app.")
        } else {
            record
        }
    }

    private var record: some View {
        VStack(alignment: .leading, spacing: 4) {
            RecordHealth(book: book)
            Text(verbatim: Words.recordLegend)
                .foregroundColor(.secondary)
                .padding(.horizontal)
            // The newest first.
            List {
                ForEach(book.entries.reversed()) { entry in
                    RecordRow(entry: entry)
                }
                if book.hasOlder {
                    Button("Show older entries") { model.readOlderRecord() }
                }
            }
        }
    }
}

/// What the record says of itself: a broken chain is never silent.
private struct RecordHealth: View {
    let book: RecordBook

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if book.breaksTotal > 0 {
                Text(verbatim: "The record's chain is broken in \(book.breaksTotal) places: `pledge history --verify` says where.")
                    .foregroundColor(.red)
                ForEach(Array(book.breaks.enumerated()), id: \.offset) { item in
                    Text(verbatim: "line \(item.element.line): \(item.element.problem.shown)")
                        .foregroundColor(.red)
                }
            }
            if book.clockBack > 0 {
                Text(verbatim: "The clock went back \(book.clockBack) times: the order is the entries' numbers, not their times.")
            }
            if let start = book.startsAt {
                Text(verbatim: "Earlier entries were removed: the record starts at number \(start).")
            }
        }
        .padding([.top, .horizontal])
    }
}

private struct RecordRow: View {
    let entry: RecordEntry

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(verbatim: "\(entry.time.shown)  number \(entry.seq)")
                .foregroundColor(.secondary)
            // `words` is escaped already.
            Text(verbatim: entry.words)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}
