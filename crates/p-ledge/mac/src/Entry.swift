// The one connection the holder serves: ../../doc/holder-protocol.md, section 2.

import Foundation

enum Entry {
    /// Accepts one connection on `listener`, a listening Unix socket, and puts it in the listener's place, so that no
    /// second connection is ever accepted. Returns it if `caller` lets its peer pass. Otherwise nil, the reason on
    /// standard error: a connection that does not pass is closed without a byte.
    static func accept(_ listener: Int32, _ caller: CallerCheck) -> Int32? {
        guard isUnixSocket(listener) else {
            Log.line("standard input is no listening Unix socket")
            return nil
        }
        var connection: Int32
        repeat { connection = Darwin.accept(listener, nil, nil) } while connection < 0 && errno == EINTR
        guard connection >= 0 else {
            Log.line("standard input is no listening Unix socket: accept: errno \(errno)")
            return nil
        }
        // The listener is closed by this, and its number stays taken.
        let placed = dup2(connection, listener)
        close(connection)
        guard placed == listener else {
            Log.line("cannot start: the listening socket does not close")
            return nil
        }
        if let why = caller.refusal(listener) {
            Log.line("the caller is not allowed: \(why)")
            close(listener)
            return nil
        }
        return listener
    }

    private static func isUnixSocket(_ descriptor: Int32) -> Bool {
        var address = sockaddr_storage()
        var length = socklen_t(MemoryLayout<sockaddr_storage>.size)
        let named = withUnsafeMutablePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { getsockname(descriptor, $0, &length) }
        }
        return named == 0 && address.ss_family == sa_family_t(AF_UNIX)
    }
}
