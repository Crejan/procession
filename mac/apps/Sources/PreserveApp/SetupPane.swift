import AppFrame
import AppKit
import PledgeModel
import PreserveModel
import SocketClient
import SwiftUI

/// The steps of a Mac's setup and the one password they can show. The password is held here only, in memory, until
/// the person says it is stored or leaves the step: no default, no file and no log gets it.
final class SetupModel: ObservableObject, @unchecked Sendable {
    @Published private(set) var pledge: PledgeSide?
    @Published private(set) var fromSite: FromSite?
    @Published private(set) var password: String?
    /// preserve has the site's target and the person has the password.
    @Published private(set) var targetTaken = false
    @Published private(set) var asking = false

    private let preserveSocket: String
    private let pledgeSocket: String

    init(preserve: String, pledge: String) {
        preserveSocket = preserve
        pledgeSocket = pledge
    }

    /// From the top each time the pane is opened. A password that is not stored yet stays as it is.
    func run() {
        guard password == nil else { return }
        pledge = nil
        fromSite = nil
        targetTaken = false
        let path = pledgeSocket
        DispatchQueue.global().async { [self] in
            let side = PreserveSetup.pledgeSide(PledgeControl(socketPath: path))
            DispatchQueue.main.async { [self] in pledge = side }
        }
    }

    func takeFromSite() {
        guard !asking, password == nil else { return }
        asking = true
        let path = preserveSocket
        DispatchQueue.global().async { [self] in
            let result = PreserveSetup.fromSite(socketPath: path)
            DispatchQueue.main.async { [self] in
                asking = false
                switch result {
                case .password(let made): password = made
                case .madeEarlier:
                    fromSite = result
                    targetTaken = true
                case .failed: fromSite = result
                }
            }
        }
    }

    /// On the pasteboard for this Mac only, marked as concealed so that password managers and histories leave it.
    func copy() {
        guard let password else { return }
        let board = NSPasteboard.general
        board.prepareForNewContents(with: .currentHostOnly)
        board.setString(password, forType: .string)
        board.setData(Data(), forType: NSPasteboard.PasteboardType("org.nspasteboard.ConcealedType"))
    }

    func stored() {
        drop()
        targetTaken = true
    }

    /// The step is left: the password goes, from the pasteboard too where it is still there.
    func drop() {
        if let password, NSPasteboard.general.string(forType: .string) == password {
            NSPasteboard.general.clearContents()
        }
        password = nil
    }
}

struct SetupPane: View {
    @ObservedObject var model: PreserveViewModel
    @ObservedObject var setup: SetupModel

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                if setup.password != nil {
                    passwordStep
                } else {
                    pledgeSteps
                    if case .ready = setup.pledge {
                        targetStep
                        if setup.targetTaken {
                            fileAccessStep
                            sourcesStep
                        }
                    }
                }
            }
            .padding()
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .onAppear {
            if WindowVariant.current == .quiet {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { setup.run() }
            } else {
                setup.run()
            }
        }
    }

    @ViewBuilder
    private var pledgeSteps: some View {
        switch setup.pledge {
        case nil:
            Line("Asking pledge")
        case .noPledge(let why):
            step("1. pledge", done: false, why)
        case .noBackup:
            step("1. pledge", done: true, "pledge answers.")
            step("2. The site's backup", done: false, "The site states no backup for you.")
        case .noTarget(let why):
            step("1. pledge", done: true, "pledge answers.")
            step("2. The site's backup", done: false, why)
        case .noKey(let target):
            step("1. pledge", done: true, "pledge answers.")
            site(target)
            step("3. preserve's key", done: false, "Set pledge up again from a new invitation.")
        case .ready(let target):
            step("1. pledge", done: true, "pledge answers.")
            site(target)
            step("3. preserve's key", done: true, "pledge holds preserve's key for this login.")
        }
    }

    private func site(_ target: SiteBackup) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            step("2. The site's backup", done: true, "")
            FieldRow("Site", target.site)
            FieldRow("Person", target.person)
            FieldRow("Host", target.host)
            FieldRow("Port", target.port)
            FieldRow("User", target.user)
            FieldRow("Path", target.path)
            FieldRow("Host key", target.hostKeyFingerprint)
            FieldRow("Fresh, hours", target.freshWithinHours)
            FieldRow("Stale, hours", target.staleAfterHours)
        }
    }

    @ViewBuilder
    private var targetStep: some View {
        if setup.targetTaken {
            step(
                "4. The site's target and the password", done: true,
                setup.fromSite == .madeEarlier
                    ? "preserve made the password at an earlier setup. It is in your password manager since then and "
                        + "cannot be shown again."
                    : "You have stored the password.")
        } else if !model.state.can("target-from-site") {
            step(
                "4. The site's target and the password", done: false,
                model.state.status == nil ? Words.notRunning + "." : "This preserve cannot take the site's target.")
        } else {
            step(
                "4. The site's target and the password", done: false,
                "preserve takes the target from pledge. At the first setup it makes the repository password and shows "
                    + "it once: have your password manager ready.")
            if case .failed(let why) = setup.fromSite {
                Line(why)
            }
            Button("Take the site's target") { setup.takeFromSite() }
                .disabled(setup.asking)
        }
    }

    @ViewBuilder
    private var passwordStep: some View {
        Line("4. The repository password")
            .font(.headline)
        Line(
            "Put this into your password manager now. It is never shown again, and without it the backups cannot be "
                + "read once this Mac is gone.")
        Text(verbatim: setup.password ?? "")
            .font(.system(.title3, design: .monospaced))
            .textSelection(.enabled)
        HStack {
            Button("Copy") { setup.copy() }
            Button("I have stored it") { setup.stored() }
        }
    }

    @ViewBuilder
    private var fileAccessStep: some View {
        switch model.state.status?.fileAccess {
        case "granted":
            step("5. File access", done: true, "preserve may read your files.")
        case "missing":
            step("5. File access", done: false, Words.fileAccess)
            Button("Open settings") { openFileAccessSettings() }
        case "unknown":
            step("5. File access", done: false, Words.fileAccessUnknown)
        default:
            EmptyView()
        }
    }

    @ViewBuilder
    private var sourcesStep: some View {
        if let status = model.state.status, !status.sources.isEmpty, !status.pairs.isEmpty {
            step("6. What is backed up", done: true, "")
            ForEach(status.sources) { source in
                FieldRow(source.name.shown, source.path)
            }
            ForEach(status.pairs) { health in
                Line("\(health.pair.source.shown) to \(health.pair.target.shown)")
            }
            firstBackup
        } else {
            step(
                "6. What is backed up", done: false,
                model.state.status == nil ? Words.notRunning + "." : Words.nothingDeclared)
        }
    }

    @ViewBuilder
    private var firstBackup: some View {
        step("7. The first backup", done: false, "")
        if model.state.can("backup") {
            Button("Make the first backup") { model.session.firstBackup() }
                .disabled(model.state.run.isGoing)
        }
        ForEach(runJobs) { job in
            JobRow(model: model, job: job)
            if job.outcome == "failed" && job.cause == nil {
                Line(Words.firstBackupFailed)
            }
        }
    }

    private var runJobs: [PreserveJob] {
        model.state.run.jobs.compactMap { model.state.status?.job($0) }
    }

    private func step(_ title: String, done: Bool, _ words: String) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Label(title, systemImage: done ? "checkmark.circle" : "circle")
                .font(.headline)
            if !words.isEmpty {
                Line(words)
            }
        }
    }
}
