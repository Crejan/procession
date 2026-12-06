import Foundation

/// Lines of diagnosis, on standard error and in the second place the program set. Never a key, a handle, a signature
/// or the words of a prompt.
enum Log {
    /// Set once, at the start, before anything else writes: the unified log of the real program.
    static var unified: (String) -> Void = { _ in }

    static func line(_ text: String) {
        FileHandle.standardError.write(Data("pledge-key-holder: \(text)\n".utf8))
        unified(text)
    }
}
