// Speaks to a key holder by hand, for the checks only a person can make. It starts the program it is given, says what
// it is told to and prints what comes back. It holds no key and touches no keychain.

import CryptoKit
import Foundation

let usage = """
    usage: pledge-key-holder-drive PROGRAM VERB ...
      list                           every key, with the number the other verbs take
      create PURPOSE                 bound shared confirmed automatic delegation connection
      sign N [OPTIONS]               32 test bytes; --times K for K signatures
      sshsig N NAMESPACE FILE        FILE.sig, for `ssh-keygen -Y verify`
      check [OPTIONS]                a presence check without a signature
      retire N [OPTIONS]             only a key this tool made
    options: --words TEXT  --timeout MS  --stop-after MS
    """

func fail(_ text: String) -> Never {
    FileHandle.standardError.write(Data("\(text)\n".utf8))
    exit(2)
}

/// What marks a key as made by hand, in its description.
let ours = "made by hand with pledge-key-holder-drive"

final class HolderProcess {
    private let process = Process()
    private let input = Pipe()
    private let output = Pipe()

    init(_ program: String) {
        process.executableURL = URL(fileURLWithPath: program)
        process.standardInput = input
        process.standardOutput = output
        do { try process.run() } catch { fail("\(program) cannot be started: \(error.localizedDescription)") }
        guard let version = call(.version(HolderProtocol.version)).flatMap(Reply.readVersion),
            version.version == HolderProtocol.version
        else { fail("the holder does not speak version \(HolderProtocol.version)") }
        print("version \(version.version), asks: \(version.asks)")
    }

    private func read(_ count: Int) -> Data {
        var bytes = Data()
        while bytes.count < count {
            let part = output.fileHandleForReading.readData(ofLength: count - bytes.count)
            if part.isEmpty {
                process.waitUntilExit()
                fail("the holder ended (status \(process.terminationStatus))")
            }
            bytes += part
        }
        return bytes
    }

    func send(_ request: Request) {
        input.fileHandleForWriting.write(HolderProtocol.frame(request.message))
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
        let length = read(4).reduce(0) { ($0 << 8) | Int($1) }
        let reply = Reply(message: read(length))
        if case .version = request {} else if case .list = request {} else {
            print(String(format: "after %.1f s:", Date().timeIntervalSince(started)), terminator: " ")
        }
        switch reply {
        case .ok(let body)?: return body
        case .error(let text)?:
            print("error: \(text)")
            return nil
        case nil: fail("a reply that does not read")
        }
    }
}

var arguments = Array(CommandLine.arguments.dropFirst())
func next(_ what: String) -> String {
    guard !arguments.isEmpty else { fail("\(what) is missing\n\(usage)") }
    return arguments.removeFirst()
}

signal(SIGPIPE, SIG_IGN)
let program = next("PROGRAM")
let verb = next("VERB")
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

let holder = HolderProcess(program)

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
