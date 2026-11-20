// kcchecks: a second throwaway program for the hand checks K of
// crates/p-ledge/proposals/stage2-mac.md, section 1.7 (M7).
//
// The question: where does pledge keep the handle of a Secure Enclave key so
// that only pledge's code signature can use it? Two ways are tried:
//
//   Way A  the handle (the blob CryptoKit returns) is the secret of an item
//          in the login keychain. The item's access list is the one the
//          system gives a new item: the program that made it.
//   Way B  the key is made as a permanent key of the data protection
//          keychain, in the Secure Enclave, under an access group. The
//          program never holds a handle. This needs an entitlement.
//
// The private key never leaves the Secure Enclave in either way.
//
// It is not part of pledge and nothing is built on it. Read README.md,
// section 8, first. Every framework call the checks depend on is marked
// "API:" with what is expected of it. The file was type-checked against the
// SDK; it was never built, signed or run by its author.

import CryptoKit
import Foundation
import LocalAuthentication
import Security

// Other builds of this file are "another program" (README.md, section 8).
#if OTHER
let programName = "kcchecks-other"
#elseif SAMETEAM
let programName = "kcchecks-sameteam"
#else
let programName = "kcchecks"
#endif

// A rebuild with -D REBUILT has other bytes and the same name: the same
// program after an update.
#if REBUILT
let buildMark = "rebuilt"
#else
let buildMark = "first"
#endif

/// What every keychain item of this program is filed under.
let service = "procession-kcchecks"

func fail(_ text: String) -> Never {
    FileHandle.standardError.write(Data("\(programName): \(text)\n".utf8))
    exit(2)
}

func say(_ text: String) {
    print("\(programName): \(text)")
}

func describe(_ error: Error) -> String {
    let ns = error as NSError
    return "error domain=\(ns.domain) code=\(ns.code) text=\(ns.localizedDescription) swift=\(String(describing: error))"
}

/// A keychain status as a number and the system's words for it.
func describe(_ status: OSStatus) -> String {
    // API: the system's text for a status; nil if it has none.
    let text = SecCopyErrorMessageString(status, nil) as String? ?? "?"
    return "status=\(status) text=\(text)"
}

func checkName(_ name: String) -> String {
    guard !name.isEmpty, name.allSatisfy({ $0.isLetter || $0.isNumber || $0 == "-" }) else {
        fail("a key name is letters, digits and '-'")
    }
    return name
}

func context(reason: String) -> LAContext {
    let context = LAContext()
    context.localizedReason = reason
    context.touchIDAuthenticationAllowableReuseDuration = 0
    return context
}

func accessControl(_ protection: String) -> SecAccessControl {
    var flags: SecAccessControlCreateFlags = [.privateKeyUsage]
    switch protection {
    case "none": break
    case "presence": flags.insert(.userPresence)
    default: fail("protection is none or presence")
    }
    var error: Unmanaged<CFError>?
    guard
        let access = SecAccessControlCreateWithFlags(
            nil, kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly, flags, &error)
    else { fail("SecAccessControlCreateWithFlags: \(String(describing: error?.takeRetainedValue()))") }
    return access
}

let testData = Data(repeating: 0x5a, count: 32)

// ------------------------------------------------------------------ Way A

/// The query that names one item of way A.
func itemQuery(_ name: String) -> [String: Any] {
    [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: service,
        kSecAttrAccount as String: name,
        // API: false is the default on macOS and means the file-based login
        // keychain, whose items carry an access list of programs. Said here
        // so that the choice is visible.
        kSecUseDataProtectionKeychain as String: false,
    ]
}

/// a-make <name> none|presence
func aMake(_ args: [String]) {
    guard args.count == 2 else { fail("a-make <name> none|presence") }
    let name = checkName(args[0])
    guard SecureEnclave.isAvailable else { fail("this Mac has no Secure Enclave") }
    let key: SecureEnclave.P256.Signing.PrivateKey
    do {
        key = try SecureEnclave.P256.Signing.PrivateKey(accessControl: accessControl(args[1]))
    } catch {
        say("MAKE FAILED: \(describe(error))")
        exit(1)
    }
    var item = itemQuery(name)
    // The handle the Secure Enclave returned. It goes nowhere but into the
    // keychain item: not into a file, not onto the terminal.
    item[kSecValueData as String] = key.dataRepresentation
    item[kSecAttrLabel as String] = "kcchecks handle \(name)"
    // API: adds the item to the login keychain. Expected: the item's access
    // list names this program (by its code signature) and nobody else; a
    // second item of the same service and account is refused as a duplicate.
    let status = SecItemAdd(item as CFDictionary, nil)
    guard status == errSecSuccess else {
        say("ITEM NOT ADDED \(name): \(describe(status))")
        exit(1)
    }
    say("MADE A \(name) protection=\(args[1]) (build: \(buildMark))")
    print("public key (x963, base64): \(key.publicKey.x963Representation.base64EncodedString())")
}

/// a-sign <name>
func aSign(_ args: [String]) {
    guard args.count == 1 else { fail("a-sign <name>") }
    let name = checkName(args[0])
    var query = itemQuery(name)
    query[kSecReturnData as String] = true
    query[kSecMatchLimit as String] = kSecMatchLimitOne
    var result: CFTypeRef?
    let started = Date()
    // API: reads the item's secret. Expected: for the program that made the
    // item, at once and unasked; for any other program, a system dialog that
    // asks the person (with the login keychain's password) before it returns.
    let status = SecItemCopyMatching(query as CFDictionary, &result)
    let waited = String(format: "%.1f", Date().timeIntervalSince(started))
    guard status == errSecSuccess, let handle = result as? Data else {
        say("HANDLE NOT READ \(name) after \(waited) s: \(describe(status))")
        exit(1)
    }
    say("HANDLE READ \(name) after \(waited) s (more than a second means: the system asked)")
    do {
        let key = try SecureEnclave.P256.Signing.PrivateKey(
            dataRepresentation: handle,
            authenticationContext: context(reason: "sign 32 test bytes with the key \(name) (way A)"))
        _ = try key.signature(for: testData)
        say("SIGNED A \(name) (build: \(buildMark))")
    } catch {
        say("NOT SIGNED A \(name): \(describe(error))")
        exit(1)
    }
}

/// a-delete <name>
func aDelete(_ args: [String]) {
    guard args.count == 1 else { fail("a-delete <name>") }
    let name = checkName(args[0])
    // API: removes the item. Expected: afterwards the handle exists nowhere
    // on this machine, because this program never wrote it anywhere else.
    let status = SecItemDelete(itemQuery(name) as CFDictionary)
    say(status == errSecSuccess ? "DELETED A \(name)" : "NOT DELETED A \(name): \(describe(status))")
    exit(status == errSecSuccess ? 0 : 1)
}

// ------------------------------------------------------------------ Way B

/// The query that names one key of way B. `group` is the access group, with
/// the team identifier in front: TEAMID.something.
func keyQuery(_ name: String, group: String) -> [String: Any] {
    [
        kSecClass as String: kSecClassKey,
        kSecAttrKeyType as String: kSecAttrKeyTypeECSECPrimeRandom,
        kSecAttrApplicationTag as String: Data("\(service).\(name)".utf8),
        kSecAttrAccessGroup as String: group,
        // API: the data protection keychain, where access goes by access
        // group and entitlement, not by an access list.
        kSecUseDataProtectionKeychain as String: true,
    ]
}

/// b-make <name> none|presence <access group>
func bMake(_ args: [String]) {
    guard args.count == 3 else { fail("b-make <name> none|presence <access group>") }
    let name = checkName(args[0])
    let group = args[2]
    let attributes: [String: Any] = [
        kSecAttrKeyType as String: kSecAttrKeyTypeECSECPrimeRandom,
        kSecAttrKeySizeInBits as String: 256,
        // API: the key is made in the Secure Enclave.
        kSecAttrTokenID as String: kSecAttrTokenIDSecureEnclave,
        kSecUseDataProtectionKeychain as String: true,
        kSecAttrAccessGroup as String: group,
        kSecPrivateKeyAttrs as String: [
            // API: the key is kept by the keychain; the program gets no handle.
            kSecAttrIsPermanent as String: true,
            kSecAttrApplicationTag as String: Data("\(service).\(name)".utf8),
            kSecAttrAccessControl as String: accessControl(args[1]),
        ] as [String: Any],
    ]
    var error: Unmanaged<CFError>?
    // API: expected to fail with status -34018 (a missing entitlement) in a
    // program that is not signed with the keychain-access-groups entitlement
    // for `group`. That failure is itself the first observation of way B.
    guard let key = SecKeyCreateRandomKey(attributes as CFDictionary, &error) else {
        say("MAKE B FAILED: \(describe(error!.takeRetainedValue() as Error))")
        exit(1)
    }
    say("MADE B \(name) protection=\(args[1]) group=\(group) (build: \(buildMark))")
    if let publicKey = SecKeyCopyPublicKey(key),
        let bytes = SecKeyCopyExternalRepresentation(publicKey, nil) as Data?
    {
        print("public key (x963, base64): \(bytes.base64EncodedString())")
    }
}

/// b-sign <name> <access group>
func bSign(_ args: [String]) {
    guard args.count == 2 else { fail("b-sign <name> <access group>") }
    let name = checkName(args[0])
    var query = keyQuery(name, group: args[1])
    query[kSecReturnRef as String] = true
    query[kSecMatchLimit as String] = kSecMatchLimitOne
    // API: gives the prompt of a key with a presence check its words.
    query[kSecUseAuthenticationContext as String] = context(
        reason: "sign 32 test bytes with the key \(name) (way B)")
    var result: CFTypeRef?
    // API: finds the key. Expected: found only by a program whose signature
    // carries the access group; for any other program "not found" or a
    // missing entitlement, with no dialog and no key.
    let status = SecItemCopyMatching(query as CFDictionary, &result)
    guard status == errSecSuccess, let found = result else {
        say("KEY NOT FOUND \(name): \(describe(status))")
        exit(1)
    }
    let key = found as! SecKey
    var error: Unmanaged<CFError>?
    // API: signs in the Secure Enclave; SHA-256 over the message, DER output.
    guard
        SecKeyCreateSignature(key, .ecdsaSignatureMessageX962SHA256, testData as CFData, &error) != nil
    else {
        say("NOT SIGNED B \(name): \(describe(error!.takeRetainedValue() as Error))")
        exit(1)
    }
    say("SIGNED B \(name) (build: \(buildMark))")
}

/// b-delete <name> <access group>
func bDelete(_ args: [String]) {
    guard args.count == 2 else { fail("b-delete <name> <access group>") }
    let name = checkName(args[0])
    // API: removes the key from the keychain. Expected: the Secure Enclave
    // key is gone with it; there is no handle anywhere to bring it back.
    let status = SecItemDelete(keyQuery(name, group: args[1]) as CFDictionary)
    say(status == errSecSuccess ? "DELETED B \(name)" : "NOT DELETED B \(name): \(describe(status))")
    exit(status == errSecSuccess ? 0 : 1)
}

// ------------------------------------------------------------------- main

let arguments = Array(CommandLine.arguments.dropFirst())
guard let verb = arguments.first else {
    fail("""
        usage: \(programName) <verb> ...
          a-make <name> none|presence        handle in a login keychain item
          a-sign <name>
          a-delete <name>
          b-make <name> none|presence <access group>   permanent key, data protection keychain
          b-sign <name> <access group>
          b-delete <name> <access group>
        """)
}
say("pid \(getpid()), build: \(buildMark)")
let rest = Array(arguments.dropFirst())
switch verb {
case "a-make": aMake(rest)
case "a-sign": aSign(rest)
case "a-delete": aDelete(rest)
case "b-make": bMake(rest)
case "b-sign": bSign(rest)
case "b-delete": bDelete(rest)
default: fail("unknown verb \(verb)")
}
