import SwiftUI
import YouTubeKit
import AVFoundation

private struct Song: Identifiable {
    let id: String
    let title: String
    let artist: String
    let cover: URL?
    var url: URL { URL(string: "https://music.youtube.com/watch?v=\(id)")! }

    func artwork() async -> Data? {
        guard let cover, cover.scheme == "https" else { return nil }
        var urls = [cover]
        if cover.host?.hasSuffix(".googleusercontent.com") == true || cover.host?.hasSuffix(".ggpht.com") == true {
            let large = cover.absoluteString.replacingOccurrences(of: #"=w[0-9]+-h[0-9]+"#, with: "=w1200-h1200", options: .regularExpression)
            if let url = URL(string: large), url != cover { urls.insert(url, at: 0) }
        }
        for url in urls {
            if let (data, response) = try? await URLSession.shared.data(from: url),
               (response as? HTTPURLResponse)?.statusCode == 200,
               let image = Artwork.prepare(data) { return image }
        }
        return nil
    }

    var filename: String {
        let label = [artist, title].filter { !$0.isEmpty }.joined(separator: " – ")
        let clean = label.components(separatedBy: CharacterSet(charactersIn: "/:").union(.controlCharacters))
            .joined(separator: " ").trimmingCharacters(in: CharacterSet(charactersIn: ". "))
        var prefix = String(clean.prefix(120))
        while prefix.utf8.count > 210 { prefix.removeLast() }
        return "\(prefix) [\(id)].m4a"
    }

    func save(to destination: URL) async throws {
        let streams = try await YouTube(videoID: id, methods: [.local]).streams
        let candidates = streams.filterAudioOnly()
            .filter { $0.fileExtension == .m4a || $0.fileExtension == .mp4 }
            .sorted { ($0.bitrate ?? 0) > ($1.bitrate ?? 0) }
        for stream in candidates {
            try Task.checkCancellation()
            do {
                let (temp, response) = try await URLSession.shared.download(from: stream.url)
                defer { try? FileManager.default.removeItem(at: temp) }
                guard let http = response as? HTTPURLResponse, http.statusCode == 200,
                      http.expectedContentLength < 0 || http.expectedContentLength == Int64((try? temp.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0),
                      let audio = try? AVAudioPlayer(contentsOf: temp, fileTypeHint: AVFileType.m4a.rawValue),
                      audio.duration > 0 else { continue }
                try FileManager.default.moveItem(at: temp, to: destination)
                return
            } catch let error as URLError {
                if error.code == .notConnectedToInternet { throw error }
            }
        }
        throw URLError(.cannotDecodeContentData)
    }

    typealias Object = [String: Any]

    static func search(_ query: String) async throws -> [Song] {
        let endpoint = URL(string: "https://music.youtube.com/youtubei/v1/search?prettyPrint=false")!
        var request = URLRequest(url: endpoint, timeoutInterval: 12)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.setValue("https://music.youtube.com", forHTTPHeaderField: "Origin")
        request.setValue("https://music.youtube.com/", forHTTPHeaderField: "Referer")
        let client = ["clientName": "WEB_REMIX", "clientVersion": "1.20250101.01.00",
                      "hl": "en", "gl": "US"]
        request.httpBody = try JSONSerialization.data(withJSONObject: [
            "context": ["client": client], "query": query, "params": "EgWKAQIIAWoMEAMQBBAJEAoQBRAV"
        ] as Object)
        let (data, response) = try await URLSession.shared.data(for: request)
        guard (response as? HTTPURLResponse)?.statusCode == 200,
              let root = try JSONSerialization.jsonObject(with: data) as? Object,
              let contents = root["contents"] else { throw URLError(.badServerResponse) }

        var songs = [Song]()
        var seen = Set<String>()
        func visit(_ node: Any) {
            if let items = node as? [Any] { items.forEach(visit); return }
            guard let object = node as? Object else { return }
            guard let row = object["musicResponsiveListItemRenderer"] as? Object else {
                object.values.forEach(visit)
                return
            }
            guard let item = row["playlistItemData"] as? Object,
                  let id = item["videoId"] as? String,
                  id.range(of: "^[A-Za-z0-9_-]{11}$", options: .regularExpression) != nil,
                  let columns = row["flexColumns"] as? [Object] else { return }
            let labels = columns.compactMap { column -> String? in
                let field = column["musicResponsiveListItemFlexColumnRenderer"] as? Object
                let text = field?["text"] as? Object
                let runs = text?["runs"] as? [Object]
                return runs?.first?["text"] as? String
            }
            guard let title = labels.first, seen.insert(id).inserted else { return }
            let thumb = row["thumbnail"] as? Object
            let renderer = thumb?["musicThumbnailRenderer"] as? Object
            let image = renderer?["thumbnail"] as? Object
            let sizes = image?["thumbnails"] as? [Object]
            let cover = (sizes?.max(by: { ($0["width"] as? Int ?? 0) < ($1["width"] as? Int ?? 0) })?["url"] as? String).flatMap { URL(string: $0) }
            songs.append(Song(id: id, title: title, artist: labels.dropFirst().first ?? "", cover: cover))
        }
        visit(contents)
        return songs
    }
}

private extension Player {
    func download(_ song: Song, playAfter: Bool = false) {
        if let saved = tracks.first(where: { $0.key.hasSuffix("[\(song.id)].m4a") }) {
            if playAfter { play(saved, in: tracks) }
            return
        }
        guard downloading.insert(song.id).inserted else { return }
        Task {
            defer { downloading.remove(song.id) }
            let target = folder.appendingPathComponent(song.filename)
            do {
                if !FileManager.default.fileExists(atPath: target.path) {
                    try await song.save(to: target)
                }
                var item = Details(title: song.title, artist: song.artist)
                item.cover = await song.artwork()
                try? JSONEncoder().encode(item).write(to: target.sidecar, options: .atomic)
                reload()
                if playAfter { play(target, in: tracks) }
            } catch {
                self.error = "Couldn’t download \(song.title). \(error.localizedDescription) Try another result or transfer the track from Linux."
            }
        }
    }
}

struct OnlineSearch: View {
    let query: String
    @ObservedObject var player: Player
    @State private var songs = [Song]()
    @State private var loading = false
    @State private var failed = false
    private var term: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        List {
            if !term.isEmpty {
                if loading { ProgressView("Searching…") }
                else if songs.isEmpty {
                    Text(failed ? "Couldn’t reach YouTube Music. Try the links below." : "No songs found.")
                }
                ForEach(songs) { song in
                    HStack(spacing: 16) {
                    Button {
                        player.download(song, playAfter: true)
                    } label: {
                        HStack {
                            AsyncImage(url: song.cover) { image in
                                image.resizable().scaledToFill()
                            } placeholder: { Image(systemName: "music.note") }
                            .frame(width: 48, height: 48).clipShape(RoundedRectangle(cornerRadius: 8))
                            VStack(alignment: .leading) {
                                Text(song.title).foregroundStyle(.primary)
                                Text(song.artist).font(.subheadline).foregroundStyle(.secondary)
                            }
                            Spacer()
                            Image(systemName: "play.circle")
                        }
                    }.buttonStyle(.plain)
                    if player.downloading.contains(song.id) {
                        ProgressView().accessibilityLabel("Downloading")
                    } else if player.tracks.contains(where: { $0.lastPathComponent.hasSuffix("[\(song.id)].m4a") }) {
                        Image(systemName: "checkmark.circle.fill").foregroundStyle(.green).accessibilityLabel("Saved")
                    } else {
                        Button { player.download(song) } label: {
                            Image(systemName: "arrow.down.circle").font(.title2).frame(width: 44, height: 44)
                        }.buttonStyle(.borderless).accessibilityLabel("Download \(song.title)")
                    }
                    }
                }
                Section("Search elsewhere") {
                    Link("YouTube Music", destination: URL(string: "https://music.youtube.com/search")!
                        .appending(queryItems: [URLQueryItem(name: "q", value: term)]))
                    Link("SoundCloud", destination: URL(string: "https://soundcloud.com/search/sounds")!
                        .appending(queryItems: [URLQueryItem(name: "q", value: term)]))
                }
            }
        }
        .overlay {
            if term.isEmpty {
                ContentUnavailableView("Find a song", systemImage: "magnifyingglass",
                    description: Text("Search YouTube Music by title or artist. Tap a song to save and play it, or the arrow to download only."))
            }
        }
        .task(id: term) {
            songs = []
            failed = false
            loading = !term.isEmpty
            guard !term.isEmpty else { return }
            do {
                try await Task.sleep(for: .milliseconds(500))
                let results = try await Song.search(term)
                try Task.checkCancellation()
                songs = results
            } catch {
                if Task.isCancelled { return }
                failed = true
            }
            loading = false
        }
    }
}
