import Foundation

// Instruments for the look at preserve's window on a Mac (crates/p-ledge/mac/hand-test/preserve-look-run.sh). They exist
// to tell the causes of a blank window apart in one session, and the fix that follows the session removes them again.
// Without the build flag PRESERVE_WINDOW_VARIANTS (the release build has none) nothing here reads the environment and
// every variant is `plain`, the window as it ships.

enum WindowVariant: String {
    /// The window as it ships.
    case plain
    /// The side bar's selection is the window's own state, as in pledge's window, and not a binding computed over the
    /// model's pane and the setup's password. What the first connection chooses is copied into it.
    case plainSelection = "plain-selection"
    /// What the connection says reaches the model one second later: after the window's first layout, not during it.
    case lateFirstState = "late-first-state"
    /// The setup pane reads pledge half a second after it appeared, and the one-second timer and the
    /// did-become-active subscription publish nothing.
    case quiet

    static let current: WindowVariant = {
        #if PRESERVE_WINDOW_VARIANTS
        let name = ProcessInfo.processInfo.environment["PRESERVE_APP_VARIANT"] ?? ""
        let variant = WindowVariant(rawValue: name) ?? .plain
        FileHandle.standardError.write(Data("preserve-app: window variant \(variant.rawValue)\n".utf8))
        return variant
        #else
        return .plain
        #endif
    }()
}
