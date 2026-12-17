// The window: ../../../doc/dialog-protocol.md, section 5. It shows the title and every line as they were handed in,
// in their order, and has the button that declines and, beside it, the buttons the show named, each with the label
// pledge gave it. The window knows no meaning of a button: it says which place was pressed. Nothing here approves. The
// Makefile compiles this directory or scripted/, never both.

import AppKit

/// The window's own words, the same for every question.
private enum Words {
    static let name = "pledge"
    static let decline = "Decline"
    static let declineOnly = "The key holder approves at the Mac's own Touch ID prompt. The button here only declines."
    /// Where the show has buttons of its own: what they release is a step, never the yes.
    static let stepsBeside =
        "The key holder approves at the Mac's own Touch ID prompt. A button here is only a step before it, or declines."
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
    private let choices: Int

    init(_ show: DialogShow, _ session: DialogSession, screenHeight: CGFloat) {
        self.session = session
        choices = show.choices.count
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

        // What the window says about itself, then the buttons: the ones the show named, then the one that declines, at
        // the right edge. A row where they fit, one under the other where they do not: no label is cut.
        let note = textLabel(
            show.choices.isEmpty ? Words.declineOnly : Words.stepsBeside, .systemFont(ofSize: 11), width: inner)
        note.textColor = .secondaryLabelColor
        y = place(note, in: content, x: Measure.margin, y: y, gap: Measure.gap)
        var buttons: [NSButton] = []
        for (position, label) in show.choices.enumerated() {
            let button = NSButton(title: label, target: self, action: #selector(choose(_:)))
            button.tag = position
            buttons.append(button)
        }
        buttons.append(NSButton(title: Words.decline, target: self, action: #selector(decline(_:))))
        for button in buttons { button.sizeToFit() }
        let across = buttons.reduce(0) { $0 + $1.frame.width } + CGFloat(buttons.count - 1) * Measure.gap
        if across <= inner {
            var x = Measure.width - Measure.margin - across
            for button in buttons {
                button.setFrameOrigin(NSPoint(x: x, y: y))
                content.addSubview(button)
                x += button.frame.width + Measure.gap
            }
            y += buttons.map { $0.frame.height }.max() ?? 0
        } else {
            for button in buttons {
                button.setFrameOrigin(NSPoint(x: Measure.width - Measure.margin - button.frame.width, y: y))
                content.addSubview(button)
                y += button.frame.height + Measure.gap
            }
            y -= Measure.gap
        }
        y += Measure.margin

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

    /// One of the buttons the show named: which place, and nothing more.
    @objc private func choose(_ sender: Any?) {
        guard let button = sender as? NSButton, (0..<choices).contains(button.tag) else { return }
        session.end(.chose(UInt8(button.tag)))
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
