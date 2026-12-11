import Foundation

/// The hex blocks of the page's section 9, by their example names.
private func pageExamples() -> [String: Data] {
    var examples: [String: Data] = [:]
    var name = ""
    var inHex = false
    for line in fileText("../doc/holder-protocol.md").components(separatedBy: "\n") {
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

private let blob = Data([1, 2])
private let signature = Data([0xaa, 0xbb])
private let listed = ListedKey(
    blob: blob, meta: Data("{}".utf8), protection: .presence, purpose: .confirmed, ended: false)
private let failure = Ending.failed(
    .notRecognised, domain: "com.apple.LocalAuthentication", code: -1, text: "retry limit")

private let requests: [(String, Request)] = [
    ("version request", .version(1)),
    ("list request", .list),
    ("create request",
     .create(keyType: "ecdsa-p256", meta: Data("{}".utf8), protection: .presence, purpose: .confirmed)),
    ("sign request", .sign(blob: blob, data: Data("hi".utf8), words: "log in", timeout: millis(60_000))),
    ("check request", .check(words: "make a key", timeout: millis(60_000))),
    ("retire request", .retire(blob: blob, words: "retire", timeout: millis(60_000))),
    ("stop", .stop),
]

private let endings: [(String, Ending)] = [
    ("signed", .done(signature)),
    ("done", .done(nil)),
    ("declined", .declined),
    ("closed at the deadline", .closed(.deadline)),
    ("closed by stop", .closed(.stop)),
    ("cannot ask now", .cannotAskNow),
    ("failed", failure),
    ("key ended", .keyEnded),
]

func codecTests() {
    Harness.test("the_bytes_on_the_pipe_are_those_of_the_page") {
        let replies: [(String, Reply)] =
            [
                ("version reply", .version(asks: false)),
                ("list reply", .list([listed])),
                ("create reply", .created(blob)),
                ("error", .error("no such key")),
            ] + endings.map { ($0.0, .ending($0.1)) }
        let page = pageExamples()
        expectEqual(page.count, 19, "examples on the page")
        let ours = requests.map { ($0.0, $0.1.message) } + replies.map { ($0.0, $0.1.message) }
        expectEqual(Set(ours.map(\.0)), Set(page.keys), "the names of the examples")
        for (name, message) in ours {
            expectEqual(HolderProtocol.frame(message), page[name] ?? Data(), "example \(name)")
        }
    }

    Harness.test("every_example_of_the_page_reads_as_what_it_shows") {
        let page = pageExamples().mapValues { Data($0.dropFirst(4)) }
        for (name, request) in requests {
            expectEqual(Request(message: page[name] ?? Data()), request, name)
        }
        let body = { (name: String) -> Data? in
            if case .ok(let body)? = Reply(message: page[name] ?? Data()) { return body }
            return nil
        }
        for (name, ending) in endings {
            expectEqual(body(name).flatMap { Ending(body: $0, signed: name == "signed") }, ending, name)
        }
        let version = body("version reply").flatMap(Reply.readVersion)
        expect(version?.version == 1 && version?.asks == false, "version reply")
        expectEqual(body("list reply").flatMap(Reply.readList), [listed], "list reply")
        expectEqual(body("create reply").flatMap(Reply.readCreated), blob, "create reply")
        expectEqual(Reply(message: page["error"] ?? Data()), .error("no such key"), "error")
    }

    Harness.test("a_request_with_bytes_missing_or_left_over_is_none") {
        for (name, request) in requests {
            let message = request.message
            for length in 0..<message.count {
                expect(Request(message: Data(message.prefix(length))) == nil, "\(name) cut to \(length) bytes")
            }
            expect(Request(message: message + Data([0])) == nil, "\(name) with a byte too many")
        }
        // A length that points past the end.
        expect(Request(message: Data([6, 0xff, 0xff, 0xff, 0xff])) == nil, "a string longer than the message")
    }

    Harness.test("a_value_outside_its_range_is_no_request") {
        let create = { (protection: UInt8, purpose: UInt8) in
            Data([3]) + Wire.string("ecdsa-p256") + Wire.string(Data()) + Data([protection, purpose])
        }
        expect(Request(message: create(1, 3)) != nil, "a create that reads")
        for (protection, purpose) in [(2, 3), (255, 3), (0, 0), (0, 7)] as [(UInt8, UInt8)] {
            expect(Request(message: create(protection, purpose)) == nil, "create \(protection) \(purpose)")
        }
        for request in [
            Request.sign(blob: blob, data: blob, words: "w", timeout: millis(0)),
            .check(words: "w", timeout: millis(0)),
            .retire(blob: blob, words: "w", timeout: millis(0)),
        ] {
            expect(Request(message: request.message) == nil, "a timeout of 0: \(request)")
        }
        for op in [0, 8, 255] as [UInt8] {
            expect(Request(message: Data([op])) == nil, "operation \(op)")
        }
        // Overlong, a surrogate, a lone continuation byte, cut short.
        for bytes in [[0xc0, 0x80], [0xed, 0xa0, 0x80], [0x80], [0xe2, 0x82]] as [[UInt8]] {
            let message = Data([6]) + Wire.string(Data(bytes)) + Wire.u32(1)
            expect(Request(message: message) == nil, "words that are not UTF-8: \(bytes)")
        }
        // Taken as it is: a byte order mark is part of the words.
        let marked = Request.check(words: "\u{feff}w", timeout: millis(1))
        expectEqual(Request(message: marked.message)?.message, marked.message, "a byte order mark")
    }

    Harness.test("mpint_is_the_shortest_positive_form") {
        for (raw, wanted) in [
            ([0, 0], [0, 0, 0, 0]),
            ([0, 1], [0, 0, 0, 1, 1]),
            ([0x80], [0, 0, 0, 2, 0, 0x80]),
            ([0, 0xff, 0], [0, 0, 0, 3, 0, 0xff, 0]),
            ([0x7f], [0, 0, 0, 1, 0x7f]),
        ] as [([UInt8], [UInt8])] {
            expectEqual(Wire.mpint(Data(raw)), Data(wanted), "\(raw)")
            // A slice of a longer buffer, as r and s are.
            expectEqual(Wire.mpint((Data([9]) + Data(raw)).dropFirst()), Data(wanted), "a slice, \(raw)")
        }
    }
}
