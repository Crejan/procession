import Foundation

guard CommandLine.arguments.count == 1 else {
    DialogLog.line("takes no argument; pledge starts it and speaks doc/dialog-protocol.md to it")
    exit(2)
}
signal(SIGPIPE, SIG_IGN)
// Only the session writes to the pipe: what a framework prints goes to standard error.
let pipe = dup(STDOUT_FILENO)
guard pipe >= 0, dup2(STDERR_FILENO, STDOUT_FILENO) >= 0 else {
    DialogLog.line("cannot start: no output")
    exit(2)
}
let session = DialogSession(input: STDIN_FILENO, output: pipe)
guard let question = session.begin() else { exit(2) }
// With a window or without one: which, is fixed when the program is built.
present(question, session)
