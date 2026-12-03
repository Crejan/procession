// The spike's listener, a launchd job: it sets the requirement on every connection and writes one line per event to
// standard error. On the verb prompt it asks for user presence, on keychain it makes, reads and deletes one item.

import Foundation
import LocalAuthentication
import Security
import XPC

let queue = DispatchQueue(label: "xpc-spike-listen")

/// Seconds after which a prompt nobody answered is closed.
let promptDeadline = 45

func failure(_ what: String, _ status: OSStatus) -> String {
    let text = SecCopyErrorMessageString(status, nil) as String? ?? "no text"
    return "failed at \(what): status \(status) \(text)"
}

/// An item of the login keychain whose access list names this program, as the holder's items are.
func keychainProbe() -> String {
    var program: SecTrustedApplication?
    var status = SecTrustedApplicationCreateFromPath(nil, &program)
    guard status == errSecSuccess, let program else { return failure("the trusted application", status) }
    var access: SecAccess?
    status = SecAccessCreate("xpc spike probe" as CFString, [program] as CFArray, &access)
    guard status == errSecSuccess, let access else { return failure("the access list", status) }
    let query: [String: Any] = [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: "xpc-spike",
        kSecAttrAccount as String: "probe",
        kSecUseDataProtectionKeychain as String: false,
    ]
    let secret = Data("not a secret".utf8)
    var item = query
    item[kSecAttrAccess as String] = access
    item[kSecAttrLabel as String] = "xpc spike probe"
    item[kSecValueData as String] = secret
    status = SecItemAdd(item as CFDictionary, nil)
    guard status == errSecSuccess else { return failure("add", status) }
    var wanted = query
    wanted[kSecReturnData as String] = true
    wanted[kSecMatchLimit as String] = kSecMatchLimitOne
    var found: CFTypeRef?
    let read = SecItemCopyMatching(wanted as CFDictionary, &found)
    let deleted = SecItemDelete(query as CFDictionary)
    guard deleted == errSecSuccess else { return failure("delete (read gave \(read))", deleted) }
    guard read == errSecSuccess else { return failure("read (the item is deleted)", read) }
    guard (found as? Data) == secret else { return "failed: other bytes were read back (the item is deleted)" }
    return "read back, deleted"
}

/// One accepted connection. Everything of it runs on `queue`.
final class Peer: @unchecked Sendable {
    private let connection: xpc_connection_t
    private var passed = false
    private var refused = false
    private var context: LAContext?

    init(_ connection: xpc_connection_t) { self.connection = connection }

    func take(_ event: xpc_object_t) {
        if spike_is_message(event) {
            passed = true
            say("passed")
            serve(field(event, "verb"))
        } else if event === spike_requirement_error() {
            refused = true
            say("refused: requirement")
            xpc_connection_cancel(connection)
        } else if event === spike_invalid_error() {
            context?.invalidate()
            if !passed && !refused { say("ended before a message") }
        } else {
            say("connection error: \(errorText(event))")
        }
    }

    private func serve(_ verb: String) {
        switch verb {
        case "hello": answer("hello")
        case "keychain": answer(keychainProbe())
        case "prompt": ask()
        default: answer("failed: an unknown verb")
        }
    }

    private func answer(_ text: String) {
        if text != "hello" { say("answered: \(text)") }
        xpc_connection_send_message(connection, message("answer", text))
    }

    private func ask() {
        let context = LAContext()
        self.context = context
        context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: "xpc spike: a prompt from a launch agent") {
            yes, error in
            let text: String
            if yes {
                text = "done"
            } else if let error = error as NSError? {
                text = "failed: \(error.domain) \(error.code) \(error.localizedDescription)"
            } else {
                text = "failed: neither a yes nor an error"
            }
            queue.async { self.answer(text) }
        }
        queue.asyncAfter(deadline: .now() + .seconds(promptDeadline)) { self.context?.invalidate() }
    }
}

func serveConnection(_ connection: xpc_connection_t) {
    let peer = Peer(connection)
    xpc_connection_set_target_queue(connection, queue)
    let status = xpc_connection_set_peer_code_signing_requirement(connection, senderRequirement)
    if status == 0 {
        xpc_connection_set_event_handler(connection) { peer.take($0) }
        xpc_connection_resume(connection)
    } else {
        say("the requirement is not taken: \(status)")
        xpc_connection_set_event_handler(connection) { _ in }
        xpc_connection_resume(connection)
        xpc_connection_cancel(connection)
    }
}

guard CommandLine.arguments.count == 2 else {
    say("takes one argument, the Mach service name; launchd starts it")
    exit(2)
}
let name = CommandLine.arguments[1]
// As the holder does: the keychain never shows a dialog for it.
let silenced = SecKeychainSetUserInteractionAllowed(false)
if silenced != errSecSuccess { say(failure("turning the keychain's dialogs off", silenced)) }
let listener = xpc_connection_create_mach_service(name, queue, UInt64(XPC_CONNECTION_MACH_SERVICE_LISTENER))
xpc_connection_set_event_handler(listener) { event in
    guard spike_is_connection(event) else {
        say("listener error: \(errorText(event))")
        exit(1)
    }
    serveConnection(event)
}
say("started as \(name)")
xpc_connection_resume(listener)
dispatchMain()
