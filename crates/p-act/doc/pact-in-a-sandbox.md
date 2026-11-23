# pact in a sandbox

*Explanation.*

How far the model is kept from the agent's key depends on the sandbox, not on
[`pact`](pact.md). `doc/approvals.md` (R2 and section 10) decides that in stage 1
the model and `pact` may run as one user, and that from stage 2 on a sandbox
runs `pact serve` under an account or in a container of its own, reached only
through `pact`'s interface. This page says what "apart" means and what `pact`
must be given for it, and for each item what `pact` checks itself and what is
left to the sandbox. How a sandbox is built is not decided here.

`pact` lowers the exposure regardless: no key file, nothing in the model's
context, the environment or the arguments, not dumpable, no core files. That is
not secrecy from a model that can run code as the same user. Where the sandbox
does not keep the two apart, the key protects against the model's text and
against accident, not against code the model runs; the design holds either way,
since every use of the key passes the person's machine and is recorded there.

## What "apart" means

A description of a good sandbox, not a precondition `pact` checks. `pact serve`
runs as a user that no process the model can start runs as, and:

1. No capability that reads another user's processes or files
   (`CAP_SYS_PTRACE`, `CAP_DAC_READ_SEARCH`, `CAP_DAC_OVERRIDE`, `CAP_SYS_ADMIN`)
   is granted to the model's processes, and `ptrace` between the users is
   denied.
2. `/proc/<pid>/mem`, `environ`, `cmdline` and `maps` of `pact serve` are not
   readable by the model's user: with another user and not dumpable they are
   root's; better, a separate PID namespace or `hidepid=2`.
3. The program `pact` and the directory of its socket are not writable by the
   model's user, so it cannot replace the program that will hold the key.
4. The socket is reachable by the model's user, and only by it and `pact`'s.
   Through it the model can do what a tool call can do and nothing else.
5. The model's user cannot start a `pact serve` of its own with a bundle it
   chose; the person's SSH connection starts the one that exists.
6. Swap is encrypted or off, and core dumps are off for `pact`'s user.
7. The model's user cannot reach a service except through `pact`. This is not
   about the key (an unsigned call is refused anyway); without it `pact` is not
   the only thing that talks to services.

## What pact must be given

| Given | Why | What `pact` checks | What it leaves to the sandbox |
|---|---|---|---|
| An account or a container of its own for `pact serve` | the key is only as secret from the model as that boundary | not dumpable and no core files on Linux, no core files on macOS (`p_act::pact::rt::harden`); the key in memory only; buffers wiped. A warning at start when the running user may connect; `--refuse-own-user` refuses to start unless `--client-uid` names somebody else | who the model is; capabilities, `/proc` visibility, a PID namespace, swap, whether its program is writable. Without `--refuse-own-user` the model can read what `pact` can read |
| Who may connect to the socket: the model's account and nobody else | whoever connects can ask for calls (never for signatures of anything else) | the socket is created under umask 077 (`guard::with_private_umask`), then set to its mode (`--socket-mode`); an existing path is refused. The peer is checked on every accept through `p_ermit::peer`: the running user only, or exactly the `--client-uid` users. Anyone else is closed without a word, with one throttled line on standard error. Each connection is a session of its own | how a sandbox names the model's user. `--client-uid` takes user ids only: the peer lookup gives the uid and primary group, not supplementary groups, and `pact` does not consult the account database |
| The socket's directory and the program's directory not writable by the model | otherwise the model can replace the socket or the program | a warning at start for each directory that group or others can write (a sticky directory is not warned about for its mode) or that is owned by a user other than root and the running user (`guard::warn_directories`) | it is a warning, not a refusal; the program's own mode, symbolic links on the way and access control lists are not looked at |
| The bundle on standard input only, never kept where others can read it | the bundle holds the key | when standard input is a regular file it is checked through the open descriptor before a byte is read (`guard::bundle_input`): regular, owned by the running user, no bit for group or others; the refusal says to run `chmod 600`. A pipe is read | what a pipe's writer did; the file's directory; a file made readable after start |
| A log only `pact`'s account reads (standard error) | the lines name each call's identifier and hash | no key material and no parameters in any line | where standard error goes and who reads it |
| No way to start another `pact serve` with a bundle of the model's choosing | the model could run one with a key it chose | nothing | all of it |
| Egress to the services for `pact`'s account only | `pact` is the only thing that talks to services | the configured URLs only: no redirect, no proxy from the environment, no URL from the model | the operating system's rule (a firewall by user, a network namespace) |
| A clock within a minute of the services' | services judge a deadline with no tolerance toward the past | a floor on the wait it signs | the clock's quality |
