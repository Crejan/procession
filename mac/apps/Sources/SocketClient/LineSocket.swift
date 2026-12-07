import Foundation
#if canImport(Darwin)
import Darwin
#else
import Glibc
#endif

/// Why the transport gave nothing.
public enum SocketFailure: Error, Equatable, Sendable {
    /// No socket at the path, or nothing accepts on it.
    case nothingListens
    /// The path does not fit a socket address.
    case pathTooLong
    /// The other end closed or reset the connection.
    case closed
    /// A line longer than the limit.
    case lineTooLong
    case timedOut
    /// Any other error of the system, by its number.
    case system(Int32)
}

/// One connection to a daemon's Unix socket, in lines. One thread reads it; `cut` may come from another.
public final class LineSocket: @unchecked Sendable {
    private let descriptor: Int32
    private var buffer = Data()

    private init(descriptor: Int32) { self.descriptor = descriptor }

    deinit { _ = close(descriptor) }

    public static func connecting(to path: String) throws -> LineSocket {
        var address = sockaddr_un()
        let bytes = Array(path.utf8)
        let room = MemoryLayout.size(ofValue: address.sun_path)
        guard bytes.count < room else { throw SocketFailure.pathTooLong }
        address.sun_family = sa_family_t(AF_UNIX)
        withUnsafeMutableBytes(of: &address.sun_path) { target in
            target.copyBytes(from: bytes)
        }
        #if canImport(Darwin)
        address.sun_len = UInt8(MemoryLayout<sockaddr_un>.size)
        let kind = SOCK_STREAM
        #else
        let kind = Int32(SOCK_STREAM.rawValue)
        #endif
        let descriptor = socket(AF_UNIX, kind, 0)
        guard descriptor >= 0 else { throw SocketFailure.system(errno) }
        let socketOfThis = LineSocket(descriptor: descriptor)
        _ = fcntl(descriptor, F_SETFD, FD_CLOEXEC)
        #if canImport(Darwin)
        // A write to a daemon that has gone is an error, never a signal that ends the app.
        var one: Int32 = 1
        _ = setsockopt(descriptor, SOL_SOCKET, SO_NOSIGPIPE, &one, socklen_t(MemoryLayout<Int32>.size))
        #endif
        let result = withUnsafePointer(to: &address) { pointer in
            pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) { generic in
                connect(descriptor, generic, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        guard result == 0 else {
            let error = errno
            if error == ENOENT || error == ECONNREFUSED { throw SocketFailure.nothingListens }
            throw SocketFailure.system(error)
        }
        return socketOfThis
    }

    /// Writes `line` and the line break.
    public func writeLine(_ line: Data, within seconds: TimeInterval) throws {
        var bytes = line
        bytes.append(0x0A)
        let deadline = Date(timeIntervalSinceNow: seconds)
        var written = 0
        while written < bytes.count {
            try wait(for: Int16(POLLOUT), until: deadline)
            let count = bytes.withUnsafeBytes { raw -> Int in
                let start = raw.baseAddress!.advanced(by: written)
                #if canImport(Darwin)
                return Int(send(descriptor, start, raw.count - written, 0))
                #else
                return Int(send(descriptor, start, raw.count - written, Int32(MSG_NOSIGNAL)))
                #endif
            }
            if count > 0 {
                written += count
            } else if errno == EPIPE || errno == ECONNRESET {
                throw SocketFailure.closed
            } else if errno != EINTR && errno != EAGAIN {
                throw SocketFailure.system(errno)
            }
        }
    }

    /// The next line without its break, at most `limit` bytes. With no `seconds` it waits as long as it takes.
    /// `nil` where the connection ended between two lines.
    public func readLine(limit: Int, within seconds: TimeInterval?) throws -> Data? {
        let deadline = seconds.map { Date(timeIntervalSinceNow: $0) }
        var searched = 0
        while true {
            if let end = buffer.dropFirst(searched).firstIndex(of: 0x0A) {
                let line = Data(buffer[buffer.startIndex..<end])
                buffer = Data(buffer[buffer.index(after: end)...])
                guard line.count <= limit else { throw SocketFailure.lineTooLong }
                return line
            }
            searched = buffer.count
            guard buffer.count <= limit else { throw SocketFailure.lineTooLong }
            try wait(for: Int16(POLLIN), until: deadline)
            var chunk = [UInt8](repeating: 0, count: 16 * 1024)
            let count = chunk.withUnsafeMutableBytes { raw in
                Int(recv(descriptor, raw.baseAddress, raw.count, 0))
            }
            if count > 0 {
                buffer.append(contentsOf: chunk[0..<count])
            } else if count == 0 {
                if buffer.isEmpty { return nil }
                throw SocketFailure.closed
            } else if errno == ECONNRESET {
                throw SocketFailure.closed
            } else if errno != EINTR && errno != EAGAIN {
                throw SocketFailure.system(errno)
            }
        }
    }

    /// Whether a line or more bytes are there to be read without waiting.
    public var hasMore: Bool {
        if buffer.contains(0x0A) { return true }
        var one = pollfd(fd: descriptor, events: Int16(POLLIN), revents: 0)
        return poll(&one, 1, 0) > 0
    }

    /// Ends the connection both ways; a thread that waits in `readLine` returns.
    public func cut() { _ = shutdown(descriptor, Int32(SHUT_RDWR)) }

    private func wait(for events: Int16, until deadline: Date?) throws {
        while true {
            var milliseconds: Int32 = -1
            if let deadline {
                let left = deadline.timeIntervalSinceNow
                guard left > 0 else { throw SocketFailure.timedOut }
                milliseconds = Int32(min(left * 1000, 3_600_000).rounded(.up))
            }
            var one = pollfd(fd: descriptor, events: events, revents: 0)
            let result = poll(&one, 1, milliseconds)
            if result > 0 { return }
            if result == 0 { throw SocketFailure.timedOut }
            if errno != EINTR { throw SocketFailure.system(errno) }
        }
    }
}
