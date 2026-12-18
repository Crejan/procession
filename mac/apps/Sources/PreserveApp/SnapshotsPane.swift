import AppFrame
import AppKit
import PreserveModel
import SocketClient
import SwiftUI

/// What the person looks at inside a target's snapshots. Kept while the pane is not shown; emptied when preserve is
/// not connected or the window closes. Every request runs off the thread that draws: macOS may be asking the person.
final class BrowserModel: ObservableObject, @unchecked Sendable {
    @Published private(set) var target: Escaped?
    @Published private(set) var snapshots: [PreserveSnapshotRecord]?
    @Published private(set) var snapshot: PreserveSnapshotRecord?
    /// The directory shown, as a request takes it.
    @Published private(set) var directory = ""
    @Published private(set) var entries: [PreserveEntry] = []
    @Published private(set) var next: String?
    @Published var selected: String?
    @Published private(set) var preview: (name: Escaped, content: PreservePreview)?
    @Published private(set) var waiting = false

    private let session: PreserveSession
    /// Counts what was asked, so that a late answer does not replace a newer one.
    private var asked = 0

    init(session: PreserveSession) { self.session = session }

    var entry: PreserveEntry? { entries.first { $0.id == selected } }

    var isClear: Bool {
        !waiting && target == nil && snapshots == nil && snapshot == nil && directory.isEmpty && entries.isEmpty
            && next == nil && selected == nil && preview == nil
    }

    /// Where nothing is held there is nothing to write, and nothing that is asked is out: no view update follows.
    func clear() {
        asked += 1
        guard !isClear else { return }
        target = nil
        snapshots = nil
        snapshot = nil
        directory = ""
        entries = []
        next = nil
        selected = nil
        preview = nil
        waiting = false
    }

    /// Listing the snapshots asks the person nothing.
    func choose(_ target: Escaped) {
        clear()
        self.target = target
        ask("List the snapshots") { session in
            try session.snapshots(target)
        } then: { model, all in
            model.snapshots = Array(all.reversed())
        }
    }

    func open(_ snapshot: PreserveSnapshotRecord) {
        self.snapshot = snapshot
        show(snapshot.start)
    }

    func show(_ path: String) {
        guard let target, let snapshot else { return }
        directory = path
        entries = []
        next = nil
        selected = nil
        preview = nil
        ask("Open the folder") { session in
            try session.list(target, snapshot: snapshot.id, path: path)
        } then: { model, page in
            model.entries = page.entries
            model.next = page.next
        }
    }

    func more() {
        guard let target, let snapshot, let next else { return }
        let path = directory
        ask("Open the folder") { session in
            try session.list(target, snapshot: snapshot.id, path: path, cursor: next)
        } then: { model, page in
            model.entries += page.entries
            model.next = page.next
        }
    }

    /// The folder above, as far as the one the look started at.
    var above: String? {
        guard let snapshot, directory != snapshot.start, let slash = directory.lastIndex(of: "/") else { return nil }
        return slash == directory.startIndex ? "/" : String(directory[..<slash])
    }

    func look(_ entry: PreserveEntry) {
        guard let target, let snapshot else { return }
        preview = nil
        ask("Preview") { session in
            try session.preview(target, snapshot: snapshot.id, path: entry.path)
        } then: { model, content in
            model.preview = (entry.name, content)
        }
    }

    /// The person names a new place; preserve never overwrites.
    func restore(_ entry: PreserveEntry) {
        guard let target, let snapshot else { return }
        let panel = NSSavePanel()
        panel.title = "Restore"
        panel.message = "Name a new file or folder. A restore never overwrites."
        panel.prompt = "Restore"
        panel.nameFieldStringValue = entry.name.shown
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let url = panel.url else { return }
        let destination = url.path
        let session = session
        // Not by `ask`: what preserve says to a restore is told also where the person has looked elsewhere meanwhile.
        DispatchQueue.global().async {
            do {
                try session.restore(target, snapshot: snapshot.id, path: entry.path, to: destination)
            } catch {
                session.report("Restore", error)
            }
        }
    }

    private func ask<T>(
        _ what: String, _ request: @escaping @Sendable (PreserveSession) throws -> T,
        then: @escaping (BrowserModel, T) -> Void
    ) {
        asked += 1
        let mine = asked
        let session = session
        waiting = true
        DispatchQueue.global().async { [self] in
            let result = Result { try request(session) }
            DispatchQueue.main.async { [self] in
                guard mine == asked else { return }
                waiting = false
                switch result {
                case .success(let value): then(self, value)
                case .failure(let error): session.report(what, error)
                }
            }
        }
    }
}

struct SnapshotsPane: View {
    @ObservedObject var model: PreserveViewModel
    @ObservedObject var browser: BrowserModel

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            header
            if browser.target != nil {
                HStack(alignment: .top, spacing: 0) {
                    snapshotList
                        .frame(width: 230)
                    folder
                }
            } else {
                EmptyNote("No target chosen")
            }
            ForEach(restores) { job in
                RestoreLine(job: job, destination: model.state.destinations[job.id] ?? "")
                    .padding(.horizontal)
            }
        }
        // Not inside the layout that the pane appears in: `first` writes into the browser.
        .onAppear { DispatchQueue.main.async { first() } }
    }

    private var targets: [PreserveTarget] { model.state.status?.targets ?? [] }

    /// This app's restores that preserve still lists.
    private var restores: [PreserveJob] {
        (model.state.status?.jobs ?? []).filter { model.state.destinations[$0.id] != nil }
    }

    /// With one target there is nothing to choose.
    private func first() {
        if browser.target == nil && targets.count == 1 { browser.choose(targets[0].name) }
    }

    private var header: some View {
        HStack {
            if targets.count > 1 {
                ForEach(targets) { target in
                    Button(target.name.shown) { browser.choose(target.name) }
                }
            }
            if let reachable = targets.first(where: { $0.name == browser.target })?.reachable {
                Line(reachable ? "The target answers." : "The target does not answer.")
                    .foregroundColor(.secondary)
            }
            if let name = browser.target {
                Button("List again") { browser.choose(name) }
            }
            if browser.waiting {
                ProgressView()
                    .controlSize(.small)
            }
        }
        .padding([.top, .horizontal])
    }

    @ViewBuilder
    private var snapshotList: some View {
        if let snapshots = browser.snapshots, !snapshots.isEmpty {
            List(snapshots) { snapshot in
                VStack(alignment: .leading, spacing: 2) {
                    Line(when(snapshot.time))
                        .font(.headline)
                    Line("\(String(snapshot.id.prefix(8))) on \(snapshot.host.shown)")
                    ForEach(snapshot.paths, id: \.self) { path in
                        EscapedText(path)
                    }
                    if !snapshot.tags.isEmpty {
                        Line("Tags: " + snapshot.tags.map { $0.shown }.joined(separator: ", "))
                    }
                    if let files = snapshot.files, let bytes = snapshot.bytes {
                        Line("\(files) files, \(size(bytes))")
                    }
                    if let unreadable = snapshot.unreadable {
                        Line("Files that could not be read: \(unreadable)")
                    }
                    if model.state.can("browse") {
                        Button("Open") { browser.open(snapshot) }
                    }
                }
                .padding(.vertical, 3)
            }
        } else {
            EmptyNote(browser.snapshots == nil ? "Not listed" : "No snapshots")
        }
    }

    @ViewBuilder
    private var folder: some View {
        if browser.snapshot == nil {
            EmptyNote(model.state.can("browse") ? "Open a snapshot" : "This preserve does not open snapshots")
        } else {
            VStack(alignment: .leading) {
                HStack {
                    if let above = browser.above {
                        Button("Up") { browser.show(above) }
                    }
                    EscapedText(Escaped(browser.directory))
                }
                List(browser.entries, selection: $browser.selected) { entry in
                    EntryRow(entry: entry)
                }
                if browser.next != nil {
                    Button("Show more") { browser.more() }
                }
                actions
                preview
            }
            .padding(.horizontal, 8)
        }
    }

    @ViewBuilder
    private var actions: some View {
        if let entry = browser.entry {
            if entry.clipped {
                Line("This name is too long for the app: use the command line.")
            } else {
                HStack {
                    if entry.isDirectory {
                        Button("Open folder") { browser.show(entry.path.raw) }
                    } else if entry.kind == "file" {
                        Button("Preview") { browser.look(entry) }
                    }
                    if model.state.can("restore") {
                        Button("Restore...") { browser.restore(entry) }
                    }
                }
            }
        }
    }

    @ViewBuilder
    private var preview: some View {
        if let preview = browser.preview {
            Line("\(preview.name.shown), \(size(preview.content.size))" + (preview.content.cut ? ", the start of it" : ""))
                .font(.headline)
            if let text = preview.content.text {
                ScrollView {
                    Line(text)
                        .font(.system(.body, design: .monospaced))
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxHeight: 180)
            } else {
                Line("No preview: this is not text.")
            }
        }
    }
}

private struct EntryRow: View {
    let entry: PreserveEntry

    var body: some View {
        HStack {
            Image(systemName: entry.isDirectory ? "folder" : "doc")
            Text(verbatim: entry.name.shown)
            Spacer()
            if !entry.isDirectory {
                Text(verbatim: size(entry.size))
                    .foregroundColor(.secondary)
            }
            Text(verbatim: when(entry.mtime))
                .foregroundColor(.secondary)
        }
    }
}
