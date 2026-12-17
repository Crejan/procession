#if PRESERVE_LOOK
import AppFrame
import AppKit
import PreserveModel
import SwiftUI

// The dump of the look build, for the blank side bar of preserve's window. The whole file is compiled only where the
// compiler is given `-DPRESERVE_LOOK`, which preserve-look-run.sh does and nothing else (package.sh builds with no flag),
// and it writes only where PRESERVE_LOOK_DIR names a directory. It reads: nothing it does changes the window or the model.
//
// Three moments, each a text file and one PNG per window in that directory:
//   1-window-up                 the window is on the screen; a state may or may not have arrived (the file says how many)
//   2-first-state               right after the first state that is not "connecting" was taken by the model
//   3-two-seconds-later         two seconds after that
// A text file holds what the model hands the side bar, then for each window titled preserve its view tree (class, address,
// frame, hidden, alpha, number of subviews; a split view's arranged subviews and whether each is collapsed; a table's rows
// and their row views). The address tells a side bar that was replaced from one that stayed.
//
// The window "preserve frozen copy" is the same PaneWindow with the same panes, drawn from the first connected state
// copied once into a value that no view and no session writes into. It opens from AppKit, not as a scene.

enum Look {
    private static let directory = ProcessInfo.processInfo.environment["PRESERVE_LOOK_DIR"]
    private static let began = Date()
    private static weak var model: PreserveViewModel?
    private static var done = Set<String>()
    private static var statesTaken = 0
    private static var handedCount = 0
    private static var handedLast = "no evaluation of the window's body yet"
    private static var frozenWindow: NSWindow?

    /// The model is made: from now on the window is looked for, and the moments are kept.
    static func attach(_ model: PreserveViewModel) {
        guard directory != nil else { return }
        self.model = model
        DispatchQueue.main.async { poll() }
        DispatchQueue.main.asyncAfter(deadline: .now() + 8) {
            guard !done.contains("2") else { return }
            done.insert("2")
            dump("2-no-state-after-8-seconds")
        }
    }

    /// The model took a state (its pane is chosen already, the views have not been drawn from it yet).
    static func stateTaken(_ state: PreserveState) {
        guard directory != nil else { return }
        statesTaken += 1
        guard state.link != .connecting, !done.contains("2") else { return }
        done.insert("2")
        if state.link == .connected { openFrozen(state) }
        dump("2-first-state")
        DispatchQueue.main.asyncAfter(deadline: .now() + 2) { dump("3-two-seconds-later") }
    }

    /// What the window's body gave to PaneWindow, each time it was evaluated.
    static func handed(panes: [String], notices: [String], selection: String, link: String) {
        guard directory != nil else { return }
        handedCount += 1
        handedLast = "evaluation \(handedCount) at \(seconds()) s: panes=\(panes) notices=\(notices) selection=\(selection) link=\(link)"
    }

    private static func poll() {
        let up = NSApplication.shared.windows.contains { $0.title == "preserve" && $0.isVisible && $0.contentView != nil }
        if up {
            done.insert("1")
            dump("1-window-up")
        } else {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { poll() }
        }
    }

    private static func seconds() -> String { String(format: "%.2f", Date().timeIntervalSince(began)) }

    private static func openFrozen(_ state: PreserveState) {
        guard frozenWindow == nil else { return }
        let window = NSWindow(contentViewController: NSHostingController(rootView: LookFrozenWindow(state: state)))
        window.title = "preserve frozen copy"
        window.isReleasedWhenClosed = false
        window.setContentSize(NSSize(width: 800, height: 500))
        window.center()
        window.setFrameOrigin(NSPoint(x: window.frame.origin.x + 60, y: window.frame.origin.y - 60))
        window.makeKeyAndOrderFront(nil)
        frozenWindow = window
    }

    private static func dump(_ moment: String) {
        guard let directory = directory, let model = model else { return }
        var out = ["moment \(moment), \(seconds()) s after the model was made", ""]
        out += modelLines(model)
        for window in NSApplication.shared.windows {
            out.append("")
            out.append(
                "window class=\(NSStringFromClass(type(of: window))) title=\"\(window.title)\" visible=\(window.isVisible) "
                    + "key=\(window.isKeyWindow) frame=\(NSStringFromRect(window.frame)) "
                    + "contentMinSize=\(NSStringFromSize(window.contentMinSize))")
            guard window.title.hasPrefix("preserve"), let content = window.contentView else { continue }
            let controller = window.contentViewController
            out.append("  contentViewController: \(controller.map { NSStringFromClass(type(of: $0)) } ?? "none")")
            controllers(controller, depth: 1, into: &out)
            tree(content, depth: 1, into: &out)
            out.append("  " + picture(window, directory: directory, file: "\(moment)-\(slug(window.title)).png"))
        }
        do {
            try FileManager.default.createDirectory(atPath: directory, withIntermediateDirectories: true)
            try out.joined(separator: "\n").write(toFile: directory + "/\(moment).txt", atomically: true, encoding: .utf8)
        } catch {
            FileHandle.standardError.write(Data("look: the dump \(moment) was not written: \(error)\n".utf8))
        }
    }

    private static func modelLines(_ model: PreserveViewModel) -> [String] {
        let state = model.state
        var out = ["== what the side bar is drawn from, as the model holds it"]
        out.append("states taken so far: \(statesTaken); evaluations of the window's body: \(handedCount)")
        out.append("link: \(state.link)")
        if let status = state.status {
            out.append(
                "status: there, exitCode=\(status.exitCode) level=\(status.level) pairs=\(status.pairs.count) "
                    + "jobs=\(status.jobs.count) questions=\(status.questions.count) fileAccess=\(status.fileAccess ?? "nil") "
                    + "can=\(status.can.joined(separator: ","))")
        } else {
            out.append("status: nil")
        }
        out.append("lastFailure: \(state.lastFailure ?? "none")")
        out.append("run.isGoing: \(state.run.isGoing)")
        out.append("model.pane: \(model.pane ?? "nil")")
        out.append("setup.password: \(model.setup.password == nil ? "nil" : "set")")
        out.append("panes listed: \(PreservePanes.listed(for: state).map { $0.id })")
        out.append("pane the first connection opens: \(PreservePanes.opening(for: state) ?? "nil")")
        out.append("notices: \(model.notices.map { $0.text })")
        out.append("last handed to PaneWindow: \(handedLast)")
        return out
    }

    private static func controllers(_ controller: NSViewController?, depth: Int, into out: inout [String]) {
        guard let controller = controller, depth < 12 else { return }
        let pad = String(repeating: "  ", count: depth)
        out.append("\(pad)controller \(NSStringFromClass(type(of: controller))) viewLoaded=\(controller.isViewLoaded)")
        if let split = controller as? NSSplitViewController {
            for item in split.splitViewItems {
                out.append(
                    "\(pad)  split item collapsed=\(item.isCollapsed) canCollapse=\(item.canCollapse) "
                        + "behavior=\(item.behavior.rawValue) controller=\(NSStringFromClass(type(of: item.viewController)))")
            }
        }
        for child in controller.children { controllers(child, depth: depth + 1, into: &out) }
    }

    private static func tree(_ view: NSView, depth: Int, into out: inout [String]) {
        guard depth < 60 else { return }
        let pad = String(repeating: "  ", count: depth)
        out.append("\(pad)\(describe(view))")
        if let split = view as? NSSplitView {
            for sub in split.arrangedSubviews {
                out.append("\(pad)  arranged: \(describe(sub)) collapsed=\(split.isSubviewCollapsed(sub))")
            }
        }
        if let scroll = view as? NSScrollView {
            out.append(
                "\(pad)  scroll documentView=\(scroll.documentView.map { NSStringFromClass(type(of: $0)) } ?? "none") "
                    + "documentVisibleRect=\(NSStringFromRect(scroll.documentVisibleRect))")
        }
        if let table = view as? NSTableView {
            out.append(
                "\(pad)  table numberOfRows=\(table.numberOfRows) numberOfColumns=\(table.numberOfColumns) "
                    + "selectedRows=\(Array(table.selectedRowIndexes))")
            for row in 0..<min(table.numberOfRows, 20) {
                if let rowView = table.rowView(atRow: row, makeIfNecessary: false) {
                    out.append("\(pad)  row \(row): \(describe(rowView))")
                } else {
                    out.append("\(pad)  row \(row): no row view")
                }
            }
        }
        for sub in view.subviews { tree(sub, depth: depth + 1, into: &out) }
    }

    /// A hosting view says too what size it asks for (`fitting`): that is what a window or a split view item takes as the
    /// least it can be, and the dump of 2026-12-17 had no such line to say which view asked for the height.
    private static func describe(_ view: NSView) -> String {
        let name = NSStringFromClass(type(of: view))
        let fitting = name.contains("HostingView") ? " fitting=\(NSStringFromSize(view.fittingSize))" : ""
        return "\(name) at \(Unmanaged.passUnretained(view).toOpaque()) frame=\(NSStringFromRect(view.frame)) "
            + "hidden=\(view.isHidden) alpha=\(view.alphaValue) subviews=\(view.subviews.count)" + fitting
    }

    private static func slug(_ title: String) -> String {
        String(title.map { $0.isLetter || $0.isNumber ? $0 : "-" })
    }

    /// The window's content, drawn by the view itself: no screen recording permission is asked for.
    private static func picture(_ window: NSWindow, directory: String, file: String) -> String {
        guard let view = window.contentView, let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else {
            return "picture: none (the view gave no bitmap)"
        }
        view.cacheDisplay(in: view.bounds, to: rep)
        guard let data = rep.representation(using: .png, properties: [:]) else { return "picture: none (no PNG)" }
        do {
            try FileManager.default.createDirectory(atPath: directory, withIntermediateDirectories: true)
            try data.write(to: URL(fileURLWithPath: directory + "/" + file))
            return "picture: \(file) \(rep.pixelsWide)x\(rep.pixelsHigh)"
        } catch {
            return "picture: not written: \(error)"
        }
    }
}

/// The same PaneWindow with preserve's panes and the notices the first connected state gives, from a copy of that state
/// which nothing writes into. The detail is a note, not a pane: the question is the side bar.
struct LookFrozenWindow: View {
    let state: PreserveState

    private var panes: [Pane] {
        PreservePanes.listed(for: state).map { Pane(id: $0.id, title: $0.title, symbol: $0.symbol) }
    }

    private var notices: [Notice] {
        var notices: [Notice] = []
        if state.status?.fileAccess == "missing" {
            notices.append(Notice(Words.fileAccess))
        } else if state.status?.fileAccess == "unknown" {
            notices.append(Notice(Words.fileAccessUnknown, symbol: "questionmark.circle"))
        }
        return notices
    }

    var body: some View {
        let selection: Binding<String?> = .constant(PreservePanes.opening(for: state) ?? "backup")
        PaneWindow(panes: panes, notices: notices, selection: selection) { pane in
            EmptyNote("Frozen copy of the first connected state. Pane \(pane); status \(state.status == nil ? "nil" : "there").")
        }
        .toolbar {
            Button {
            } label: {
                Label("Read again", systemImage: "arrow.clockwise")
            }
        }
    }
}
#endif
