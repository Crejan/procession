import Foundation

/// A check is named as the property it protects; `failed` counts over all of them.
enum Harness {
    static var ran = 0
    static var failed = 0
    private static var current = ""

    static func check(_ name: String, _ body: () throws -> Void) {
        current = name
        ran += 1
        let before = failed
        do {
            try body()
        } catch {
            fail("threw \(error)")
        }
        print("\(failed == before ? "ok  " : "FAIL") \(name)")
        fflush(stdout)
    }

    static func fail(_ text: String) {
        failed += 1
        FileHandle.standardError.write(Data("     \(current): \(text)\n".utf8))
    }
}

func expect(_ holds: Bool, _ text: @autoclosure () -> String, line: UInt = #line) {
    if !holds { Harness.fail("line \(line): \(text())") }
}

func expectEqual<T: Equatable>(_ found: T, _ wanted: T, _ what: String = "", line: UInt = #line) {
    if found != wanted { Harness.fail("line \(line): \(what) found \(found), wanted \(wanted)") }
}

struct CheckFailed: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}
