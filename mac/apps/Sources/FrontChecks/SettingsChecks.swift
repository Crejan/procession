import Foundation
import PreserveModel
import SocketClient

/// The settings of a Mac as preserve gives them: what the app says of folders that lie one inside another.
func settingsChecks() {
    Harness.check("a_folder_inside_another_source_is_said_to_be_in_both") {
        func settings(_ paths: [(String, String)]) throws -> PreserveSettings {
            let list = paths.map { #"{"name":"\#($0.0)","path":"\#($0.1)","escaped":false}"# }.joined(separator: ",")
            let text =
                #"{"sources":{"from":"person","revision":"r","list":["# + list
                + #"]},"excludes":{"from":"default","revision":"e","lines":[]},"bounds":{"sources_max":32}}"#
            return try PreserveSettings(try JSONValue.parse(Data(text.utf8)))
        }
        // the default's home and a folder added inside it: both, until the person removes the home
        let both = try settings([("home", "/Users/kim"), ("notes", "/Users/kim/Documents/Notes")])
        let found = both.nested()
        expectEqual(found.count, 1, "one folder inside another")
        expectEqual(found.first?.inner.name.raw, "notes")
        expectEqual(found.first?.outer.name.raw, "home")
        if let pair = found.first {
            let words = Words.nestedSource(inner: pair.inner, outer: pair.outer)
            expect(words.contains("/Users/kim/Documents/Notes") && words.contains("/Users/kim"), words)
        }
        // a folder that only starts with the other's name is not inside it
        expectEqual(try settings([("work", "/Users/kim/Work"), ("shop", "/Users/kim/Workshop")]).nested().count, 0)
        expectEqual(try settings([("home", "/Users/kim"), ("other", "/Users/kimberly")]).nested().count, 0)
    }
}
