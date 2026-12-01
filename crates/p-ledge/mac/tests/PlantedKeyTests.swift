import Foundation

/// The values `PLANTED...` of the tick list in ../doc/holder-for-a-mac.md, as the operator plants them by hand.
private func tickListValues() -> [String: String] {
    var values: [String: String] = [:]
    for line in fileText("../doc/holder-for-a-mac.md").components(separatedBy: "\n") {
        let parts = line.split(separator: "=", maxSplits: 1).map(String.init)
        if parts.count == 2, parts[0].hasPrefix("PLANTED") { values[parts[0]] = parts[1] }
    }
    return values
}

private func bytes(_ hex: String) -> Data {
    let digits = Array(hex)
    return Data(stride(from: 0, to: digits.count - 1, by: 2).compactMap { UInt8(String(digits[$0...($0 + 1)]), radix: 16) })
}

func plantedKeyTests() {
    Harness.test("only_the_tag_stands_between_the_planted_key_of_the_tick_list_and_a_key") {
        let values = tickListValues()
        expectEqual(values.keys.sorted(), ["PLANTED", "PLANTED_HANDLE", "PLANTED_KEY"], "the values of the tick list")
        let (key, handle) = (bytes(values["PLANTED_KEY"] ?? ""), bytes(values["PLANTED_HANDLE"] ?? ""))
        let keychain = FakeKeychain()
        let holder = Holder(signer: FakeSigner(), store: KeyStore(keychain))
        let listed = { () -> [ListedKey] in
            guard case .ok(let body) = holder.list(), let keys = Reply.readList(body) else { return [] }
            return keys
        }
        // The holder has a key and a secret of its own.
        _ = holder.create(keyType: "ecdsa-p256", meta: Data(), protection: .none, purpose: .bound)
        let names = [KeyStore.Service.key, KeyStore.Service.handle].map {
            FakeKeychain.Name(service: $0, account: values["PLANTED"] ?? "")
        }
        keychain.items[names[0]] = key
        keychain.items[names[1]] = handle
        expectEqual(listed().count, 1, "as the tick list plants it: no key")

        // The same description and handle, under the holder's own tags, are one.
        var reader = Wire.Reader(handle)
        let secret = keychain.items[FakeKeychain.Name(service: KeyStore.Service.secret, account: KeyStore.secretAccount)]
        guard reader.u8() == 2, let description = reader.string(), let planted = reader.string(), let secret else {
            return Harness.fail("the planted handle does not read")
        }
        let untagged: Data = Data([2]) + Wire.string(description) + Wire.string(Data(count: 32))
        expectEqual(key, untagged, "the planted description: the same, with a tag of nothing")
        let ours = Handle(Data(secret.suffix(KeyStore.secretBytes)))
        keychain.items[names[0]] = KeyStore.descriptionItem(description, ours)
        keychain.items[names[1]] = KeyStore.handleItem(description, Handle(planted), ours)
        let found = listed().first { $0.meta == Data("planted by hand".utf8) }
        expectEqual(found?.purpose, .automatic, "with good tags: a key")
        expectEqual(found?.ended, false, "with good tags: a key that signs")
    }
}
