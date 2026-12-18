/// The name preserve is given for a folder the person adds as a source: a plain word (`[a-z0-9][a-z0-9._-]{0,63}`)
/// made of the folder's own name, and one that no source has. The name is what the ledger and the jobs call the source;
/// the person is shown the folder.
public enum SourceNames {
    public static func name(for folder: String, avoiding taken: [String]) -> String {
        let last = folder.split(separator: "/").last.map(String.init) ?? ""
        var word = ""
        for scalar in last.lowercased().unicodeScalars {
            let plain = (scalar.value >= 0x61 && scalar.value <= 0x7a) || (scalar.value >= 0x30 && scalar.value <= 0x39)
            if plain || scalar == "." || scalar == "_" || scalar == "-" {
                word.unicodeScalars.append(scalar)
            } else if !word.hasSuffix("-") {
                word.append("-")
            }
        }
        while let first = word.unicodeScalars.first, !((first.value >= 0x61 && first.value <= 0x7a) || (first.value >= 0x30 && first.value <= 0x39)) {
            word.removeFirst()
        }
        if word.isEmpty { word = "folder" }
        word = String(word.prefix(56))
        var candidate = word
        var count = 1
        while taken.contains(candidate) {
            count += 1
            candidate = "\(word)-\(count)"
        }
        return candidate
    }
}
