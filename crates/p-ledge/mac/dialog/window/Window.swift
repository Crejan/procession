// The window: ../../../doc/dialog-protocol.md, section 5. It shows the title and every line as they were handed in,
// in their order, and has one button, which declines. Nothing here approves. The Makefile compiles this directory or
// scripted/, never both.

import AppKit

/// The window's own words, the same for every question.
private enum Words {
    static let name = "pledge"
    static let decline = "Decline"
    static let cannotApprove = "This window cannot approve anything. It can only decline."
    static let more = "There is more below. Scroll to read every line."
}

private enum Measure {
    static let width: CGFloat = 580
    static let margin: CGFloat = 20
    /// Kept free beside the lines, for the scroller.
    static let scroller: CGFloat = 20
    static let gap: CGFloat = 12
    /// The least the lines get of the window's height, and their share of the screen's.
    static let leastLines: CGFloat = 120
    static let share: CGFloat = 0.6
}

/// A view whose first line is at the top.
private final class TopDown: NSView {
    override var isFlipped: Bool { true }
}

/// A label that shows `text` as it is, on as many lines as it needs at `width`. A word longer than a line breaks
/// inside the word; nothing is cut and nothing ends in an ellipsis.
private func textLabel(_ text: String, _ font: NSFont, width: CGFloat) -> NSTextField {
    let field = NSTextField(wrappingLabelWithString: text)
    field.font = font
    field.isSelectable = false
    field.allowsEditingTextAttributes = false
    field.lineBreakMode = .byWordWrapping
    field.maximumNumberOfLines = 0
    field.cell?.truncatesLastVisibleLine = false
    let needed = field.cell?.cellSize(forBounds: NSRect(x: 0, y: 0, width: width, height: .greatestFiniteMagnitude))
    field.frame = NSRect(x: 0, y: 0, width: width, height: ceil(needed?.height ?? 0))
    return field
}

/// Puts `view` into `parent` at `x` and `y`, and gives back where the next one below it goes.
private func place(_ view: NSView, in parent: NSView, x: CGFloat, y: CGFloat, gap: CGFloat) -> CGFloat {
    view.setFrameOrigin(NSPoint(x: x, y: y))
    parent.addSubview(view)
    return y + view.frame.height + gap
}

private final class RequestWindow: NSObject, NSWindowDelegate {
    private let session: DialogSession
    private let window: NSWindow
    private let lines = NSScrollView()
    private let more: NSTextField

    init(_ show: DialogShow, _ session: DialogSession, screenHeight: CGFloat) {
        self.session = session
        let inner = Measure.width - 2 * Measure.margin
        let text = inner - Measure.scroller
        more = textLabel(Words.more, .systemFont(ofSize: 11), width: inner)
        window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: Measure.width, height: 200),
            styleMask: [.titled, .closable], backing: .buffered, defer: false)
        super.init()

        // Every line: its label, then its value, in the order they came.
        let document = TopDown(frame: .zero)
        var below: CGFloat = 0
        for line in show.lines {
            let name = textLabel(line.label, .systemFont(ofSize: 11, weight: .semibold), width: text)
            name.textColor = .secondaryLabelColor
            below = place(name, in: document, x: 0, y: below, gap: 1)
            let value = textLabel(line.value, .monospacedSystemFont(ofSize: 12, weight: .regular), width: text)
            below = place(value, in: document, x: 0, y: below, gap: 9)
        }
        document.setFrameSize(NSSize(width: text, height: below))

        let visible = min(below, max(Measure.leastLines, screenHeight * Measure.share))
        let scrolls = below > visible
        lines.frame = NSRect(x: 0, y: 0, width: inner, height: visible)
        lines.documentView = document
        lines.hasVerticalScroller = scrolls
        lines.hasHorizontalScroller = false
        lines.autohidesScrollers = false
        lines.scrollerStyle = .legacy
        lines.borderType = .noBorder
        lines.drawsBackground = false

        let content = TopDown(frame: .zero)
        var y = Measure.margin
        let title = textLabel(show.title, .boldSystemFont(ofSize: 15), width: inner)
        y = place(title, in: content, x: Measure.margin, y: y, gap: Measure.gap)
        y = place(lines, in: content, x: Measure.margin, y: y, gap: Measure.gap)
        if scrolls {
            more.textColor = .secondaryLabelColor
            y = place(more, in: content, x: Measure.margin, y: y, gap: Measure.gap)
        }

        let button = NSButton(title: Words.decline, target: self, action: #selector(decline(_:)))
        button.sizeToFit()
        let note = textLabel(
            Words.cannotApprove, .systemFont(ofSize: 11), width: inner - button.frame.width - Measure.gap)
        note.textColor = .secondaryLabelColor
        let row = max(note.frame.height, button.frame.height)
        note.setFrameOrigin(NSPoint(x: Measure.margin, y: y + (row - note.frame.height) / 2))
        button.setFrameOrigin(
            NSPoint(x: Measure.width - Measure.margin - button.frame.width, y: y + (row - button.frame.height) / 2))
        content.addSubview(note)
        content.addSubview(button)
        y += row + Measure.margin

        content.setFrameSize(NSSize(width: Measure.width, height: y))
        window.setContentSize(content.frame.size)
        window.contentView = content
        window.title = Words.name
        window.isReleasedWhenClosed = false
        window.level = .floating
        window.delegate = self

        lines.contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(
            self, selector: #selector(scrolled(_:)), name: NSView.boundsDidChangeNotification, object: lines.contentView)
    }

    /// Puts the window on the screen, above the other windows, without taking the keyboard from them.
    func show() {
        window.center()
        window.orderFrontRegardless()
        window.displayIfNeeded()
    }

    @objc private func decline(_ sender: Any?) {
        session.end(.declined)
    }

    /// The person closes the window: that is an answer.
    func windowShouldClose(_ sender: NSWindow) -> Bool {
        session.end(.closed(.window))
    }

    /// Says that there is more below for as long as the last line is not in view.
    @objc private func scrolled(_ notification: Notification) {
        guard let document = lines.documentView else { return }
        more.isHidden = lines.contentView.documentVisibleRect.maxY >= document.frame.height - 1
    }
}

func present(_ show: DialogShow, _ session: DialogSession) -> Never {
    let application = NSApplication.shared
    guard let screen = NSScreen.main ?? NSScreen.screens.first else {
        DialogLog.line("no screen to show a window on: nothing is shown")
        session.leave(2)
    }
    // No icon in the Dock and no menu: the window is all there is.
    _ = application.setActivationPolicy(.accessory)
    let window = RequestWindow(show, session, screenHeight: screen.visibleFrame.height)
    // The button and the window hold it weakly: it must outlive the run.
    withExtendedLifetime(window) {
        window.show()
        session.showing()
        application.run()
    }
    // Nothing here stops the application.
    session.leave(1)
}
