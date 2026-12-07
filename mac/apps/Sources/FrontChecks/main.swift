// The checks of the part of the apps that needs no Apple framework.
//
//   swift run front-checks [--pledge PATH_OF_A_BUILT_PLEDGE]
//
// Without --pledge the checks against a real `pledge serve` are SKIPPED, and said so. Everything the run makes is in a
// directory of its own under TMPDIR, which it removes.
import Foundation
#if canImport(Darwin)
import Darwin
#else
import Glibc
#endif

var arguments = Array(CommandLine.arguments.dropFirst())
var pledge: String?
if arguments.count == 2 && arguments[0] == "--pledge" {
    pledge = URL(fileURLWithPath: arguments[1]).path
    arguments = []
}
guard arguments.isEmpty else {
    print("usage: swift run front-checks [--pledge PATH_OF_A_BUILT_PLEDGE]")
    exit(2)
}

let base = ProcessInfo.processInfo.environment["TMPDIR"] ?? "/tmp"
var template = Array(((base.hasSuffix("/") ? base : base + "/") + "pac-XXXXXX").utf8CString)
guard let made = template.withUnsafeMutableBufferPointer({ mkdtemp($0.baseAddress!) }) else {
    print("cannot make a directory under \(base)")
    exit(2)
}
let scratch = String(cString: made)

clientChecks(scratch: scratch)
if let pledge {
    pledgeChecks(pledge: pledge, scratch: scratch)
} else {
    print("SKIPPED the checks against a real pledge serve: give --pledge PATH")
}

try? FileManager.default.removeItem(atPath: scratch)
print("\(Harness.ran) checks, \(Harness.failed) failures")
exit(Harness.failed == 0 ? 0 : 1)
