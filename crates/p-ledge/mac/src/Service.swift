// The holder as a service (ADR mac-holder-binds-each-request-to-pledge, "The holder as a launchd service"): what
// happens to each of its connections. real/XpcService.swift hands XPC's events in, one after the other on one queue;
// XPC has checked every message against the requirement on pledge before it hands it in.

import Foundation

/// What the program is started as: the one argument of its launch agent.
enum Role: String {
    case asking
    case automatic

    /// The role in a command line, the program's path first; nil for any other line.
    init?(arguments: [String]) {
        guard arguments.count == 2 else { return nil }
        self.init(rawValue: arguments[1])
    }

    /// The Mach service of the holder signed under `identifier` that is started in this role.
    func service(_ identifier: String) -> String { "\(identifier).\(rawValue)" }
}

/// The other end of one connection.
protocol Peer: AnyObject {
    /// The effective user of the process at the other end.
    var user: uid_t { get }
    /// Sends one message that holds `frame`.
    func send(_ frame: Data)
    /// Ends the connection.
    func cancel()
}

/// One connection of the service. Touched on the service's one queue only.
final class Seat: @unchecked Sendable {
    fileprivate let peer: Peer
    fileprivate let line: Line
    /// A message of it was delivered and it runs as the holder's user: the holder serves it.
    fileprivate var served = false
    fileprivate var over = false

    fileprivate init(_ peer: Peer) {
        self.peer = peer
        line = Line { frame in
            peer.send(frame)
            return true
        }
    }
}

/// Called on one queue only.
final class Service: @unchecked Sendable {
    private let desk: Desk
    private let user: uid_t
    private let finished: () -> Void
    /// The connections served that have not ended.
    private var serving = 0

    /// `user` is the holder's own. `finished` is called when the last connection served has ended.
    init(_ holder: Answering, user: uid_t, finished: @escaping () -> Void) {
        desk = Desk(holder)
        self.user = user
        self.finished = finished
    }

    func seat(_ peer: Peer) -> Seat { Seat(peer) }

    /// XPC delivered a message on `seat`: its sender satisfies the requirement. `frame` is nil where the message has
    /// not the one form there is.
    func delivered(_ frame: Data?, on seat: Seat) {
        guard !seat.over else { return }
        // A second check beside XPC's. A uid does not change by exec.
        guard seat.peer.user == user else { return refuse(seat, "it runs as another user") }
        if !seat.served {
            seat.served = true
            serving += 1
            Log.line("serving a caller that passed as pledge")
        }
        guard let message = frame.flatMap(HolderProtocol.message(frame:)), desk.take(message, seat.line) else {
            Log.line("a connection is cancelled: it sent what the protocol does not take")
            return end(seat)
        }
    }

    /// XPC delivered nothing: what was sent on `seat` does not satisfy the requirement.
    func refused(_ seat: Seat) {
        guard !seat.over else { return }
        refuse(seat, "it does not satisfy pledge's requirement")
    }

    /// The connection of `seat` is invalid or interrupted.
    func ended(_ seat: Seat) {
        guard !seat.over else { return }
        if !seat.served { Log.line("a connection ended before its first message") }
        end(seat)
    }

    private func refuse(_ seat: Seat, _ why: String) {
        Log.line("the caller is not allowed: \(why)")
        end(seat)
    }

    /// Closes what is pending on `seat` and cancels it. A connection that was never served does not end the holder.
    private func end(_ seat: Seat) {
        seat.over = true
        desk.end(seat.line)
        seat.peer.cancel()
        guard seat.served else { return }
        serving -= 1
        if serving == 0 { finished() }
    }
}
