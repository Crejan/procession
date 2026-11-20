// kcchecks: a second throwaway program, for the hand checks K1 to K11 of
// README.md, section 8 (crates/p-ledge/proposals/stage2-mac.md, M7).
//
// The question: where does pledge keep the handle of a Secure Enclave key so
// that only pledge's code signature can use it?
//
//   Way A  the handle (what the Secure Enclave returns when it makes a key)
//          is the secret of a generic password item in the login keychain,
//          with an access list that names only the program that made it.
//   Way B  the key is made as a permanent key of the data protection
//          keychain, in the Secure Enclave, under an access group. The
//          program then holds no handle. This needs an entitlement.
//
// The private key never leaves the Secure Enclave in either way.
//
// Nothing of this is part of pledge. Everything it makes has a name that
// starts with the fixed test prefix below, and `remove-all` removes it.
// Every framework call the checks depend on is marked "API:" with what is
// expected of it. The file was type-checked against the SDK; it was never
// built, signed or run by its author.

import CryptoKit
import Foundation
import LocalAuthentication
import Security

// Another build of this file is "another program" (README.md, section 8).
#if OTHER
let programName = "kcchecks-other"
#elseif SAMETEAM
let programName = "kcchecks-sameteam"
#else
let programName = "kcchecks"
#endif

// The one-line change of check K5: a build with -D REBUILT has other bytes.
#if REBUILT
let buildMark = "rebuilt"
#else
let buildMark = "first"
#endif

/// The fixed test prefix. Every keychain item and key of this program is
/// filed under it, and `remove-all` removes exactly what carries it.
let testPrefix = "procession-kcchecks-test"

func fail(_ text: String) -> Never {
    FileHandle.standardError.write(Data("\(programName): \(text)\n".utf8))
    exit(2)
}

func say(_ text: String) {
    print("\(programName): \(text)")
}

func describe(_ error: Error) -> String {
    let ns = error as NSError
    return "error domain=\(ns.domain) code=\(ns.code) text=\(ns.localizedDescription)"
}

/// A keychain status, in the same shape as an error: domain, code, text.
func describe(_ status: OSStatus) -> String {
    // API: the system's text for a status; nil if it has none.
    let text = SecCopyErrorMessageString(status, nil) as String? ?? "?"
    return "error domain=\(NSOSStatusErrorDomain) code=\(status) text=\(text)"
}

/// The account of a way A item, the tag of a way B key: prefix and protection.
func testName(_ protection: String) -> String {
    guard protection == "none" || protection == "presence" else { fail("say none or presence") }
    return "\(testPrefix)-\(protection)"
}

// ------------------------------------------------- this program's signature

struct OwnSignature {
    var identifier = "?"
    var team = ""
    var requirement = "?"
}

/// Reads this program's own code signature, as the system sees it.
func ownSignature() -> OwnSignature {
    var own = OwnSignature()
    var code: SecCode?
    var staticCode: SecStaticCode?
    // API: the running program as a code object, then its signature on disk.
    guard SecCodeCopySelf([], &code) == errSecSuccess, let code,
        SecCodeCopyStaticCode(code, [], &staticCode) == errSecSuccess, let staticCode
    else { return own }
    var information: CFDictionary?
    // API: identifier and team identifier of the signature. No team for an
    // ad-hoc signature.
    if SecCodeCopySigningInformation(staticCode, SecCSFlags(rawValue: kSecCSSigningInformation), &information)
        == errSecSuccess, let information = information as? [String: Any]
    {
        own.identifier = information[kSecCodeInfoIdentifier as String] as? String ?? "?"
        own.team = information[kSecCodeInfoTeamIdentifier as String] as? String ?? ""
    }
    var requirement: SecRequirement?
    var text: CFString?
    // API: the designated requirement: the rule by which a later build
    // counts as this same program. An access list is expected to hold it.
    if SecCodeCopyDesignatedRequirement(staticCode, [], &requirement) == errSecSuccess, let requirement,
        SecRequirementCopyString(requirement, [], &text) == errSecSuccess, let text
    {
        own.requirement = text as String
    }
    return own
}

let own = ownSignature()

func printOwnSignature() {
    say("pid \(getpid()), build: \(buildMark)")
    say("signed as: identifier=\(own.identifier) team=\(own.team.isEmpty ? "(none: ad hoc or unsigned)" : own.team)")
    say("designated requirement: \(own.requirement)")
}

// ----------------------------------------------------------------- shared

func context(reason: String) -> LAContext {
    let context = LAContext()
    context.localizedReason = reason
    context.touchIDAuthenticationAllowableReuseDuration = 0
    return context
}

func accessControl(_ protection: String) -> SecAccessControl {
    var flags: SecAccessControlCreateFlags = [.privateKeyUsage]
    if protection == "presence" { flags.insert(.userPresence) }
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
func itemQuery(_ protection: String) -> [String: Any] {
    [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: testPrefix,
        kSecAttrAccount as String: testName(protection),
        // API: false is the default on macOS and means the file-based login
        // keychain, whose items carry an access list of programs.
        kSecUseDataProtectionKeychain as String: false,
    ]
}

/// An access list that names this program and nobody else.
func accessListOfThisProgramOnly(label: String) -> SecAccess {
    var trusted: SecTrustedApplication?
    // API (deprecated since macOS 10.10 with all of SecKeychain, still
    // present): nil means "the calling program". Expected: the entry holds
    // this program's designated requirement, not the hash of this build.
    let made = SecTrustedApplicationCreateFromPath(nil, &trusted)
    guard made == errSecSuccess, let trusted else {
        fail("SecTrustedApplicationCreateFromPath: \(describe(made))")
    }
    var access: SecAccess?
    // API (deprecated likewise): an access list with exactly this one entry.
    let created = SecAccessCreate(label as CFString, [trusted] as CFArray, &access)
    guard created == errSecSuccess, let access else { fail("SecAccessCreate: \(describe(created))") }
    return access
}

/// a-make none|presence
func aMake(_ args: [String]) {
    guard args.count == 1 else { fail("a-make none|presence") }
    let protection = args[0]
    let name = testName(protection)
    guard SecureEnclave.isAvailable else { fail("this Mac has no Secure Enclave") }
    let key: SecureEnclave.P256.Signing.PrivateKey
    do {
        key = try SecureEnclave.P256.Signing.PrivateKey(accessControl: accessControl(protection))
    } catch {
        say("MAKE FAILED: \(describe(error))")
        exit(1)
    }
    var item = itemQuery(protection)
    // The handle goes nowhere but into the keychain item.
    item[kSecValueData as String] = key.dataRepresentation
    item[kSecAttrLabel as String] = name
    item[kSecAttrAccess as String] = accessListOfThisProgramOnly(label: name)
    // API: adds the item to the login keychain with that access list.
    // Expected: a second item of the same service and account is refused.
    let status = SecItemAdd(item as CFDictionary, nil)
    guard status == errSecSuccess else {
        say("ITEM NOT ADDED \(name): \(describe(status))")
        exit(1)
    }
    say("MADE A \(name): a Secure Enclave key, protection=\(protection); its handle is a login keychain item")
    say("the access list names this program only; the requirement it stands for is the one printed above")
    say("the handle was not written to a file and not to standard output")
}

/// a-sign none|presence: reads the handle back and signs with it.
func aSign(_ args: [String]) {
    guard args.count == 1 else { fail("a-sign none|presence") }
    let name = testName(args[0])
    var query = itemQuery(args[0])
    query[kSecReturnData as String] = true
    query[kSecMatchLimit as String] = kSecMatchLimitOne
    var result: CFTypeRef?
    let started = Date()
    // API: reads the item's secret. Expected: for the program on the access
    // list, at once and unasked; for any other program, a system dialog that
    // asks the person for the keychain's password before it returns.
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
            authenticationContext: context(reason: "sign 32 test bytes (kcchecks, way A)"))
        _ = try key.signature(for: testData)
        say("SIGNED A \(name)")
    } catch {
        say("NOT SIGNED A \(name): \(describe(error))")
        exit(1)
    }
}

/// a-delete none|presence
func aDelete(_ args: [String]) {
    guard args.count == 1 else { fail("a-delete none|presence") }
    let name = testName(args[0])
    // API: removes the item. Expected: afterwards the handle exists nowhere
    // on this machine.
    let status = SecItemDelete(itemQuery(args[0]) as CFDictionary)
    guard status == errSecSuccess else {
        say("NOT DELETED A \(name): \(describe(status))")
        exit(1)
    }
    say("DELETED A \(name)")
    say("this program never wrote the handle to a file or to standard output: the item was its only place")
}

// ------------------------------------------------------------------ Way B

/// The access group of way B: this program's team, then the test prefix.
/// A program without a team (ad hoc) has none and searches without one.
func accessGroup() -> String? {
    own.team.isEmpty ? nil : "\(own.team).\(testPrefix)"
}

func keyQuery(_ protection: String) -> [String: Any] {
    var query: [String: Any] = [
        kSecClass as String: kSecClassKey,
        kSecAttrKeyType as String: kSecAttrKeyTypeECSECPrimeRandom,
        kSecAttrApplicationTag as String: Data(testName(protection).utf8),
        // API: the data protection keychain, where access goes by access
        // group and entitlement, not by an access list.
        kSecUseDataProtectionKeychain as String: true,
    ]
    if let group = accessGroup() { query[kSecAttrAccessGroup as String] = group }
    return query
}

/// b-make none|presence
func bMake(_ args: [String]) {
    guard args.count == 1 else { fail("b-make none|presence") }
    let name = testName(args[0])
    guard let group = accessGroup() else {
        fail("this program is not signed with a team, so it has no access group to make a key under")
    }
    say("access group: \(group)")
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
            kSecAttrApplicationTag as String: Data(name.utf8),
            kSecAttrAccessControl as String: accessControl(args[0]),
        ] as [String: Any],
    ]
    var error: Unmanaged<CFError>?
    // API: expected to FAIL here with code -34018 (a missing entitlement) in
    // a plain command line program. That refusal is the finding of K8.
    guard SecKeyCreateRandomKey(attributes as CFDictionary, &error) != nil else {
        say("MAKE B REFUSED \(name): \(describe(error!.takeRetainedValue() as Error))")
        exit(1)
    }
    say("MADE B \(name): a permanent Secure Enclave key in the data protection keychain, protection=\(args[0])")
    say("this program holds no handle of it")
}

/// b-sign none|presence
func bSign(_ args: [String]) {
    guard args.count == 1 else { fail("b-sign none|presence") }
    let name = testName(args[0])
    var query = keyQuery(args[0])
    query[kSecReturnRef as String] = true
    query[kSecMatchLimit as String] = kSecMatchLimitOne
    query[kSecUseAuthenticationContext as String] = context(reason: "sign 32 test bytes (kcchecks, way B)")
    var result: CFTypeRef?
    // API: finds the key. Expected: found only by a program whose signature
    // carries the access group; for any other program "not found" or a
    // missing entitlement, with no dialog.
    let status = SecItemCopyMatching(query as CFDictionary, &result)
    guard status == errSecSuccess, let found = result else {
        say("KEY NOT FOUND \(name): \(describe(status))")
        exit(1)
    }
    let key = found as! SecKey
    var error: Unmanaged<CFError>?
    // API: signs in the Secure Enclave; SHA-256 over the message.
    guard SecKeyCreateSignature(key, .ecdsaSignatureMessageX962SHA256, testData as CFData, &error) != nil
    else {
        say("NOT SIGNED B \(name): \(describe(error!.takeRetainedValue() as Error))")
        exit(1)
    }
    say("SIGNED B \(name)")
}

/// b-delete none|presence
func bDelete(_ args: [String]) {
    guard args.count == 1 else { fail("b-delete none|presence") }
    let name = testName(args[0])
    // API: removes the key from the keychain, and with it the key itself.
    let status = SecItemDelete(keyQuery(args[0]) as CFDictionary)
    guard status == errSecSuccess else {
        say("NOT DELETED B \(name): \(describe(status))")
        exit(1)
    }
    say("DELETED B \(name)")
}

// --------------------------------------------------------------- clean-up

/// remove-all: removes everything this program made, and says what.
func removeAll() {
    var removed = 0
    for protection in ["none", "presence"] {
        let name = testName(protection)
        // Way A items. Deleting needs no secret, so no dialog is expected.
        var status = SecItemDelete(itemQuery(protection) as CFDictionary)
        if status == errSecSuccess {
            say("REMOVED login keychain item \(name)")
            removed += 1
        } else if status != errSecItemNotFound {
            say("COULD NOT REMOVE login keychain item \(name): \(describe(status))")
        }
        // Way B keys. Without the entitlement there are none to find.
        status = SecItemDelete(keyQuery(protection) as CFDictionary)
        if status == errSecSuccess {
            say("REMOVED data protection keychain key \(name)")
            removed += 1
        } else if status != errSecItemNotFound && status != errSecMissingEntitlement {
            say("COULD NOT REMOVE data protection keychain key \(name): \(describe(status))")
        }
    }
    say("REMOVED \(removed) in all; nothing else was ever made: no file, no setting")
}

// ------------------------------------------------------------------- main

let arguments = Array(CommandLine.arguments.dropFirst())
guard let verb = arguments.first else {
    fail("""
        usage: \(programName) <verb>
          a-make none|presence     way A: make a key, keep its handle as a login keychain item
          a-sign none|presence     read the handle back and sign
          a-delete none|presence
          b-make none|presence     way B: a permanent key in the data protection keychain
          b-sign none|presence
          b-delete none|presence
          remove-all               remove everything this program made
        """)
}
printOwnSignature()
let rest = Array(arguments.dropFirst())
switch verb {
case "a-make": aMake(rest)
case "a-sign": aSign(rest)
case "a-delete": aDelete(rest)
case "b-make": bMake(rest)
case "b-sign": bSign(rest)
case "b-delete": bDelete(rest)
case "remove-all": removeAll()
default: fail("unknown verb \(verb)")
}
