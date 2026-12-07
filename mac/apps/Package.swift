// swift-tools-version:5.9
// SPDX-License-Identifier: MIT OR Apache-2.0
// The Mac front ends of procession (doc/adr/mac-apps-from-atticus-behind-the-sockets.md): one package with what both
// apps need and one target per app. README.md says what builds where.
import PackageDescription

// What needs no Apple framework: it builds and is checked on any system that has a Swift compiler.
var products: [Product] = [
    .executable(name: "front-checks", targets: ["FrontChecks"]),
]
var targets: [Target] = [
    // The socket client both apps share: the line transport, JSON values and text that came from outside.
    .target(name: "SocketClient"),
    // pledge's side of control.sock, as values: no view in it.
    .target(name: "PledgeModel", dependencies: ["SocketClient"]),
    // A program and not a test target, so that it runs with the Command Line Tools, which have no XCTest.
    .executableTarget(name: "FrontChecks", dependencies: ["SocketClient", "PledgeModel"]),
]

#if os(macOS)
products.append(.executable(name: "pledge-app", targets: ["PledgeApp"]))
targets += [
    // The components and the window and menu bar frame both apps share.
    .target(name: "AppFrame", dependencies: ["SocketClient"]),
    .executableTarget(name: "PledgeApp", dependencies: ["AppFrame", "PledgeModel", "SocketClient"]),
]
#endif

let package = Package(
    name: "procession-apps",
    // MenuBarExtra, Window and NavigationSplitView.
    platforms: [.macOS(.v13)],
    products: products,
    targets: targets
)
