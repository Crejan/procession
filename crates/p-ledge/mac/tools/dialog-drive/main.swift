// Speaks to a dialog program by hand, for the looks only a person can take. It starts the program it is given, sends
// one sample request and prints what comes back. It holds no key and reads nothing but its arguments.

import Foundation

let usage = """
    usage: pledge-dialog-drive PROGRAM SAMPLE [OPTIONS]
      short      a request as pledge shows one, a dozen lines
      long       many lines, long words, text in several scripts: more than a window holds
      refused    a value with a line break in it: the program must show nothing
    options: --timeout MS  --stop-after MS
    """

func fail(_ text: String) -> Never {
    FileHandle.standardError.write(Data("\(text)\n".utf8))
    exit(2)
}

func line(_ label: String, _ value: String) -> DialogLine { DialogLine(label: label, value: value) }

let short = [
    line("person", "jan"),
    line("agent", "d-7f3a91"),
    line("service", "player on studio-1.example"),
    line("action", "set nice"),
    line("parameter", "pid=4711"),
    line("parameter", "nice=10"),
    line("the agent's claim", "the render job starves the audio thread"),
    line("exposure", "reads nothing"),
    line("damage", "can be undone"),
    line("disruption", "slows one process"),
    line("deadline", "2026-12-01T14:05:00Z"),
]

/// Sixty parameters: among them one word of 512 characters, text in other scripts, and values that differ in one
/// character only.
func long() -> [DialogLine] {
    var lines = Array(short.prefix(4))
    lines.append(line("parameter", "path=/srv/" + String(repeating: "a-very-long-directory-name/", count: 18) + "end"))
    lines.append(line("parameter", String(repeating: "0123456789abcdef", count: 32)))
    lines.append(line("parameter", "name=Zürich, Øresund, Łódź, 東京都, Αθήνα, Санкт-Петербург"))
    lines.append(line("parameter", "target=l1lI1l0OoO0 (one, small L, capital i, zero, capital o)"))
    for number in 5...60 {
        lines.append(line("parameter", "option-\(number)=value number \(number) of sixty"))
    }
    lines.append(line("the agent's claim", String(repeating: "this claim is two hundred characters long. ", count: 5)))
    lines.append(contentsOf: short.suffix(4))
    lines.append(line("note", "the last line: if this is in view, every line was reachable"))
    return lines
}

var arguments = Array(CommandLine.arguments.dropFirst())
func next(_ what: String) -> String {
    guard !arguments.isEmpty else { fail("\(what) is missing\n\(usage)") }
    return arguments.removeFirst()
}

signal(SIGPIPE, SIG_IGN)
let program = next("PROGRAM")
let sample = next("SAMPLE")
var timeout: UInt32 = 60_000
var stopAfter: Int?
while !arguments.isEmpty {
    switch arguments.removeFirst() {
    case "--timeout": timeout = UInt32(next("MS")) ?? { fail("--timeout: not a number") }()
    case "--stop-after": stopAfter = Int(next("MS")) ?? { fail("--stop-after: not a number") }()
    default: fail(usage)
    }
}

let lines: [DialogLine]
switch sample {
case "short": lines = short
case "long": lines = long()
case "refused": lines = short + [line("parameter", "one line\nand what looks like another")]
default: fail(usage)
}
let show = DialogShow(
    version: DialogProtocol.version, timeout: timeout, title: "an agent asks for this to be carried out", lines: lines)

let process = Process()
let input = Pipe()
let output = Pipe()
process.executableURL = URL(fileURLWithPath: program)
process.standardInput = input
process.standardOutput = output
do { try process.run() } catch { fail("\(program) cannot be started: \(error.localizedDescription)") }

let started = Date()
func after() -> String { String(format: "after %.1f s:", Date().timeIntervalSince(started)) }

func send(_ request: DialogRequest) {
    input.fileHandleForWriting.write(DialogProtocol.frame(request.message))
}

/// `count` bytes; nil if the program's output ends before.
func take(_ count: Int) -> Data? {
    var bytes = Data()
    while bytes.count < count {
        let part = output.fileHandleForReading.readData(ofLength: count - bytes.count)
        if part.isEmpty { return nil }
        bytes += part
    }
    return bytes
}

print("\(lines.count) lines, timeout \(timeout) ms")
send(.show(show))
if let stopAfter {
    DispatchQueue.global().asyncAfter(deadline: .now() + .milliseconds(stopAfter)) {
        print("\(after()) stop")
        send(.stop)
    }
}
while true {
    guard let header = take(4) else {
        process.waitUntilExit()
        print("\(after()) the program ended without an answer (status \(process.terminationStatus))")
        exit(1)
    }
    let length = header.reduce(0) { ($0 << 8) | Int($1) }
    guard (1...DialogProtocol.maxFromDialog).contains(length), let message = take(length),
        let answer = DialogAnswer(message: message)
    else { fail("\(after()) a message that does not read") }
    switch answer {
    case .showing(let version):
        print("\(after()) showing, version \(version)")
    case .declined:
        print("\(after()) declined")
        exit(0)
    case .closed(let cause):
        switch cause {
        case .deadline: print("\(after()) closed at the deadline")
        case .stop: print("\(after()) closed by stop")
        case .window: print("\(after()) closed by the person")
        }
        exit(0)
    }
}
