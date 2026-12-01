import Foundation

guard CommandLine.arguments.count == 1 else {
    Log.line("takes no argument; pledge starts it and speaks doc/holder-protocol.md to it")
    exit(2)
}
signal(SIGPIPE, SIG_IGN)
// Only the server writes to the pipe: what a framework prints goes to standard error.
let pipe = dup(STDOUT_FILENO)
guard pipe >= 0, dup2(STDERR_FILENO, STDOUT_FILENO) >= 0 else {
    Log.line("cannot start: no output")
    exit(2)
}
exit(Server(makeHolder(), input: STDIN_FILENO, output: pipe).serve())
