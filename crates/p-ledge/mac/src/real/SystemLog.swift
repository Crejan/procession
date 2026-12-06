import os

/// The unified log, under the holder identifier as its subsystem.
enum SystemLog {
    /// The words are public: no line holds a key, a handle or a signature.
    static func writer(_ subsystem: String) -> (String) -> Void {
        let log = Logger(subsystem: subsystem, category: "holder")
        return { line in log.notice("\(line, privacy: .public)") }
    }
}
