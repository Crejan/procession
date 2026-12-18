import AppFrame
import PreserveModel
import SocketClient
import SwiftUI

/// How many snapshots are kept. The rules are the person's only where the site and `p-reserve.toml` set none. Rules that
/// keep fewer snapshots than the present ones are counted by preserve first (`retention.preview`, which lists the
/// snapshots and reads no contents), and the person says yes once before they are saved; a snapshot that is forgotten
/// cannot be brought back. The app checks nothing itself: preserve's refusal is the check.
struct RetentionSection: View {
    @ObservedObject var model: PreserveViewModel
    let retention: PreserveSettings.Retention
    let bounds: PreserveSettings.Bounds
    @State private var draft = RetentionDraft(nil)
    @State private var edited = false
    @State private var loaded = ""
    @State private var counting = false
    @State private var asking: Asking?

    /// What the person is asked before the rules are saved.
    private struct Asking: Identifiable {
        let id = "asking"
        let rules: RetentionRules
        let words: String
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(verbatim: "How long snapshots are kept").font(.headline)
            Line(Words.retentionFrom(retention.from)).foregroundColor(.secondary)
            if retention.from == "site" || retention.from == "file" {
                if let rules = retention.rules {
                    ForEach(rules.set, id: \.kind) { rule in Line(Words.keep(rule.kind, rule.keep)) }
                }
            } else {
                ForEach(RetentionRules.Kind.allCases, id: \.self) { kind in
                    HStack {
                        TextField("", text: field(kind)).frame(width: 80)
                        Line(Words.keepKind(kind))
                    }
                }
                Line("A number from 1 to \(bounds.keepMax), or all. Leave a rule empty to not use it; one rule at least is needed.")
                    .foregroundColor(.secondary)
                if edited && loaded != retention.revision {
                    Line("The rules changed elsewhere since you started. Saving will be refused until you read them again.")
                        .foregroundColor(.orange)
                }
                HStack {
                    Button("Save") { save() }
                        .disabled(!edited || counting || draft.rules() == nil)
                    Button("Read again") {
                        edited = false
                        read()
                    }
                    if retention.from == "person" {
                        Button("Use the standard retention") {
                            model.session.resetRetention()
                            edited = false
                        }
                    }
                }
                if draft.rules() == nil {
                    Line("A rule is a number or all.").foregroundColor(.orange)
                }
            }
        }
        .padding()
        .frame(maxWidth: .infinity, alignment: .leading)
        .onAppear { read() }
        .onChange(of: retention.revision) { _ in read() }
        .alert(item: $asking) { asked in
            Alert(
                title: Text(verbatim: "Keep fewer snapshots?"), message: Text(verbatim: asked.words),
                primaryButton: .destructive(Text(verbatim: "Save the rules")) {
                    model.session.setRetention(asked.rules)
                    edited = false
                },
                secondaryButton: .cancel())
        }
    }

    private func field(_ kind: RetentionRules.Kind) -> Binding<String> {
        Binding(
            get: { draft.text[kind] ?? "" },
            set: {
                draft.text[kind] = $0
                edited = true
            })
    }

    private func read() {
        guard !edited else { return }
        draft = RetentionDraft(retention.rules)
        loaded = retention.revision
    }

    /// Counts what the new rules and the present ones would keep, off the thread that draws; saves the rules where they
    /// keep no fewer, asks where they keep fewer or could not be counted.
    private func save() {
        guard let rules = draft.rules() else { return }
        counting = true
        let session = model.session!
        let present = retention.rules
        DispatchQueue.global().async {
            var asking: Asking?
            do {
                let new = try session.previewRetention(rules)
                let now = try present.map { try session.previewRetention($0) }
                if let now, new.keepsLess(than: now) {
                    asking = Asking(rules: rules, words: Words.retentionPreview(new, now: now))
                }
            } catch {
                let why = (error as? PreserveError).map { Words.error($0) } ?? "\(error)"
                asking = Asking(rules: rules, words: Words.retentionUncounted(why))
            }
            DispatchQueue.main.async {
                counting = false
                if let asking {
                    self.asking = asking
                } else {
                    session.setRetention(rules)
                    edited = false
                }
            }
        }
    }
}
