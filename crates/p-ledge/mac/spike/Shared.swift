// The spike of the key holder over XPC (../../adr/mac-holder-binds-each-request-to-pledge.md, "What only a Mac can
// show first"): what its listener and its sender share. The piece that builds the holder under XPC removes spike/.

import Foundation
import XPC

/// The Mach service the listener's job registers and the sender connects to.
let spikeService = "\(spikeIdentifier).listener"

/// What the listener requires of a sender: the draft's requirement of the holder on pledge.
let senderRequirement =
    Caller.requirement(team: spikeTeam, identifier: spikeIdentifier)
    + Caller.letsCodeIn.map { " and !(entitlement[\"\($0)\"] exists)" }.joined()

/// What the sender requires of the listener: the draft's requirement of pledge on the holder.
let listenerRequirement = Caller.requirement(team: spikeTeam, identifier: spikeService)

func say(_ text: String) {
    FileHandle.standardError.write(Data("\(text)\n".utf8))
}

func field(_ message: xpc_object_t, _ key: String) -> String {
    xpc_dictionary_get_string(message, key).map { String(cString: $0) } ?? "(no \(key))"
}

func message(_ key: String, _ value: String) -> xpc_object_t {
    let message = xpc_dictionary_create_empty()
    xpc_dictionary_set_string(message, key, value)
    return message
}

func errorText(_ error: xpc_object_t) -> String {
    spike_error_text(error).map { String(cString: $0) } ?? "an event without a description"
}
