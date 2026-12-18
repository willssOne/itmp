import SwiftUI

/// Manual LRCLIB lookup opened from the Lyrics view. Only synced matches are listed; tapping one
/// saves it as this track's lyrics, exactly as an automatic match from `fetchLyrics` is saved.
struct LyricsSearch: View {
    let player: Player
    let url: URL
    @Environment(\.dismiss) private var dismiss
    @State private var query: String
    @State private var results = [Recording]()
    @State private var searching = false
    @State private var searched = false
    @State private var message = ""

    init(player: Player, url: URL) {
        self.player = player
        self.url = url
        let item = player.info(url)
        let artist = item.artist == "Unknown artist" ? "" : item.artist
        _query = State(initialValue: [artist, item.title].filter { !$0.isEmpty }.joined(separator: " "))
    }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    TextField("Artist and title", text: $query)
                        .textInputAutocapitalization(.words)
                        .autocorrectionDisabled()
                        .submitLabel(.search)
                        .onSubmit { Task { await search() } }
                    Button("Search", systemImage: "magnifyingglass") { Task { await search() } }
                        .disabled(searching || query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
                if searching {
                    Section {
                        HStack(spacing: 12) {
                            ProgressView()
                            Text("Searching LRCLIB…").foregroundStyle(.secondary)
                        }
                    }
                } else if searched {
                    if !results.isEmpty {
                        Section("Synced matches") {
                            ForEach(Array(results.enumerated()), id: \.offset) { _, row in
                                Button { save(row) } label: { resultLabel(row) }.buttonStyle(.plain)
                            }
                        }
                    }
                    if !message.isEmpty {
                        Section { Text(message).foregroundStyle(.secondary) }
                    }
                }
            }
            .navigationTitle("Search Lyrics").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
            }
        }.tint(pear).presentationDragIndicator(.visible)
    }

    private func resultLabel(_ row: Recording) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("\(row.trackName) — \(row.artistName)").font(.headline).lineLimit(2)
            Text(details(row)).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            Text(preview(row.syncedLyrics ?? "")).font(.subheadline).foregroundStyle(.secondary).lineLimit(2)
        }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
    }

    /// "album · m:ss", leaving out whichever part LRCLIB did not send.
    private func details(_ row: Recording) -> String {
        var parts = [String]()
        if let album = row.albumName, !album.isEmpty { parts.append(album) }
        if let seconds = row.duration { parts.append(clock(seconds)) }
        return parts.joined(separator: " · ")
    }

    private func clock(_ seconds: Double) -> String {
        String(format: "%d:%02d", Int(seconds) / 60, Int(seconds) % 60)
    }

    /// The first two lyric lines with their [mm:ss.xx] stamps removed.
    private func preview(_ text: String) -> String {
        Lyric.parse(Details(title: "", artist: "", lyrics: text)).prefix(2).map { $0.text }.joined(separator: "\n")
    }

    private func search() async {
        let text = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, !searching else { return }
        searching = true
        message = ""
        var found = [Recording]()
        do {
            var allowed = CharacterSet.urlQueryAllowed
            allowed.remove(charactersIn: "&+=#")
            guard let encoded = text.addingPercentEncoding(withAllowedCharacters: allowed),
                  let endpoint = URL(string: "https://lrclib.net/api/search?q=" + encoded) else {
                throw URLError(.badURL)
            }
            var request = URLRequest(url: endpoint, timeoutInterval: 12)
            request.setValue("Pear Music iOS/2.0", forHTTPHeaderField: "User-Agent")
            let (data, response) = try await URLSession.shared.data(for: request)
            if let http = response as? HTTPURLResponse, !(200..<300).contains(http.statusCode) {
                throw URLError(.badServerResponse)
            }
            found = try JSONDecoder().decode([Recording].self, from: data).filter { row in
                guard let lyrics = row.syncedLyrics else { return false }
                return !Lyric.parse(Details(title: "", artist: "", lyrics: lyrics)).isEmpty
            }
        } catch {
            message = error.localizedDescription
        }
        results = found
        if found.isEmpty && message.isEmpty { message = "No synced lyrics for that search." }
        searched = true
        searching = false
    }

    private func save(_ row: Recording) {
        guard let lyrics = row.syncedLyrics else { return }
        do {
            try player.saveChosenLyrics(lyrics, for: url)
            dismiss()
        } catch {
            message = error.localizedDescription
        }
    }
}

extension Player {
    /// Saves lyrics the user picked by hand. Same write as `fetchLyrics`: the track's sidecar
    /// (`<file>.pear.json`) and the in-memory details, with word timings cleared.
    func saveChosenLyrics(_ lyrics: String, for url: URL) throws {
        guard tracks.contains(url) else { throw CocoaError(.fileNoSuchFile) }
        var updated = info(url)
        updated.lyrics = lyrics
        updated.lines = nil
        try JSONEncoder().encode(updated).write(to: url.sidecar, options: .atomic)
        details[url] = updated
    }
}
