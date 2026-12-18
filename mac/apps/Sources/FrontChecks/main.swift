// The checks of the part of the apps that needs no Apple framework.
//
//   swift run front-checks [--pledge PATH_OF_A_BUILT_PLEDGE] [--preserve PATH_OF_A_PRESERVE_WITH_THE_ENGINE]
//
// Without --pledge the checks against a real `pledge serve` are SKIPPED, and without --preserve those against a real
// `preserve serve`, and said so. On a Mac the latter are SKIPPED in any case. Everything the run makes is in a
// directory of its own under TMPDIR, which it removes.
import Foundation
#if canImport(Darwin)
import Darwin
#else
import Glibc
#endif

var arguments = Array(CommandLine.arguments.dropFirst())
var pledge: String?
var preserve: String?
while arguments.count >= 2 && (arguments[0] == "--pledge" || arguments[0] == "--preserve") {
    let path = URL(fileURLWithPath: arguments[1]).path
    if arguments[0] == "--pledge" { pledge = path } else { preserve = path }
    arguments.removeFirst(2)
}
guard arguments.isEmpty else {
    print("usage: swift run front-checks [--pledge PATH_OF_A_BUILT_PLEDGE] [--preserve PATH_OF_A_PRESERVE_WITH_THE_ENGINE]")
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
vpnChecks()
alertChecks()
settingsChecks()
windowChecks(scratch: scratch)
if let pledge {
    pledgeChecks(pledge: pledge, scratch: scratch)
} else {
    print("SKIPPED the checks against a real pledge serve: give --pledge PATH")
}
#if canImport(Darwin)
print("SKIPPED the checks against a real preserve serve: a Mac's preserve takes no local target")
#else
if let preserve {
    preserveChecks(preserve: preserve, scratch: scratch)
} else {
    print("SKIPPED the checks against a real preserve serve: give --preserve PATH")
}
#endif

try? FileManager.default.removeItem(atPath: scratch)
print("\(Harness.ran) checks, \(Harness.failed) failures")
exit(Harness.failed == 0 ? 0 : 1)
