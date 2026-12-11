import Foundation

/// A test is named as the property it protects; `failed` counts over all of them.
enum Harness {
    static var ran = 0
    static var failed = 0
    private static var current = ""
    private static let lock = NSLock()

    static func test(_ name: String, _ body: () -> Void) {
        current = name
        ran += 1
        let before = failed
        autoreleasepool { body() }
        print("\(failed == before ? "ok  " : "FAIL") \(name)")
    }

    static func fail(_ text: String) {
        lock.lock()
        failed += 1
        lock.unlock()
        FileHandle.standardError.write(Data("     \(current): \(text)\n".utf8))
    }
}

func expect(_ holds: Bool, _ text: @autoclosure () -> String, line: UInt = #line) {
    if !holds { Harness.fail("line \(line): \(text())") }
}

func expectEqual<T: Equatable>(_ found: T, _ wanted: T, _ what: String = "", line: UInt = #line) {
    if found != wanted { Harness.fail("line \(line): \(what) found \(found), wanted \(wanted)") }
}

/// The hang guard of the Swift tests, in seconds: the one ceiling on a wait for what must come. It only turns a wait that
/// never ends into a failure that names what was waited for.
let hangGuard = 120.0

/// Waits for `signal`; a failure that names `what` if it never comes.
func expectSignal(_ signal: DispatchSemaphore, _ what: String, line: UInt = #line) {
    expect(signal.wait(timeout: .now() + hangGuard) == .success, "never came: \(what)", line: line)
}

/// Waits until `holds`; a failure that names `what` if it never does.
func eventually(_ what: String, line: UInt = #line, _ holds: () -> Bool) {
    let until = Date(timeIntervalSinceNow: hangGuard)
    while !holds() {
        if Date() >= until { return Harness.fail("line \(line): never came: \(what)") }
        usleep(2_000)
    }
}

/// Milliseconds of a message or of a call whose clock the test moves: no time that passes.
func millis(_ number: UInt32) -> UInt32 { number }

/// A clock a test moves, in nanoseconds.
final class Hand {
    private let lock = NSLock()
    private var at: UInt64 = 1

    var now: () -> UInt64 { { self.lock.withLock { self.at } } }

    func advance(_ milliseconds: UInt32) { lock.withLock { at += UInt64(milliseconds) * 1_000_000 } }
}

/// The directory of this program: src, tests and, one above, doc.
let macDirectory = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()

func fileText(_ path: String) -> String {
    guard let text = try? String(contentsOf: macDirectory.appendingPathComponent(path), encoding: .utf8) else {
        Harness.fail("cannot read \(path)")
        return ""
    }
    return text
}
