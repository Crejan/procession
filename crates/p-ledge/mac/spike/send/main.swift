// The spike's sender: it does to the listener what pledge-key-holder-drive will do to the holder, and requires the
// listener's signature. Every form of it ends by itself.

import Foundation
import XPC

let usage = """
    usage: xpc-spike-send VERB                          VERB: hello, prompt or keychain
           xpc-spike-send --exec-after-send TOOL VERB   sends VERB, then becomes `TOOL wait 10` by exec
           xpc-spike-send wait SECONDS                  sends nothing
    """

func fail(_ text: String) -> Never {
    say(text)
    exit(2)
}

var arguments = Array(CommandLine.arguments.dropFirst())
func next(_ what: String) -> String {
    guard !arguments.isEmpty else { fail("\(what) is missing\n\(usage)") }
    return arguments.removeFirst()
}

var tool: String?
var verb = next("VERB")
if verb == "wait" {
    guard let seconds = UInt32(next("SECONDS")), seconds <= 600, arguments.isEmpty else { fail(usage) }
    say("waiting \(seconds) s, sending nothing")
    sleep(seconds)
    exit(0)
}
if verb == "--exec-after-send" {
    let path = next("TOOL")
    guard access(path, X_OK) == 0 else { fail("\(path) cannot be run: errno \(errno)") }
    tool = path
    verb = next("VERB")
}
guard ["hello", "prompt", "keychain"].contains(verb), arguments.isEmpty else { fail(usage) }

let queue = DispatchQueue(label: "xpc-spike-send")
let connection = xpc_connection_create_mach_service(spikeService, queue, 0)
let status = xpc_connection_set_peer_code_signing_requirement(connection, listenerRequirement)
guard status == 0 else { fail("the requirement is not taken: \(status)") }
// The first event ends the program. The second line names XPC's error as it came.
xpc_connection_set_event_handler(connection) { event in
    if spike_is_message(event) {
        say("answered: \(field(event, "answer"))")
        exit(0)
    }
    let text = errorText(event)
    if event === spike_requirement_error() {
        fail("the listener does not satisfy its requirement\n  XPC_ERROR_PEER_CODE_SIGNING_REQUIREMENT: \(text)")
    }
    if event === spike_interrupted_error() {
        fail("the listener closed the connection\n  XPC_ERROR_CONNECTION_INTERRUPTED: \(text)")
    }
    if event === spike_invalid_error() {
        fail("the service is not there\n  XPC_ERROR_CONNECTION_INVALID: \(text)")
    }
    fail("another XPC error: \(text)")
}
xpc_connection_resume(connection)
xpc_connection_send_message(connection, message("verb", verb))

if let tool {
    let sent = DispatchSemaphore(value: 0)
    xpc_connection_send_barrier(connection) { sent.signal() }
    guard sent.wait(timeout: .now() + .seconds(10)) == .success else {
        fail("the message was not handed to the kernel within 10 s")
    }
    say("sent as the unsigned tool; becoming the signed one by exec")
    var argv: [UnsafeMutablePointer<CChar>?] = [tool, "wait", "10"].map { strdup($0) }
    argv.append(nil)
    execv(tool, &argv)
    fail("\(tool) cannot be run: errno \(errno)")
}

// Longer than the listener leaves a prompt open.
let limit = verb == "prompt" ? 60 : 15
queue.asyncAfter(deadline: .now() + .seconds(limit)) { fail("no answer within \(limit) s") }
dispatchMain()
