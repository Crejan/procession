// The spike of the key holder over XPC (../../adr/mac-holder-binds-each-request-to-pledge.md, "What only a Mac can
// show first" and "The experiment on the Mac"): what its listener and its sender share. The piece that builds the
// holder under XPC removes spike/.

import Foundation
import Security
import XPC

/// The Mach service the listener's job registers and the sender connects to.
let spikeService = "\(spikeIdentifier).listener"

/// The service of the listener's second job, which requires notarized of a sender as well.
let spikeNotarizedService = "\(spikeIdentifier).notarized"

/// The keychain access group of the listener's bundle: its application identifier.
let spikeGroup = "\(spikeTeam).\(spikeService)"

/// What the listener requires of a sender: the draft's requirement of the holder on pledge.
let senderRequirement =
    Caller.requirement(team: spikeTeam, identifier: spikeIdentifier)
    + Caller.letsCodeIn.map { " and !(entitlement[\"\($0)\"] exists)" }.joined()

/// What the sender requires of the listener: the draft's requirement of pledge on the holder.
let listenerRequirement = Caller.requirement(team: spikeTeam, identifier: spikeService)

/// The services of every item the spike makes. All have the account `probe`.
enum Item {
    static let probe = "xpc-spike"
    static let old = "xpc-spike-move"
    static let protected = "xpc-spike-dp"
    static let moved = "xpc-spike-moved"
    static let enclave = "xpc-spike-enclave"
    static let all = [probe, old, protected, moved, enclave]
}

func query(_ service: String, dataProtection: Bool) -> [String: Any] {
    [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: service,
        kSecAttrAccount as String: "probe",
        kSecUseDataProtectionKeychain as String: dataProtection,
    ]
}

/// An item of the data protection keychain; with no group, in whichever the system takes for the program.
func protectedItem(_ service: String, group: String?) -> [String: Any] {
    var item = query(service, dataProtection: true)
    if let group { item[kSecAttrAccessGroup as String] = group }
    return item
}

/// Adds an item to the listener's group as the holder's are to be: after first unlock, on this device only.
func addProtected(_ service: String, _ bytes: Data) -> OSStatus {
    var item = protectedItem(service, group: spikeGroup)
    item[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
    item[kSecAttrSynchronizable as String] = false
    item[kSecValueData as String] = bytes
    return SecItemAdd(item as CFDictionary, nil)
}

func readBytes(_ item: [String: Any]) -> (status: OSStatus, bytes: Data) {
    var wanted = item
    wanted[kSecReturnData as String] = true
    wanted[kSecMatchLimit as String] = kSecMatchLimitOne
    var found: CFTypeRef?
    let status = SecItemCopyMatching(wanted as CFDictionary, &found)
    return (status, found as? Data ?? Data())
}

func updateBytes(_ item: [String: Any], _ bytes: Data) -> OSStatus {
    SecItemUpdate(item as CFDictionary, [kSecValueData as String: bytes] as CFDictionary)
}

func text(_ bytes: Data) -> String {
    String(decoding: bytes, as: UTF8.self)
}

func statusText(_ status: OSStatus) -> String {
    "status \(status) \(SecCopyErrorMessageString(status, nil) as String? ?? "no text")"
}

func failure(_ what: String, _ status: OSStatus) -> String {
    "failed at \(what): \(statusText(status))"
}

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
