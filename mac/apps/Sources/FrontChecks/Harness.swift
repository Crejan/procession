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

/// The hang guard of these checks, in seconds: the one ceiling on a wait for what must come. It only turns a wait that
/// never ends into a failure that names what was waited for.
let hangGuard = 120.0

func hangGuardDate() -> Date { Date(timeIntervalSinceNow: hangGuard) }

func hangGuardTime() -> DispatchTime { .now() + hangGuard }

/// Looks until `ready`, for what nothing announces. The pause decides nothing; false only past the hang guard.
func awaited(_ ready: () throws -> Bool) rethrows -> Bool {
    let hangGuardAt = hangGuardDate()
    while try !ready() {
        if Date() > hangGuardAt { return false }
        usleep(50_000)
    }
    return true
}

struct CheckFailed: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}
