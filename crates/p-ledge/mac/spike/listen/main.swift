// The spike's listener, a launchd job: it sets the requirement on every connection, with the second argument
// notarized that term as well, and writes one line per event to standard error. Each verb is answered with one line: prompt asks for user presence, keychain makes, reads and
// deletes one item of the login keychain, the others are the experiment on the data protection keychain.

import CryptoKit
import Foundation
import LocalAuthentication
import Security
import XPC

let queue = DispatchQueue(label: "xpc-spike-listen")

/// Seconds after which a prompt nobody answered is closed.
let promptDeadline = 45

let enclaveReason = "xpc spike: a key whose handle is in the data protection keychain"

/// A check of the spike's own that failed: the system gave no status for it.
func unmet(_ what: String, _ found: String) -> String {
    "failed at \(what): status 0 \(found)"
}

/// What CryptoKit or Security threw or gave back, which is no keychain status.
func thrown(_ what: String, _ error: Error) -> String {
    let error = error as NSError
    return "failed at \(what): status \(error.code) \(error.domain) \(error.localizedDescription)"
}

func outcome(_ what: String, _ status: OSStatus, _ done: String) -> String {
    status == errSecSuccess ? done : failure(what, status)
}

/// Adds an item of the login keychain whose access list names this program, as the holder's items are; nil if added.
func addNamingThisProgram(_ service: String, label: String, _ bytes: Data) -> String? {
    var program: SecTrustedApplication?
    var status = SecTrustedApplicationCreateFromPath(nil, &program)
    guard status == errSecSuccess, let program else { return failure("the trusted application", status) }
    var access: SecAccess?
    status = SecAccessCreate(label as CFString, [program] as CFArray, &access)
    guard status == errSecSuccess, let access else { return failure("the access list", status) }
    var item = query(service, dataProtection: false)
    item[kSecAttrAccess as String] = access
    item[kSecAttrLabel as String] = label
    item[kSecValueData as String] = bytes
    status = SecItemAdd(item as CFDictionary, nil)
    return status == errSecSuccess ? nil : failure("add", status)
}

func keychainProbe() -> String {
    let secret = Data("not a secret".utf8)
    if let failed = addNamingThisProgram(Item.probe, label: "xpc spike probe", secret) { return failed }
    let item = query(Item.probe, dataProtection: false)
    let (read, found) = readBytes(item)
    let deleted = SecItemDelete(item as CFDictionary)
    guard deleted == errSecSuccess else { return failure("delete (read gave \(read))", deleted) }
    guard read == errSecSuccess else { return failure("read (the item is deleted)", read) }
    guard found == secret else { return "failed: other bytes were read back (the item is deleted)" }
    return "read back, deleted"
}

/// The item the move starts from, as the bare holder makes its items.
func oldAdd() -> String {
    addNamingThisProgram(Item.old, label: "xpc spike move", Data("moved secret".utf8)) ?? "old item added"
}

func dataProtectionAdd() -> String {
    outcome("add", addProtected(Item.protected, Data("first".utf8)), "added")
}

func dataProtectionRead() -> String {
    let (status, bytes) = readBytes(protectedItem(Item.protected, group: spikeGroup))
    return outcome("read", status, "read: \(text(bytes))")
}

func dataProtectionUpdate() -> String {
    let status = updateBytes(protectedItem(Item.protected, group: spikeGroup), Data("second".utf8))
    return outcome("update", status, "updated")
}

func dataProtectionDelete() -> String {
    outcome("delete", SecItemDelete(protectedItem(Item.protected, group: spikeGroup) as CFDictionary), "deleted")
}

/// What the holder is to do at its first start: the item of the login keychain into the group, unasked.
func move() -> String {
    let silenced = SecKeychainSetUserInteractionAllowed(false)
    guard silenced == errSecSuccess else { return failure("turning the keychain's dialogs off", silenced) }
    let old = query(Item.old, dataProtection: false)
    let (read, bytes) = readBytes(old)
    guard read == errSecSuccess else { return failure("reading the old item", read) }
    let added = addProtected(Item.moved, bytes)
    guard added == errSecSuccess else { return failure("adding the new item", added) }
    let (back, new) = readBytes(protectedItem(Item.moved, group: spikeGroup))
    guard back == errSecSuccess else { return failure("reading the new item back", back) }
    guard new == bytes else { return unmet("comparing", "the new item has other bytes") }
    return outcome(
        "deleting the old item", SecItemDelete(old as CFDictionary),
        "moved: the old item read unasked, the new one read back, the old one deleted")
}

func movedCheck() -> String {
    let moved = protectedItem(Item.moved, group: spikeGroup)
    let (read, _) = readBytes(moved)
    guard read == errSecSuccess else { return failure("reading the moved item", read) }
    var one = query(Item.old, dataProtection: false)
    one[kSecMatchLimit as String] = kSecMatchLimitOne
    let old = SecItemCopyMatching(one as CFDictionary, nil)
    if old == errSecSuccess { return unmet("looking for the old item", "it is still there") }
    guard old == errSecItemNotFound else { return failure("looking for the old item", old) }
    return outcome(
        "deleting the moved item", SecItemDelete(moved as CFDictionary),
        "the moved item reads back; the old one is gone; the moved one deleted")
}

/// Reads the handle back from the group and signs with it; nil if the signature verifies with `publicKey`.
func signWithKeptHandle(_ publicKey: P256.Signing.PublicKey, _ context: LAContext) -> String? {
    let (read, handle) = readBytes(protectedItem(Item.enclave, group: spikeGroup))
    guard read == errSecSuccess else { return failure("reading the handle back", read) }
    let data = Data((0..<32).map { _ in UInt8.random(in: 0...255) })
    do {
        let key = try SecureEnclave.P256.Signing.PrivateKey(dataRepresentation: handle, authenticationContext: context)
        let signature = try key.signature(for: data)
        guard publicKey.isValidSignature(signature, for: data) else {
            return unmet("verifying", "the signature does not verify")
        }
        return nil
    } catch {
        return thrown("signing", error)
    }
}

/// A key with presence, made as mac/src/real/SecureEnclaveSigner.swift makes one, its handle kept in the group. It
/// returns only once the prompt is answered or `context` is invalidated.
func enclaveProbe(_ context: LAContext) -> String {
    guard SecureEnclave.isAvailable else { return unmet("the Secure Enclave", "there is none") }
    var error: Unmanaged<CFError>?
    guard
        let access = SecAccessControlCreateWithFlags(
            nil, kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly, [.privateKeyUsage, .userPresence], &error)
    else {
        return error.map { thrown("the access control", $0.takeRetainedValue()) }
            ?? unmet("the access control", "none was made")
    }
    let made: SecureEnclave.P256.Signing.PrivateKey
    do {
        made = try SecureEnclave.P256.Signing.PrivateKey(accessControl: access)
    } catch {
        return thrown("making the key", error)
    }
    let kept = addProtected(Item.enclave, made.dataRepresentation)
    guard kept == errSecSuccess else { return failure("keeping the handle", kept) }
    let failed = signWithKeptHandle(made.publicKey, context)
    let deleted = SecItemDelete(protectedItem(Item.enclave, group: spikeGroup) as CFDictionary)
    if let failed { return failed }
    return outcome(
        "deleting the handle", deleted, "made, kept, read back, signed after the presence check, verified, deleted")
}

/// Deletes every item the spike makes, in both keychains. A failure does not keep it from the rest.
func cleanup() -> String {
    var deleted = 0
    var first: String?
    for service in Item.all {
        let places = [
            ("the login keychain", query(service, dataProtection: false)),
            ("the data protection keychain", protectedItem(service, group: spikeGroup)),
        ]
        for (keychain, item) in places {
            let status = SecItemDelete(item as CFDictionary)
            if status == errSecSuccess {
                deleted += 1
            } else if status != errSecItemNotFound && first == nil {
                first = failure("deleting \(service) in \(keychain)", status)
            }
        }
    }
    return first ?? "cleaned: \(deleted) items deleted"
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
        case "old-add": answer(oldAdd())
        case "dp-add": answer(dataProtectionAdd())
        case "dp-read": answer(dataProtectionRead())
        case "dp-update": answer(dataProtectionUpdate())
        case "dp-delete": answer(dataProtectionDelete())
        case "move": answer(move())
        case "moved-check": answer(movedCheck())
        case "enclave": enclave()
        case "cleanup": answer(cleanup())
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
        closeAtDeadline()
    }

    /// Signing waits for the person, so it runs off `queue`, which keeps the deadline.
    private func enclave() {
        let context = LAContext()
        context.localizedReason = enclaveReason
        context.touchIDAuthenticationAllowableReuseDuration = 0
        self.context = context
        DispatchQueue.global().async {
            let text = enclaveProbe(context)
            queue.async { self.answer(text) }
        }
        closeAtDeadline()
    }

    private func closeAtDeadline() {
        queue.asyncAfter(deadline: .now() + .seconds(promptDeadline)) { self.context?.invalidate() }
    }
}

func serveConnection(_ connection: xpc_connection_t, requiring requirement: String) {
    let peer = Peer(connection)
    xpc_connection_set_target_queue(connection, queue)
    let status = xpc_connection_set_peer_code_signing_requirement(connection, requirement)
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

let arguments = Array(CommandLine.arguments.dropFirst())
guard arguments.count == 1 || (arguments.count == 2 && arguments[1] == "notarized") else {
    say("takes the Mach service name and, after it, nothing or the word notarized; launchd starts it")
    exit(2)
}
let name = arguments[0]
let requirement = arguments.count == 2 ? senderRequirement + " and notarized" : senderRequirement
// As the holder does: the keychain never shows a dialog for it.
let silenced = SecKeychainSetUserInteractionAllowed(false)
if silenced != errSecSuccess { say(failure("turning the keychain's dialogs off", silenced)) }
let listener = xpc_connection_create_mach_service(name, queue, UInt64(XPC_CONNECTION_MACH_SERVICE_LISTENER))
xpc_connection_set_event_handler(listener) { event in
    guard spike_is_connection(event) else {
        say("listener error: \(errorText(event))")
        exit(1)
    }
    serveConnection(event, requiring: requirement)
}
say("started as \(name)")
say("requires: \(requirement)")
xpc_connection_resume(listener)
dispatchMain()
