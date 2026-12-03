import Foundation

guard CommandLine.arguments.count == 1 else {
    Log.line("takes no argument; pledge starts it and speaks doc/holder-protocol.md to it")
    exit(2)
}
signal(SIGPIPE, SIG_IGN)
let start = makeStart()
// Standard input is the listening socket. The keychain is opened only for a caller that passed.
guard let connection = Entry.accept(STDIN_FILENO, start.caller) else { exit(2) }
exit(Server(start.holder(), input: connection, output: connection).serve())
