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

/// The directory of this program: src, tests and, one above, doc.
let macDirectory = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()

func fileText(_ path: String) -> String {
    guard let text = try? String(contentsOf: macDirectory.appendingPathComponent(path), encoding: .utf8) else {
        Harness.fail("cannot read \(path)")
        return ""
    }
    return text
}
