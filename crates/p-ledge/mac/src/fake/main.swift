// The holder with the fake: software keys, on the socket pledge hands its child, answering any caller. For the tests.

import Foundation

guard CommandLine.arguments.count == 1 else {
    Log.line("takes no argument; pledge starts it and speaks doc/holder-protocol.md to it")
    exit(2)
}
signal(SIGPIPE, SIG_IGN)
Log.line("FAKE: software keys, made now and kept nowhere, that protect nothing; any caller is answered")
guard let connection = Entry.accept(STDIN_FILENO) else { exit(2) }
let holder = Holder(signer: FakeSigner(), store: KeyStore(FakeKeychain()))
exit(Server(holder, input: connection, output: connection).serve())
