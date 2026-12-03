import Foundation

signal(SIGPIPE, SIG_IGN)
codecTests()
endingsTests()
serverTests()
callerTests()
holderTests()
plantedKeyTests()
sourceTests()
print("\(Harness.ran) tests, \(Harness.failed) failures")
exit(Harness.failed == 0 ? 0 : 1)
