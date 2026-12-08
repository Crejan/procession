import AppKit
import SwiftUI

// The frame both apps share: a window with a side bar of panes under the notices, and a menu bar item that opens it.

public struct Pane: Identifiable, Hashable {
    public let id: String
    public let title: String
    public let symbol: String

    public init(id: String, title: String, symbol: String) {
        self.id = id
        self.title = title
        self.symbol = symbol
    }
}

public struct PaneWindow<Detail: View>: View {
    private let panes: [Pane]
    private let notices: [Notice]
    private let detail: (String) -> Detail
    private let selection: Binding<String?>?
    @State private var own: String?

    /// With `selection` the app holds which pane is shown, and can set it; without, the window does.
    public init(
        panes: [Pane], notices: [Notice], selection: Binding<String?>? = nil,
        @ViewBuilder detail: @escaping (String) -> Detail
    ) {
        self.panes = panes
        self.notices = notices
        self.selection = selection
        self.detail = detail
    }

    public var body: some View {
        NavigationSplitView {
            List(panes, selection: selection ?? $own) { pane in
                Label(pane.title, systemImage: pane.symbol)
            }
            .navigationSplitViewColumnWidth(min: 150, ideal: 170)
        } detail: {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(notices) { notice in
                    NoticeBar(notice: notice)
                }
                detail(selection?.wrappedValue ?? own ?? panes.first?.id ?? "")
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            }
        }
        .frame(minWidth: 760, minHeight: 440)
    }
}

/// The menu of the menu bar item: one line on how things stand, the app's own items, the window and the end.
public struct MenuFrame<Items: View>: View {
    private let window: String
    private let line: String
    private let items: Items
    @Environment(\.openWindow) private var openWindow

    public init(window: String, line: String, @ViewBuilder items: () -> Items) {
        self.window = window
        self.line = line
        self.items = items()
    }

    public var body: some View {
        Text(verbatim: line)
        items
        Divider()
        Button("Open window") {
            openWindow(id: window)
            NSApplication.shared.activate(ignoringOtherApps: true)
        }
        Button("Quit") { NSApplication.shared.terminate(nil) }
    }
}

/// A menu bar app: no icon in the Dock, and closing the window does not end it.
public final class MenuBarAppDelegate: NSObject, NSApplicationDelegate {
    public func applicationDidFinishLaunching(_ notification: Notification) {
        _ = NSApplication.shared.setActivationPolicy(.accessory)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    public func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }
}
