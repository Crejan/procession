# The dialog protocol: what pledge and its dialog process say to each other

*Explanation.*

This page fixes, byte for byte, what `pledge serve` (the reader) and the
dialog process for a request exchange. A dialog program written against this
page alone, in any language, works with pledge. pledge's side is
[`../src/dialog_process.rs`](../src/dialog_process.rs); the dialog program for
a Mac is in [`../mac/dialog/`](../mac/dialog/). The examples in section 9 are
checked against both by a test named
`the_bytes_on_the_dialog_pipe_are_those_of_the_page` on each side.

Where a rule comes from is given in brackets: an ADR by its file, or "chosen
here" for what section 10 lists as chosen on this page. The page is made in
the manner of [the key holder protocol](holder-protocol.md) and uses its
types.

## 1. The parts

- **pledge** (the reader) parses, checks and decides. What a dialog shows is
  a `Description` ([`../src/dialog.rs`](../src/dialog.rs)): a title and
  labelled lines, each value exactly as it was signed, already checked by
  pledge as showable.
- **The dialog process** is a small program of its own, started by pledge. It
  shows what it is handed and can say only that the person declined or that
  the window was closed. It holds no key, decides nothing, has no connection
  to `control.sock`, no network, no file and no state
  ([`../adr/mac-process-split.md`](../adr/mac-process-split.md)).
- **It can never approve.** Where a key enforces presence, the person's yes is
  the answer to the key holder's prompt, never a click
  ([`../adr/confirmed-approval-in-one-step.md`](../adr/confirmed-approval-in-one-step.md)).
  No message of this protocol says yes, and pledge reads none as one
  (section 7).
- How the dialog and the key holder's prompt follow each other in an
  approval is pledge's and not part of this page.

## 2. Transport

- pledge starts the dialog process as a child, one process for one question.
  pledge writes to its standard input; the dialog process writes to its
  standard output. Nothing else crosses: no socket, no file, no argument and
  no environment variable carries anything of the question
  ([`../adr/mac-process-split.md`](../adr/mac-process-split.md): one pipe).
- The dialog process may write lines of diagnosis on its standard error,
  which pledge passes through. They never carry the title, a label or a
  value (chosen here).
- The command line that starts a dialog process and its exit status are not
  part of this protocol. pledge reads the pipe, not the status.

## 3. Encoding

The types are those of SSH (RFC 4251 section 5), as in the key holder
protocol:

| Type | Bytes |
|---|---|
| `byte` | one byte |
| `uint32` | four bytes, most significant first |
| `string` | a `uint32` length `n`, then `n` bytes |
| `text` | a `string` whose bytes are UTF-8 and follow section 5 |

**Frame.** Every message, either way, is a `uint32` length `N`, then `N`
bytes. The first of the `N` bytes is the message type; the rest is the
payload. From pledge `1 <= N <= 65536`; from the dialog process
`1 <= N <= 5`. A frame of length 0 or above its limit, a type the receiver
does not know, a payload with bytes left over or missing, and a value outside
its bounds are all the same: the message does not read, and the side that
sent it is broken (section 6). Nothing is answered to a message that does
not read.

Every length and count has a bound:

| What | Bound |
|---|---|
| a message from pledge | 1 to 65536 bytes |
| a message from the dialog process | 1 to 5 bytes |
| the title | 1 to 256 bytes |
| the number of lines | 1 to 128 |
| a label | 1 to 64 bytes |
| a value | 0 to 4096 bytes |
| the timeout | 1 to 4294967295 milliseconds |

## 4. Messages

| Type | Message | From | Payload |
|---|---|---|---|
| `1` | show | pledge | `uint32` version, `uint32` timeout, `text` title, `uint32` count, then per line: `text` label, `text` value |
| `2` | stop | pledge | (none) |
| `3` | showing | the dialog process | `uint32` version |
| `4` | declined | the dialog process | (none) |
| `5` | closed | the dialog process | `byte` cause: `1` deadline, `2` stop, `3` window |

There is no message of type `0` and none that says yes.

- **show** is the first message, and the only one of its kind: the version
  pledge speaks (section 8), how long the window may stay, and what to show.
  The timeout is in milliseconds, counted by the dialog process from when it
  has read the message.
- **stop** closes the window (section 6).
- **showing** says that the window is on the screen with every line. It
  comes once, before any answer of the person, and names the version the
  dialog process speaks.
- **declined** and **closed** are the endings. Exactly one ending is the last
  message of a dialog process:

| Ending | Meaning |
|---|---|
| declined | the person pressed the button that declines |
| closed, cause `3` window | the person closed the window |
| closed, cause `1` deadline | the dialog process closed the window at the timeout |
| closed, cause `2` stop | the dialog process closed the window on stop |

declined and closed with cause `3` come only after showing. closed with
cause `1` or `2` may come without it, when the timeout passed or stop came
before the window was up.

## 5. What is shown

- The window shows the title, then the lines in the order they came, each
  with its label and its value, and nothing else from the message. The dialog
  process shows every byte as given: it parses no value, follows no link,
  styles nothing and cleans nothing.
- **Nothing is cut.** A long value wraps, a word longer than a line breaks
  inside the word, and what does not fit the window is reached by scrolling.
  No line, and no part of one, is left out or ends in an ellipsis.
- The title, a label and a value hold no control character (U+0000 to U+001F,
  U+007F to U+009F), no bidirectional mark (U+061C, U+200E, U+200F, U+202A
  to U+202E, U+2066 to U+2069) and no line or paragraph separator (U+2028,
  U+2029), so one line cannot pass for two and no text reads in another order
  than its bytes. The first two are the rule pledge's own checks apply to
  everything from outside; the separators are refused here because a window
  starts a new line at them. pledge checks the whole rule before it sends,
  and the dialog process checks what it is handed. A show that breaks it, or
  a bound of section 3, is **not shown at all**: never shortened, never
  cleaned (the reason is that of
  [`../../../doc/adr/presence-prompt-words-never-cut.md`](../../../doc/adr/presence-prompt-words-never-cut.md):
  what was left out is where a lie would be).
- Besides the message the window has words of its own, the same for every
  question: its name, the button that declines, and that it cannot approve.
  There is one button, and it declines. Nothing in the window approves.

## 6. One question, stop, the deadline, and the end of either side

- **One question per process.** pledge starts a dialog process, sends one
  show and reads until the ending. After its ending the dialog process
  writes nothing more and exits. pledge runs one dialog process at a time; a
  question that waits its turn counts the wait against its own time
  ([`../adr/confirmed-approval-in-one-step.md`](../adr/confirmed-approval-in-one-step.md):
  one dialog at a time).
- **Showing.** pledge takes a dialog process that has not said showing 5
  seconds after the show was written as broken, unless an ending came first.
- **Stop.** pledge sends stop when the question is no longer wanted. The
  dialog process closes the window and ends with closed, cause `2`; if the
  person answered first, with that answer. Stop has no reply of its own.
- **The deadline.** The dialog process closes the window at the timeout and
  ends with closed, cause `1`. pledge does not rely on that alone: at its own
  deadline it sends stop, and if no ending has come 5 seconds after a stop it
  takes the dialog process as broken.
- **While the window is up** the dialog process keeps reading its input. The
  only message pledge sends then is stop. Anything else, a second show
  included, breaks pledge's side: the dialog process closes the window,
  writes nothing more and exits.
- **A show that does not read**, that names a version the dialog process
  does not speak, or that cannot be shown (section 5; no screen): the dialog
  process shows nothing, writes no message, says why on its standard error
  and exits.
- **The dialog process is broken** when it ends without an ending, writes a
  message that does not read, says showing twice, gives an answer of the
  person before showing, says closed with cause `2` when pledge sent no stop,
  or keeps silent past a bound above. pledge then ends the process and takes
  the question as one that could not be asked (section 7). Another question
  starts another process.
- **pledge dies** (end of file on the dialog's input): the dialog process
  closes the window, writes nothing and exits.

```mermaid
sequenceDiagram
    participant P as pledge
    participant D as dialog process
    participant W as window
    P->>D: show (version, timeout, title, lines)
    D->>W: the title and every line, one button
    D-->>P: showing, version 1
    Note over P: the question is no longer wanted
    P->>D: stop
    D->>W: close
    D-->>P: closed, cause stop
    Note over D: exits
```

## 7. What pledge makes of it

| What came | pledge takes it as |
|---|---|
| declined | the person's no |
| closed, cause `3` window | the person's no |
| closed, cause `1` deadline | nobody answered in time |
| closed, cause `2` stop, after pledge's stop | what pledge stopped it for: no longer wanted, or its own deadline |
| a dialog process that is broken, or cannot be started | the question could not be asked |
| a `Description` that breaks section 3 or 5 | the question could not be asked; no process is started |

- **Nothing here is a yes.** Whatever a dialog process writes, the most it
  reaches is the person's no. A question that could not be asked is never
  taken as agreed to, and it is not the person's no either: it does not count
  toward muting.
- An ending that arrives after pledge sent stop is taken as it is: a decline
  that came first stands.
- What pledge does with a request whose question could not be asked, or was
  declined, is in [`../SPEC.md`](../SPEC.md) and not on this page.

## 8. Versions

- This page is **version 1**. Any change to the bytes of sections 3 to 5 is
  a new version.
- The show names the one version pledge speaks. A dialog process that does
  not speak it shows nothing and exits; it names both versions on its
  standard error.
- showing names the one version the dialog process speaks. If it is not
  pledge's, the dialog process is broken.
- A show is read by the layout of version 1 up to the version field; a later
  version keeps the type byte and the version field where they are.

## 9. Examples

Hex bytes as they cross the pipe, frame length included.

#### Example: show

Version 1, timeout 60000 ms, the title `a request`, two lines: `action` with
the value `restart`, and `host` with the value `a.example`.

```hex
00 00 00 44 01 00 00 00 01 00 00 ea 60 00 00 00 09 61 20 72 65 71 75 65 73 74 00 00 00 02 00 00 00 06 61 63 74 69 6f 6e 00 00 00 07 72 65 73 74 61 72 74 00 00 00 04 68 6f 73 74 00 00 00 09 61 2e 65 78 61 6d 70 6c 65
```

#### Example: stop

```hex
00 00 00 01 02
```

#### Example: showing

The dialog process speaks version 1.

```hex
00 00 00 05 03 00 00 00 01
```

#### Example: declined

```hex
00 00 00 01 04
```

#### Example: closed at the deadline

```hex
00 00 00 02 05 01
```

#### Example: closed by stop

```hex
00 00 00 02 05 02
```

#### Example: closed by the person

```hex
00 00 00 02 05 03
```

## 10. Chosen here

The ADRs fix that the dialog is a program of its own on one pipe, that it
receives what to show, and that it can answer only declined or closed and
never approve. They do not fix what follows. Each point is the simplest form
that makes the page complete, or, where it touches what the person is shown
or what counts as an answer, the stricter one. A change is a new version
(section 8).

1. **One process for one question.** Other form: one process that stays and
   shows one question after the other. A process per question keeps nothing
   between questions, and one that breaks takes one question with it, not
   every later one.
2. **The version travels in the show and in showing**, and the versions must
   be equal. Other form: a version exchange of its own before the show.
3. **Security: the dialog process says when the window is up, and pledge
   waits 5 seconds for that.** Other form: no such message, and a dialog
   process that hangs is noticed only at the deadline.
4. **Security: closing the window is the person's no**, as the button is. It
   has a cause of its own, so that the two can be told apart. Other form: a
   closed window leaves the question open until its deadline.
5. **Security: an answer of the person before showing, and closed by stop
   without a stop, break the dialog process.** Other form: taken as they
   come.
6. **Security: the text rule is checked on both sides, and a show that
   breaks it or a bound is not shown at all.** Other form: the dialog
   process relies on pledge's check alone. The rule is pledge's own, and the
   line and paragraph separators on top of it: a request that holds one
   passes pledge's checks and cannot be asked through this dialog.
7. **The bounds of section 3.** A request's call is at most 16 KiB and has
   at most 64 parameters of at most 512 bytes; the bounds leave room above
   that. Bytes are counted, not characters, so that both sides count alike.
8. **Security: a dialog process that is broken, or a question that cannot be
   shown, is a question that could not be asked**: never a yes, and not the
   person's no. Other form: taken as a decline, which would count against
   the agent for a fault that is not the person's answer.
9. **The timeout is relative milliseconds, enforced by the dialog process;
   pledge sends stop at its own deadline and takes the dialog process as
   broken 5 seconds later**, as the key holder protocol does.
10. **Any message other than stop while the window is up ends the dialog
    process**, as in the key holder protocol.
11. **The window's own words are not part of the protocol**, only that there
    is one button and that it declines.
12. **Only a request is shown by a dialog process.** The other questions
    pledge asks (admitting a program, a presence check, a confirmation) have
    a yes among their answers; a window that cannot say yes cannot ask them.
    Until they have a form of their own, a pledge that uses this dialog
    process cannot ask them at all.
