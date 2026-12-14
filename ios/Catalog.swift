import Foundation

struct Timing: Codable {
    let t: Double
    let words: [[Double]]
}

struct Details: Codable {
    var title: String
    var artist: String
    var album = ""
    var cover: Data?
    var lyrics: String?
    var lines: [Timing]?
    var liked: Bool?
    var plays: Int?
    var offset: Double?
}

extension URL {
    var key: String { lastPathComponent }
    var sidecar: URL { appendingPathExtension("pear.json") }
}

struct History: Codable {
    var likes = [String:Bool]()
    var counts = [String:Int]()
    var dates = [String:Date]()
    var lists = [String:[String]]()
    var offsets = [String:Double]()
    var hidden = Set<String>()
    var queue = [String]()
    var last: String?
    var position = 0.0
    var seconds = 0.0
    var gains = Array(repeating: Float(0), count: 10)
}

struct Lyric: Identifiable {
    var id: Int
    var time: Double
    var text: String
    var starts: [Double]
    static func parse(_ item: Details) -> [Lyric] {
        var result = [Lyric]()
        for line in (item.lyrics ?? "").components(separatedBy: .newlines) {
            guard line.hasPrefix("["), let end = line.firstIndex(of: "]") else { continue }
            let parts = line[line.index(after: line.startIndex)..<end].split(separator: ":")
            guard parts.count == 2, let m = Double(parts[0]), let s = Double(parts[1]) else { continue }
            let t = m*60+s
            let label = String(line[line.index(after: end)...]).trimmingCharacters(in: .whitespaces)
            guard t.isFinite, !label.isEmpty else { continue }
            let times = item.lines?.first { abs($0.t - t) < 0.06 }?.words.compactMap { $0.first } ?? []
            result.append(Lyric(id: result.count, time: t, text: label, starts: times))
        }
        return result
    }
}

struct PlaylistImport {
    typealias Row = (title: String, artist: String)
    typealias Object = [String:Any]

    static func csv(_ line: String) -> [String] {
        var fields = [""]
        var quoted = false
        var chars = line.makeIterator()
        var lastQuote = false
        while let ch = chars.next() {
            if ch == "\"" {
                if lastQuote && !quoted { fields[fields.count-1].append(ch) }
                quoted.toggle()
                lastQuote = !quoted
            } else {
                if ch == "," && !quoted { fields.append("") }
                else { fields[fields.count-1].append(ch) }
                lastQuote = false
            }
        }
        return fields
    }

    static func rows(_ data: Data, json: Bool) throws -> [Row] {
        if json {
            let root = try JSONSerialization.jsonObject(with: data)
            let object = root as? Object
            let lists = (object?["playlists"] as? [Object]) ?? []
            let items = (root as? [Object]) ?? (object?["items"] as? [Object]) ??
                (object?["tracks"] as? [Object]) ?? lists.flatMap { $0["items"] as? [Object] ?? [] }
            return items.compactMap { row -> Row? in
                let track = row["track"] as? Object ?? row
                guard let title = track["trackName"] as? String ?? track["name"] as? String ?? track["title"] as? String else { return nil }
                let artists = track["artists"] as? [Object]
                let artist = track["artistName"] as? String ?? track["artist"] as? String ?? artists?.first?["name"] as? String
                return (title, artist ?? "")
            }
        }
        let lines = String(decoding: data, as: UTF8.self).replacingOccurrences(of: "\u{FEFF}", with: "").components(separatedBy: .newlines)
        let header = csv(lines.first?.lowercased() ?? "")
        guard let title = header.firstIndex(where: { ["track name","title","name"].contains($0) }) else { return [] }
        let artist = header.firstIndex { ["artist name(s)","artist name","artist","artists"].contains($0) }
        return lines.dropFirst().compactMap { line -> Row? in
            let fields = csv(line)
            guard fields.indices.contains(title), !fields[title].isEmpty else { return nil }
            let name = artist.flatMap { fields.indices.contains($0) ? fields[$0] : nil } ?? ""
            return (fields[title], name.components(separatedBy: ";").first ?? "")
        }
    }

    static func normalized(_ text: String) -> String {
        text.folding(options: [.diacriticInsensitive, .caseInsensitive], locale: .current)
            .filter { $0.isLetter || $0.isNumber }
    }
}

