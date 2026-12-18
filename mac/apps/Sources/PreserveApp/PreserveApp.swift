import AppFrame
import AppKit
import Combine
import PreserveModel
import SocketClient
import SwiftUI

// preserve's app: what preserve's daemon says over `p-reserve.sock`, and asking it to do things. It holds no rule and
// approves nothing; macOS asks the person where preserve asks for a yes. `--socket-dir D` points it at another
// preserve, `--pledge-socket-dir D` at another pledge.

@main
struct PreserveMacApp: App {
    @NSApplicationDelegateAdaptor(PreserveAppDelegate.self) private var delegate
    @StateObject private var model = PreserveViewModel()

    var body: some Scene {
        Window("preserve", id: "main") {
            PreserveWindow(model: model)
        }
        MenuBarExtra {
            MenuFrame(window: "main", line: model.menuLine) {
                if model.canBackUpAll {
                    Button("Back up now") { model.session.backUpAll() }
                }
                StartAtLoginToggle(model.alerts)
            }
        } label: {
            Image(systemName: model.menuSymbol)
        }
    }
}

/// As the frame's delegate, and: quitting asks once more while a password that was just shown is not stored yet.
final class PreserveAppDelegate: NSObject, NSApplicationDelegate {
    static var passwordPending: () -> Bool = { false }
    private let frame = MenuBarAppDelegate()

    func applicationDidFinishLaunching(_ notification: Notification) {
        frame.applicationDidFinishLaunching(notification)
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        frame.applicationShouldTerminateAfterLastWindowClosed(sender)
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard Self.passwordPending() else { return .terminateNow }
        let alert = NSAlert()
        alert.messageText = "Quit before the password is stored?"
        alert.informativeText = "The repository password is never shown again."
        alert.addButton(withTitle: "Stay")
        alert.addButton(withTitle: "Quit")
        return alert.runModal() == .alertSecondButtonReturn ? .terminateNow : .terminateCancel
    }
}

/// The session's state for the views, which pane is shown, and what the panes keep between visits.
final class PreserveViewModel: ObservableObject, @unchecked Sendable {
    @Published private(set) var state = PreserveState()
    @Published var pane: String?
    /// Set each second while a question is open, so that the time it has left is drawn again.
    @Published var now = Date()

    let socketPath: String
    let pledgeSocketPath: String
    /// What the app tells a person who has not opened it, and its login item.
    let alerts = AppAlerts()
    private var passing: AnyCancellable?
    private var minute: Timer?
    private(set) var session: PreserveSession!
    private(set) var browser: BrowserModel!
    private(set) var setup: SetupModel!
    /// The first connection chooses the pane once.
    private var greeted = false

    init() {
        let arguments = CommandLine.arguments
        let environment = ProcessInfo.processInfo.environment
        socketPath = PreserveSockets.socket(arguments: arguments, environment: environment)
        pledgeSocketPath = PreserveSetup.pledgeSocket(arguments: arguments, environment: environment)
        session = PreserveSession(socketPath: socketPath) { [weak self] state in
            let model = self
            DispatchQueue.main.async { model?.take(state) }
        }
        browser = BrowserModel(session: session)
        setup = SetupModel(preserve: socketPath, pledge: pledgeSocketPath)
        PreserveAppDelegate.passwordPending = { [weak setup] in setup?.password != nil }
        session.start()
        // A change of the alerts' own state (a permission, the login item) is a change of what the window draws.
        passing = alerts.objectWillChange.sink { [weak self] _ in self?.objectWillChange.send() }
        alerts.start()
        // A state that lasts is told again after a day: the time passing is a change too.
        minute = Timer.scheduledTimer(withTimeInterval: 60, repeats: true) { [weak self] _ in
            guard let self else { return }
            self.alerts.tell(states: PreserveAlerts.states(self.state, now: Date()))
        }
        #if PRESERVE_LOOK
        Look.attach(self)
        #endif
    }

    private func take(_ state: PreserveState) {
        let before = self.state
        self.state = state
        alerts.tell(
            states: PreserveAlerts.states(state, now: Date()), events: PreserveAlerts.events(from: before, to: state))
        if state.link != .connected {
            browser.clear()
        } else if !greeted {
            greeted = true
            if pane == nil { pane = PreservePanes.opening(for: state) }
        }
        #if PRESERVE_LOOK
        Look.stateTaken(state)
        #endif
    }

    var menuLine: String {
        switch state.link {
        case .connecting: return "Connecting to preserve"
        case .connected: return Words.overall(state.status?.exitCode ?? 3)
        case .down: return Words.notRunning
        }
    }

    var menuSymbol: String {
        switch state.status?.exitCode {
        case 0: return "externaldrive.badge.checkmark"
        case 1: return "externaldrive.badge.exclamationmark"
        case 2: return "externaldrive.badge.xmark"
        default: return "externaldrive.badge.questionmark"
        }
    }

    var canBackUpAll: Bool {
        state.can("backup") && state.status?.pairs.isEmpty == false && !state.run.isGoing
    }

    var notices: [Notice] {
        var notices: [Notice] = []
        if case .down(let error) = state.link {
            notices.append(Notice(Words.error(error)))
        }
        for question in state.status?.questions ?? [] {
            let left = max(0, question.deadline - Int64(Date().timeIntervalSince1970))
            let targets = question.targets.map { $0.shown }.joined(separator: ", ")
            let id = question.id
            notices.append(
                Notice(
                    "macOS is asking you whether to allow \(Words.asks(question.asks)) (\(targets)). "
                        + "\(left) seconds left.",
                    symbol: "hand.raised",
                    action: NoticeAction("Decline") { [weak self] in self?.session.decline(id) }))
        }
        if state.status?.fileAccess == "missing" {
            notices.append(
                Notice(Words.fileAccess, action: NoticeAction("Open settings") { openFileAccessSettings() }))
        } else if state.status?.fileAccess == "unknown" {
            notices.append(Notice(Words.fileAccessUnknown, symbol: "questionmark.circle"))
        }
        if let failure = state.lastFailure {
            notices.append(Notice(failure, dismiss: { [weak self] in self?.session.dismissFailure() }))
        }
        notices.append(contentsOf: alerts.notices(telling: "a backup stops"))
        return notices
    }
}

func openFileAccessSettings() {
    if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles") {
        NSWorkspace.shared.open(url)
    }
}

/// Seconds of the Unix epoch as the person reads a time.
func when(_ seconds: Int64?) -> String {
    guard let seconds else { return "never" }
    return Date(timeIntervalSince1970: TimeInterval(seconds)).formatted(date: .abbreviated, time: .shortened)
}

func size(_ bytes: Int64) -> String {
    ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file)
}

/// A line of the app's own words; what preserve or pledge named goes through the frame's views, or `shown`.
struct Line: View {
    private let text: String

    init(_ text: String) { self.text = text }

    var body: some View {
        Text(verbatim: text)
            .textSelection(.enabled)
            .fixedSize(horizontal: false, vertical: true)
    }
}

struct PreserveWindow: View {
    @ObservedObject var model: PreserveViewModel
    @ObservedObject private var setup: SetupModel
    /// The pane the person wants while a password is not stored yet.
    @State private var leaving: String?

    private var panes: [Pane] {
        let listed = PreservePanes.listed(for: model.state).map { Pane(id: $0.id, title: $0.title, symbol: $0.symbol) }
        #if PRESERVE_LOOK
        Look.handed(
            panes: listed.map { $0.id }, notices: model.notices.map { $0.text }, selection: shown,
            link: "\(model.state.link)")
        #endif
        return listed
    }
    private let clock = Timer.publish(every: 1, on: .main, in: .common).autoconnect()

    init(model: PreserveViewModel) {
        self.model = model
        setup = model.setup
    }

    var body: some View {
        PaneWindow(panes: panes, notices: model.notices, selection: selection) { pane in
            content(pane)
        }
        .toolbar {
            Button {
                model.session.refresh()
            } label: {
                Label("Read again", systemImage: "arrow.clockwise")
            }
        }
        .onReceive(clock) { time in
            if model.state.status?.questions.isEmpty == false { model.now = time }
        }
        // No event carries the file access: it is asked again when the app comes to the front.
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            model.session.refresh()
        }
        // preserve lets the repository go, and the next look into it asks again. What a view says on its way in or
        // out writes into no model that the window draws from: the window is being laid out then.
        .onDisappear {
            DispatchQueue.main.async { model.browser.clear() }
            model.session.endBrowsing()
        }
        .alert("Leave before the password is stored?", isPresented: asking) {
            Button("Stay", role: .cancel) {}
            Button("Leave", role: .destructive) {
                setup.drop()
                model.pane = leaving
            }
        } message: {
            Text(verbatim: "The repository password is never shown again.")
        }
    }

    /// A password that has just come is shown, whichever pane was open.
    private var shown: String { setup.password != nil ? "setup" : model.pane ?? "backup" }

    private var selection: Binding<String?> {
        Binding(
            get: { shown },
            set: { wanted in
                // The list says its selection again where the app moved it, and that is no change: an equal value
                // written here would publish from inside the layout that the list is in.
                guard wanted != shown else { return }
                if setup.password != nil && wanted != "setup" {
                    leaving = wanted
                } else {
                    model.pane = wanted
                }
            })
    }

    private var asking: Binding<Bool> {
        Binding(get: { leaving != nil }, set: { if !$0 { leaving = nil } })
    }

    @ViewBuilder
    private func content(_ pane: String) -> some View {
        if pane == "setup" {
            SetupPane(model: model, setup: setup)
        } else if model.state.status == nil {
            EmptyNote("Not connected")
        } else if pane == "sources" {
            SourcesPane(model: model)
        } else if pane == "snapshots" {
            SnapshotsPane(model: model, browser: model.browser)
        } else if pane == "jobs" {
            JobsPane(model: model)
        } else if pane == "repository" {
            RepositoryPane(model: model)
        } else {
            BackupPane(model: model)
        }
    }
}
