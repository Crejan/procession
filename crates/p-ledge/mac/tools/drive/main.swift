// Speaks to a key holder by hand, for the checks only a person can make. It does what pledge does: it connects to the
// service `HOLDER_ID.asking`, sets pledge's requirement on the holder and speaks version 1
// (../../../doc/holder-protocol.md), says what it is told to and prints what comes back. It holds no key and touches no
// keychain. `holderTeam` and `holderIdentifier` are written by the Makefile.

import CryptoKit
import Foundation
import XPC

let usage = """
    usage: pledge-key-holder-drive VERB ...
      list                           every key, with the number the other verbs take
      create PURPOSE                 bound shared confirmed automatic delegation connection
      sign N [OPTIONS]               32 test bytes; --times K for K signatures
      sshsig N NAMESPACE FILE        FILE.sig, for `ssh-keygen -Y verify`
      check [OPTIONS]                a presence check without a signature
      retire N [OPTIONS]             only a key this tool made
      wait SECONDS                   sends nothing: waits, then ends
    options: --words TEXT  --timeout MS  --stop-after MS
    before VERB: --exec-after-send TOOL  connects, sends the first request of every VERB, the version, then becomes
      `TOOL wait 10` by exec, in the same process
    """

func say(_ text: String) {
    FileHandle.standardError.write(Data("\(text)\n".utf8))
}

func fail(_ text: String) -> Never {
    say(text)
    exit(2)
}

/// What marks a key as made by hand, in its description.
let ours = "made by hand with pledge-key-holder-drive"

let verbs = ["list", "create", "sign", "sshsig", "check", "retire"]

/// Seconds for launchd to start the holder and the version reply to come, as pledge gives them.
let versionLimit = 10.0
/// Seconds for a reply to a request that asks nobody.
let replyLimit = 30.0

/// The connection to the holder. What comes on it waits in a list until it is taken.
final class HolderConnection: @unchecked Sendable {
    private enum Event {
        case message(Data?)
        case notTheHolder
        case closed
        case notThere(String)
    }

    let name = "\(holderIdentifier).asking"
    private let connection: xpc_connection_t
    private let came = DispatchSemaphore(value: 0)
    private let lock = NSLock()
    private var events: [Event] = []
    private var agreed = false

    init() {
        let queue = DispatchQueue(label: "pledge-key-holder-drive")
        connection = xpc_connection_create_mach_service(name, queue, 0)
        let requirement = PeerRequirement.onHolder(team: holderTeam, identifier: holderIdentifier)
        let status = xpc_connection_set_peer_code_signing_requirement(connection, requirement)
        guard status == 0 else { fail("the requirement on the holder is not taken: \(status)") }
        xpc_connection_set_event_handler(connection) { [unowned self] event in
            if holder_is_message(event) {
                take(.message(XpcFrame.frame(event)))
            } else if event === holder_requirement_error() {
                take(.notTheHolder)
            } else if event === holder_interrupted_error() {
                take(.closed)
            } else {
                take(.notThere(XpcFrame.errorText(event)))
            }
        }
        xpc_connection_resume(connection)
    }

    private func take(_ event: Event) {
        lock.lock()
        events.append(event)
        lock.unlock()
        came.signal()
    }

    func send(_ request: Request) {
        xpc_connection_send_message(connection, XpcFrame.message(HolderProtocol.frame(request.message)))
    }

    /// Returns once what was sent so far is with the kernel.
    func handedOver() {
        let sent = DispatchSemaphore(value: 0)
        xpc_connection_send_barrier(connection) { sent.signal() }
        guard sent.wait(timeout: .now() + .seconds(10)) == .success else {
            fail("the message was not handed to the kernel within 10 s")
        }
    }

    private func next(within seconds: Double) -> Data {
        guard came.wait(timeout: .now() + seconds) == .success else {
            fail(agreed ? "no reply within \(seconds) s" : "no version reply within \(Int(seconds)) s")
        }
        lock.lock()
        let event = events.removeFirst()
        lock.unlock()
        let before = agreed ? "" : " before the version reply"
        switch event {
        case .message(let frame):
            guard let message = frame.flatMap(HolderProtocol.message(frame:)) else { fail("a message that is no frame") }
            return message
        case .notTheHolder: fail("the key holder does not satisfy its requirement")
        case .closed: fail("the holder closed the connection\(before)")
        case .notThere(let text): fail("the key holder service is not there: \(name)\n  \(text)")
        }
    }

    /// Agrees the version, as the first thing on the connection.
    func agree() {
        send(.version(HolderProtocol.version))
        guard let version = ok(next(within: versionLimit)).flatMap(Reply.readVersion),
            version.version == HolderProtocol.version
        else { fail("the holder does not speak version \(HolderProtocol.version)") }
        agreed = true
        print("version \(version.version), asks: \(version.asks)")
    }

    /// The ok body of a reply; nil after an error reply, which is printed.
    private func ok(_ message: Data) -> Data? {
        switch Reply(message: message) {
        case .ok(let body)?: return body
        case .error(let text)?:
            print("error: \(text)")
            return nil
        case nil: fail("a reply that does not read")
        }
    }

    /// The ok body; nil after an error reply, which is printed.
    func call(_ request: Request, stopAfter milliseconds: Int? = nil) -> Data? {
        let started = Date()
        send(request)
        if let milliseconds {
            DispatchQueue.global().asyncAfter(deadline: .now() + .milliseconds(milliseconds)) {
                print("stop")
                self.send(.stop)
            }
        }
        let limit: Double
        switch request {
        case .sign(_, _, _, let timeout), .check(_, let timeout), .retire(_, _, let timeout):
            limit = Double(timeout) / 1000 + 5
        default:
            limit = replyLimit
        }
        let reply = next(within: limit)
        if case .list = request {} else {
            print(String(format: "after %.1f s:", Date().timeIntervalSince(started)), terminator: " ")
        }
        return ok(reply)
    }
}

var arguments = Array(CommandLine.arguments.dropFirst())
func next(_ what: String) -> String {
    guard !arguments.isEmpty else { fail("\(what) is missing\n\(usage)") }
    return arguments.removeFirst()
}

signal(SIGPIPE, SIG_IGN)
var becomes: String?
if arguments.first == "--exec-after-send" {
    arguments.removeFirst()
    becomes = next("TOOL")
}
let verb = next("VERB")
if verb == "wait", becomes == nil {
    guard let seconds = UInt32(next("SECONDS")), seconds <= 600, arguments.isEmpty else { fail(usage) }
    say("waiting \(seconds) s, sending nothing")
    sleep(seconds)
    exit(0)
}
guard verbs.contains(verb) else { fail(usage) }
var positional: [String] = []
var words = "check the key holder by hand"
var timeout: UInt32 = 60_000
var stopAfter: Int?
var times = 1
while !arguments.isEmpty {
    let argument = arguments.removeFirst()
    switch argument {
    case "--words": words = next("TEXT")
    case "--timeout": timeout = UInt32(next("MS")) ?? { fail("--timeout: not a number") }()
    case "--stop-after": stopAfter = Int(next("MS")) ?? { fail("--stop-after: not a number") }()
    case "--times": times = Int(next("K")) ?? { fail("--times: not a number") }()
    default: positional.append(argument)
    }
}
func positional(_ index: Int, _ what: String) -> String {
    guard positional.count > index else { fail("\(what) is missing\n\(usage)") }
    return positional[index]
}

if let tool = becomes {
    guard access(tool, X_OK) == 0 else { fail("\(tool) cannot be run: errno \(errno)") }
    let unread = HolderConnection()
    unread.send(.version(HolderProtocol.version))
    unread.handedOver()
    say("sent as the unsigned tool; becoming the signed one by exec")
    var argv: [UnsafeMutablePointer<CChar>?] = [tool, "wait", "10"].map { (word: String) in strdup(word) }
    argv.append(nil)
    execv(tool, &argv)
    fail("\(tool) cannot be run: errno \(errno)")
}

let holder = HolderConnection()
holder.agree()

func keys() -> [ListedKey] {
    guard let keys = holder.call(.list).flatMap(Reply.readList) else { fail("no list") }
    return keys
}

func chosen() -> ListedKey {
    let keys = keys()
    guard let number = Int(positional(0, "N")), keys.indices.contains(number) else { fail("no key of that number") }
    return keys[number]
}

func line(_ blob: Data) -> String { "ecdsa-sha2-nistp256 \(blob.base64EncodedString())" }

/// The account of the key's keychain items: the SHA-256 of its public blob.
func account(_ blob: Data) -> String {
    "keychain account \(SHA256.hash(data: blob).map { String(format: "%02x", $0) }.joined())"
}

func told(_ body: Data?, signed: Bool) -> Ending? {
    guard let body else { return nil }
    guard let ending = Ending(body: body, signed: signed) else { fail("an ending that does not read") }
    switch ending {
    case .done(let signature): print(signature.map { "done, a signature of \($0.count) bytes" } ?? "done")
    case .declined: print("declined")
    case .closed(let cause): print(cause == .deadline ? "closed at the deadline" : "closed by stop")
    case .cannotAskNow: print("cannot ask now")
    case .failed(let reason, let domain, let code, let text): print("failed, \(reason): \(domain) \(code) \(text)")
    case .keyEnded: print("key ended")
    }
    return ending
}

func sign(_ key: ListedKey, _ data: Data) -> Ending? {
    let request = Request.sign(blob: key.blob, data: data, words: words, timeout: timeout)
    return told(holder.call(request, stopAfter: stopAfter), signed: true)
}

switch verb {
case "list":
    for (number, key) in keys().enumerated() {
        print("\(number): \(key.purpose), protection \(key.protection)\(key.ended ? ", ENDED" : "")")
        print("   \(line(key.blob)) \(String(decoding: key.meta, as: UTF8.self))")
        print("   \(account(key.blob))")
    }
case "create":
    let name = positional(0, "PURPOSE")
    guard let purpose = Purpose.allCases.first(where: { "\($0)" == name && $0 != .notKept }) else { fail(usage) }
    let request = Request.create(
        keyType: "ecdsa-p256", meta: Data(ours.utf8), protection: purpose.fitting, purpose: purpose)
    guard let blob = holder.call(request).flatMap(Reply.readCreated) else { exit(1) }
    print("made\n\(line(blob))\n\(account(blob))")
case "sign":
    let key = chosen()
    for _ in 0..<times {
        guard case .done? = sign(key, Data(repeating: 0x5a, count: 32)) else { exit(1) }
    }
case "sshsig":
    let key = chosen()
    let (namespace, path) = (positional(1, "NAMESPACE"), positional(2, "FILE"))
    guard let message = FileManager.default.contents(atPath: path) else { fail("\(path) cannot be read") }
    let fields = Wire.string(namespace) + Wire.string("") + Wire.string("sha512")
    let data = Data("SSHSIG".utf8) + fields + Wire.string(Data(SHA512.hash(data: message)))
    guard case .done(let signature?)? = sign(key, data) else { exit(1) }
    let blob = Data("SSHSIG".utf8) + Wire.u32(1) + Wire.string(key.blob) + fields + Wire.string(signature)
    let armoured = blob.base64EncodedString(options: [.lineLength76Characters, .endLineWithLineFeed])
    let text = "-----BEGIN SSH SIGNATURE-----\n\(armoured)\n-----END SSH SIGNATURE-----\n"
    do { try Data(text.utf8).write(to: URL(fileURLWithPath: path + ".sig")) } catch { fail("\(path).sig: \(error)") }
    print("wrote \(path).sig")
case "check":
    guard case .done? = told(holder.call(.check(words: words, timeout: timeout), stopAfter: stopAfter), signed: false)
    else { exit(1) }
case "retire":
    let key = chosen()
    guard key.meta == Data(ours.utf8) else { fail("this tool did not make that key: it is left as it is") }
    let request = Request.retire(blob: key.blob, words: words, timeout: timeout)
    guard case .done? = told(holder.call(request, stopAfter: stopAfter), signed: false) else { exit(1) }
default:
    fail(usage)
}
