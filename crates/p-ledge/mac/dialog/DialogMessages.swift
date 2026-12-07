// The messages between pledge and its dialog process, byte for byte: ../../doc/dialog-protocol.md, sections 3 to 5.

import Foundation

enum DialogProtocol {
    static let version: UInt32 = 2
    /// The longest message of either side, without its length.
    static let maxFromPledge = 65_536
    static let maxFromDialog = 5
    /// Bytes, and the number of lines.
    static let maxTitle = 256
    static let maxLines = 128
    static let maxLabel = 64
    static let maxValue = 4096
    /// The buttons a show names beside the one that declines, and the bytes of a label.
    static let maxChoices = 3
    static let maxChoice = 64

    /// `message` as it crosses the pipe.
    static func frame(_ message: Data) -> Data { Wire.string(message) }
}

enum DialogText {
    /// Whether `text` may be shown: no control character, no bidirectional mark, no line or paragraph separator.
    static func fits(_ text: String) -> Bool {
        text.unicodeScalars.allSatisfy { scalar in
            switch scalar.value {
            case 0x00...0x1f, 0x7f...0x9f: return false
            case 0x061c, 0x200e, 0x200f, 0x202a...0x202e, 0x2066...0x2069: return false
            case 0x2028, 0x2029: return false
            default: return true
            }
        }
    }
}

struct DialogLine: Equatable {
    let label: String
    let value: String
}

/// One question: what to show, and for how long.
struct DialogShow: Equatable {
    let version: UInt32
    /// Milliseconds.
    let timeout: UInt32
    let title: String
    let lines: [DialogLine]
    /// The labels of the buttons that stand beside the one that declines. pledge names what each does; this program
    /// knows no meaning of a button and reports only its place.
    var choices: [String] = []

    /// Whether every length and count is within its bound and every text may be shown.
    var fits: Bool {
        let within = { (text: String, least: Int, most: Int) in
            (least...most).contains(text.utf8.count) && DialogText.fits(text)
        }
        guard timeout > 0, within(title, 1, DialogProtocol.maxTitle), (1...DialogProtocol.maxLines).contains(lines.count),
            choices.count <= DialogProtocol.maxChoices,
            choices.allSatisfy({ within($0, 1, DialogProtocol.maxChoice) })
        else { return false }
        return lines.allSatisfy {
            within($0.label, 1, DialogProtocol.maxLabel) && within($0.value, 0, DialogProtocol.maxValue)
        }
    }
}

private enum DialogType {
    static let show: UInt8 = 1
    static let stop: UInt8 = 2
    static let showing: UInt8 = 3
    static let declined: UInt8 = 4
    static let closed: UInt8 = 5
    static let chose: UInt8 = 6
}

/// What pledge says.
enum DialogRequest: Equatable {
    case show(DialogShow)
    case stop

    /// The request in `message` (type and payload); nil if it is not one, to the byte, or cannot be shown.
    init?(message: Data) {
        guard message.count <= DialogProtocol.maxFromPledge else { return nil }
        var reader = Wire.Reader(message)
        guard let type = reader.u8(), let request = DialogRequest.read(type, &reader), reader.remaining == 0
        else { return nil }
        self = request
    }

    private static func read(_ type: UInt8, _ reader: inout Wire.Reader) -> DialogRequest? {
        switch type {
        case DialogType.show:
            guard let version = reader.u32(), let timeout = reader.u32(), let title = reader.text(),
                let count = reader.u32(), count <= UInt32(DialogProtocol.maxLines)
            else { return nil }
            var lines: [DialogLine] = []
            for _ in 0..<count {
                guard let label = reader.text(), let value = reader.text() else { return nil }
                lines.append(DialogLine(label: label, value: value))
            }
            guard let choiceCount = reader.u32(), choiceCount <= UInt32(DialogProtocol.maxChoices) else { return nil }
            var choices: [String] = []
            for _ in 0..<choiceCount {
                guard let label = reader.text() else { return nil }
                choices.append(label)
            }
            let show = DialogShow(version: version, timeout: timeout, title: title, lines: lines, choices: choices)
            return show.fits ? .show(show) : nil
        case DialogType.stop:
            return .stop
        default:
            return nil
        }
    }

    /// The version a show names, whatever follows it; nil if `message` is no show.
    static func versionAsked(_ message: Data) -> UInt32? {
        var reader = Wire.Reader(message)
        guard reader.u8() == DialogType.show else { return nil }
        return reader.u32()
    }

    /// As it is, also where it could not be shown: the tool for checks by hand sends such a one on purpose.
    var message: Data {
        switch self {
        case .show(let show):
            var message = Wire.u8(DialogType.show)
            message += Wire.u32(show.version)
            message += Wire.u32(show.timeout)
            message += Wire.string(show.title)
            message += Wire.u32(UInt32(show.lines.count))
            for line in show.lines {
                message += Wire.string(line.label)
                message += Wire.string(line.value)
            }
            message += Wire.u32(UInt32(show.choices.count))
            for choice in show.choices {
                message += Wire.string(choice)
            }
            return message
        case .stop:
            return Wire.u8(DialogType.stop)
        }
    }
}

/// Why the dialog process closed the window.
enum DialogCause: UInt8 {
    case deadline = 1
    case stop = 2
    /// The person closed it.
    case window = 3
}

/// What the dialog process says. Nothing here agrees to anything: a button is the step before a touch, or an answer
/// that only narrows, and pledge decides which.
enum DialogAnswer: Equatable {
    case showing(UInt32)
    case declined
    case closed(DialogCause)
    case chose(UInt8)

    init?(message: Data) {
        guard message.count <= DialogProtocol.maxFromDialog else { return nil }
        var reader = Wire.Reader(message)
        guard let type = reader.u8(), let answer = DialogAnswer.read(type, &reader), reader.remaining == 0
        else { return nil }
        self = answer
    }

    private static func read(_ type: UInt8, _ reader: inout Wire.Reader) -> DialogAnswer? {
        switch type {
        case DialogType.showing: return reader.u32().map(DialogAnswer.showing)
        case DialogType.declined: return .declined
        case DialogType.chose: return reader.u8().map(DialogAnswer.chose)
        case DialogType.closed: return reader.u8().flatMap(DialogCause.init(rawValue:)).map(DialogAnswer.closed)
        default: return nil
        }
    }

    var message: Data {
        switch self {
        case .showing(let version): return Wire.u8(DialogType.showing) + Wire.u32(version)
        case .declined: return Wire.u8(DialogType.declined)
        case .closed(let cause): return Data([DialogType.closed, cause.rawValue])
        case .chose(let place): return Data([DialogType.chose, place])
        }
    }
}
