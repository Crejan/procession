/// What main.swift serves with, in the program with the fake.
func makeHolder() -> Answering {
    Log.line("FAKE: software keys, made now and kept nowhere, that protect nothing")
    return Holder(signer: FakeSigner(), store: KeyStore(FakeKeychain()))
}
