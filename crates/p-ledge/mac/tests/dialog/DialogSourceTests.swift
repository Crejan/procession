import Foundation

/// The Swift files under `directory`, by their path, comments taken out.
private func sources(_ directory: String) -> [String: String] {
    let root = macDirectory.appendingPathComponent(directory)
    let names = (FileManager.default.enumerator(atPath: root.path)?.allObjects as? [String] ?? []).sorted()
    var found: [String: String] = [:]
    for name in names where name.hasSuffix(".swift") {
        let lines = fileText("\(directory)/\(name)").components(separatedBy: "\n").map {
            $0.trimmingCharacters(in: .whitespaces).hasPrefix("//") ? "" : $0
        }
        found["\(directory)/\(name)"] = lines.joined(separator: "\n")
    }
    expect(!found.isEmpty, "no source in \(directory)")
    return found
}

/// How often `word` stands in which files.
private func occurrences(_ word: String, _ sources: [String: String]) -> [String: Int] {
    sources.mapValues { $0.components(separatedBy: word).count - 1 }.filter { $0.value > 0 }
}

/// What no run shows: the sources themselves.
func dialogSourceTests() {
    let all = sources("dialog")
    let shipped = all.filter { !$0.key.hasPrefix("dialog/scripted/") }
    let window = "dialog/window/Window.swift"

    Harness.test("the_dialog_program_reaches_no_network_no_file_and_no_keychain") {
        for word in [
            "URLSession", "socket(", "connect(", "FileManager", "FileHandle", "fopen", "open(", ".write(to",
            "contentsOf", "UserDefaults", "Archiver", "Pasteboard", "NSLog", "os_log", "Logger", "print(", "syslog",
            "Security", "SecItem", "SecKey", "LocalAuthentication", "LAContext", "CryptoKit", "Process(", "NSWorkspace",
            "NSTask", "posix_spawn",
        ] {
            expectEqual(occurrences(word, all), [:], "a way out: \(word)")
        }
        let session = "dialog/DialogSession.swift"
        expectEqual(occurrences("Darwin.write(", shipped), [session: 2], "the pipe, and standard error for diagnosis")
        expectEqual(occurrences("Darwin.read(", all), [session: 1], "the pipe")
        let imports = Set(all.values.flatMap { $0.components(separatedBy: "\n") }.filter { $0.hasPrefix("import ") })
        expectEqual(imports, ["import Foundation", "import AppKit"], "what is imported")
        expectEqual(occurrences("import AppKit", all), [window: 1], "the window in one place")
    }

    Harness.test("the_window_has_one_button_and_nothing_in_it_approves") {
        expectEqual(occurrences("NSButton(", shipped), [window: 1], "one button")
        expectEqual(occurrences("#selector(decline(_:))", shipped), [window: 1], "and it declines")
        expectEqual(occurrences("session.end(", shipped), [window: 2], "the button and the closed window")
        expectEqual(occurrences("session.end(.declined)", shipped), [window: 1])
        expectEqual(occurrences("session.end(.closed(.window))", shipped), [window: 1])
        for word in ["keyEquivalent", "NSAlert", "NSMenu", "NSTextView", "isEditable = true", "isSelectable = true", "http"] {
            expectEqual(occurrences(word, shipped), [:], word)
        }
        // What can be said at all: three messages, none of which agrees.
        let messages = all["dialog/DialogMessages.swift"] ?? ""
        let said = messages.components(separatedBy: "enum DialogAnswer").last ?? ""
        let cases = said.components(separatedBy: "\n").map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { $0.hasPrefix("case ") && !$0.contains(":") }
        expectEqual(cases, ["case showing(UInt32)", "case declined", "case closed(DialogCause)"], "what a dialog says")
    }

    Harness.test("nothing_at_run_time_chooses_the_window_or_the_script") {
        for word in ["getenv", "environment", "ProcessInfo", "#if", "dlopen", "Bundle"] {
            expectEqual(occurrences(word, all), [:], word)
        }
        expectEqual(occurrences("CommandLine", all), ["dialog/main.swift": 1], "only to refuse arguments")
        expectEqual(occurrences("Script", shipped), [:], "the script outside its directory")
        expectEqual(occurrences("SCRIPTED", shipped), [:], "the script outside its directory")
    }
}
