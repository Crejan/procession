import AppFrame
import Foundation
import PledgeModel
import SwiftUI

// pledge's app: keys, programs, delegations and the record over `control.sock`. It decides and approves nothing; what
// widens something is asked by pledge itself. `--socket-dir D` points it at another pledge, as for the command line.

@main
struct PledgeMacApp: App {
    @NSApplicationDelegateAdaptor(MenuBarAppDelegate.self) private var delegate
    @StateObject private var model = PledgeViewModel()

    var body: some Scene {
        Window("pledge", id: "main") {
            PledgeWindow(model: model)
        }
        MenuBarExtra("pledge", systemImage: "key") {
            MenuFrame(window: "main", line: model.menuLine) {
                Button("Read again") { model.refresh() }
            }
        }
    }
}

/// The session's snapshot for the views.
final class PledgeViewModel: ObservableObject, @unchecked Sendable {
    @Published private(set) var snapshot = PledgeSnapshot()
    private var session: PledgeSession?

    init() {
        let path = PledgeSockets.controlSocket(
            arguments: CommandLine.arguments, environment: ProcessInfo.processInfo.environment)
        let started = PledgeSession(socketPath: path) { [weak self] snapshot in
            let model = self
            DispatchQueue.main.async { model?.snapshot = snapshot }
        }
        session = started
        started.start()
    }

    func refresh() { session?.refresh() }
    func perform(_ action: PledgeAction) { session?.perform(action) }
    func readOlderRecord() { session?.readOlderRecord() }
    func dismissFailure() { session?.dismissFailure() }
    func report(_ failure: String) { session?.report(failure) }

    var menuLine: String {
        switch snapshot.link {
        case .connecting: return "Connecting to pledge"
        case .connected: return snapshot.waiting.isEmpty ? "pledge is running" : "pledge is asking you"
        case .down: return "pledge is not connected"
        }
    }

    var notices: [Notice] {
        var notices: [Notice] = []
        if case .down(let error) = snapshot.link {
            notices.append(Notice(Words.down(error)))
        }
        if let words = snapshot.status?.protectsNothing {
            notices.append(Notice("This pledge protects nothing: \(words.shown)."))
        }
        if let pin = snapshot.status?.pinNotice {
            notices.append(Notice(pin.shown, symbol: "info.circle"))
        }
        for action in snapshot.waiting {
            notices.append(Notice("\(action.words): waiting for pledge. Where it asks you, answer there.", symbol: "hourglass"))
        }
        if let failure = snapshot.lastFailure {
            notices.append(Notice(failure, dismiss: { [weak self] in self?.dismissFailure() }))
        }
        for (command, why) in snapshot.unread.sorted(by: { $0.key < $1.key }) {
            notices.append(Notice("pledge did not answer \(command): \(why)"))
        }
        return notices
    }
}

struct PledgeWindow: View {
    @ObservedObject var model: PledgeViewModel

    private let panes = [
        Pane(id: "keys", title: "Keys", symbol: "key"),
        Pane(id: "programs", title: "Programs", symbol: "terminal"),
        Pane(id: "delegations", title: "Delegations", symbol: "person.2"),
        Pane(id: "record", title: "Record", symbol: "list.bullet.rectangle"),
    ]

    var body: some View {
        PaneWindow(panes: panes, notices: model.notices) { pane in
            content(pane)
        }
        .toolbar {
            Button {
                model.refresh()
            } label: {
                Label("Read again", systemImage: "arrow.clockwise")
            }
        }
    }

    @ViewBuilder
    private func content(_ pane: String) -> some View {
        if model.snapshot.link != .connected {
            EmptyNote("Not connected")
        } else if pane == "programs" {
            ProgramsPane(model: model)
        } else if pane == "delegations" {
            DelegationsPane(model: model)
        } else if pane == "record" {
            RecordPane(model: model)
        } else {
            KeysPane(model: model)
        }
    }
}
