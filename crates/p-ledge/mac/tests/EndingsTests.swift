import Foundation

private let authentication = "com.apple.LocalAuthentication"
private let token = "CryptoTokenKit"

private func ending(_ domain: String, _ code: Int64, closed: Closing? = nil) -> Ending {
    Endings.of(SystemError(domain: domain, code: code, text: "t"), closed: closed)
}

private func failed(_ reason: FailReason, _ domain: String, _ code: Int64) -> Ending {
    .failed(reason, domain: domain, code: code, text: "t")
}

func endingsTests() {
    Harness.test("each_observed_pair_has_the_ending_of_the_page") {
        expectEqual(ending(authentication, -2), .declined)
        expectEqual(ending(authentication, -4), .cannotAskNow)
        expectEqual(ending(authentication, -1), failed(.notRecognised, authentication, -1))
        expectEqual(ending(token, -3), .keyEnded)
    }

    Harness.test("an_invalidation_is_closed_only_if_the_holder_caused_it") {
        expectEqual(ending(authentication, -9, closed: .deadline), .closed(.deadline))
        expectEqual(ending(authentication, -9, closed: .stop), .closed(.stop))
        expectEqual(ending(authentication, -9), failed(.system, authentication, -9))
        // What the person or the system said counts, also where the holder was closing.
        expectEqual(ending(authentication, -2, closed: .stop), .declined)
        expectEqual(ending(authentication, -10, closed: .stop), failed(.system, authentication, -10))
    }

    Harness.test("a_pair_the_table_does_not_know_is_failed_with_domain_and_code") {
        let known: [String: Set<Int64>] = [authentication: [-1, -2, -4, -9], token: [-3]]
        let domains = [authentication, token, NSOSStatusErrorDomain, NSPOSIXErrorDomain, "pledge-holder", ""]
        for domain in domains + [authentication + " ", authentication.lowercased()] {
            for code in Array(-40...40) + Array(-1010 ... -990) + [-25300, -128, Int64.min, Int64.max]
            where known[domain]?.contains(code) != true {
                for closed in [nil, Closing.deadline, .stop] {
                    expectEqual(
                        ending(domain, code, closed: closed), failed(.system, domain, code), "\(domain) \(code)")
                }
            }
        }
    }
}
