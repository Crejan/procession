// What the system reports, and the one table that turns it into an ending: ../../doc/holder-protocol.md, section 5.1.

import Foundation

/// An error as the system gave it: only domain and code together mean anything.
struct SystemError: Error, Equatable {
    let domain: String
    let code: Int64
    let text: String

    init(domain: String, code: Int64, text: String) {
        self.domain = domain
        self.code = code
        self.text = text
    }

    init(_ error: Error) {
        let error = error as NSError
        self.init(domain: error.domain, code: Int64(error.code), text: error.localizedDescription)
    }

    /// A failure of the holder itself, without a system error.
    static func holder(_ text: String) -> SystemError {
        SystemError(domain: "pledge-holder", code: 0, text: text)
    }
}

enum Endings {
    private struct Pair: Hashable {
        let domain: String
        let code: Int64
    }

    private enum Meaning {
        case declined
        case invalidated
        case cannotAskNow
        case notRecognised
        case keyEnded
    }

    private static let authentication = "com.apple.LocalAuthentication"

    /// Every pair that was observed. Any other is failed, with its domain and code.
    private static let table: [Pair: Meaning] = [
        Pair(domain: authentication, code: -2): .declined,
        Pair(domain: authentication, code: -9): .invalidated,
        Pair(domain: authentication, code: -4): .cannotAskNow,
        Pair(domain: authentication, code: -1): .notRecognised,
        Pair(domain: "CryptoTokenKit", code: -3): .keyEnded,
    ]

    /// The ending of a call that gave `error`; `closed`: why the holder itself had ended the prompt, if it had.
    static func of(_ error: SystemError, closed: Closing?) -> Ending {
        switch table[Pair(domain: error.domain, code: error.code)] {
        case .declined?: return .declined
        case .invalidated?: return closed.map(Ending.closed) ?? failed(error)
        case .cannotAskNow?: return .cannotAskNow
        case .notRecognised?:
            return .failed(.notRecognised, domain: error.domain, code: error.code, text: error.text)
        case .keyEnded?: return .keyEnded
        case nil: return failed(error)
        }
    }

    static func failed(_ error: SystemError) -> Ending {
        .failed(.system, domain: error.domain, code: error.code, text: error.text)
    }
}
