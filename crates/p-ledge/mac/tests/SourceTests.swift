import Foundation

/// What no run shows: the sources themselves.
private struct Source {
    let path: String
    let text: String

    var lines: [String] { text.components(separatedBy: "\n") }

    func count(_ word: String) -> Int { text.components(separatedBy: word).count - 1 }
}

/// The Swift files under `directory`, comments taken out.
private func sources(_ directory: String) -> [Source] {
    let root = macDirectory.appendingPathComponent(directory)
    let names = (FileManager.default.enumerator(atPath: root.path)?.allObjects as? [String] ?? []).sorted()
    let found = names.filter { $0.hasSuffix(".swift") }.map { name -> Source in
        let lines = fileText("\(directory)/\(name)").components(separatedBy: "\n").map {
            $0.trimmingCharacters(in: .whitespaces).hasPrefix("//") ? "" : $0
        }
        return Source(path: "\(directory)/\(name)", text: lines.joined(separator: "\n"))
    }
    expect(!found.isEmpty, "no source in \(directory)")
    return found
}

/// How often `word` stands in which files.
private func occurrences(_ word: String, _ sources: [Source]) -> [String: Int] {
    Dictionary(uniqueKeysWithValues: sources.map { ($0.path, $0.count(word)) }.filter { $0.1 > 0 })
}

func sourceTests() {
    let all = sources("src")
    let real = all.filter { $0.path.hasPrefix("src/real/") }
    let shipped = all.filter { !$0.path.hasPrefix("src/fake/") }

    Harness.test("nothing_holds_a_context_or_a_key_loaded_with_one") {
        for source in shipped {
            for line in source.lines {
                // Members and globals; what is declared inside a function is gone when it returns.
                let indent = line.prefix { $0 == " " }.count
                let words = line.split { !$0.isLetter && !$0.isNumber && $0 != "." && $0 != "_" }.map(String.init)
                guard indent <= 4, words.contains("let") || words.contains("var") else { continue }
                for word in ["LAContext", "PresenceContext", "S.Context", "Context", "PrivateKey", "SecKey", "Handle"] {
                    expect(
                        !words.contains { $0 == word || $0.hasSuffix("." + word) }, "\(source.path) keeps a \(word): \(line)")
                }
            }
        }
        let signer = "src/real/SecureEnclaveSigner.swift"
        expectEqual(occurrences("LAContext()", shipped), [signer: 1], "contexts are made in one place")
        expectEqual(occurrences("Signing.PrivateKey(", shipped), [signer: 2], "keys are made and loaded in one place")
        expectEqual(occurrences("freshContext(", shipped.filter { $0.path != signer }).filter { $0.key != "src/Signer.swift" },
                    ["src/Holder.swift": 1], "contexts are asked for in one place")
    }

    Harness.test("no_key_is_made_with_touch_id_only_or_bound_to_the_fingers") {
        for word in [
            "biometry", "deviceOwnerAuthenticationWithBiometrics", "WhenUnlocked", "AccessibleAlways", "devicePasscode",
            "touchIDAuthenticationMaximum",
        ] {
            for source in all + sources("tools") {
                expect(source.text.range(of: word, options: .caseInsensitive) == nil, "\(source.path) says \(word)")
            }
        }
        let signer = "src/real/SecureEnclaveSigner.swift"
        expectEqual(occurrences(".userPresence", shipped), [signer: 1], "presence")
        expectEqual(occurrences(".privateKeyUsage", shipped), [signer: 1], "the key's use")
        let keychain = "src/real/GroupKeychain.swift"
        expectEqual(
            occurrences("kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly", shipped), [signer: 1, keychain: 1], "the class")
        // The attribute of an item names the word once more.
        expectEqual(occurrences("kSecAttrAccessible", shipped), [signer: 1, keychain: 2], "no other class")
        expectEqual(occurrences("AllowableReuseDuration = 0", shipped), [signer: 1], "a touch is not reused")
    }

    Harness.test("no_handle_goes_anywhere_but_into_its_keychain_item") {
        for word in [
            "FileManager", "createFile", "forWriting", "fopen", "open(", ".write(to", "UserDefaults", "Archiver",
            "Pasteboard", "NSLog", "os_log", "print(", "dump(", "syslog", "base64", "URLSession", "socket(",
        ] {
            expectEqual(occurrences(word, shipped), [:], "a way out: \(word)")
        }
        expectEqual(occurrences("FileHandle", shipped), ["src/Log.swift": 1], "standard error, for lines of diagnosis")
        expectEqual(occurrences("Logger(", shipped), ["src/real/SystemLog.swift": 1], "and the unified log")
        expectEqual(occurrences("xpc_connection_send_message(", shipped), ["src/real/XpcService.swift": 1], "the connection")
        expectEqual(occurrences("dataRepresentation", shipped).keys.sorted(), ["src/real/SecureEnclaveSigner.swift"])
        expectEqual(occurrences("dataRepresentation", shipped).values.reduce(0, +), 2, "the handle, out of and into a key")
        let store = "src/KeyStore.swift"
        expectEqual(occurrences("Service.secret", shipped).keys.sorted(), [store], "the holder's secret stays in the store")
        expectEqual(occurrences("SystemRandomNumberGenerator()", shipped), [store: 1], "and is made in one place")
        expectEqual(occurrences("keychain.add(Service.secret", shipped), [store: 1], "with a key, never alone")
    }

    Harness.test("every_item_lies_in_the_holders_group_of_the_data_protection_keychain") {
        let keychain = "src/real/GroupKeychain.swift"
        expectEqual(occurrences("SecItemAdd(", shipped), [keychain: 1])
        expectEqual(occurrences("SecItemCopyMatching(", shipped), [keychain: 3])
        expectEqual(occurrences("SecItemDelete(", shipped), [keychain: 1])
        expectEqual(occurrences("kSecClass as String", shipped), [keychain: 1], "every query is made in one place")
        expectEqual(occurrences("kSecUseDataProtectionKeychain as String: true", shipped), [keychain: 1], "which keychain")
        expectEqual(occurrences("kSecAttrAccessGroup as String: group", shipped), [keychain: 1], "the group")
        expectEqual(occurrences("kSecAttrSynchronizable as String: false", shipped), [keychain: 1], "never elsewhere")
        for word in [
            "SecItemUpdate", "SecKeychain", "SecAccessCreate", "SecTrustedApplication", "kSecAttrAccess as",
            "kSecUseDataProtectionKeychain as String: false", "kSecAttrSynchronizableAny",
        ] {
            expectEqual(occurrences(word, shipped), [:], word)
        }
        expectEqual(occurrences("GroupKeychain(", real), ["src/real/main.swift": 1])
        expectEqual(occurrences("GroupKeychain(build)", real), ["src/real/main.swift": 1],
                    "opened only by a build that has shown its signature")
        expectEqual(occurrences("try SignedBuild(team: signingTeam)", real), ["src/real/main.swift": 1])
    }

    Harness.test("nothing_is_registered_before_the_build_and_the_argument_are_found_good") {
        let main = fileText("src/real/main.swift")
        let (signed, role) = (main.range(of: "try SignedBuild("), main.range(of: "Role(arguments:"))
        let served = main.range(of: "XpcService.serve(")
        expect(signed != nil && role != nil && served != nil, "the three in main.swift")
        if let signed, let role, let served {
            expect(signed.upperBound < role.lowerBound && role.upperBound < served.lowerBound, "the order")
        }
        expectEqual(occurrences("xpc_connection_create_mach_service(", shipped), ["src/real/XpcService.swift": 1])
    }

    Harness.test("xpc_has_the_requirement_on_pledge_before_anything_of_a_connection_is_delivered") {
        let service = "src/real/XpcService.swift"
        let text = fileText(service)
        let accept = text.range(of: "private static func accept(").map { String(text[$0.lowerBound...]) } ?? ""
        let required = accept.range(of: "xpc_connection_set_peer_code_signing_requirement(connection, requirement)")
        let resumed = accept.range(of: "xpc_connection_resume(connection)")
        expect(required != nil && resumed != nil && required!.upperBound < resumed!.lowerBound, "the order")
        expectEqual(occurrences("xpc_connection_set_peer_code_signing_requirement(", shipped), [service: 1])
        expectEqual(occurrences("service.delivered(", shipped), [service: 1], "messages come in one way")
        expectEqual(occurrences("requirement: PeerRequirement.onPledge(", real), ["src/real/main.swift": 1])
    }

    Harness.test("nothing_at_run_time_chooses_the_fake_or_anything_else") {
        // Not the bare word: the name of an entitlement the requirement refuses holds it.
        for word in ["getenv", ".environment", "environ[", "ProcessInfo", "UserDefaults", "#if", "dlopen", "Bundle"] {
            expectEqual(occurrences(word, all), [:], word)
        }
        expectEqual(
            occurrences("CommandLine", all), ["src/fake/main.swift": 1, "src/real/main.swift": 1], "only for the argument")
        expectEqual(occurrences("Fake", shipped), [:], "the fake outside its directory")
        expectEqual(occurrences("import LocalAuthentication", all).keys.sorted(), ["src/real/SecureEnclaveSigner.swift"])
        for module in ["import Security", "import XPC", "import os"] {
            expect(occurrences(module, all).keys.allSatisfy { $0.hasPrefix("src/real/") }, "\(module) outside real/")
        }
    }
}
