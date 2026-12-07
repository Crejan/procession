# The dialog program for a Mac: how it is built and what only a look shows

*Explanation.*

`pledge-dialog` is a program in Swift ([`../mac/dialog/`](../mac/dialog/))
that shows one question in a window and speaks
[the dialog protocol](dialog-protocol.md) on its standard input and output.
It can say that the person declined, that the window was closed, or which of
the buttons that pledge named in the show was pressed, and nothing else: it has
no button that approves, and it knows no meaning of a button
([`../adr/mac-process-split.md`](../adr/mac-process-split.md)). It takes no
argument and reads no setting, no environment variable and no file. pledge's
side is [`../src/dialog_process.rs`](../src/dialog_process.rs). `pledge serve`
starts it for each question where `config.json` names it (`../SPEC.md`,
section 8), without arguments and with an empty environment. The questions
asked in it are a request, the question of a setup and of `agents start`
(a button that goes on to the key holder's touch), and the question about an
unknown program (a button each for admitting it once, admitting it generally
and blocking it); with them `pledge serve` needs no terminal on a Mac.

## Building

In `crates/p-ledge/mac`, with the Command Line Tools (no Xcode, no SwiftPM):

| Command | Makes |
|---|---|
| `make dialog` | `mac/build/pledge-dialog`, the one with the window |
| `make dialog-scripted` | `mac/build/pledge-dialog-scripted`, without a window, answered by a script |
| `make dialog-drive` | `mac/build/pledge-dialog-drive`, which speaks to a dialog program by hand: the samples `short`, `long` and `refused` of a request, `go-on` and `admission` with their buttons |
| `make test` | the tests, the key holder's too; builds the first two and starts neither |
| `make clean` | removes `mac/build/`, which holds everything that is built |

Nothing here signs. The window runs from an unsigned build; the release's
signature is not part of this page.

## How it is made

| File | What |
|---|---|
| `mac/src/Wire.swift`, `mac/dialog/DialogMessages.swift` | the bytes of the protocol, both ways, the bounds and the rule for text |
| `mac/dialog/DialogSession.swift` | the pipe: the one show, stop, the deadline, the ending, the end of either side |
| `mac/dialog/main.swift` | refuses arguments, keeps the pipe apart from what a framework prints |
| `mac/dialog/window/` | the window |
| `mac/dialog/scripted/` | what stands in for the window and the person |
| `mac/tools/dialog-drive/` | the tool for a look by hand |

The Makefile compiles `mac/dialog/window/` or `mac/dialog/scripted/`, never
both: which one a program has is fixed when it is built.

**The window** shows the title, then every line in the order it came: the
label small, the value below it in a fixed-width type. A value wraps; a word
longer than a line breaks inside the word; lines that do not fit the window
are reached by scrolling, and a sentence under them says so until the last
line is in view. Below stand the window's own words, that it cannot approve
(where the show has buttons of its own: that only the touch does), and its
buttons: those of the show, each with the label pledge gave it, then `Decline`
at the right edge. They stand in a row where they fit and one under the other
where they do not, so that no label is cut. A button of the show says its
place and nothing more. The window comes up above the other windows
and does not take the keyboard from them. It has no menu and no icon in the
Dock. The process ends with its ending: the window never outlives the answer.

**The build without a window** takes its step from the last word of the
title, in square brackets: `[decline]`, `[close]`, `[hold]`, `[die]`,
`[die-shown]`, `[mute]`, `[choose 0]` for the first button of the show, and `[say 0502]` for
a message given in hex;
`mac/dialog/scripted/Scripted.swift` has all of them. A title without one
holds.

**The tests are a check of** the protocol in both directions against the
page's examples, the bounds and the rule for text, what pledge makes of each
ending and of a program that dies, keeps silent or says what the page does
not know, the deadline and stop, one dialog at a time, and that the sources
of the window reach no network, no file and no keychain, and that its buttons
are the one that declines and those that say their place.

**They are no check of** the window: that it comes up, where, what it shows
and how, that nothing is cut, the button and the close button. No test
starts the build with the window. Only a look by a person shows those.

`cargo test -p p-ledge` drives the build without a window with pledge's own
`Dialogs` where `mac/build/pledge-dialog-scripted` is built and not older than
its sources; otherwise those tests say `SKIPPED`, and fail under
`PLEDGE_REQUIRE_SWIFT_HOLDER=1`.

## A look at the window

A hand check for the owner, on their own Mac, in a terminal of the logged-in
session (not over `ssh`). It needs no key, no keychain and no signature. It
is valid for the commit it ran on: record the date, `git rev-parse HEAD`,
`sw_vers` and what each step showed. Where a step shows something else than
it says, write down what, and go on. A step marked **to see** has no known
answer.

From the root of the checkout, in zsh:

```sh
cd crates/p-ledge/mac
make clean && make dialog dialog-drive
W=$PWD/build/pledge-dialog
V=$PWD/build/pledge-dialog-drive
```

The second line prints two `swiftc` lines and no warning. The tool starts the
dialog program, sends it one sample request and prints what comes back, with
the time since the start.

| | Command | What to see |
|---|---|---|
| 1 | `$V $W short`, then look, then press `Decline` | the terminal says `11 lines, 0 buttons besides Decline, timeout 60000 ms`, then `showing, version 2` after well under a second. A window named `pledge` is above the other windows. In it, from the top: the title `an agent asks for this to be carried out` in bold; eleven lines in this order: `person`, `agent`, `service`, `action`, `parameter`, `parameter`, `the agent's claim`, `exposure`, `damage`, `disruption`, `deadline`, each label small and grey with its value below it; the sentence `This window cannot approve anything. It can only decline.`; one button, `Decline`. No other button, no menu of its own, no icon in the Dock. After the press the window is gone at once and the terminal says `declined` |
| 2 | `$V $W short`, then type a few letters on the keyboard | **to see:** the letters arrive in the terminal, not in the window: it did not take the keyboard. Then close the window with the red button in its title bar: `closed by the person` |
| 3 | `$V $W short --timeout 5000` | the window goes away by itself; `after 5.0 s: closed at the deadline` |
| 4 | `$V $W short --stop-after 3000` | `stop`, the window goes away, `after 3.0 s: closed by stop` |
| 5 | `$V $W long --timeout 600000`, then read as in step 6, then press `Decline` | `70 lines`, and ten minutes to read them. The window is not taller than the screen, has a scroller at its right edge, and under the lines the sentence `There is more below. Scroll to read every line.` |
| 6 | in the window of step 5, scroll to the end, line by line | nothing is cut and nothing ends in three dots. The fifth line, a path of about 500 characters, wraps and ends in `/end`. The sixth, `0123456789abcdef` 32 times without a space, breaks inside the word and ends in `89abcdef`. The seventh shows `Zürich, Øresund, Łódź, 東京都, Αθήνα, Санкт-Петербург`, every letter legible. The eighth shows `l1lI1l0OoO0`, and small L, one, capital i, zero and capital o can be told apart. Then `option-5` to `option-60`, none missing, in order. The last line says `the last line: if this is in view, every line was reachable`, and with it in view the sentence about more below is gone. `Decline` was in view the whole time |
| 7 | `$V $W refused` | no window. `pledge-dialog: the first message is not a show that reads and can be shown: nothing is shown`, then `the program ended without an answer (status 2)`: a value with a line break in it is not shown, not even without the break |
| 8 | `$V $W short & sleep 3; kill $!; sleep 1; pgrep -fl pledge-dialog` | the window comes up and goes away after 3 seconds, when the tool is ended: the dialog program does not outlive whoever started it. The last command prints nothing |
| 9 | **to see:** `$V $W short --timeout 20000` while another program is in full screen, and once more with a second display attached, if there is one | whether the window comes up where the person is looking, and above the full screen. Write down where it came up |
| 10 | `make clean` | `build/` is gone |

Not in this look: `pledge serve` starting the dialog program and the window
together with the key holder's prompt (both are
[the first approval on a Mac](first-approval-on-a-mac.md)), VoiceOver.

## The window with pledge's own code, one run

`hand-test/window-run.sh` ([`../mac/hand-test/window-run.sh`](../mac/hand-test/window-run.sh))
is the run of the questions that are asked in the window, on the operator's own
Mac, in a terminal of the logged-in session. It builds the window from a copy of
the sources in a directory of its own (the checkout's `mac/build/` stays as it
is), builds pledge's tool `dialog-ask` ([`../examples/dialog-ask.rs`](../examples/dialog-ask.rs)),
which asks one question through the dialog program as `pledge serve` does,
starts the window, reads what comes back and asks the person only what a look
alone shows. It makes no key, starts no `pledge serve` and asks nothing of a key
holder: the touch that follows a button is the key holder's and is in
[the first approval](first-approval-on-a-mac.md), step 22.

On the Mac, in Terminal, from anywhere in the checkout that is on the commit to
check:

```sh
cd "$(git rev-parse --show-toplevel)"
sh crates/p-ledge/mac/hand-test/window-run.sh
```

The script finds the commit itself, prints it as
`this record is for the commit` followed by its hash, and stops where tracked
files differ from it. Steps 3 and 6 alone, the two whose looks are not shown
yet:

```sh
cd "$(git rev-parse --show-toplevel)"
sh crates/p-ledge/mac/hand-test/window-run.sh --steps 3,6
```

Those two take about 2 minutes at the windows, after a build of a few minutes
that needs nobody (both are estimates). The record of such a run names the
steps that were not run.

It needs the Command Line Tools, cargo and perl, no identity and no profile, and
it asks for nothing but returns and answers at the terminal and presses in the
window. Where a window is to be looked at (steps 3, 6, 10 and 11), the script
names what to look at, waits for return, opens the window and keeps it up, for
up to 10 minutes, while it asks one thing at a time; `y` says it was so, and
anything else is written down as typed. Only then does it say what to press
([the rule](../../../ci/hand-test/README.md)). In the other steps it says what to
press before the window opens; a window nobody answers goes away by itself after
2 minutes, and the step then reports a difference. It ends with the path of its
record, to send back. If the run is stopped, or something is left, run
`sh crates/p-ledge/mac/hand-test/window-run.sh --undo`; it ends what ran under
the run's directory, removes it, and says what is still there.

| | What is shown | What the run checks, and what it asks the person |
|---|---|---|
| 3 | the question of a setup, by the window alone, held up: `Go on to the touch` | `showing, version 2` and `chose button 1: Go on to the touch`. Asked: the terminal keeps the keyboard (the answer arrives while the window is up), the title, the six labels with their values, the sentence about the touch, the two buttons, no new icon in the Dock, the menu bar still names the terminal app |
| 4, 5 | the same: `Decline`, then the window closed with the red button | `declined`, `closed by the person` |
| 6 | the question about an unknown program, by the window alone, the first window held up | `chose button 2: Admit generally` and `chose button 3: Block this program`. Asked: the title, the three labels, the four buttons in their order, none cut |
| 7 | nobody answers | the window goes away after 5 seconds: `closed at the deadline` |
| 8 | pledge's own code, the question of a setup | `go on: the person went on to the touch (this is no yes)` for the button, `go on: no` for `Decline` |
| 9 | pledge's own code, an unknown program that may be admitted generally | `admit once`, `admit generally`, `block`, `decline once` for the four buttons |
| 10 | the same for a program that may not be admitted generally, the first window held up | `block` and `admit once`. Asked: the buttons are `Admit once`, `Block this program` and `Decline`, no `Admit generally` |
| 11 | a request, held up | `request: declined`. Asked: `Decline` is the only button, the sentence that the window can only decline |
| 12 | the question is no longer wanted after 3 seconds | the window goes away by itself; `the question was no longer wanted` |
| 13 | nothing of the run is left | no process under the run's directory |

Not in this run: the key holder's touch after a button, which is the first
approval's; that a click on `Admit generally` takes effect only after a presence
check that names the program (tested against a model of a Mac in the Linux
guest); VoiceOver; a screen with another scale. The run is valid for the commit
it names. `hand-test/tests/window-run-test.sh` runs the script's flow against
stand-ins on any system, and shows nothing of a window.
