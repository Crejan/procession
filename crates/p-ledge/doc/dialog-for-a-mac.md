# The dialog program for a Mac: how it is built and what only a look shows

*Explanation.*

`pledge-dialog` is a program in Swift ([`../mac/dialog/`](../mac/dialog/))
that shows one request in a window and speaks
[the dialog protocol](dialog-protocol.md) on its standard input and output.
It can say that the person declined or that the window was closed, and
nothing else: it has no button that approves
([`../adr/mac-process-split.md`](../adr/mac-process-split.md)). It takes no
argument and reads no setting, no environment variable and no file. pledge's
side is [`../src/dialog_process.rs`](../src/dialog_process.rs). `pledge serve`
starts it for each request where `config.json` names it (`../SPEC.md`,
section 8), without arguments and with an empty environment.

## Building

In `crates/p-ledge/mac`, with the Command Line Tools (no Xcode, no SwiftPM):

| Command | Makes |
|---|---|
| `make dialog` | `mac/build/pledge-dialog`, the one with the window |
| `make dialog-scripted` | `mac/build/pledge-dialog-scripted`, without a window, answered by a script |
| `make dialog-drive` | `mac/build/pledge-dialog-drive`, which speaks to a dialog program by hand |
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
line is in view. Below stand the window's own words, that it cannot approve,
and its one button, `Decline`. The window comes up above the other windows
and does not take the keyboard from them. It has no menu and no icon in the
Dock. The process ends with its ending: the window never outlives the answer.

**The build without a window** takes its step from the last word of the
title, in square brackets: `[decline]`, `[close]`, `[hold]`, `[die]`,
`[die-shown]`, `[mute]`, and `[say 0502]` for a message given in hex;
`mac/dialog/scripted/Scripted.swift` has all of them. A title without one
holds.

**The tests are a check of** the protocol in both directions against the
page's examples, the bounds and the rule for text, what pledge makes of each
ending and of a program that dies, keeps silent or says what the page does
not know, the deadline and stop, one dialog at a time, and that the sources
of the window reach no network, no file and no keychain and have one button.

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
| 1 | `$V $W short`, then look, then press `Decline` | the terminal says `11 lines, timeout 60000 ms`, then `showing, version 1` after well under a second. A window named `pledge` is above the other windows. In it, from the top: the title `an agent asks for this to be carried out` in bold; eleven lines in this order: `person`, `agent`, `service`, `action`, `parameter`, `parameter`, `the agent's claim`, `exposure`, `damage`, `disruption`, `deadline`, each label small and grey with its value below it; the sentence `This window cannot approve anything. It can only decline.`; one button, `Decline`. No other button, no menu of its own, no icon in the Dock. After the press the window is gone at once and the terminal says `declined` |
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
