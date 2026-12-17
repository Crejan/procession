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
  shows what it is handed and can say that the person declined, that the
  window was closed, or which of the buttons that pledge named in the show
  the person pressed. It holds no key, decides nothing, has no connection to
  `control.sock`, no network, no file and no state
  ([`../adr/mac-process-split.md`](../adr/mac-process-split.md)).
- **It can never approve.** Where a key enforces presence, the person's yes is
  the answer to the key holder's prompt, never a click
  ([`../adr/a-plan-keeps-two-steps-as-a-delegation-does.md`](../adr/a-plan-keeps-two-steps-as-a-delegation-does.md)).
  No message of this protocol says yes, and pledge reads none as one
  (section 7). A button is the step before a touch, or an answer that only
  narrows (a program blocked); what a button released alone, nothing could
  be.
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
| the number of buttons | 0 to 3 |
| the label of a button | 1 to 64 bytes |
| the timeout | 1 to 4294967295 milliseconds |

## 4. Messages

| Type | Message | From | Payload |
|---|---|---|---|
| `1` | show | pledge | `uint32` version, `uint32` timeout, `text` title, `uint32` count, then per line: `text` label, `text` value; then `uint32` number of buttons, then per button: `text` label |
| `2` | stop | pledge | (none) |
| `3` | showing | the dialog process | `uint32` version |
| `4` | declined | the dialog process | (none) |
| `5` | closed | the dialog process | `byte` cause: `1` deadline, `2` stop, `3` window |
| `6` | chose | the dialog process | `byte` place of the button in the show's list, from `0` |

There is no message of type `0` and none that says yes.

- **show** is the first message, and the only one of its kind: the version
  pledge speaks (section 8), how long the window may stay, what to show, and
  the buttons that stand beside the one that declines. The timeout is in
  milliseconds, counted by the dialog process from when it has read the
  message.
- **stop** closes the window (section 6).
- **showing** says that the window is on the screen with every line. It
  comes once, before any answer of the person, and names the version the
  dialog process speaks.
- **declined**, **chose** and **closed** are the endings. Exactly one ending is
  the last message of a dialog process:

| Ending | Meaning |
|---|---|
| declined | the person pressed the button that declines |
| chose, place `n` | the person pressed the button at place `n` of the show's list (`0` is the first) |
| closed, cause `3` window | the person closed the window |
| closed, cause `1` deadline | the dialog process closed the window at the timeout |
| closed, cause `2` stop | the dialog process closed the window on stop |

declined, chose and closed with cause `3` come only after showing. chose
names a place that the show's list has; a show with no buttons has none to
press. closed with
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
  than its bytes. This is the rule pledge's own checks apply to everything
  from outside (a window starts a new line at a separator). pledge checks
  the whole rule before it sends, and the dialog process checks what it is
  handed. A show that breaks it, or
  a bound of section 3, is **not shown at all**: never shortened, never
  cleaned (the reason is that of
  [`../../../doc/adr/presence-prompt-names-what-is-asked-and-never-cuts.md`](../../../doc/adr/presence-prompt-names-what-is-asked-and-never-cuts.md):
  what was left out is where a lie would be).
- **The buttons** are those of the show's list, in its order, each with its
  label as it came, beside the one that declines. The label is pledge's
  word for what the button does and is shown as given; the dialog process
  gives no meaning to a button and knows none.
- Besides the message the window has words of its own, the same for every
  question: its name, the button that declines, and where the approval is
  given: the key holder approves at the Mac's own Touch ID prompt, and a button
  here only declines or is a step before it. The button
  that declines is always there. Nothing in the window approves.

## 6. One question, stop, the deadline, and the end of either side

- **One question per process.** pledge starts a dialog process, sends one
  show and reads until the ending. After its ending the dialog process
  writes nothing more and exits. pledge runs one dialog process at a time; a
  question that waits its turn counts the wait against its own time
  ([`../adr/a-plan-keeps-two-steps-as-a-delegation-does.md`](../adr/a-plan-keeps-two-steps-as-a-delegation-does.md):
  one dialog at a time).
- **Showing.** pledge takes a dialog process that has not said showing 5
  seconds after the show was written as broken, unless an ending came first.
- **Stop.** pledge sends stop when the question is no longer wanted. The
  dialog process closes the window and ends with closed, cause `2`; if the
  person answered first, with that answer. Stop has no reply of its own.
  A button pressed before pledge's stop is taken as no answer if the stop
  was sent before pledge read it (section 7).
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
  names a button that the show did not list, or keeps silent past a bound
  above. pledge then ends the process and takes the question as one that could
  not be asked (section 7). Another question starts another process.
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
| chose, place `n` | the person pressed the button at place `n`: the step before the key holder's touch, or the answer that the button names. If pledge had sent stop before it read the message, what pledge stopped it for |
| closed, cause `1` deadline | nobody answered in time |
| closed, cause `2` stop, after pledge's stop | what pledge stopped it for: no longer wanted, or its own deadline |
| a dialog process that is broken, or cannot be started | the question could not be asked |
| a `Description` that breaks section 3 or 5 | the question could not be asked; no process is started |

- **Nothing here is a yes.** Whatever a dialog process writes, the most it
  reaches is the person's no, or a button of the show: a click a program can
  send as well as a person. So a button never releases a signature, never
  approves a request and never admits a program for good alone; what pledge
  does with it is only to go on to the touch of the key holder's, or to
  narrow. A question that could not be asked is never taken as agreed to, and
  it is not the person's no either: it does not count toward muting.
- A decline or a closed window that arrives after pledge sent stop is taken as
  it is: a no that came first stands. A button does not: after a stop the
  question is no longer wanted, and the step it asked for is not taken.
- What pledge does with a request whose question could not be asked, or was
  declined, is in [`../SPEC.md`](../SPEC.md) and not on this page.

## 8. Versions

- This page is **version 2**. Any change to the bytes of sections 3 to 5 is
  a new version. Version 1 had no buttons: its show ended with the last line,
  and it could say declined and closed only.
- The show names the one version pledge speaks. A dialog process that does
  not speak it shows nothing and exits; it names both versions on its
  standard error.
- showing names the one version the dialog process speaks. If it is not
  pledge's, the dialog process is broken.
- Every version keeps the type byte and the version field where they are, so
  that a show is read up to the version field by one layout.

## 9. Examples

Hex bytes as they cross the pipe, frame length included.

#### Example: show

Version 2, timeout 60000 ms, the title `a request`, two lines: `action` with
the value `restart`, and `host` with the value `a.example`, and no button.

```hex
00 00 00 48 01 00 00 00 02 00 00 ea 60 00 00 00 09 61 20 72 65 71 75 65 73 74 00 00 00 02 00 00 00 06 61 63 74 69 6f 6e 00 00 00 07 72 65 73 74 61 72 74 00 00 00 04 68 6f 73 74 00 00 00 09 61 2e 65 78 61 6d 70 6c 65 00 00 00 00
```

#### Example: show with a button

The same, with one button, `Go on to the touch`.

```hex
00 00 00 5e 01 00 00 00 02 00 00 ea 60 00 00 00 09 61 20 72 65 71 75 65 73 74 00 00 00 02 00 00 00 06 61 63 74 69 6f 6e 00 00 00 07 72 65 73 74 61 72 74 00 00 00 04 68 6f 73 74 00 00 00 09 61 2e 65 78 61 6d 70 6c 65 00 00 00 01 00 00 00 12 47 6f 20 6f 6e 20 74 6f 20 74 68 65 20 74 6f 75 63 68
```

#### Example: stop

```hex
00 00 00 01 02
```

#### Example: showing

The dialog process speaks version 2.

```hex
00 00 00 05 03 00 00 00 02
```

#### Example: declined

```hex
00 00 00 01 04
```

#### Example: chose the first button

```hex
00 00 00 02 06 00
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
receives what to show, and that it never approves. They do not fix what
follows. Each point is the simplest form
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
   process relies on pledge's check alone. The rule is pledge's own, the
   same on both sides.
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
12. **Buttons beside the one that declines, named by pledge** (new in
    version 2; operator, 2026-12-02: the questions that are still asked on the
    terminal of `pledge serve` move into the window, the touch being the
    yes). A question with a touch after it needs a step before the touch
    (a setup and a delegation keep two steps,
    [`../adr/a-plan-keeps-two-steps-as-a-delegation-does.md`](../adr/a-plan-keeps-two-steps-as-a-delegation-does.md)),
    and the question about an unknown program has several answers. Other
    form: a window that shows the question while the key holder's prompt is
    up (one step, which those ADRs do not allow for a delegation or a
    setup), or one button per kind of question, fixed in the dialog program
    (which would give it a meaning to know and to get wrong). The dialog
    process gives no meaning to a button; pledge names what each does and
    reads the place back.
13. **Security: chose is no yes and is read only where a touch follows or
    where the answer narrows.** A button is a click, which a program can send
    as well as a person; so that `pledge serve` takes "go on" only as the
    step before the key holder's prompt, takes "admit once" only as the step
    before the signature's touch, and takes "admit generally" only after a
    presence check of the key holder's that names the program. "Block" and
    "decline" narrow. Other form: a button that approves, which no message
    of this protocol may be.
14. **Security: chose names a place the show listed, from a window that is
    up, and not after a stop; else the dialog process is broken or the
    question is no longer wanted.** Other form: taken as it comes.
15. **The most buttons is three**, the question about an unknown program
    being the most that needs them (admit once, admit generally, block). A
    label has the bounds of a label of a line.
