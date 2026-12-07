// Stands in for the window and the person, in a program of its own: the Makefile compiles this directory or window/,
// never both. Nothing is shown anywhere. What happens is the last word of the title, in square brackets.

import Foundation

enum ScriptStep: Equatable {
    /// Nobody answers: the window stays until the deadline or stop.
    case hold
    /// The person presses the button that declines.
    case decline
    /// The person presses the button at this place of the show's list. Not checked against the list: a test sends
    /// a place the show did not name on purpose.
    case choose(UInt8)
    /// The person closes the window.
    case close
    /// The program dies before the window is up.
    case die
    /// The program dies with the window up.
    case dieShown
    /// The window never comes up, and the program stays.
    case mute
    /// With the window up, the program writes this message, whatever it is.
    case say(Data)

    /// The step a title asks for: hold where it names none, nil for one this program does not know.
    static func of(_ title: String) -> ScriptStep? {
        guard title.hasSuffix("]"), let open = title.lastIndex(of: "[") else { return .hold }
        let word = String(title[open...].dropFirst().dropLast())
        switch word {
        case "hold": return .hold
        case "decline": return .decline
        case _ where word.hasPrefix("choose "):
            return UInt8(word.dropFirst(7)).map(ScriptStep.choose)
        case "close": return .close
        case "die": return .die
        case "die-shown": return .dieShown
        case "mute": return .mute
        default:
            guard word.hasPrefix("say "), let bytes = hex(String(word.dropFirst(4))) else { return nil }
            return .say(bytes)
        }
    }

    private static func hex(_ digits: String) -> Data? {
        let digits = Array(digits)
        guard !digits.isEmpty, digits.count % 2 == 0 else { return nil }
        var bytes = Data()
        for index in stride(from: 0, to: digits.count, by: 2) {
            guard let byte = UInt8(String(digits[index...(index + 1)]), radix: 16) else { return nil }
            bytes.append(byte)
        }
        return bytes
    }
}

func present(_ show: DialogShow, _ session: DialogSession) -> Never {
    DialogLog.line("SCRIPTED: no window, nobody is asked")
    guard let step = ScriptStep.of(show.title) else {
        DialogLog.line("a step this program does not know")
        _exit(4)
    }
    switch step {
    case .hold:
        session.showing()
    case .decline:
        session.showing()
        session.end(.declined)
    case .choose(let place):
        session.showing()
        session.end(.chose(place))
    case .close:
        session.showing()
        session.end(.closed(.window))
    case .die:
        _exit(3)
    case .dieShown:
        session.showing()
        _exit(3)
    case .mute:
        break
    case .say(let message):
        session.showing()
        let frame = Array(DialogProtocol.frame(message))
        _ = Darwin.write(session.output, frame, frame.count)
    }
    // The deadline, stop and pledge's end go on being watched.
    DialogSession.park()
}
