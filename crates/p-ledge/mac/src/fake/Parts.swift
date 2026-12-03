/// What main.swift starts with, in the program with the fake: it answers any caller.
func makeStart() -> Start {
    Log.line("FAKE: software keys, made now and kept nowhere, that protect nothing; any caller is answered")
    return Start(caller: FakeCaller()) { Holder(signer: FakeSigner(), store: KeyStore(FakeKeychain())) }
}
