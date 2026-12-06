// XPC's side of Service.swift: the Mach service of one holder.

import Foundation
import XPC

private final class XpcPeer: Peer {
    private let connection: xpc_connection_t

    init(_ connection: xpc_connection_t) { self.connection = connection }

    var user: uid_t { xpc_connection_get_euid(connection) }

    func send(_ frame: Data) { xpc_connection_send_message(connection, XpcFrame.message(frame)) }

    func cancel() { xpc_connection_cancel(connection) }
}

enum XpcService {
    /// Registers the Mach service `name` and serves it until its last served connection ends. Every connection gets
    /// `requirement` before anything of it is delivered.
    static func serve(_ name: String, requirement: String, holder: Answering) -> Never {
        // Every event of every connection comes on this queue, one after the other.
        let queue = DispatchQueue(label: "pledge-key-holder")
        let service = Service(holder, user: geteuid()) { exit(0) }
        let listener = xpc_connection_create_mach_service(name, queue, UInt64(XPC_CONNECTION_MACH_SERVICE_LISTENER))
        xpc_connection_set_event_handler(listener) { event in
            guard holder_is_connection(event) else {
                Log.line("cannot serve \(name): \(XpcFrame.errorText(event))")
                exit(2)
            }
            accept(event, requiring: requirement, service, queue)
        }
        xpc_connection_resume(listener)
        dispatchMain()
    }

    private static func accept(
        _ connection: xpc_connection_t, requiring requirement: String, _ service: Service, _ queue: DispatchQueue
    ) {
        xpc_connection_set_target_queue(connection, queue)
        let status = xpc_connection_set_peer_code_signing_requirement(connection, requirement)
        guard status == 0 else {
            // A connection XPC would not check gets no handler that reads it.
            Log.line("a connection is cancelled: XPC does not take the requirement on it: \(status)")
            xpc_connection_set_event_handler(connection) { _ in }
            xpc_connection_resume(connection)
            xpc_connection_cancel(connection)
            return
        }
        let seat = service.seat(XpcPeer(connection))
        xpc_connection_set_event_handler(connection) { event in
            if holder_is_message(event) {
                service.delivered(XpcFrame.frame(event), on: seat)
            } else if event === holder_requirement_error() {
                service.refused(seat)
            } else {
                service.ended(seat)
            }
        }
        xpc_connection_resume(connection)
    }
}
