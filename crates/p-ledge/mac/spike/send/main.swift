// The spike's sender: it does to the listener what pledge-key-holder-drive will do to the holder, and requires the
// listener's signature. On direct it speaks to no listener and tries the listener's item itself; on build it says
// which of the three builds it is. Every form of it ends by itself.

import Foundation
import Security
import XPC

/// The verbs the listener answers.
let verbs = [
    "hello", "prompt", "keychain", "old-add", "dp-add", "dp-read", "dp-update", "dp-delete", "move", "moved-check",
    "enclave", "cleanup",
]

#if SPIKE_UNNOTARIZED
let buildName = "the unnotarized build"
#elseif SPIKE_OFFLINE
let buildName = "the offline build"
#else
let buildName = "the first build"
#endif

let usage = """
    usage: xpc-spike-send [--notarized] VERB            VERB: hello, prompt, keychain, old-add, dp-add,
                                                              dp-read, dp-update, dp-delete, move, moved-check,
                                                              enclave or cleanup; with --notarized, to the
                                                              listener's job that requires notarized
           xpc-spike-send build                         sends nothing: prints which build it is
           xpc-spike-send --exec-after-send TOOL VERB   sends VERB, then becomes `TOOL wait 10` by exec
           xpc-spike-send wait SECONDS                  sends nothing
           xpc-spike-send direct                        speaks to no listener: tries the item xpc-spike-dp itself
    """

func fail(_ text: String) -> Never {
    say(text)
    exit(2)
}

func tried(_ what: String, _ status: OSStatus) {
    say("\(what): \(status == errSecSuccess ? "done" : statusText(status))")
}

func triedToRead(_ what: String, group: String?) {
    let (status, bytes) = readBytes(protectedItem(Item.protected, group: group))
    if status == errSecSuccess {
        say("\(what): read: \(text(bytes))")
    } else {
        tried(what, status)
    }
}

/// What another program could do with the listener's item of the data protection keychain, tried in this process.
func direct() {
    let stranger = Data("stranger".utf8)
    let inGroup = protectedItem(Item.protected, group: spikeGroup)
    triedToRead("read without the group", group: nil)
    triedToRead("read with the group", group: spikeGroup)
    tried("update with the group", updateBytes(inGroup, stranger))
    tried("delete without the group", SecItemDelete(protectedItem(Item.protected, group: nil) as CFDictionary))
    tried("delete with the group", SecItemDelete(inGroup as CFDictionary))
    tried("add with the group", addProtected(Item.protected, stranger))
}

var arguments = Array(CommandLine.arguments.dropFirst())
func next(_ what: String) -> String {
    guard !arguments.isEmpty else { fail("\(what) is missing\n\(usage)") }
    return arguments.removeFirst()
}

var tool: String?
var service = spikeService
var verb = next("VERB")
if verb == "--notarized" {
    service = spikeNotarizedService
    verb = next("VERB")
    guard verbs.contains(verb) else { fail(usage) }
}
if verb == "build" {
    guard arguments.isEmpty else { fail(usage) }
    say(buildName)
    exit(0)
}
if verb == "wait" {
    guard let seconds = UInt32(next("SECONDS")), seconds <= 600, arguments.isEmpty else { fail(usage) }
    say("waiting \(seconds) s, sending nothing")
    sleep(seconds)
    exit(0)
}
if verb == "direct" {
    guard arguments.isEmpty else { fail(usage) }
    direct()
    exit(0)
}
if verb == "--exec-after-send" {
    let path = next("TOOL")
    guard access(path, X_OK) == 0 else { fail("\(path) cannot be run: errno \(errno)") }
    tool = path
    verb = next("VERB")
}
guard verbs.contains(verb), arguments.isEmpty else { fail(usage) }

let queue = DispatchQueue(label: "xpc-spike-send")
let connection = xpc_connection_create_mach_service(service, queue, 0)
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
let limit = ["prompt", "enclave"].contains(verb) ? 60 : 15
queue.asyncAfter(deadline: .now() + .seconds(limit)) { fail("no answer within \(limit) s") }
dispatchMain()
