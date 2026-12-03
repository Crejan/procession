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
        expectEqual(occurrences("kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly", shipped), [signer: 1], "the class")
        expectEqual(occurrences("kSecAttrAccessible", shipped), [signer: 1], "no other class")
        expectEqual(occurrences("AllowableReuseDuration = 0", shipped), [signer: 1], "a touch is not reused")
    }

    Harness.test("no_handle_goes_anywhere_but_into_its_keychain_item") {
        for word in [
            "FileManager", "createFile", "forWriting", "fopen", "open(", ".write(to", "UserDefaults", "Archiver",
            "Pasteboard", "NSLog", "os_log", "Logger", "print(", "dump(", "syslog", "base64", "URLSession", "socket(",
        ] {
            expectEqual(occurrences(word, shipped), [:], "a way out: \(word)")
        }
        expectEqual(occurrences("FileHandle", shipped), ["src/Holder.swift": 1], "standard error, for lines of diagnosis")
        expectEqual(occurrences("Darwin.write(", shipped), ["src/Server.swift": 1], "the pipe")
        expectEqual(occurrences("dataRepresentation", shipped).keys.sorted(), ["src/real/SecureEnclaveSigner.swift"])
        expectEqual(occurrences("dataRepresentation", shipped).values.reduce(0, +), 2, "the handle, out of and into a key")
        let store = "src/KeyStore.swift"
        expectEqual(occurrences("Service.secret", shipped).keys.sorted(), [store], "the holder's secret stays in the store")
        expectEqual(occurrences("SystemRandomNumberGenerator()", shipped), [store: 1], "and is made in one place")
        expectEqual(occurrences("keychain.add(Service.secret", shipped), [store: 1], "with a key, never alone")
    }

    Harness.test("an_item_is_made_only_with_the_access_list_of_this_program") {
        let keychain = "src/real/LoginKeychain.swift"
        expectEqual(occurrences("SecItemAdd(", shipped), [keychain: 1])
        expectEqual(occurrences("kSecAttrAccess as", shipped), [keychain: 1], "the access list")
        expectEqual(occurrences("SecTrustedApplicationCreateFromPath(nil,", shipped), [keychain: 1], "of this program")
        expectEqual(occurrences("[program] as CFArray", shipped), [keychain: 1], "and nobody else")
        expectEqual(occurrences("SecKeychainSetUserInteractionAllowed(false)", shipped), [keychain: 1], "no dialog")
        for word in ["SecItemUpdate", "AccessGroup", "Synchronizable", "UserInteractionAllowed(true)"] {
            expectEqual(occurrences(word, shipped), [:], word)
        }
        expectEqual(occurrences("LoginKeychain(", real), ["src/real/Parts.swift": 1])
        expectEqual(occurrences("let build = try SignedBuild(team: signingTeam)", real), ["src/real/Parts.swift": 1])
        expectEqual(occurrences("LoginKeychain(build)", real), ["src/real/Parts.swift": 1],
                    "opened only by a build that has shown its signature")
    }

    Harness.test("the_keychain_is_opened_only_after_a_caller_passed") {
        let main = fileText("src/main.swift")
        let (accepted, opened) = (main.range(of: "Entry.accept("), main.range(of: "start.holder()"))
        expect(accepted != nil && opened != nil && accepted!.upperBound < opened!.lowerBound, "the order in main.swift")
        expectEqual(occurrences("start.holder()", shipped), ["src/main.swift": 1])
        expectEqual(occurrences("Start(caller: caller) {", real), ["src/real/Parts.swift": 1], "the keychain is in holder")
        expectEqual(occurrences("CallerSignature(team: signingTeam, identifier: callerIdentifier)", real),
                    ["src/real/Parts.swift": 1], "the real program asks the token")
    }

    Harness.test("nothing_at_run_time_chooses_the_fake_or_anything_else") {
        for word in ["getenv", "environment", "ProcessInfo", "UserDefaults", "#if", "dlopen", "Bundle"] {
            expectEqual(occurrences(word, all), [:], word)
        }
        expectEqual(occurrences("CommandLine", all), ["src/main.swift": 1], "only to refuse arguments")
        expectEqual(occurrences("Fake", shipped), [:], "the fake outside its directory")
        expectEqual(occurrences("import LocalAuthentication", all).keys.sorted(), ["src/real/SecureEnclaveSigner.swift"])
        expect(occurrences("import Security", all).keys.allSatisfy { $0.hasPrefix("src/real/") }, "Security outside real/")
    }
}
