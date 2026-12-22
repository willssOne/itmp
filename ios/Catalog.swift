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
    /// Lifetime plays per track key. Player.play() bumps these; every increase is also filed under today in `days`.
    var counts = [String:Int]() {
        didSet {
            for (track, total) in counts where total > (oldValue[track] ?? 0) {
                let added = total - (oldValue[track] ?? 0)
                History.update(&days) { $0.plays[track, default: 0] += added }
            }
        }
    }
    var dates = [String:Date]()
    var lists = [String:[String]]()
    var offsets = [String:Double]()
    var hidden = Set<String>()
    var queue = [String]()
    var mixes: [String: [String: SongMix]]?
    var last: String?
    var position = 0.0
    /// Lifetime listening seconds. Player.account() adds to it; the growth is also filed under today in `days`.
    var seconds = 0.0 {
        didSet {
            let added = seconds - oldValue
            if added > 0 { History.update(&days) { $0.seconds += added } }
        }
    }
    var gains = Array(repeating: Float(0), count: 10)
    var following: Set<String>? = nil
    /// Per-day buckets keyed "yyyy-MM-dd" (see ListeningDay). Optional so libraries saved before stats still decode.
    var days: [String:DayStat]? = nil

    /// Applies `change` to today's bucket, creating it on first use.
    private static func update(_ days: inout [String:DayStat]?, _ change: (inout DayStat) -> Void) {
        let key = ListeningDay.key(Date())
        var day = days?[key] ?? DayStat()
        change(&day)
        if days == nil { days = [:] }
        days?[key] = day
    }
}

/// Listening for one local day.
struct DayStat: Codable {
    var seconds = 0.0
    /// Plays per track key on this day.
    var plays = [String:Int]()
    var playCount: Int { plays.values.reduce(0, +) }
    /// Desktop rule for "days listened" and streaks: 30+ seconds listened, or any play.
    var isActive: Bool { seconds >= 30 || playCount > 0 }
}

/// Local calendar days keyed "yyyy-MM-dd", the same shape as the desktop day keys.
enum ListeningDay {
    static let calendar: Calendar = {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = .current
        return calendar
    }()

    static func key(_ date: Date) -> String {
        let parts = calendar.dateComponents([.year, .month, .day], from: date)
        func pad(_ value: Int?) -> String {
            let number = value ?? 0
            return number < 10 ? "0\(number)" : "\(number)"
        }
        return "\(parts.year ?? 0)-\(pad(parts.month))-\(pad(parts.day))"
    }

    /// Start of the local day for a key, or nil when the key is malformed.
    static func date(_ key: String) -> Date? {
        let parts = key.split(separator: "-").compactMap { Int($0) }
        guard parts.count == 3 else { return nil }
        return calendar.date(from: DateComponents(year: parts[0], month: parts[1], day: parts[2]))
    }

    /// Days since 1970-01-01 (Howard Hinnant's days_from_civil), so consecutive days differ by exactly 1.
    static func index(_ key: String) -> Int? {
        let parts = key.split(separator: "-").compactMap { Int($0) }
        guard parts.count == 3 else { return nil }
        let year = parts[0], month = parts[1], day = parts[2]
        let y = month <= 2 ? year - 1 : year
        let era = (y >= 0 ? y : y - 399) / 400
        let yearOfEra = y - era * 400
        let monthIndex = (month + 9) % 12
        let dayOfYear = (153 * monthIndex + 2) / 5 + day - 1
        let dayOfEra = yearOfEra * 365 + yearOfEra / 4 - yearOfEra / 100 + dayOfYear
        return era * 146097 + dayOfEra - 719468
    }
}

/// Rolling windows ending today, mirroring the desktop stats ranges.
enum StatsRange: String, CaseIterable, Identifiable {
    case today = "Today"
    case week = "Week"
    case month = "Month"
    case year = "Year"
    case all = "All"

    var id: String { rawValue }

    /// Number of local days in the window, or nil for everything recorded.
    var span: Int? {
        switch self {
        case .today: return 1
        case .week: return 7
        case .month: return 30
        case .year: return 365
        case .all: return nil
        }
    }

    /// Chart bucket: days for short windows, weeks for a year, months for all time.
    var bucket: Calendar.Component {
        switch self {
        case .today, .week, .month: return .day
        case .year: return .weekOfYear
        case .all: return .month
        }
    }
}

/// Listening seconds for one chart bucket (a day, week or month, depending on the range).
struct DayPoint: Identifiable {
    let date: Date
    let seconds: Double
    var id: Date { date }
    var minutes: Double { seconds / 60 }
}

/// One row of a ranking: a track, artist or album key with its plays in the range.
struct Ranked<Key: Hashable>: Identifiable {
    let key: Key
    let plays: Int
    var id: Key { key }
}

struct ListeningTotals {
    var seconds = 0.0
    var plays = 0
    var days = 0
}

extension History {
    /// Local day starts inside `range`, oldest first. "All" runs from the first recorded day to today.
    func window(_ range: StatsRange, now: Date = Date()) -> [Date] {
        let calendar = ListeningDay.calendar
        let today = calendar.startOfDay(for: now)
        let first: Date
        if let span = range.span {
            first = calendar.date(byAdding: .day, value: 1 - span, to: today) ?? today
        } else if let earliest = (days ?? [:]).keys.min(), let date = ListeningDay.date(earliest) {
            first = date
        } else {
            return []
        }
        var dates = [Date]()
        var day = first
        while day <= today {
            dates.append(day)
            guard let next = calendar.date(byAdding: .day, value: 1, to: day) else { break }
            day = next
        }
        return dates
    }

    /// Plays per track key inside `range`.
    func playCounts(_ range: StatsRange, now: Date = Date()) -> [String:Int] {
        var counts = [String:Int]()
        for date in window(range, now: now) {
            guard let day = days?[ListeningDay.key(date)] else { continue }
            for (track, plays) in day.plays { counts[track, default: 0] += plays }
        }
        return counts
    }

    /// Listening per chart bucket across `range`, zero-filled so the chart has no gaps.
    func series(_ range: StatsRange, now: Date = Date()) -> [DayPoint] {
        let calendar = ListeningDay.calendar
        var buckets = [Date:Double]()
        for date in window(range, now: now) {
            let start = calendar.dateInterval(of: range.bucket, for: date)?.start ?? date
            buckets[start, default: 0] += days?[ListeningDay.key(date)]?.seconds ?? 0
        }
        return buckets.keys.sorted().map { DayPoint(date: $0, seconds: buckets[$0] ?? 0) }
    }

    /// Seconds listened, plays and active days inside `range`.
    func totals(_ range: StatsRange, now: Date = Date()) -> ListeningTotals {
        var totals = ListeningTotals()
        for date in window(range, now: now) {
            guard let day = days?[ListeningDay.key(date)] else { continue }
            totals.seconds += day.seconds
            totals.plays += day.playCount
            if day.isActive { totals.days += 1 }
        }
        return totals
    }

    /// Plays inside `range` grouped by `groups(trackKey)`, most played first. A track can belong to several groups,
    /// such as the credited artists on a collab.
    func ranked<Key: Hashable>(_ range: StatsRange, now: Date = Date(), groups: (String) -> [Key]) -> [Ranked<Key>] {
        var plays = [Key:Int]()
        for (track, count) in playCounts(range, now: now) {
            for group in groups(track) { plays[group, default: 0] += count }
        }
        return plays.map { Ranked<Key>(key: $0.key, plays: $0.value) }.sorted {
            $0.plays != $1.plays ? $0.plays > $1.plays : String(describing: $0.key) < String(describing: $1.key)
        }
    }

    /// Current streak (ending today or yesterday) and the longest run of consecutive active days.
    func streaks(now: Date = Date()) -> (current: Int, longest: Int) {
        let active = (days ?? [:]).compactMap { $0.value.isActive ? ListeningDay.index($0.key) : nil }.sorted()
        guard let last = active.last else { return (0, 0) }
        var longest = 1, run = 1
        for (previous, next) in zip(active, active.dropFirst()) {
            if next == previous + 1 { run += 1; longest = max(longest, run) } else { run = 1 }
        }
        let today = ListeningDay.index(ListeningDay.key(now)) ?? last
        var current = 0
        if last == today || last == today - 1 {
            current = 1
            var day = last
            for past in active.dropLast().reversed() {
                guard past == day - 1 else { break }
                current += 1
                day = past
            }
        }
        return (current, longest)
    }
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
    /// otherwise estimate from word length and the next distinct line start.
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
            if let ranges, ranges.count == parts.count,
               ranges.allSatisfy({ $0.count >= 2 && $0[0].isFinite && $0[1].isFinite && $0[0] <= $0[1] }),
               zip(ranges, ranges.dropFirst()).allSatisfy({ $0.0[0] <= $0.1[0] }) {
                let words = parts.indices.map { CineWord(text: parts[$0], start: ranges[$0][0], end: ranges[$0][1], adlib: marks[$0]) }
                result.append(CineLine(time: line.time, text: line.text, words: words, timed: true))
            } else {
                let next = parsed.dropFirst(index + 1).first { $0.time > line.time + 0.01 }?.time ?? line.time + 3.5
                let span = min(6, next - line.time) * 0.82
                let weights = parts.map { 0.6 + 0.12 * Double(min(12, $0.count)) }
                let unit = span / weights.reduce(0, +)
                var cursor = line.time
                let words = parts.indices.map { i in
                    let start = cursor
                    cursor += weights[i] * unit
                    return CineWord(text: parts[i], start: start, end: cursor, adlib: marks[i])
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

struct PlaylistDraft: Identifiable {
    let id = UUID()
    var original: String? = nil
    var name = ""
    var keys: [String] = []

    var trimmed: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

    func valid(in lists: [String: [String]]) -> Bool {
        !trimmed.isEmpty && (trimmed == original || lists[trimmed] == nil)
    }

    mutating func add(_ songs: [String]) {
        var seen = Set(keys)
        keys.append(contentsOf: songs.filter { seen.insert($0).inserted })
    }

    @discardableResult
    func commit(to lists: inout [String: [String]]) -> Bool {
        guard valid(in: lists) else { return false }
        if let original { lists[original] = nil }
        lists[trimmed] = keys
        return true
    }
}

struct SongMix: Codable, Equatable {
    enum Curve: String, Codable, CaseIterable {
        case linear = "Linear"
        case power = "Equal power"
        case slow = "Slow start"

        func gain(_ fraction: Float) -> Float {
            let t = min(1, max(0, fraction))
            switch self {
            case .linear: return t
            case .power: return sin(t * .pi / 2)
            case .slow: return t * t
            }
        }
    }

    var length = 5.0
    var skipOutro = 0.0
    var skipIntro = 0.0
    var fadeOut = Curve.power
    var fadeIn = Curve.power

    func bounded(outgoing: Double, incoming: Double) -> SongMix {
        var mix = self
        mix.length = min(max(0.1, length), outgoing / 2, incoming / 2)
        mix.skipOutro = min(max(0, skipOutro), outgoing - mix.length)
        mix.skipIntro = min(max(0, skipIntro), incoming - mix.length)
        return mix
    }
}

extension History {
    mutating func setMix(_ mix: SongMix?, from: String, to: String) {
        var pairs = mixes ?? [:]
        pairs[from, default: [:]][to] = mix
        if pairs[from]?.isEmpty == true { pairs[from] = nil }
        mixes = pairs
    }
}

enum DJStyle: String, CaseIterable {
    case off = "Off", auto = "Automatic", bass = "Bass swap", sweep = "Filter sweep"
    case echo = "Echo out", rise = "Rise & drop", cut = "Quick cut"
}

/// RMS envelope sampled every 10 ms. Beat period and phase are estimates, in seconds.
struct DJWindow {
    var beat: Double?
    var phase = 0.0
    var silence = 0.0
    var energy = 0.0
    var span = 0.0

    init(_ levels: [Double], tail: Bool) {
        span = Double(levels.count) / 100
        guard let peak = levels.max(), peak > 0.0001 else { return }
        let edge = tail ? Array(levels.reversed()) : levels
        silence = min(3, Double(edge.prefix { $0 < peak * 0.025 }.count) / 100)
        energy = edge.dropFirst(Int(silence * 100)).prefix(150).reduce(0, +) / 150
        guard levels.count >= 400 else { return }
        var onset = levels
        onset[0] = 0
        for i in 1..<levels.count { onset[i] = max(0, levels[i] - levels[i-1] - peak * 0.03) }
        let power = onset.reduce(0) { $0 + $1 * $1 }
        guard power > 0 else { return }
        var best = power * 0.24
        var period = 0
        for lag in 33...85 {
            var score = 0.0
            for i in lag..<onset.count { score += onset[i] * onset[i-lag] }
            if score > best { best = score; period = lag }
        }
        guard period > 0 else { return }
        var bins = Array(repeating: 0.0, count: period)
        for i in onset.indices { bins[i % period] += onset[i] }
        beat = Double(period) / 100
        phase = Double(bins.indices.max { bins[$0] < bins[$1] } ?? 0) / 100
    }
}

struct DJPlan {
    var style: DJStyle
    var mix: SongMix
    var beat: Double

    init(_ choice: DJStyle, from a: DJWindow, to b: DJWindow, seconds: Double) {
        beat = a.beat ?? 0.5
        style = choice
        if choice == .auto {
            if let x = a.beat, let y = b.beat {
                let difference = abs(x - y) / x
                if difference < 0.045 { style = .bass }
                else if difference > 0.16 { style = .echo }
                else { style = .sweep }
            } else if b.energy > max(0.03, a.energy * 1.65) { style = .rise }
            else if a.energy > 0.12 && b.energy > 0.12 { style = .cut }
            else { style = .sweep }
        }
        var length = seconds
        var tail = a.silence
        var intro = b.silence
        if a.beat != nil {
            length = min(12, max(2, (seconds / beat).rounded() * beat))
        }
        if style == .cut { length = 0.16 }
        if let step = b.beat {
            let advance = (b.phase - intro + 10 * step).truncatingRemainder(dividingBy: step)
            intro += advance
        }
        if a.beat != nil {
            tail += max(0, a.span - tail - length - a.phase).truncatingRemainder(dividingBy: beat)
        }
        mix = SongMix(length: length, skipOutro: tail, skipIntro: intro)
    }
}

/// Stable identifiers shared by the picker and the Metal fragment function.
enum CinemaScene: Int, CaseIterable {
    case auto, storm, tide, nightDrive, mercury, broadcast, swarm, xerox, wetPaint, flyPoster
    case footage, liquid, aurora, warp, halo, neon, rain, kaleido

    var name: String {
        ["Auto", "Storm", "Tide", "Night Drive", "Mercury", "Broadcast", "Swarm", "Xerox",
         "Wet Paint", "Fly Poster", "Footage", "Liquid", "Aurora", "Warp", "Halo", "Neon",
         "Rain", "Kaleido"][rawValue]
    }

    var paper: Bool { self == .xerox || self == .flyPoster }

    static func seed(_ key: String) -> Int {
        key.utf8.reduce(0) { ($0 &* 31 &+ Int($1)) & 0x7fffffff }
    }

    /// Keep a scene through a phrase. Re-evaluating the same position after a seek gives the same cut.
    func resolve(seed: Int, seconds: Double, lines: [CineLine], reduced: Bool) -> CinemaScene {
        guard self == .auto else { return self }
        let current = lines.last { !$0.backing && $0.time <= seconds }
        let cut = current.flatMap { seconds - $0.time < 8 ? $0.time : nil } ?? seconds
        let chapter = reduced ? 0 : Int(max(0, cut) / 22)
        let fast = lines.prefix(16).filter { !$0.backing }.reduce(0) { n, line in
            let span = max(0.5, (line.words.last?.end ?? line.time) - line.time)
            return n + (Double(line.words.count) / span > 3.2 ? 1 : 0)
        } >= 5
        let choices: [CinemaScene] = fast
            ? [.broadcast, .swarm, .flyPoster, .nightDrive, .mercury, .xerox, .storm]
            : [.tide, .wetPaint, .storm, .nightDrive, .aurora, .mercury, .halo]
        return choices[(seed + chapter) % choices.count]
    }
}
