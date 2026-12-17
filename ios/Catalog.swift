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
    var following: Set<String>? = nil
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


/// Splits "A, B & C feat. D" into the credited artists, like the desktop library index.
func splitArtists(_ text: String) -> [String] {
    let separators = [", ", " & ", " feat. ", " feat ", " ft. ", " ft ", " x ", " with ", " and ", "; ", " / "]
    var parts = [String]()
    var start = text.startIndex
    var i = text.startIndex
    while i < text.endIndex {
        if i > start, let sep = separators.first(where: { text[i...].lowercased().hasPrefix($0) }) {
            parts.append(String(text[start..<i]))
            i = text.index(i, offsetBy: sep.count, limitedBy: text.endIndex) ?? text.endIndex
            start = i
        } else { i = text.index(after: i) }
    }
    if start < text.endIndex { parts.append(String(text[start...])) }
    return parts.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
}

// MARK: Cinema lyric model (a port of the desktop "Edit" look)

struct CineWord: Equatable {
    var text: String
    var start: Double
    var end: Double
    var adlib: Bool
}

struct CineLine: Equatable {
    var time: Double
    var text: String
    var words: [CineWord]
    var timed: Bool
    var backing: Bool {
        let trimmed = text.trimmingCharacters(in: .whitespaces)
        let tail = trimmed.trimmingCharacters(in: CharacterSet(charactersIn: ",.!?"))
        return (trimmed.hasPrefix("(") && tail.hasSuffix(")")) || (!words.isEmpty && words.allSatisfy(\.adlib))
    }
}

struct CinePhrase: Equatable {
    var line: Int
    var range: Range<Int>
    var start: Double
    var finish: Double
    var lane = 0
}

enum Cine {
    /// Word timings come from the PC's .words.json when their count matches the text,
    /// otherwise the words are spread evenly across the line, as on desktop.
    static func lines(_ item: Details) -> [CineLine] {
        let parsed = Lyric.parse(item)
        var result = [CineLine]()
        for (index, line) in parsed.enumerated() {
            let parts = line.text.split(whereSeparator: \.isWhitespace).map(String.init)
            guard !parts.isEmpty else { continue }
            var inside = false
            var marks = [Bool]()
            for part in parts {
                if part.hasPrefix("(") { inside = true }
                marks.append(inside)
                if part.hasSuffix(")") { inside = false }
            }
            let ranges = item.lines?.first { abs($0.t - line.time) < 0.06 }?.words
            if let ranges, ranges.count == parts.count, ranges.allSatisfy({ $0.count >= 2 }) {
                let words = parts.indices.map { CineWord(text: parts[$0], start: ranges[$0][0], end: ranges[$0][1], adlib: marks[$0]) }
                result.append(CineLine(time: line.time, text: line.text, words: words, timed: true))
            } else {
                let next = index + 1 < parsed.count ? parsed[index + 1].time : line.time + 3.5
                let span = min(6, max(0.6, next - line.time)) * 0.82
                let step = span / Double(parts.count)
                let words = parts.indices.map {
                    CineWord(text: parts[$0], start: line.time + Double($0) * step, end: line.time + Double($0 + 1) * step, adlib: marks[$0])
                }
                result.append(CineLine(time: line.time, text: line.text, words: words, timed: false))
            }
        }
        return result
    }

    static func smooth(_ t: Double) -> Double {
        let x = min(1, max(0, t))
        return x * x * (3 - 2 * x)
    }

    static func easeOutBack(_ t: Double) -> Double {
        let c1 = 1.5, c3 = 2.5
        return 1 + c3 * pow(t - 1, 3) + c1 * pow(t - 1, 2)
    }

    static func intro(_ pos: Double, first: Double) -> Double {
        if first < 0.8 { return 0 }
        return min(1, max(0, (first - pos - 0.06) / 0.42)) * 0.9
    }

    /// Every backing-vocal phrase with the lane count of its overlap group.
    static func schedule(_ lines: [CineLine]) -> [(lanes: Int, phrase: CinePhrase)] {
        var phrases = [CinePhrase]()
        for (index, line) in lines.enumerated() {
            let all = line.backing
            if all && !line.timed, let last = line.words.last {
                phrases.append(CinePhrase(line: index, range: 0..<line.words.count, start: line.time - 0.12, finish: last.end + 0.55))
                continue
            }
            var i = 0
            while i < line.words.count {
                let first = line.words[i]
                if !all && !first.adlib { i += 1; continue }
                let begin = i
                var end = max(first.end, first.start + 0.15)
                i += 1
                while i < line.words.count, all || line.words[i].adlib, line.words[i].start <= end + 0.45, !line.words[i].text.hasPrefix("(") {
                    end = max(end, line.words[i].end, line.words[i].start + 0.15)
                    i += 1
                }
                phrases.append(CinePhrase(line: index, range: begin..<i, start: first.start - 0.12, finish: end + 0.55))
            }
        }
        phrases.sort { $0.start < $1.start }
        var out = [(lanes: Int, phrase: CinePhrase)]()
        var ends = [Double]()
        var group = 0
        for var phrase in phrases {
            if ends.allSatisfy({ $0 <= phrase.start }) {
                for k in group..<out.count { out[k].lanes = ends.count }
                group = out.count
                ends.removeAll()
            }
            phrase.lane = ends.firstIndex { $0 <= phrase.start } ?? ends.count
            if phrase.lane == ends.count { ends.append(phrase.finish) } else { ends[phrase.lane] = phrase.finish }
            out.append((0, phrase))
        }
        for k in group..<out.count { out[k].lanes = ends.count }
        return out
    }

    static func active(_ schedule: [(lanes: Int, phrase: CinePhrase)], _ pos: Double) -> (lanes: Int, phrases: [CinePhrase]) {
        var lanes = 0
        var visible = [CinePhrase]()
        for item in schedule {
            if item.phrase.start > pos { break }
            if pos < item.phrase.finish { lanes = max(lanes, item.lanes); visible.append(item.phrase) }
        }
        return (lanes, visible)
    }

    /// Index of the lead line plus its visible words, or nil between phrases.
    static func lead(_ lines: [CineLine], _ pos: Double) -> (index: Int, words: [CineWord])? {
        guard let index = lines.lastIndex(where: { $0.time <= pos + 0.04 && !$0.backing }) else { return nil }
        let words = lines[index].words.filter { !$0.adlib }
        guard words.contains(where: { pos < $0.end + 1.6 }) else { return nil }
        return (index, words)
    }

    static let stop: Set<String> = [
        "the", "and", "that", "this", "with", "your", "you're", "it's", "i'm", "just", "they", "them", "what", "when", "then", "from",
        "like", "have", "been", "were", "where", "there", "their", "gonna", "wanna", "into", "ain't", "don't", "can't", "yeah"
    ]

    static func clean(_ word: String) -> String {
        word.trimmingCharacters(in: CharacterSet.alphanumerics.union(CharacterSet(charactersIn: "'")).inverted).lowercased()
    }

    /// One stable word per line set in serif italic, as on desktop.
    static func accent(_ words: [CineWord], _ text: String) -> Int? {
        let main = words.indices.filter { !words[$0].adlib }
        guard main.count >= 3 else { return nil }
        var h: UInt64 = 0xcbf29ce484222325
        for byte in text.utf8 { h = (h ^ UInt64(byte)) &* 0x100000001b3 }
        if h % 5 == 0 { return nil }
        let eligible = main.filter { clean(words[$0].text).count >= 4 && !stop.contains(clean(words[$0].text)) }
        return eligible.max { a, b in
            let ka = (clean(words[a].text).count, Int((h >> UInt64(a % 32)) & 7))
            let kb = (clean(words[b].text).count, Int((h >> UInt64(b % 32)) & 7))
            return ka < kb
        }
    }

    static func fit(_ widths: [Double], preferred: Double, width: Double, height: Double) -> Double {
        var size = min(preferred, width / max(1, widths.max() ?? 1))
        for _ in 0..<24 {
            var rows = 1.0
            var used = 0.0
            for em in widths {
                if used > 0 && used + em * size > width { rows += 1; used = 0 }
                used += (em + 0.24) * size
            }
            if size * (rows * 1.52 + 0.42) <= height { break }
            size *= 0.9
        }
        return size
    }
}

extension Details {
    static func inferred(_ url: URL) -> Details {
        var name = url.deletingPathExtension().lastPathComponent
        if name.hasSuffix("]"), let bracket = name.range(of: " [", options: .backwards) {
            name = String(name[..<bracket.lowerBound])
        }
        let stripped = name.replacingOccurrences(of: #"^\d{1,3}[._ -]+"#, with: "", options: .regularExpression)
        var artist = "Unknown artist"
        for separator in [" – ", " - ", " — "] {
            if let range = stripped.range(of: separator) {
                artist = String(stripped[..<range.lowerBound])
                name = String(stripped[range.upperBound...])
                break
            }
        }
        if artist == "Unknown artist", stripped != name, !stripped.isEmpty {
            name = stripped.replacingOccurrences(of: "-", with: " ")
        }
        return Details(title: name.replacingOccurrences(of: "_", with: " "), artist: artist)
    }

    var lookupKey: [String] { [title, artist, album, lyrics ?? ""] }
}

struct Recording: Decodable {
    let trackName: String
    let artistName: String
    let albumName: String?
    let duration: Double?
    let syncedLyrics: String?

    static func match(_ results: [Recording], for item: Details, seconds: Double) -> String? {
        let norm = PlaylistImport.normalized
        let artist = norm(item.artist)
        guard !artist.isEmpty, artist != "unknownartist", !norm(item.title).isEmpty else { return nil }
        var best: (score: Double, text: String)?
        var tied = false
        for row in results {
            guard norm(row.trackName) == norm(item.title),
                  norm(row.artistName) == artist,
                  let text = row.syncedLyrics,
                  !Lyric.parse(Details(title: "", artist: "", lyrics: text)).isEmpty else { continue }
            let delta = abs((row.duration ?? 0) - seconds)
            guard seconds <= 0 || delta <= 4 && row.duration != nil else { continue }
            let album = !item.album.isEmpty && norm(row.albumName ?? "") == norm(item.album)
            let score = (album ? 5.0 : 0.0) - (seconds > 0 ? delta : 0)
            if let prior = best, prior.score >= score {
                if prior.score == score && prior.text != text { tied = true }
            } else {
                best = (score, text)
                tied = false
            }
        }
        return tied ? nil : best?.text
    }
}
