// One frame per message (ADR mac-holder-binds-each-request-to-pledge, "The transport"): a dictionary with one key,
// `frame`, whose value is the bytes of one frame, its length included. The holder and its test tool share this.

import Foundation
import XPC

enum XpcFrame {
    private static let key = "frame"

    static func message(_ frame: Data) -> xpc_object_t {
        let message = xpc_dictionary_create_empty()
        frame.withUnsafeBytes { xpc_dictionary_set_data(message, key, $0.baseAddress!, $0.count) }
        return message
    }

    /// The bytes under `frame`; nil for a message of any other form. Whether they are one frame is not looked at here.
    static func frame(_ message: xpc_object_t) -> Data? {
        guard xpc_dictionary_get_count(message) == 1 else { return nil }
        var length = 0
        guard let bytes = xpc_dictionary_get_data(message, key, &length) else { return nil }
        return Data(bytes: bytes, count: length)
    }

    static func errorText(_ error: xpc_object_t) -> String {
        holder_error_text(error).map { String(cString: $0) } ?? "an event without a description"
    }
}
