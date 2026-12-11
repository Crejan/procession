import Foundation

/// A listening Unix socket at a path of its own, and connections to it.
private final class Listening {
    let listener = socket(AF_UNIX, SOCK_STREAM, 0)
    private let path = "/tmp/pledge-tests.\(getpid()).\(UInt32.random(in: 0...UInt32.max))"

    init() {
        expect(withAddress { bind(listener, $0, $1) } == 0 && listen(listener, 2) == 0, "listening: errno \(errno)")
    }

    deinit { unlink(path) }

    private func withAddress<T>(_ body: (UnsafePointer<sockaddr>, socklen_t) -> T) -> T {
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        withUnsafeMutableBytes(of: &address.sun_path) { $0.copyBytes(from: path.utf8) }
        let length = socklen_t(MemoryLayout<sockaddr_un>.size)
        return withUnsafePointer(to: &address) { $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { body($0, length) } }
    }

    /// A new connection; nil if none can be made.
    func connection() -> Int32? {
        let descriptor = socket(AF_UNIX, SOCK_STREAM, 0)
        if withAddress({ connect(descriptor, $0, $1) }) == 0 { return descriptor }
        close(descriptor)
        return nil
    }
}

/// The bytes that come, up to `count`; empty at the end or a reset; nil if the hang guard's time passes first.
private func read(_ descriptor: Int32, _ count: Int) -> Data? {
    var ready = pollfd(fd: descriptor, events: Int16(POLLIN), revents: 0)
    guard poll(&ready, 1, Int32(hangGuard * 1000)) == 1 else { return nil }
    var bytes = [UInt8](repeating: 0, count: count)
    let n = Darwin.read(descriptor, &bytes, count)
    return Data(bytes.prefix(max(n, 0)))
}

private func send(_ descriptor: Int32, _ request: Request) {
    let frame = HolderProtocol.frame(request.message)
    let written = frame.withUnsafeBytes { Darwin.write(descriptor, $0.baseAddress!, $0.count) }
    expectEqual(written, frame.count, "written")
}

private final class Outcome: @unchecked Sendable {
    var status: Int32?
}

/// The socket entry of the fake, which the holder in a test of pledge is reached by.
func entryTests() {
    Harness.test("one_connection_is_accepted_and_never_a_second") {
        let socket = Listening()
        guard let peer = socket.connection(), let waiting = socket.connection() else { return expect(false, "no connection") }
        defer {
            close(peer)
            close(waiting)
        }
        guard let accepted = Entry.accept(socket.listener) else { return expect(false, "not accepted") }
        defer { close(accepted) }
        expect(socket.connection() == nil, "a connection was still taken")
        expectEqual(read(waiting, 16), Data(), "one that waited is ended")
    }

    Harness.test("what_is_no_listening_unix_socket_is_not_accepted_on") {
        var ends: [Int32] = [0, 0]
        expectEqual(socketpair(AF_UNIX, SOCK_STREAM, 0, &ends), 0)
        var pipeEnds: [Int32] = [0, 0]
        expectEqual(pipe(&pipeEnds), 0)
        for descriptor in [ends[0], pipeEnds[0]] {
            expect(Entry.accept(descriptor) == nil, "accepted on \(descriptor)")
        }
        for descriptor in ends + pipeEnds { close(descriptor) }
    }

    Harness.test("a_pledge_that_goes_with_a_reply_unread_is_the_end_not_a_broken_frame") {
        var ends: [Int32] = [0, 0]
        expectEqual(socketpair(AF_UNIX, SOCK_STREAM, 0, &ends), 0)
        let ended = DispatchSemaphore(value: 0)
        let outcome = Outcome()
        let server = Server(Stub(), input: ends[0], output: ends[0])
        Thread {
            outcome.status = server.serve()
            ended.signal()
        }.start()
        send(ends[1], .version(1))
        var ready = pollfd(fd: ends[1], events: Int16(POLLIN), revents: 0)
        expectEqual(poll(&ready, 1, Int32(hangGuard * 1000)), 1, "a reply")
        close(ends[1])
        expectSignal(ended, "the holder ends")
        expectEqual(outcome.status, 0)
        close(ends[0])
    }
}
