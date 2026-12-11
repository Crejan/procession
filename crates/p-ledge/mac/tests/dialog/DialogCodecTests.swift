import Foundation

/// The hex blocks of the page's section 9, by their example names.
private func pageExamples() -> [String: Data] {
    var examples: [String: Data] = [:]
    var name = ""
    var inHex = false
    for line in fileText("../doc/dialog-protocol.md").components(separatedBy: "\n") {
        if line.hasPrefix("#### Example: ") {
            name = String(line.dropFirst("#### Example: ".count))
        } else if line == "```hex" {
            inHex = true
        } else if line == "```" {
            inHex = false
        } else if inHex {
            expect(examples[name] == nil, "two examples named \(name)")
            examples[name] = Data(line.split(separator: " ").map { UInt8($0, radix: 16)! })
        }
    }
    return examples
}

private let shown = DialogShow(
    version: 2, timeout: millis(60_000), title: "a request",
    lines: [DialogLine(label: "action", value: "restart"), DialogLine(label: "host", value: "a.example")])

private let shownWithAButton = DialogShow(
    version: 2, timeout: millis(60_000), title: "a request", lines: shown.lines, choices: ["Go on to the touch"])

private let requests: [(String, DialogRequest)] = [
    ("show", .show(shown)),
    ("show with a button", .show(shownWithAButton)),
    ("stop", .stop),
]

private let answers: [(String, DialogAnswer)] = [
    ("showing", .showing(2)),
    ("declined", .declined),
    ("chose the first button", .chose(0)),
    ("closed at the deadline", .closed(.deadline)),
    ("closed by stop", .closed(.stop)),
    ("closed by the person", .closed(.window)),
]

/// A show with one line, as bytes, whatever its texts are.
private func show(
    title: String = "t", label: String = "l", value: String = "v", timeout: UInt32 = 1, choices: [String] = []
) -> Data {
    DialogRequest.show(
        DialogShow(
            version: 2, timeout: timeout, title: title, lines: [DialogLine(label: label, value: value)],
            choices: choices)
    ).message
}

private func lines(_ count: Int) -> Data {
    let lines = Array(repeating: DialogLine(label: "l", value: ""), count: count)
    return DialogRequest.show(DialogShow(version: 2, timeout: millis(1), title: "t", lines: lines)).message
}

func dialogCodecTests() {
    Harness.test("the_bytes_on_the_dialog_pipe_are_those_of_the_page") {
        let page = pageExamples()
        expectEqual(page.count, 9, "examples on the page")
        let ours = requests.map { ($0.0, $0.1.message) } + answers.map { ($0.0, $0.1.message) }
        expectEqual(Set(ours.map(\.0)), Set(page.keys), "the names of the examples")
        for (name, message) in ours {
            expectEqual(DialogProtocol.frame(message), page[name] ?? Data(), "example \(name)")
        }
        let read = page.mapValues { Data($0.dropFirst(4)) }
        for (name, request) in requests {
            expectEqual(DialogRequest(message: read[name] ?? Data()), request, name)
        }
        for (name, answer) in answers {
            expectEqual(DialogAnswer(message: read[name] ?? Data()), answer, name)
        }
    }

    Harness.test("a_show_that_breaks_a_bound_or_holds_what_cannot_be_shown_is_no_show") {
        let most = (
            title: String(repeating: "t", count: DialogProtocol.maxTitle),
            label: String(repeating: "l", count: DialogProtocol.maxLabel),
            value: String(repeating: "v", count: DialogProtocol.maxValue)
        )
        expect(DialogRequest(message: show(title: most.title, label: most.label, value: most.value)) != nil, "the most")
        expect(DialogRequest(message: show(value: "")) != nil, "an empty value")
        expect(DialogRequest(message: lines(DialogProtocol.maxLines)) != nil, "the most lines")
        let longest = String(repeating: "b", count: DialogProtocol.maxChoice)
        expect(DialogRequest(message: show(choices: ["a", "b", longest])) != nil, "the most buttons")
        // Counted in bytes: one character too many, and one byte too many in two-byte characters.
        let broken: [(String, Data)] = [
            ("no title", show(title: "")),
            ("a title too long", show(title: most.title + "t")),
            ("a title too long in bytes", show(title: String(repeating: "\u{e9}", count: DialogProtocol.maxTitle / 2) + "t")),
            ("no label", show(label: "")),
            ("a label too long", show(label: most.label + "l")),
            ("a value too long", show(value: most.value + "v")),
            ("no line", lines(0)),
            ("too many lines", lines(DialogProtocol.maxLines + 1)),
            ("a timeout of 0", show(timeout: millis(0))),
            ("too many buttons", show(choices: ["a", "b", "c", "d"])),
            ("a button with no label", show(choices: [""])),
            ("a button label too long", show(choices: [longest + "b"])),
            ("a line break in a button label", show(choices: ["a\nb"])),
        ]
        for (what, message) in broken {
            expect(DialogRequest(message: message) == nil, what)
        }
        // A line break, a tab, a C1 control, two bidirectional marks, the two separators.
        for scalar in ["\n", "\t", "\u{85}", "\u{202e}", "\u{2066}", "\u{2028}", "\u{2029}"] {
            for message in [
                show(title: "a\(scalar)b"), show(label: "a\(scalar)b"), show(value: "a\(scalar)b"),
                show(choices: ["a\(scalar)b"]),
            ] {
                expect(DialogRequest(message: message) == nil, "U+\(String(scalar.unicodeScalars.first!.value, radix: 16))")
            }
        }
        expect(DialogRequest(message: show(value: "ordinary \u{fc} \u{65e5}\u{672c} \u{2713}")) != nil, "ordinary text")
        // Overlong, a surrogate, a lone continuation byte.
        for bytes in [[0xc0, 0x80], [0xed, 0xa0, 0x80], [0x80]] as [[UInt8]] {
            var message = Data([1]) + Wire.u32(2) + Wire.u32(1) + Wire.string("t") + Wire.u32(1)
            message += Wire.string("l") + Wire.string(Data(bytes)) + Wire.u32(0)
            expect(DialogRequest(message: message) == nil, "a value that is not UTF-8: \(bytes)")
            var button = Data([1]) + Wire.u32(2) + Wire.u32(1) + Wire.string("t") + Wire.u32(1)
            button += Wire.string("l") + Wire.string("v") + Wire.u32(1) + Wire.string(Data(bytes))
            expect(DialogRequest(message: button) == nil, "a button label that is not UTF-8: \(bytes)")
        }
    }

    Harness.test("a_message_with_bytes_missing_or_left_over_is_none") {
        for (name, request) in requests {
            let message = request.message
            for length in 0..<message.count {
                expect(DialogRequest(message: Data(message.prefix(length))) == nil, "\(name) cut to \(length) bytes")
            }
            expect(DialogRequest(message: message + Data([0])) == nil, "\(name) with a byte too many")
        }
        for (name, answer) in answers {
            let message = answer.message
            for length in 0..<message.count {
                expect(DialogAnswer(message: Data(message.prefix(length))) == nil, "\(name) cut to \(length) bytes")
            }
            expect(DialogAnswer(message: message + Data([0])) == nil, "\(name) with a byte too many")
        }
        for type in [0, 1, 2, 7, 255] as [UInt8] {
            expect(DialogAnswer(message: Data([type])) == nil, "an answer of type \(type)")
        }
        expect(DialogAnswer(message: Data([6])) == nil, "a choice with no place")
        expectEqual(DialogAnswer(message: Data([6, 2])), .chose(2), "a choice of the third button")
        for cause in [0, 4, 255] as [UInt8] {
            expect(DialogAnswer(message: Data([5, cause])) == nil, "closed with cause \(cause)")
        }
        for type in [0, 3, 4, 5, 255] as [UInt8] {
            expect(DialogRequest(message: Data([type])) == nil, "a request of type \(type)")
        }
    }
}
