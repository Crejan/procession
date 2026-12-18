import AppFrame
import AppKit
import PreserveModel
import SocketClient
import SwiftUI

/// What is backed up on this Mac: the folders and the list of what is left out of them. The app checks nothing itself:
/// preserve's refusal is the check, and the app shows it in preserve's codes, worded here. A part that
/// `p-reserve.toml` declares is shown and not offered for change.
struct SourcesPane: View {
    @ObservedObject var model: PreserveViewModel
    /// The text in the editor, and the `revision` of the list it was read from.
    @State private var draft = ""
    @State private var loaded = ""
    @State private var edited = false
    @State private var removing: Escaped?
    @State private var resetting = false

    var body: some View {
        if let settings = model.state.status?.settings {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    sources(settings)
                    Divider()
                    excludes(settings)
                }
                .padding()
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .onAppear { read(settings.excludes) }
            .onChange(of: settings.excludes.revision) { _ in read(settings.excludes) }
            .alert(
                "Stop backing up this folder?",
                isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } })
            ) {
                Button("Cancel", role: .cancel) {}
                Button("Stop backing it up", role: .destructive) {
                    if let name = removing { model.session.removeSource(name) }
                }
            } message: {
                Text(verbatim: "Its snapshots stay until the rule for how long they are kept removes them.")
            }
            .alert("Use the standard list?", isPresented: $resetting) {
                Button("Cancel", role: .cancel) {}
                Button("Use the standard list", role: .destructive) {
                    model.session.resetExcludes()
                    edited = false
                }
            } message: {
                Text(verbatim: "Your own list in ~/.backup_excludes is removed.")
            }
        } else {
            EmptyNote("This preserve does not offer to change what is backed up.")
        }
    }

    private func sources(_ settings: PreserveSettings) -> some View {
        let fixed = settings.sources.from == "file"
        return VStack(alignment: .leading, spacing: 8) {
            Text(verbatim: "Folders").font(.headline)
            Line(Words.sourcesFrom(settings.sources.from)).foregroundColor(.secondary)
            ForEach(settings.sources.list) { source in
                HStack(alignment: .firstTextBaseline) {
                    EscapedText(source.path)
                    Spacer()
                    if !fixed && settings.sources.list.count > 1 {
                        Button("Remove") { removing = source.name }
                    }
                }
            }
            // A folder added inside a folder that is backed up already (the home folder, while the folders are the
            // default) is in both until the person removes the outer one: say so where it happens.
            ForEach(settings.nested(), id: \.inner.name.raw) { pair in
                VStack(alignment: .leading, spacing: 4) {
                    Line(Words.nestedSource(inner: pair.inner, outer: pair.outer)).foregroundColor(.orange)
                    if !fixed && settings.sources.list.count > 1 {
                        Button("Stop backing up \(pair.outer.path.shown)") { removing = pair.outer.name }
                    }
                }
            }
            if !fixed {
                HStack {
                    Button("Add a folder...") {
                        if let folder = chooseFolder() { model.session.addSource(folder: folder) }
                    }
                    .disabled(Int64(settings.sources.list.count) >= settings.sourcesMax)
                    if settings.sources.from == "person" {
                        Button("Back up my home folder") { model.session.resetSources() }
                    }
                }
                Line("Folders inside your home folder can be added; at most \(settings.sourcesMax) are backed up.")
                    .foregroundColor(.secondary)
            }
        }
    }

    private func excludes(_ settings: PreserveSettings) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(verbatim: "Left out of every folder").font(.headline)
            Line(Words.excludesFrom(settings.excludes.from)).foregroundColor(.secondary)
            if let refused = settings.excludes.refused {
                Line(Words.excludesRefusal(refused)).foregroundColor(.red)
            }
            Line("One pattern per line. A line that starts with # is a note. A pattern that starts with / names a path from the top of the folder.")
                .foregroundColor(.secondary)
            TextEditor(text: Binding(get: { draft }, set: { draft = $0; edited = true }))
                .font(.system(.body, design: .monospaced))
                .frame(minHeight: 220)
                .border(Color.secondary.opacity(0.4))
            if edited && loaded != settings.excludes.revision {
                Line("The list changed elsewhere since you started. Saving will be refused until you read it again.")
                    .foregroundColor(.orange)
            }
            HStack {
                Button("Save") {
                    model.session.setExcludes(Self.lines(of: draft))
                    edited = false
                }
                .disabled(!edited)
                Button("Read again") {
                    edited = false
                    read(settings.excludes)
                }
                if settings.excludes.from == "person" {
                    Button("Use the standard list...") { resetting = true }
                }
            }
        }
    }

    /// The list as the editor shows it.
    private func read(_ excludes: PreserveSettings.Excludes) {
        guard !edited else { return }
        draft = excludes.lines.map { $0 + "\n" }.joined()
        loaded = excludes.revision
    }

    /// What the editor holds, as the lines of the file: the text after the last line break is a line only where it is
    /// not empty.
    static func lines(of text: String) -> [String] {
        var lines = text.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        if lines.last == "" { lines.removeLast() }
        return lines
    }

    private func chooseFolder() -> String? {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = false
        panel.prompt = "Back up this folder"
        panel.directoryURL = FileManager.default.homeDirectoryForCurrentUser
        return panel.runModal() == .OK ? panel.url?.path : nil
    }
}
