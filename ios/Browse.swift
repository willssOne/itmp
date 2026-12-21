import SwiftUI

struct Album: Identifiable, Hashable {
    let id: String
    let title: String
    let artist: String
    let tracks: [URL]
}

struct Artist: Identifiable, Hashable {
    let id: String
    let name: String
    let tracks: [URL]
    let albums: [String]
}

struct LibIndex {
    var artists = [Artist]()
    var albums = [Album]()
    var albumByID = [String:Album]()
    var artistByID = [String:Artist]()
}

extension Player {
    /// Groups the library like the desktop index: every credited artist gets a page and
    /// albums are keyed by their first artist and title.
    func rebuildIndex() {
        let norm = PlaylistImport.normalized
        func number(_ url: URL) -> Int { Int(url.key.prefix(while: \.isNumber)) ?? 999 }
        func order(_ urls: [URL]) -> [URL] {
            urls.sorted { number($0) != number($1) ? number($0) < number($1) : $0.key < $1.key }
        }
        var albumRows = [String:(title: String, artist: String, tracks: [URL])]()
        var albumKeys = [String]()
        var albumsByArtist = [String:[String]]()
        var artistRows = [String:(name: String, tracks: [URL])]()
        var artistKeys = [String]()
        for url in tracks {
            let item = info(url)
            let names = splitArtists(item.artist).filter { $0 != "Unknown artist" }
            let album = item.album.trimmingCharacters(in: .whitespacesAndNewlines)
            if !album.isEmpty {
                let lead = names.first ?? ""
                let key = norm(lead) + "\u{1f}" + norm(album)
                if albumRows[key] == nil {
                    albumRows[key] = (album, lead, [])
                    albumKeys.append(key)
                    albumsByArtist[norm(lead), default: []].append(key)
                }
                albumRows[key]?.tracks.append(url)
            }
            for name in names {
                let key = norm(name)
                guard !key.isEmpty else { continue }
                if artistRows[key] == nil { artistRows[key] = (name, []); artistKeys.append(key) }
                if artistRows[key]?.tracks.contains(url) == false { artistRows[key]?.tracks.append(url) }
            }
        }
        var next = LibIndex()
        next.albums = albumKeys.compactMap { key in
            albumRows[key].map { Album(id: key, title: $0.title, artist: $0.artist, tracks: order($0.tracks)) }
        }
        next.artists = artistKeys.compactMap { key in
            artistRows[key].map { Artist(id: key, name: $0.name, tracks: $0.tracks, albums: albumsByArtist[key] ?? []) }
        }
        next.albumByID = Dictionary(uniqueKeysWithValues: next.albums.map { ($0.id, $0) })
        next.artistByID = Dictionary(uniqueKeysWithValues: next.artists.map { ($0.id, $0) })
        index = next
    }

    func following(_ artist: Artist) -> Bool { state.following?.contains(artist.id) == true }

    func toggleFollow(_ artist: Artist) {
        var set = state.following ?? []
        if !set.insert(artist.id).inserted { set.remove(artist.id) }
        state.following = set
        save()
    }

    /// Adds songs after the current one, keeping their order.
    func enqueueAll(_ urls: [URL], last: Bool = false) {
        guard let current else {
            if let first = urls.first { shuffle = false; play(first, in: urls) }
            return
        }
        let add = urls.filter { $0 != current }
        let selected = Set(add)
        queue.removeAll { selected.contains($0) }
        queue.insert(contentsOf: add, at: last ? queue.count : (queue.firstIndex(of: current) ?? -1) + 1)
        save()
    }
}

// MARK: Artwork

struct ArtPlaceholder: View {
    let seed: String
    var body: some View {
        let hash = seed.unicodeScalars.reduce(UInt32(7)) { ($0 &* 31) &+ $1.value }
        let hue = Double(hash % 360) / 360
        ZStack {
            LinearGradient(colors: [Color(hue: hue, saturation: 0.5, brightness: 0.8),
                                    Color(hue: (hue + 0.09).truncatingRemainder(dividingBy: 1), saturation: 0.72, brightness: 0.4)],
                           startPoint: .topLeading, endPoint: .bottomTrailing)
            GeometryReader { geo in
                Image(systemName: "music.note").font(.system(size: geo.size.width * 0.38, weight: .semibold))
                    .foregroundStyle(.white.opacity(0.85)).frame(width: geo.size.width, height: geo.size.height)
            }
        }
    }
}

extension UIImage {
    var averageColor: Color? {
        guard let source = cgImage else { return nil }
        var pixel = [UInt8](repeating: 0, count: 4)
        pixel.withUnsafeMutableBytes { raw in
            guard let context = CGContext(data: raw.baseAddress, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
                                          space: CGColorSpaceCreateDeviceRGB(),
                                          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return }
            context.interpolationQuality = .medium
            context.draw(source, in: CGRect(x: 0, y: 0, width: 1, height: 1))
        }
        guard pixel[3] > 0 else { return nil }
        return Color(red: Double(pixel[0]) / 255, green: Double(pixel[1]) / 255, blue: Double(pixel[2]) / 255)
    }
}

/// Square cover that fills whatever width the layout offers.
struct FlexCover: View {
    @ObservedObject var player: Player
    let url: URL
    var body: some View {
        Color.clear.aspectRatio(1, contentMode: .fit).overlay {
            GeometryReader { geo in Cover(player: player, url: url, size: geo.size.width) }
        }
    }
}

/// Online artist photos (Deezer's public search), cached on disk. Falls back to the cover art.
@MainActor final class ArtistPhotos {
    static let shared = ArtistPhotos()
    private var memory = [String:UIImage]()
    private var missing = Set<String>()
    private let folder = URL.cachesDirectory.appending(path: "ArtistPhotos")

    func image(for name: String) async -> UIImage? {
        let key = PlaylistImport.normalized(name)
        guard !key.isEmpty, key.count < 80 else { return nil }
        if let hit = memory[key] { return hit }
        if missing.contains(key) { return nil }
        let file = folder.appending(path: key + ".jpg")
        if let data = try? Data(contentsOf: file), let image = UIImage(data: data) { memory[key] = image; return image }
        guard let data = await fetch(name, key), let image = UIImage(data: data) else { missing.insert(key); return nil }
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try? data.write(to: file, options: .atomic)
        memory[key] = image
        return image
    }

    private struct Result: Decodable {
        struct Item: Decodable { let name: String; let picture_big: String? }
        let data: [Item]?
    }

    private func fetch(_ name: String, _ key: String) async -> Data? {
        guard var components = URLComponents(string: "https://api.deezer.com/search/artist") else { return nil }
        components.queryItems = [URLQueryItem(name: "q", value: name), URLQueryItem(name: "limit", value: "5")]
        guard let endpoint = components.url else { return nil }
        do {
            let (body, _) = try await URLSession.shared.data(for: URLRequest(url: endpoint, timeoutInterval: 10))
            let found = try JSONDecoder().decode(Result.self, from: body).data ?? []
            guard let match = found.first(where: { PlaylistImport.normalized($0.name) == key }),
                  let picture = match.picture_big.flatMap(URL.init(string:)), picture.scheme == "https" else { return nil }
            let (image, _) = try await URLSession.shared.data(from: picture)
            return image.count < 3_000_000 ? image : nil
        } catch { return nil }
    }
}

struct ArtistPhoto: View {
    @ObservedObject var player: Player
    let artist: Artist
    @State private var photo: UIImage?
    var lead: URL? { artist.tracks.max { player.count($0) < player.count($1) } }
    var body: some View {
        Color.clear.aspectRatio(1, contentMode: .fit).overlay {
            if let photo { Image(uiImage: photo).resizable().scaledToFill() }
            else if let lead { FlexCover(player: player, url: lead) }
            else { ArtPlaceholder(seed: artist.name) }
        }.clipShape(Circle())
            .task(id: artist.id) { photo = await ArtistPhotos.shared.image(for: artist.name) }
    }
}

// MARK: Artists

struct ArtistsPage: View {
    @ObservedObject var player: Player
    @State private var filter = ""
    @Environment(\.openPlayer) private var open

    var body: some View {
        let everyone = player.index.artists
        let shown = everyone.filter { filter.isEmpty || $0.name.localizedStandardContains(filter) }.sorted { a, b in
            let fa = player.following(a), fb = player.following(b)
            return fa != fb ? fa : a.name.localizedCaseInsensitiveCompare(b.name) == .orderedAscending
        }
        let followed = everyone.filter { player.following($0) }.count
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                Text("\(everyone.count) artists" + (followed > 0 ? " · following \(followed)" : ""))
                    .font(.subheadline).foregroundStyle(.secondary)
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 104, maximum: 160), spacing: 18, alignment: .top)], spacing: 24) {
                    ForEach(shown) { artist in
                        NavigationLink { ArtistPage(player: player, artistID: artist.id) } label: {
                            VStack(spacing: 8) {
                                ArtistPhoto(player: player, artist: artist)
                                    .overlay { if player.following(artist) { Circle().stroke(Color.accentColor.opacity(0.85), lineWidth: 3) } }
                                    .shadow(color: .black.opacity(0.25), radius: 8, y: 4)
                                Text(artist.name).font(.footnote.weight(.medium)).lineLimit(1)
                                Text(artist.tracks.count == 1 ? "1 song" : "\(artist.tracks.count) songs")
                                    .font(.caption2).foregroundStyle(.secondary)
                            }.contentShape(Rectangle())
                        }.buttonStyle(.plain)
                    }
                }
            }.padding(.horizontal).padding(.bottom, 24)
        }.overlay {
            if everyone.isEmpty {
                ContentUnavailableView("No artists yet", systemImage: "music.mic",
                    description: Text("Songs with artist information appear here."))
            }
        }.navigationTitle("Artists").searchable(text: $filter, prompt: "Artists")
            .safeAreaInset(edge: .bottom) { Mini(player: player, open: open) }
    }
}

struct ArtistPage: View {
    @ObservedObject var player: Player
    let artistID: String
    @Environment(\.openPlayer) private var open

    var body: some View {
        Group {
            if let artist = player.index.artistByID[artistID] { page(artist) }
            else { ContentUnavailableView("No songs by this artist in your library.", systemImage: "music.mic") }
        }.navigationBarTitleDisplayMode(.inline)
            .safeAreaInset(edge: .bottom) { Mini(player: player, open: open) }
    }

    @ViewBuilder func page(_ artist: Artist) -> some View {
        let songs = artist.tracks.sorted { player.info($0).title.localizedCaseInsensitiveCompare(player.info($1).title) == .orderedAscending }
        let top = Array(artist.tracks.sorted { player.count($0) > player.count($1) }.prefix(5))
        let albums = artist.albums.compactMap { player.index.albumByID[$0] }
        let plays = songs.reduce(0) { $0 + player.count($1) }
        let tint = songs.first.flatMap { player.art($0)?.averageColor } ?? pear
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                VStack(spacing: 8) {
                    ArtistPhoto(player: player, artist: artist).frame(width: 190)
                        .shadow(color: .black.opacity(0.3), radius: 14, y: 8)
                    Text("ARTIST").font(.caption.weight(.bold)).tracking(1.4).foregroundStyle(.secondary).padding(.top, 6)
                    Text(artist.name).font(.largeTitle.bold()).multilineTextAlignment(.center)
                    Text("\(songs.count) songs · \(albums.count) albums in your library" + (plays > 0 ? " · you played \(plays)×" : ""))
                        .font(.footnote).foregroundStyle(.secondary).multilineTextAlignment(.center)
                    HStack(spacing: 12) {
                        Button { player.shuffle = false; if let first = songs.first { player.play(first, in: songs) } } label: {
                            Label("Play", systemImage: "play.fill").frame(maxWidth: .infinity)
                        }.buttonStyle(.borderedProminent)
                        Button { player.randomize(songs) } label: {
                            Label("Shuffle", systemImage: "shuffle").frame(maxWidth: .infinity)
                        }.glassButtons()
                    }.controlSize(.large).font(.headline).padding(.top, 8)
                    HStack(spacing: 10) {
                        Menu {
                            Button("Play next", systemImage: "text.insert") { player.enqueueAll(songs) }
                            Button("Play last", systemImage: "text.append") { player.enqueueAll(songs, last: true) }
                        } label: {
                            Label("Add to Queue", systemImage: "text.badge.plus").frame(maxWidth: .infinity)
                        }
                        Button { player.toggleFollow(artist) } label: {
                            Label(player.following(artist) ? "Following" : "Follow",
                                  systemImage: player.following(artist) ? "checkmark" : "plus").frame(maxWidth: .infinity)
                        }
                        NavigationLink {
                            OnlineSearch(query: artist.name, player: player).navigationTitle(artist.name)
                        } label: { Label("Discography", systemImage: "arrow.up.right").frame(maxWidth: .infinity) }
                    }.glassButtons().controlSize(.regular).font(.subheadline)
                }.frame(maxWidth: .infinity)
                if !top.isEmpty {
                    section("Top Songs")
                    VStack(spacing: 6) { TrackRows(player: player, urls: top) }
                }
                if !albums.isEmpty {
                    section("Albums")
                    ScrollView(.horizontal, showsIndicators: false) {
                        LazyHStack(alignment: .top, spacing: 16) {
                            ForEach(albums) { AlbumTile(player: player, album: $0, size: 160) }
                        }.padding(.horizontal, 1)
                    }
                }
                section("All Songs")
                VStack(spacing: 6) { TrackRows(player: player, urls: songs) }
            }.padding(.horizontal).padding(.bottom, 24)
        }.background(alignment: .top) {
            LinearGradient(colors: [tint.opacity(0.42), .clear], startPoint: .top, endPoint: .bottom)
                .frame(height: 440).ignoresSafeArea(edges: .top).allowsHitTesting(false)
        }
    }

    func section(_ title: String) -> some View {
        Text(title).font(.title2.bold()).padding(.top, 4)
    }
}

// MARK: Albums

struct AlbumTile: View {
    @ObservedObject var player: Player
    let album: Album
    var size: CGFloat? = nil
    var body: some View {
        NavigationLink { AlbumPage(player: player, albumID: album.id) } label: {
            VStack(alignment: .leading, spacing: 6) {
                Group {
                    if let size { Cover(player: player, url: album.tracks[0], size: size) }
                    else { FlexCover(player: player, url: album.tracks[0]) }
                }.shadow(color: .black.opacity(0.28), radius: 8, y: 4)
                Text(album.title).font(.subheadline.weight(.medium)).lineLimit(1)
                Text(album.artist).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }.frame(width: size, alignment: .leading).contentShape(Rectangle())
        }.buttonStyle(.plain)
    }
}

struct AlbumsGrid: View {
    @ObservedObject var player: Player
    @State private var filter = ""
    @Environment(\.openPlayer) private var open
    var body: some View {
        let shown = player.index.albums.filter {
            filter.isEmpty || $0.title.localizedStandardContains(filter) || $0.artist.localizedStandardContains(filter)
        }.sorted { $0.title.localizedCaseInsensitiveCompare($1.title) == .orderedAscending }
        ScrollView {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 150, maximum: 220), spacing: 16, alignment: .top)], spacing: 22) {
                ForEach(shown) { AlbumTile(player: player, album: $0) }
            }.padding(.horizontal).padding(.bottom, 24)
        }.overlay {
            if player.index.albums.isEmpty {
                ContentUnavailableView("No albums yet", systemImage: "square.stack",
                    description: Text("Songs with album information appear here."))
            }
        }.navigationTitle("Albums").searchable(text: $filter, prompt: "Albums")
            .safeAreaInset(edge: .bottom) { Mini(player: player, open: open) }
    }
}

struct AlbumPage: View {
    @ObservedObject var player: Player
    let albumID: String
    @Environment(\.openPlayer) private var open

    var body: some View {
        Group {
            if let album = player.index.albumByID[albumID] { page(album) }
            else { ContentUnavailableView("This album is no longer in your library.", systemImage: "square.stack") }
        }.navigationBarTitleDisplayMode(.inline)
            .safeAreaInset(edge: .bottom) { Mini(player: player, open: open) }
    }

    @ViewBuilder func page(_ album: Album) -> some View {
        let plays = album.tracks.reduce(0) { $0 + player.count($1) }
        let tint = album.tracks.first.flatMap { player.art($0)?.averageColor } ?? pear
        let artistID = PlaylistImport.normalized(album.artist)
        ScrollView {
            VStack(spacing: 22) {
                VStack(spacing: 8) {
                    FlexCover(player: player, url: album.tracks[0]).frame(width: 230)
                        .shadow(color: .black.opacity(0.32), radius: 16, y: 8)
                    Text(album.tracks.count <= 3 ? "SINGLE / EP" : "ALBUM").font(.caption.weight(.bold))
                        .tracking(1.4).foregroundStyle(.secondary).padding(.top, 6)
                    Text(album.title).font(.title.bold()).multilineTextAlignment(.center)
                    if player.index.artistByID[artistID] != nil {
                        NavigationLink { ArtistPage(player: player, artistID: artistID) } label: {
                            Text(album.artist).font(.headline).foregroundStyle(Color.accentColor)
                        }.buttonStyle(.plain)
                    } else if !album.artist.isEmpty {
                        Text(album.artist).font(.headline).foregroundStyle(.secondary)
                    }
                    Text((album.tracks.count == 1 ? "1 song" : "\(album.tracks.count) songs") + (plays > 0 ? " · you played \(plays)×" : ""))
                        .font(.footnote).foregroundStyle(.secondary)
                    HStack(spacing: 12) {
                        Button { player.shuffle = false; player.play(album.tracks[0], in: album.tracks) } label: {
                            Label("Play", systemImage: "play.fill").frame(maxWidth: .infinity)
                        }.buttonStyle(.borderedProminent)
                        Button { player.randomize(album.tracks) } label: {
                            Label("Shuffle", systemImage: "shuffle").frame(maxWidth: .infinity)
                        }.glassButtons()
                        Menu {
                            Button("Play next", systemImage: "text.insert") { player.enqueueAll(album.tracks) }
                            Button("Play last", systemImage: "text.append") { player.enqueueAll(album.tracks, last: true) }
                        } label: {
                            Label("Queue", systemImage: "text.badge.plus").frame(maxWidth: .infinity)
                        }.glassButtons()
                    }.controlSize(.large).font(.subheadline.weight(.semibold)).padding(.top, 8)
                }
                VStack(spacing: 6) { TrackRows(player: player, urls: album.tracks) }
            }.padding(.horizontal).padding(.bottom, 24)
        }.background(alignment: .top) {
            LinearGradient(colors: [tint.opacity(0.42), .clear], startPoint: .top, endPoint: .bottom)
                .frame(height: 440).ignoresSafeArea(edges: .top).allowsHitTesting(false)
        }
    }
}
