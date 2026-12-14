import SwiftUI
import SafariServices

private struct Song: Identifiable {
    let id: String
    let title: String
    let artist: String
    let cover: URL?
    var url: URL { URL(string: "https://music.youtube.com/watch?v=\(id)")! }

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
            let cover = (sizes?.last?["url"] as? String).flatMap { URL(string: $0) }
            songs.append(Song(id: id, title: title, artist: labels.dropFirst().first ?? "", cover: cover))
        }
        visit(contents)
        return songs
    }
}

private struct MusicPage: UIViewControllerRepresentable {
    let url: URL
    func makeUIViewController(context: Context) -> SFSafariViewController {
        SFSafariViewController(url: url)
    }
    func updateUIViewController(_ controller: SFSafariViewController, context: Context) {}
}

struct OnlineSearch: View {
    let query: String
    @ObservedObject var player: Player
    @State private var songs = [Song]()
    @State private var selected: Song?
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
                    Button {
                        if player.playing { player.toggle() }
                        selected = song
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
                    description: Text("Search YouTube Music by title or artist. Tap a result to open the song in the web player."))
            }
        }
        .sheet(item: $selected) { song in MusicPage(url: song.url) }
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
