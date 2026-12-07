import AppFrame
import AppKit
import PledgeModel
import SocketClient
import SwiftUI

struct KeysPane: View {
    @ObservedObject var model: PledgeViewModel
    @State private var retiring: PledgeKey? = nil

    init(model: PledgeViewModel) { self.model = model }

    var body: some View {
        VStack(alignment: .leading) {
            if model.snapshot.can("keys.create") {
                Button("Make a shared key") { model.perform(.createSharedKey) }
                    .padding([.top, .horizontal])
            }
            list
        }
        .alert("Retire this key?", isPresented: asking, presenting: retiring) { key in
            Button("Retire", role: .destructive) { model.perform(.retireKey(key.fingerprint)) }
            Button("Cancel", role: .cancel) {}
        } message: { key in
            Text(verbatim: "pledge deletes \(key.fingerprint.shown). This cannot be undone. pledge asks you before it does.")
        }
    }

    @ViewBuilder
    private var list: some View {
        if let why = model.snapshot.missing("keys.list") {
            EmptyNote(why)
        } else if model.snapshot.keys.isEmpty {
            EmptyNote("No keys")
        } else {
            List(model.snapshot.keys) { key in
                KeyRow(key: key, canRetire: model.snapshot.can("keys.retire")) { retiring = key }
            }
        }
    }

    private var asking: Binding<Bool> {
        Binding(get: { retiring != nil }, set: { if !$0 { retiring = nil } })
    }
}

private struct KeyRow: View {
    let key: PledgeKey
    let canRetire: Bool
    let retire: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            FieldRow("Purpose", key.purpose)
            FieldRow("Fingerprint", key.fingerprint)
            if let program = key.program {
                FieldRow("Program", program)
            }
            if let use = key.use {
                FieldRow("For", use)
            }
            FieldRow("Presence", Outside(Words.presence(key.presence)))
            FieldRow("Made", key.created)
            if key.ended {
                FieldRow("State", Outside("ended: the key holder no longer signs with it"))
            }
            if !key.own {
                FieldRow("State", Outside("not pledge's own: never used"))
            }
            HStack {
                // The escaped form: the same for every clean line, and never a second line where it is pasted.
                Button("Copy public key") { copy(key.publicLine.shown) }
                if canRetire {
                    Button("Retire", action: retire)
                }
            }
        }
        .padding(.vertical, 4)
    }

    private func copy(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }
}
