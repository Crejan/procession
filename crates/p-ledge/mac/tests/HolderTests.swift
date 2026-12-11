import CryptoKit
import Foundation

private let authentication = "com.apple.LocalAuthentication"

/// A holder with the fake signer and keychain.
private final class Fixture {
    let signer = FakeSigner()
    let keychain: FakeKeychain
    let holder: Holder<FakeSigner>
    /// The clock of the calls: it moves only where a test or a held prompt moves it.
    let hand = Hand()

    init(_ keychain: FakeKeychain = FakeKeychain()) {
        self.keychain = keychain
        holder = Holder(signer: signer, store: KeyStore(keychain))
    }

    func make(_ purpose: Purpose, _ meta: String = "{}") -> Data {
        let reply = holder.create(
            keyType: "ecdsa-p256", meta: Data(meta.utf8), protection: purpose.fitting, purpose: purpose)
        guard case .ok(let body) = reply, let blob = Reply.readCreated(body) else {
            Harness.fail("no key was made: \(reply)")
            return Data()
        }
        return blob
    }

    func sign(
        _ blob: Data, _ words: String = "w", data: Data = Data("data".utf8), timeout: UInt32 = millis(60_000),
        call: Call? = nil
    ) -> Ending? {
        let reply =
            call.map { holder.sign(blob: blob, data: data, words: words, call: $0) }
            ?? timed(words, timeout) { holder.sign(blob: blob, data: data, words: words, call: $0) }
        return Self.ending(reply, signed: true)
    }

    func check(_ words: String = "w", timeout: UInt32 = millis(60_000)) -> Ending? {
        Self.ending(timed(words, timeout) { holder.check(words: words, call: $0) }, signed: false)
    }

    func retire(_ blob: Data, _ words: String = "w", timeout: UInt32 = millis(60_000)) -> Ending? {
        Self.ending(timed(words, timeout) { holder.retire(blob: blob, words: words, call: $0) }, signed: false)
    }

    /// `body` with a call on this clock. Where the prompt holds until it is closed, the call's time passes once the
    /// prompt is shown.
    private func timed(_ words: String, _ timeout: UInt32, _ body: (Call) -> Reply) -> Reply {
        let call = Call(timeout: timeout, now: hand.now)
        guard words.hasSuffix("[hold]") || words.hasSuffix("[late]") else { return body(call) }
        let shown = prompts.count
        let passed = DispatchSemaphore(value: 0)
        Thread {
            eventually("the prompt is shown") { self.prompts.count > shown }
            self.hand.advance(timeout)
            passed.signal()
        }.start()
        let reply = body(call)
        expectSignal(passed, "the call's time has passed")
        return reply
    }

    /// nil for an error reply.
    private static func ending(_ reply: Reply, signed: Bool) -> Ending? {
        guard case .ok(let body) = reply else { return nil }
        return Ending(body: body, signed: signed)
    }

    /// The keys as listed; nil for an error reply.
    var keys: [ListedKey]? {
        guard case .ok(let body) = holder.list() else { return nil }
        return Reply.readList(body)
    }

    func item(_ service: String, _ blob: Data) -> FakeKeychain.Name {
        FakeKeychain.Name(service: service, account: KeyStore.account(blob))
    }

    var prompts: [String] { signer.counts.prompts }
}

private func isDone(_ ending: Ending?) -> Bool {
    if case .done? = ending { return true }
    return false
}

private func isSystemFailure(_ ending: Ending?) -> Bool {
    if case .failed(.system, _, _, _)? = ending { return true }
    return false
}

/// A secret and a handle of another program's making.
private let foreign = Handle(Data(repeating: 7, count: KeyStore.secretBytes))
private let planted = Handle(Data(repeating: 9, count: 32))

private let asking: [Purpose] = [.shared, .confirmed, .delegation]
private let silent: [Purpose] = [.bound, .automatic, .connection]
/// Every step that ends without the holder's help or with its deadline.
private let steps = FakeStep.allCases.filter { $0 != .die }

/// r and s of a signature blob, and whether they verify under `blob`'s key.
private func verifies(_ signature: Data, _ blob: Data, _ data: Data) -> Bool {
    var outer = Wire.Reader(signature)
    guard outer.text() == "ecdsa-sha2-nistp256", let body = outer.string(), outer.remaining == 0 else { return false }
    var inner = Wire.Reader(body)
    guard let r = inner.string(), let s = inner.string(), inner.remaining == 0 else { return false }
    let fixed = { (mpint: Data) in Data(count: max(0, 32 - mpint.count)) + mpint.suffix(32) }
    guard let raw = try? P256.Signing.ECDSASignature(rawRepresentation: fixed(r) + fixed(s)),
        let point = SSHKey.point(of: blob), let key = try? P256.Signing.PublicKey(x963Representation: point)
    else { return false }
    return key.isValidSignature(raw, for: data)
}

func holderTests() {
    Harness.test("a_key_is_made_only_with_the_protection_of_its_purpose") {
        let fixture = Fixture()
        for purpose in asking + silent {
            let other: Protection = purpose.fitting == .none ? .presence : .none
            let reply = fixture.holder.create(
                keyType: "ecdsa-p256", meta: Data(), protection: other, purpose: purpose)
            guard case .error = reply else { return Harness.fail("\(purpose) with protection \(other) was made") }
        }
        for keyType in ["ed25519", "ecdsa-p384", "", "ECDSA-P256"] {
            let reply = fixture.holder.create(keyType: keyType, meta: Data(), protection: .none, purpose: .bound)
            guard case .error = reply else { return Harness.fail("a key of type \(keyType) was made") }
        }
        expect(fixture.keychain.items.isEmpty, "a refused create left something")
        for purpose in asking + silent { _ = fixture.make(purpose, "\(purpose)") }
        let listed = fixture.keys ?? []
        expectEqual(listed.count, 6)
        for key in listed {
            expectEqual(key.protection, asking.contains(key.purpose) ? .presence : .none, "\(key.purpose)")
            expectEqual(key.meta, Data("\(key.purpose)".utf8))
            expect(!key.ended, "\(key.purpose) is usable")
        }
    }

    Harness.test("every_signature_takes_one_context_of_its_own_and_ends_it_on_every_path") {
        let fixture = Fixture()
        let blob = fixture.make(.confirmed)
        for step in steps {
            let before = fixture.signer.counts
            _ = fixture.sign(blob, "w [\(step.rawValue)]", timeout: millis(step == .slow ? 60_000 : 100))
            let after = fixture.signer.counts
            expectEqual(after.contexts, before.contexts + 1, "contexts for \(step)")
            expectEqual(after.invalidated, after.contexts, "contexts ended after \(step)")
            expectEqual(fixture.signer.contextsHeld, 0, "contexts held after \(step)")
            // Marked as ended by that step: the next one needs a key that signs.
            if step == .keyEnded { fixture.keychain.items[fixture.item(KeyStore.Service.ended, blob)] = nil }
        }
        let before = fixture.signer.counts
        expect(isDone(fixture.sign(blob)) && isDone(fixture.sign(blob)), "two signatures")
        expectEqual(fixture.signer.counts.contexts, before.contexts + 2, "two signatures, two contexts")
        expectEqual(fixture.prompts.count, before.prompts.count + 2, "two signatures, two prompts")
        let checks = fixture.signer.counts
        for step in steps { _ = fixture.check("w [\(step.rawValue)]", timeout: millis(step == .slow ? 60_000 : 100)) }
        expectEqual(fixture.signer.counts.contexts, checks.contexts + steps.count, "contexts of the checks")
        expectEqual(fixture.signer.counts.invalidated, fixture.signer.counts.contexts, "ended after the checks")
        expectEqual(fixture.signer.contextsHeld, 0, "held after the checks")
    }

    Harness.test("a_key_without_presence_signs_at_once_and_asks_nobody") {
        let fixture = Fixture()
        for purpose in silent {
            expect(isDone(fixture.sign(fixture.make(purpose), "w [cancel]")), "\(purpose)")
        }
        expectEqual(fixture.signer.counts.contexts, 0)
        expectEqual(fixture.prompts, [])
    }

    Harness.test("each_step_at_the_prompt_ends_as_the_page_says") {
        let system = { (domain: String, code: Int64, text: String) in
            Ending.failed(.system, domain: domain, code: code, text: text)
        }
        let wanted: [FakeStep: Ending] = [
            .cancel: .declined,
            .hold: .closed(.deadline),
            .late: .closed(.deadline),
            .locked: .cannotAskNow,
            .wrongFingers: .failed(
                .notRecognised, domain: authentication, code: -1, text: "Application retry limit exceeded."),
            .invalidated: system(authentication, -9, "Invalidated by client."),
            .unknown: system(authentication, -1004, "User interaction is required."),
            .foreignCancel: system("CryptoTokenKit", -2, "not the person's cancel"),
            .foreignInvalidated: system(NSOSStatusErrorDomain, -9, "not the holder's -9"),
        ]
        let fixture = Fixture()
        for purpose in asking {
            let blob = fixture.make(purpose)
            for (step, ending) in wanted {
                expectEqual(fixture.sign(blob, "w [\(step.rawValue)]", timeout: millis(200)), ending, "sign, \(step)")
            }
            for step in [FakeStep.yes, .slow] {
                expect(isDone(fixture.sign(blob, "w [\(step.rawValue)]")), "sign, \(step)")
            }
        }
        for (step, ending) in wanted {
            expectEqual(fixture.check("w [\(step.rawValue)]", timeout: millis(200)), ending, "check, \(step)")
        }
        for step in [FakeStep.yes, .slow] {
            expectEqual(fixture.check("w [\(step.rawValue)]"), .done(nil), "check, \(step)")
        }
        expect(!fixture.prompts.contains { $0.hasSuffix("[locked]") }, "nothing is shown behind a locked screen")
    }

    Harness.test("a_stopped_call_ends_at_the_stop_and_one_stopped_before_shows_nothing") {
        let fixture = Fixture()
        let blob = fixture.make(.shared)
        for step in [FakeStep.hold, .late] {
            let call = Call(timeout: millis(60_000), now: fixture.hand.now)
            let shown = fixture.prompts.count
            Thread {
                eventually("the prompt is shown") { fixture.prompts.count > shown }
                call.stop()
            }.start()
            expectEqual(fixture.sign(blob, "w [\(step.rawValue)]", call: call), .closed(.stop), "\(step)")
        }
        let before = fixture.signer.counts
        let stopped = Call(timeout: millis(60_000), now: fixture.hand.now)
        stopped.stop()
        expectEqual(fixture.sign(blob, call: stopped), .closed(.stop))
        let expired = Call(timeout: millis(1), now: fixture.hand.now)
        fixture.hand.advance(1)
        expectEqual(fixture.sign(blob, call: expired), .closed(.deadline))
        expectEqual(fixture.signer.counts.contexts, before.contexts, "a context for a call that was over")
        expectEqual(fixture.prompts.count, before.prompts.count, "a prompt for a call that was over")
    }

    Harness.test("a_signature_verifies_under_its_key_and_is_another_each_time") {
        let fixture = Fixture()
        let data = Data("what is signed".utf8)
        var seen: Set<Data> = []
        // Enough for a leading zero byte in r or s to occur.
        let blobs = [fixture.make(.automatic), fixture.make(.confirmed)]
        for round in 0..<600 {
            let blob = blobs[round == 0 ? 1 : 0]
            guard case .done(let signature?)? = fixture.sign(blob, data: data) else {
                return Harness.fail("no signature in round \(round)")
            }
            expect(verifies(signature, blob, data), "round \(round)")
            expect(!verifies(signature, blob, data + Data([0])), "verifies over other data")
            expect(seen.insert(signature).inserted, "the same signature again")
        }
    }

    Harness.test("the_prompt_is_the_fixed_words_of_the_purpose_then_the_words_handed_in") {
        let fixture = Fixture()
        let fixed: [Purpose: String] = [
            .shared: "pledge (shared key):", .confirmed: "pledge (approval):", .delegation: "pledge (delegation):",
        ]
        // Words that read like other fixed words change nothing.
        let words = "pledge (confirm): log in"
        for (purpose, text) in fixed {
            _ = fixture.sign(fixture.make(purpose), words)
            expectEqual(fixture.prompts.last, text + " " + words, "\(purpose)")
        }
        _ = fixture.check(words)
        expectEqual(fixture.prompts.last, "pledge (confirm): " + words, "check")
        for text in Array(fixed.values) + ["pledge (confirm):"] {
            expect(text.unicodeScalars.count <= 40, "longer than 40: \(text)")
        }
        expect(40 + 1 + Words.most <= 300, "a prompt of more than 300 characters")
    }

    Harness.test("words_that_do_not_fit_fail_before_anything_is_shown_or_read") {
        let fixture = Fixture()
        let (confirmed, automatic) = (fixture.make(.confirmed), fixture.make(.automatic))
        let longest = String(repeating: "\u{e9}", count: 259)
        // 130 characters as one sees them, 260 as they are counted.
        let combining = String(repeating: "e\u{301}", count: 130)
        let before = fixture.signer.counts
        let reads = fixture.keychain.reads.filter { $0 == KeyStore.Service.handle }.count
        for words in ["", longest + "x", combining, "a\nb", "a\u{0}", "\u{1f}", "\u{7f}", "\u{85}", "\u{9f}"] {
            for ending in [
                fixture.sign(confirmed, words), fixture.sign(automatic, words), fixture.check(words),
                fixture.retire(confirmed, words), fixture.retire(automatic, words),
            ] {
                expectEqual(ending, Ending.words, "\(words.unicodeScalars.map(\.value).prefix(3))")
            }
        }
        expectEqual(fixture.signer.counts.contexts, before.contexts)
        expectEqual(fixture.prompts.count, before.prompts.count)
        expectEqual(fixture.keychain.reads.filter { $0 == KeyStore.Service.handle }.count, reads, "handles read")
        expectEqual(fixture.keys?.count, 2, "a key was deleted")
        for words in [longest, "\u{20}", "\u{a0}", "~"] {
            expect(isDone(fixture.sign(confirmed, words)), "words that fit")
        }
    }

    Harness.test("a_key_with_presence_is_deleted_only_after_its_own_signature") {
        let fixture = Fixture()
        let blob = fixture.make(.delegation)
        for step in steps where ![.yes, .slow, .keyEnded].contains(step) {
            let ending = fixture.retire(blob, "w [\(step.rawValue)]", timeout: millis(200))
            expect(ending != nil && !isDone(ending) && ending != .keyEnded, "\(step) gave \(String(describing: ending))")
            expectEqual(fixture.keys?.map(\.blob), [blob], "the key after \(step)")
        }
        expectEqual(fixture.retire(blob, "retire"), .done(nil))
        expectEqual(fixture.prompts.last, "pledge (delegation): retire")
        expectEqual(fixture.signer.counts.signed.last, Data("pledge-holder retire v1".utf8) + blob, "what was signed")
        expect(fixture.keychain.items.isEmpty, "an item is left")
    }

    Harness.test("a_key_without_presence_or_one_that_ended_is_deleted_at_once") {
        let fixture = Fixture()
        let silentKey = fixture.make(.bound)
        let endedKey = fixture.make(.shared)
        expectEqual(fixture.sign(endedKey, "w [key-ended]"), .keyEnded)
        let before = fixture.prompts.count
        expectEqual(fixture.retire(silentKey), .done(nil))
        expectEqual(fixture.retire(endedKey), .done(nil))
        expectEqual(fixture.prompts.count, before, "prompts")
        expect(fixture.keychain.items.isEmpty, "an item is left")
    }

    Harness.test("a_key_that_ended_is_listed_as_ended_from_then_on_and_is_not_tried_again") {
        let fixture = Fixture()
        let blob = fixture.make(.confirmed)
        expectEqual(fixture.sign(blob, "w [key-ended]"), .keyEnded)
        let prompts = fixture.prompts.count
        expectEqual(fixture.sign(blob), .keyEnded)
        expectEqual(fixture.prompts.count, prompts, "a prompt for a key that has ended")
        expectEqual(fixture.keys?.map(\.ended), [true])
        // The next start finds it so.
        let next = Fixture(fixture.keychain)
        expectEqual(next.keys?.map(\.ended), [true])
        expectEqual(next.sign(blob), .keyEnded)
    }

    Harness.test("check_and_retire_never_end_in_key_ended") {
        let fixture = Fixture()
        let ended = Ending.failed(.system, domain: "CryptoTokenKit", code: -3, text: "unable to sign digest")
        expectEqual(fixture.check("w [key-ended]"), ended)
        let blob = fixture.make(.shared)
        expectEqual(fixture.retire(blob, "w [key-ended]"), ended)
        expectEqual(fixture.keys?.map(\.ended), [true], "kept, and listed as ended")
    }

    Harness.test("a_key_whose_handle_is_gone_or_not_the_holders_own_has_ended") {
        for purpose in [Purpose.confirmed, .automatic] {
            let fixture = Fixture()
            let blob = fixture.make(purpose)
            let key = StoredKey(blob: blob, meta: Data("{}".utf8), protection: purpose.fitting, purpose: purpose)
            let name = fixture.item(KeyStore.Service.handle, blob)
            let whole = fixture.keychain.items[name]!
            // Another program's item in the handle's place, which the holder cannot read.
            fixture.keychain.denying = [KeyStore.Service.handle]
            expectEqual(fixture.keys?.map(\.ended), [true], "refused, \(purpose)")
            expectEqual(fixture.sign(blob), .keyEnded, "refused, \(purpose)")
            fixture.keychain.denying = []
            expectEqual(fixture.keys?.map(\.ended), [false], "nothing was marked, \(purpose)")
            // One it can read: another handle under another secret, the layout before there were tags, the holder's
            // own item with one bit of its tag turned.
            var turned = whole
            turned[turned.count - 1] ^= 1
            let untagged: Data = Data([1]) + Wire.string(Data(count: 32)) + Wire.string(planted.bytes)
            for replaced in [KeyStore.handleItem(key.description, planted, foreign), untagged, turned] {
                fixture.keychain.items[name] = replaced
                expectEqual(fixture.keys?.map(\.ended), [true], "replaced, \(purpose)")
                expectEqual(fixture.sign(blob), .keyEnded, "replaced, \(purpose)")
            }
            expectEqual(fixture.prompts, [], "a prompt for a handle that is not the holder's own, \(purpose)")
            expectEqual(fixture.signer.counts.signed, [], "a signature with it, \(purpose)")
            // Checked at the use again, not only when the key is looked up.
            let store = KeyStore(fixture.keychain)
            fixture.keychain.items[name] = whole
            let read = try? store.key(blob).get()
            expectEqual(read, key, "as it was stored, \(purpose)")
            fixture.keychain.items[name] = turned
            if case .success(nil)? = read.map(store.handle) {} else { Harness.fail("a handle after it was replaced") }
            fixture.keychain.items[name] = whole
            expect(isDone(fixture.sign(blob)), "once it is there again, \(purpose)")
            fixture.keychain.items[name] = nil
            expectEqual(fixture.keys?.map(\.ended), [true], "gone, before any signature, \(purpose)")
            expectEqual(fixture.sign(blob), .keyEnded)
            fixture.keychain.items[name] = turned
            expectEqual(fixture.retire(blob), .done(nil), "one that ended goes at once, with what lies in its place")
            expect(fixture.keychain.items.isEmpty, "an item is left")
        }
    }

    Harness.test("a_key_whose_description_is_gone_or_not_the_holders_own_is_listed_as_ended_never_absent") {
        let fixture = Fixture()
        let blob = fixture.make(.confirmed, "meta")
        let ended = [ListedKey(blob: blob, meta: Data("meta".utf8), protection: .presence, purpose: .confirmed, ended: true)]
        let name = fixture.item(KeyStore.Service.key, blob)
        let whole = fixture.keychain.items[name]!
        fixture.keychain.denying = [KeyStore.Service.key]
        expectEqual(fixture.keys, ended, "refused")
        expectEqual(fixture.sign(blob), .keyEnded, "refused")
        fixture.keychain.denying = []
        // Another purpose with the same protection, so other fixed words; another meta; another protection. Each as
        // it was before there were tags, and under another secret.
        let changed = [
            StoredKey(blob: blob, meta: Data("meta".utf8), protection: .presence, purpose: .shared),
            StoredKey(blob: blob, meta: Data("other".utf8), protection: .presence, purpose: .confirmed),
            StoredKey(blob: blob, meta: Data("meta".utf8), protection: .none, purpose: .automatic),
        ].flatMap { [$0.description, KeyStore.descriptionItem($0.description, foreign)] }
        // Not one, cut short, a byte too many.
        for replaced in changed + [Data([7]), Data(whole.dropLast()), whole + Data([0])] {
            fixture.keychain.items[name] = replaced
            expectEqual(fixture.keys, ended, "what the holder stored, not what lies in the description's place")
            expectEqual(fixture.sign(blob), .keyEnded)
        }
        expectEqual(fixture.prompts, [], "a prompt")
        fixture.keychain.items[name] = whole
        expect(isDone(fixture.sign(blob)), "as it was stored")
        fixture.keychain.items[name] = nil
        expectEqual(fixture.keys, ended, "gone")
        // The holder's own item under another key's name is no key.
        fixture.keychain.items[fixture.item(KeyStore.Service.key, Data([1]))] = whole
        expectEqual(fixture.keys, ended, "a description under another key's name")
        // Two keys' handles exchanged.
        fixture.keychain.items[name] = whole
        let other = fixture.make(.confirmed, "meta")
        let handles = [blob, other].map { fixture.item(KeyStore.Service.handle, $0) }
        let first = fixture.keychain.items[handles[0]]
        fixture.keychain.items[handles[0]] = fixture.keychain.items[handles[1]]
        fixture.keychain.items[handles[1]] = first
        expect(fixture.sign(blob) == .keyEnded && fixture.sign(other) == .keyEnded, "with the other's handle")
    }

    Harness.test("a_whole_key_another_program_planted_is_not_listed_and_never_used") {
        let fixture = Fixture()
        let own = fixture.make(.automatic)
        let ownTag = Data(fixture.keychain.items[fixture.item(KeyStore.Service.key, own)]!.suffix(32))
        // Well formed, readable by the holder, of another program's making.
        let key = StoredKey(
            blob: SSHKey.blob(point: Data(repeating: 4, count: 65)), meta: Data("planted".utf8), protection: .none,
            purpose: .automatic)
        let names = [KeyStore.Service.key, KeyStore.Service.handle].map { fixture.item($0, key.blob) }
        let description = key.description
        let described: Data = Data([2]) + Wire.string(description)
        let held: Data = described + Wire.string(planted.bytes)
        let hashed: Data = Wire.string(Data(SHA256.hash(data: description)))
        let untagged: Data = Data([1]) + hashed + Wire.string(planted.bytes)
        let zero: Data = Wire.string(Data(count: 32))
        let borrowed: Data = Wire.string(ownTag)
        // Under another secret; as before there were tags; with a tag of nothing; with a tag of the holder's own,
        // made for another key.
        let variants: [[Data]] = [
            [KeyStore.descriptionItem(description, foreign), KeyStore.handleItem(description, planted, foreign)],
            [description, untagged],
            [described + zero, held + zero],
            [described + borrowed, held + borrowed],
        ]
        for items in variants {
            for present in [[0, 1], [0], [1]] {
                for (index, name) in names.enumerated() {
                    fixture.keychain.items[name] = present.contains(index) ? items[index] : nil
                }
                let before = fixture.keychain.items
                expectEqual(fixture.keys?.map(\.blob), [own], "the holder's own key and no other")
                expect(fixture.sign(key.blob) == nil, "a signature with a planted key")
                expect(fixture.retire(key.blob) == nil, "a planted key retired")
                expectEqual(fixture.keychain.items, before, "what was planted is left as it is, and nothing is added")
            }
        }
        expectEqual(fixture.signer.counts.signed, [], "what was signed")
        expect(isDone(fixture.sign(own)), "the holder's own key beside it")
    }

    Harness.test("without_its_secret_the_holder_has_no_key_and_it_takes_no_other_in_its_place") {
        let fixture = Fixture()
        let blob = fixture.make(.automatic)
        let name = FakeKeychain.Name(service: KeyStore.Service.secret, account: KeyStore.secretAccount)
        guard let item = fixture.keychain.items[name] else { return Harness.fail("no item of the secret") }
        // Made with the first key, in its one item, and nowhere else.
        let secret = Data(item.suffix(KeyStore.secretBytes))
        expectEqual(item.count, 5 + KeyStore.secretBytes, "the item of the secret")
        for (other, bytes) in fixture.keychain.items where other != name {
            expect(bytes.range(of: secret) == nil, "the secret in the item \(other.service)")
        }
        expect(fixture.holder.list().message.range(of: secret) == nil, "the secret in the list")
        _ = fixture.make(.bound)
        expectEqual(fixture.keychain.items[name], item, "one secret, made once")
        let all = fixture.keychain.items
        let create = { fixture.holder.create(keyType: "ecdsa-p256", meta: Data(), protection: .none, purpose: .bound) }

        // In its place: an item the holder cannot read, and one that is no secret. Nothing is listed, made or used,
        // and what lies there is left.
        let short: Data = Data([1]) + Wire.string(Data(count: 16))
        for foreignItem in [item, Data("planted".utf8), short] {
            fixture.keychain.items[name] = foreignItem
            fixture.keychain.denying = foreignItem == item ? [KeyStore.Service.secret] : []
            expect(fixture.keys == nil, "a list without the holder's secret")
            expect(isSystemFailure(fixture.sign(blob)), "a signature without the holder's secret")
            guard case .error = create() else { return Harness.fail("a key was made without the holder's secret") }
            expectEqual(fixture.keychain.items[name], foreignItem, "what lies in the secret's place")
            expectEqual(fixture.keychain.items.count, all.count, "nothing is added")
        }
        fixture.keychain.denying = []
        // Another program's secret, well formed: the keys the holder made are none under it.
        fixture.keychain.items[name] = KeyStore.secretItem(foreign)
        expectEqual(fixture.keys, [], "keys under another secret")
        expect(fixture.sign(blob) == nil, "a signature under another secret")

        // Gone: every key with it, and nothing is tagged again.
        fixture.keychain.items[name] = nil
        expectEqual(fixture.keys, [], "keys without the secret")
        expect(fixture.sign(blob) == nil, "a signature without the secret")
        expectEqual(fixture.keychain.items.count, all.count - 1, "nothing is added")
        // A new secret comes only with a new key.
        let new = fixture.make(.bound)
        expectEqual(fixture.keys?.map(\.blob), [new], "the new key, and none of the old")
        expect(fixture.keychain.items[name] != nil && fixture.keychain.items[name] != item, "a new secret")
        fixture.keychain.full = [KeyStore.Service.handle]
        fixture.keychain.items[name] = nil
        guard case .error = create() else { return Harness.fail("made, though the handle's service is full") }
        expect(fixture.keychain.items[name] == nil, "a secret without a key")
    }

    Harness.test("a_key_that_is_not_stored_whole_leaves_nothing") {
        for service in [KeyStore.Service.key, KeyStore.Service.handle] {
            let fixture = Fixture()
            fixture.keychain.full = [service]
            let reply = fixture.holder.create(
                keyType: "ecdsa-p256", meta: Data(), protection: .presence, purpose: .shared)
            guard case .error = reply else { return Harness.fail("made, though \(service) is full") }
            expect(fixture.keychain.items.isEmpty, "an item is left, \(service) full")
        }
        let fixture = Fixture()
        _ = fixture.make(.bound, String(repeating: "m", count: 150_000))
        let reply = fixture.holder.create(
            keyType: "ecdsa-p256", meta: Data(count: 150_000), protection: .none, purpose: .bound)
        guard case .error = reply else { return Harness.fail("made, though the list is then too long") }
        expectEqual(fixture.keys?.count, 1, "the list still fits a message")
    }

    Harness.test("a_key_whose_deletion_fails_is_not_reported_as_deleted") {
        for service in [KeyStore.Service.handle, KeyStore.Service.key] {
            let fixture = Fixture()
            let blob = fixture.make(.bound)
            fixture.keychain.stuck = [service]
            expect(isSystemFailure(fixture.retire(blob)), "\(service) could not be deleted")
            expectEqual(fixture.keys?.map(\.ended), [service == KeyStore.Service.key], "what is left of it")
        }
    }

    Harness.test("a_blob_the_holder_does_not_have_is_an_error") {
        let fixture = Fixture()
        _ = fixture.make(.shared)
        let unknown = SSHKey.blob(point: Data(repeating: 4, count: 65))
        for blob in [Data(), Data([1, 2]), unknown] {
            expect(fixture.sign(blob) == nil, "sign")
            expect(fixture.retire(blob) == nil, "retire")
        }
        expectEqual(fixture.prompts, [])
    }

    Harness.test("a_handle_is_in_its_item_and_nowhere_else") {
        let fixture = Fixture()
        let blob = fixture.make(.confirmed)
        guard let secret = fixture.keychain.items[fixture.item(KeyStore.Service.handle, blob)] else {
            return Harness.fail("no item of the handle")
        }
        var reader = Wire.Reader(secret)
        _ = reader.u8()
        _ = reader.string()
        guard let handle = reader.string() else { return Harness.fail("no handle in its item") }
        for (name, other) in fixture.keychain.items where name.service != KeyStore.Service.handle {
            expect(other.range(of: handle) == nil, "in the item \(name.service)")
        }
        expect(fixture.holder.list().message.range(of: handle) == nil, "in the list")
        let before = fixture.keychain.reads.count
        _ = fixture.holder.list()
        expect(fixture.keychain.reads.dropFirst(before).contains(KeyStore.Service.handle), "a list that reads no handle")
        let printed = Handle(handle)
        for text in ["\(printed)", String(describing: printed), String(reflecting: printed), "\([printed])"] {
            expect(text.contains("(a key handle)") && !text.contains("bytes"), "printed as \(text)")
        }
        var dumped = ""
        dump(printed, to: &dumped)
        expect(!dumped.contains("bytes"), "dumped as \(dumped)")
    }

    Harness.test("a_build_without_the_identity_the_hardened_runtime_and_exactly_its_entitlements_makes_no_key") {
        let team = "ABCDE12345"
        let group = "ABCDE12345.de.example.holder"
        let three: [String: Entitlement] = [
            "com.apple.application-identifier": .text(group),
            "com.apple.developer.team-identifier": .text(team),
            "keychain-access-groups": .texts([group]),
        ]
        let good = CodeFacts(satisfies: true, flags: 0x1_0000, status: 0x1_0001, identifier: "de.example.holder", entitlements: three)
        expect(BuildSignature.refusal(good, team: team) == nil, "a build as it should be")
        var spoil: [(String, (inout CodeFacts) -> Void)] = [
            ("another identity", { $0.satisfies = false }),
            ("ad hoc", { $0.flags |= 0x2 }),
            ("no hardened runtime", { $0.flags = 0 }),
            ("no longer valid", { $0.status = 0x1_0000 }),
            ("a debugger", { $0.status |= 0x1000_0000 }),
            ("an identifier that does not read", { $0.identifier = nil }),
            ("another identifier than the entitlements name", { $0.identifier = "de.example.holder.other" }),
            ("entitlements that do not read", { $0.entitlements = nil }),
            ("no entitlement", { $0.entitlements = [:] }),
            ("an entitlement more", { $0.entitlements?["com.apple.security.device.usb"] = .other }),
            ("another application identifier", { $0.entitlements?["com.apple.application-identifier"] = .text("ABCDE12345.x") }),
            ("another team", { $0.entitlements?["com.apple.developer.team-identifier"] = .text("ZZZZZ12345") }),
            ("another group", { $0.entitlements?["keychain-access-groups"] = .texts(["ABCDE12345.x"]) }),
            ("a second group", { $0.entitlements?["keychain-access-groups"] = .texts([group, "ABCDE12345.x"]) }),
            ("the team's wildcard", { $0.entitlements?["keychain-access-groups"] = .texts(["ABCDE12345.*"]) }),
        ]
        for name in three.keys {
            spoil.append(("without \(name)", { $0.entitlements?[name] = nil }))
        }
        for name in PeerRequirement.letsCodeIn {
            spoil.append((name, { $0.entitlements?[name] = .other }))
        }
        for (what, change) in spoil {
            var facts = good
            change(&facts)
            expect(BuildSignature.refusal(facts, team: team) != nil, what)
        }
        for team in ["", "ABCDE1234", "ABCDE123456", "abcde12345", "ABCDE1234\"", "ABCDE12\u{e9}4"] {
            expect(!BuildSignature.isTeam(team), "a team \(team)")
        }
        expect(BuildSignature.isTeam("ABCDE12345"), "a team")
    }
}
