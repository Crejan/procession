import AppFrame
import Combine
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
                StartAtLoginToggle(model.alerts)
            }
        }
    }
}

/// The session's snapshot for the views.
final class PledgeViewModel: ObservableObject, @unchecked Sendable {
    @Published private(set) var snapshot = PledgeSnapshot()
    private var session: PledgeSession?
    /// What the app tells a person who has not opened it, and its login item.
    let alerts = AppAlerts()
    private var passing: AnyCancellable?
    private var minute: Timer?

    init() {
        let path = PledgeSockets.controlSocket(
            arguments: CommandLine.arguments, environment: ProcessInfo.processInfo.environment)
        let started = PledgeSession(socketPath: path) { [weak self] snapshot in
            let model = self
            DispatchQueue.main.async {
                model?.snapshot = snapshot
                model?.tell()
            }
        }
        session = started
        started.start()
        // A change of the alerts' own state (a permission, the login item) is a change of what the window draws.
        passing = alerts.objectWillChange.sink { [weak self] _ in self?.objectWillChange.send() }
        alerts.start()
        // A state that lasts is told again after a day: the time passing is a change too.
        minute = Timer.scheduledTimer(withTimeInterval: 60, repeats: true) { [weak self] _ in self?.tell() }
    }

    private func tell() { alerts.tell(states: PledgeAlerts.states(snapshot, now: Date())) }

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
        notices.append(contentsOf: alerts.notices(telling: "your VPN needs you"))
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
