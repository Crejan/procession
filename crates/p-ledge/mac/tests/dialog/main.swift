import Foundation

dialogCodecTests()
dialogSourceTests()
print("\(Harness.ran) tests, \(Harness.failed) failures")
exit(Harness.failed == 0 ? 0 : 1)
