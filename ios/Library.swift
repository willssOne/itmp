import Charts
import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

let pear = Color(red: 0.99, green: 0.19, blue: 0.32)

struct Cover: View {
    @ObservedObject var player: Player
    let url: URL
    var size: CGFloat = 50
    var body: some View {
        Group {
            if let picture = player.art(url) { Image(uiImage: picture).resizable().interpolation(.high) }
            else { ArtPlaceholder(seed: player.info(url).title + player.info(url).artist) }
        }
        .scaledToFill().frame(width: size, height: size)
        .clipShape(RoundedRectangle(cornerRadius: size * 0.12, style: .continuous))
    }
}

struct Library: View {
    @StateObject private var player = Player()
    @Environment(\.scenePhase) private var phase
    @State private var tab = 0
    @State private var picker = false
    @State private var detail = false
    @State private var browse: BrowseTarget?
    @State private var usb = false
    @State private var query = ""
    @State private var draft: PlaylistDraft?
    @State private var pendingDelete: String?
    @State private var importingList = false
    @State private var range = StatsRange.week
    @AppStorage("appearance") private var appearance = 0
    @AppStorage("accent") private var accent = 0

    var body: some View {
        TabView(selection: $tab) {
            NavigationStack {
                home.navigationTitle("Home").toolbar { tools }
                    .safeAreaInset(edge: .bottom) { mini }
            }.tabItem { Label("Home", systemImage: "house.fill") }.tag(0)
            NavigationStack {
                collections.navigationTitle("Library").toolbar { tools }
                    .safeAreaInset(edge: .bottom) { mini }
            }.tabItem { Label("Library", systemImage: "music.note.list") }.tag(1)
            NavigationStack {
                ArtistsPage(player: player)
                    .safeAreaInset(edge: .bottom) { mini }
            }.tabItem { Label("Artists", systemImage: "music.mic") }.tag(4)
            NavigationStack {
                OnlineSearch(query: query, player: player)
                    .navigationTitle("Search").searchable(text: $query, prompt: "Song or artist")
                    .safeAreaInset(edge: .bottom) { mini }
            }.tabItem { Label("Search", systemImage: "magnifyingglass") }.tag(2)
            NavigationStack {
                settings.navigationTitle("Replay & Settings").safeAreaInset(edge: .bottom) { mini }
            }.tabItem { Label("Replay", systemImage: "chart.bar.fill") }.tag(3)
        }
        .modifier(Accessory(player: player, devices: player.devices) { detail = true })
        .preferredColorScheme(appearance == 0 ? nil : appearance == 1 ? .light : .dark)
        .tint([pear, Color.teal, Color.indigo, Color.orange][accent])
        .environmentObject(player)
        .background(DevicePresenter(player: player, devices: player.devices))
        .environment(\.openPlayer, { detail = true })
        .environment(\.openBrowse, { browse = $0 })
        .fullScreenCover(isPresented: $detail) { Listening(player: player) }
        .sheet(item: $browse) { BrowseSheet(player: player, target: $0) }
        .fileImporter(isPresented: $picker, allowedContentTypes: [.audio], allowsMultipleSelection: true) { result in
            do {
                let urls = try result.get()
                Task { await player.add(urls); tab = 1 }
            } catch { player.error = error.localizedDescription }
        }
        .alert("Import over USB", isPresented: $usb) {
            Button("Refresh") { player.reload(); tab = 1 }
            Button("Close", role: .cancel) {}
        } message: {
            Text("Connect and unlock your iPhone. On Linux, launch Pear Music USB, check your songs and click Send to iPhone. Your library refreshes automatically.")
        }
        .sheet(item: $draft) { PlaylistEditor(player: player, draft: $0) }
        .alert("Delete “\(pendingDelete ?? "")”?", isPresented: Binding(
            get: { pendingDelete != nil }, set: { if !$0 { pendingDelete = nil } }
        ), presenting: pendingDelete) { name in
            Button("Delete playlist", role: .destructive) { player.state.lists[name] = nil; player.save() }
            Button("Cancel", role: .cancel) {}
        } message: { _ in Text("Songs will stay on your iPhone.") }
        .alert("Pear Music", isPresented: Binding(get: { player.error != nil }, set: { if !$0 { player.error = nil } })) {
            Button("OK", role: .cancel) {}
        } message: { Text(player.error ?? "") }
        .onChange(of: phase) { _, value in
            if value == .active {
                player.reload()
                Task { await player.scrobbler.flush() }
            } else {
                player.save()
            }
        }
        .task(id: phase) {
            guard phase == .active else { return }
            while !Task.isCancelled {
                do { try await Task.sleep(for: .seconds(3)) } catch { return }
                player.reload()
            }
        }
    }

    @ToolbarContentBuilder var tools: some ToolbarContent {
        ToolbarItemGroup(placement: .topBarTrailing) {
            if player.importing { ProgressView() }
            Button("Devices", systemImage: "airplayaudio") { player.devices.presenting = true }
            Menu {
                Button("Import from Files", systemImage: "folder") { picker = true }.disabled(player.importing)
                Button("Transfer over USB", systemImage: "cable.connector") { usb = true }
            } label: { Label("Import", systemImage: "plus") }
        }
    }

    @ViewBuilder var mini: some View {
        Mini(player: player) { detail = true }
    }

    var recent: [URL] {
        player.tracks.filter { player.state.dates[$0.key] != nil }.sorted {
            (player.state.dates[$0.key] ?? .distantPast) > (player.state.dates[$1.key] ?? .distantPast)
        }
    }

    var top: [URL] {
        player.tracks.filter { player.count($0) > 0 }.sorted { player.count($0) > player.count($1) }
    }

    var home: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                if let song = player.current ?? recent.first ?? player.tracks.first {
                    Spotlight(player: player, song: song) {
                        if player.current != song { player.play(song) }
                        else if !player.playing && player.devices.active == nil { player.toggle() }
                        detail = true
                    }
                    HStack(spacing: 12) {
                        Button {
                            player.shuffle = false
                            if let first = player.tracks.first { player.play(first, in: player.tracks) }
                        } label: { Label("Play All", systemImage: "play.fill").frame(maxWidth: .infinity) }
                            .glassPrimary()
                        Button { player.randomize(player.tracks) } label: {
                            Label("Shuffle", systemImage: "shuffle").frame(maxWidth: .infinity)
                        }
                    }.glassButtons().controlSize(.large).font(.headline)
                    shelf("Recently played", recent)
                    shelf("Heavy rotation", top)
                    shelf("Loved songs", player.tracks.filter { player.liked($0) })
                    shelf("All songs", player.tracks)
                } else {
                    ContentUnavailableView("Start your library", systemImage: "music.note",
                        description: Text("Bring music from your PC, import audio from Files or search for a song."))
                    VStack(spacing: 16) {
                        Button("Import from Files", systemImage: "folder") { picker = true }
                        Button("Pair a PC", systemImage: "desktopcomputer") { player.devices.presenting = true }
                        Button("Search online", systemImage: "magnifyingglass") { tab = 2 }
                    }.glassButtons().controlSize(.large).frame(maxWidth: .infinity)
                }
            }.padding()
        }.refreshable { player.reload() }
    }

    @ViewBuilder func shelf(_ name: String, _ urls: [URL]) -> some View {
        if !urls.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                NavigationLink { Songs(player: player, title: name, names: urls.map(\.key)) } label: {
                    HStack { Text(name).font(.title2.bold()).foregroundStyle(.primary); Image(systemName: "chevron.right") }
                }.buttonStyle(.plain)
                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(spacing: 14) {
                        ForEach(Array(urls.prefix(12)), id: \.self) { url in
                            Button { player.shuffle = false; player.play(url, in: urls) } label: {
                                VStack(alignment: .leading, spacing: 4) {
                                    Cover(player: player, url: url, size: 154)
                                    Text(player.info(url).title).font(.subheadline.weight(.medium))
                                    Text(player.info(url).artist).foregroundStyle(.secondary).font(.caption)
                                }.lineLimit(1).frame(width: 154, alignment: .leading)
                            }.buttonStyle(.plain)
                        }
                    }
                }
            }
        }
    }

    private func editPlaylist(_ name: String) {
        draft = PlaylistDraft(original: name, name: name, keys: player.state.lists[name] ?? [])
    }

    var collections: some View {
        List {
            Section {
                NavigationLink { Songs(player: player, title: "Songs") } label: {
                    Label("Songs  ·  \(player.tracks.count)", systemImage: "music.note")
                }
                NavigationLink { ArtistsPage(player: player) } label: { Label("Artists", systemImage: "music.mic") }
                NavigationLink { AlbumsGrid(player: player) } label: { Label("Albums", systemImage: "square.stack") }
                NavigationLink { Songs(player: player, title: "Loved", loved: true) } label: {
                    Label("Loved Songs", systemImage: "heart.fill")
                }
                NavigationLink { Songs(player: player, title: "Recently Added", newest: true) } label: {
                    Label("Recently Added", systemImage: "clock")
                }
                NavigationLink { Songs(player: player, title: "Possible duplicates", duplicates: true) } label: {
                    Label("Find duplicates", systemImage: "square.on.square")
                }
            }
            Section("Smart playlists") {
                ForEach(SmartList.allCases, id: \.self) { list in
                    NavigationLink { Songs(player: player, title: list.rawValue, smart: list) } label: {
                        Label(list.rawValue, systemImage: list.icon)
                    }
                }
            }
            Section("Playlists") {
                Button("New playlist", systemImage: "plus") { draft = PlaylistDraft() }
                Button("Import CSV or Spotify JSON", systemImage: "square.and.arrow.down") { importingList = true }
                    .fileImporter(isPresented: $importingList, allowedContentTypes: [.commaSeparatedText, .json]) { result in
                        do { player.importList(try result.get()) }
                        catch { player.error = error.localizedDescription }
                    }
                ForEach(player.state.lists.keys.sorted(), id: \.self) { name in
                    NavigationLink { Songs(player: player, title: name, playlist: name) } label: {
                        Label(name, systemImage: "music.note.list")
                        Spacer()
                        Text(String(player.state.lists[name]?.count ?? 0)).foregroundStyle(.secondary)
                    }.swipeActions(allowsFullSwipe: false) {
                        Button("Delete", role: .destructive) { pendingDelete = name }
                        Button("Edit") { editPlaylist(name) }.tint(.blue)
                    }.contextMenu {
                        Button("Edit playlist", systemImage: "pencil") { editPlaylist(name) }
                        Button("Duplicate", systemImage: "doc.on.doc") {
                            draft = PlaylistDraft(name: name + " copy", keys: player.state.lists[name] ?? [])
                        }
                    }
                }
            }
            Section("Your music") {
                TrackRows(player: player, urls: player.tracks)
            }
        }.refreshable { player.reload() }
    }

    /// Replay stats, ported from the desktop Stats view: range picker, tiles, minutes chart and top lists.
    @ViewBuilder var replaySections: some View {
        let now = Date()
        let lookup = Dictionary(player.tracks.map { ($0.key, $0) }, uniquingKeysWith: { first, _ in first })
        let totals = player.state.totals(range, now: now)
        let streak = player.state.streaks(now: now)
        let series = player.state.series(range, now: now)
        let songs = player.state.ranked(range, now: now) { (key: String) -> [String] in
            lookup[key] == nil ? [] : [key]
        }
        let artists = player.state.ranked(range, now: now) { (key: String) -> [String] in
            guard let url = lookup[key] else { return [] }
            let names = splitArtists(player.info(url).artist).filter { $0 != "Unknown artist" }
            return Array(Set(names.map(PlaylistImport.normalized).filter { !$0.isEmpty }))
        }
        // Album keys match LibIndex (rebuildIndex), so rows can open AlbumPage.
        let albums = player.state.ranked(range, now: now) { (key: String) -> [String] in
            guard let url = lookup[key] else { return [] }
            let item = player.info(url)
            let album = item.album.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !album.isEmpty else { return [] }
            let lead = splitArtists(item.artist).first { $0 != "Unknown artist" } ?? ""
            return [PlaylistImport.normalized(lead) + "\u{1f}" + PlaylistImport.normalized(album)]
        }
        let queue = songs.compactMap { lookup[$0.key] }

        Section("Listening") {
            Picker("Range", selection: $range) {
                ForEach(StatsRange.allCases) { Text($0.rawValue).tag($0) }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            VStack(spacing: 10) {
                HStack(spacing: 10) {
                    statTile(Int(totals.seconds / 60).formatted(), "Minutes")
                    statTile(totals.plays.formatted(), "Songs", "\(songs.count) unique")
                }
                HStack(spacing: 10) {
                    statTile(totals.days.formatted(), "Days")
                    statTile(streak.current.formatted(), "Streak", "Best \(streak.longest)")
                }
            }
            if series.contains(where: { $0.seconds > 0 }) {
                Chart(series) { point in
                    BarMark(x: .value("Day", point.date, unit: range.bucket), y: .value("Minutes", point.minutes))
                        .foregroundStyle(.tint)
                }
                .frame(height: 180)
                .padding(.top, 6)
                .accessibilityLabel("Minutes listened, \(range.rawValue)")
            } else {
                Text("No listening in this range yet.").foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, minHeight: 80)
            }
        }
        Section("Top Songs") {
            if songs.isEmpty { Text("Nothing played in this range yet.").foregroundStyle(.secondary) }
            ForEach(Array(songs.prefix(10))) { row in
                if let url = lookup[row.key] {
                    Button {
                        player.shuffle = false
                        player.play(url, in: queue)
                    } label: {
                        HStack(spacing: 12) {
                            Cover(player: player, url: url, size: 44)
                            VStack(alignment: .leading) {
                                Text(player.info(url).title).foregroundStyle(player.current == url ? pear : Color.primary)
                                Text(player.info(url).artist).font(.subheadline).foregroundStyle(.secondary)
                            }.lineLimit(1)
                            Spacer()
                            Text(row.plays.formatted()).font(.subheadline).foregroundStyle(.secondary).monospacedDigit()
                        }.contentShape(Rectangle())
                    }.buttonStyle(.plain)
                }
            }
        }
        Section("Top Artists") {
            if artists.isEmpty { Text("Nothing played in this range yet.").foregroundStyle(.secondary) }
            ForEach(Array(artists.prefix(10))) { row in
                if let artist = player.index.artistByID[row.key] {
                    NavigationLink { ArtistPage(player: player, artistID: artist.id) } label: {
                        LabeledContent(artist.name, value: row.plays.formatted())
                    }
                }
            }
        }
        Section("Top Albums") {
            if albums.isEmpty { Text("Nothing played in this range yet.").foregroundStyle(.secondary) }
            ForEach(Array(albums.prefix(10))) { row in
                if let album = player.index.albumByID[row.key] {
                    NavigationLink { AlbumPage(player: player, albumID: album.id) } label: {
                        HStack(spacing: 12) {
                            if let first = album.tracks.first { Cover(player: player, url: first, size: 44) }
                            VStack(alignment: .leading) {
                                Text(album.title).lineLimit(1)
                                Text(album.artist).font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
                            }
                            Spacer()
                            Text(row.plays.formatted()).font(.subheadline).foregroundStyle(.secondary).monospacedDigit()
                        }
                    }
                }
            }
        }
    }

    func statTile(_ value: String, _ label: String, _ detail: String = "") -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(value).font(.title2.bold()).lineLimit(1).minimumScaleFactor(0.6)
            Text(label).font(.caption.weight(.semibold)).foregroundStyle(.secondary)
            if !detail.isEmpty { Text(detail).font(.caption2).foregroundStyle(.secondary) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(14)
        .pearGlass(RoundedRectangle(cornerRadius: 18, style: .continuous))
    }

    var settings: some View {
        List {
            replaySections
            Section("Lifetime") {
                LabeledContent("Minutes on this iPhone", value: "\(Int(player.state.seconds / 60))")
                LabeledContent("Songs", value: "\(player.tracks.count)")
                LabeledContent("Loved", value: "\(player.tracks.filter { player.liked($0) }.count)")
            }
            Section("Accounts") {
                ScrobbleRow(scrobbler: player.scrobbler)
            }
            Section("Appearance") {
                Picker("Mode", selection: $appearance) {
                    Text("System").tag(0); Text("Light").tag(1); Text("Dark").tag(2)
                }
                Picker("Accent", selection: $accent) {
                    Text("Pear").tag(0); Text("Teal").tag(1); Text("Indigo").tag(2); Text("Orange").tag(3)
                }
                LabeledContent("Pear Music", value: appVersion)
            }
        }
    }

    /// Marketing version and build number from the bundle, so the label follows MARKETING_VERSION and CURRENT_PROJECT_VERSION.
    var appVersion: String {
        let info = Bundle.main.infoDictionary
        let version = (info?["CFBundleShortVersionString"] as? String) ?? "?"
        let build = (info?["CFBundleVersion"] as? String) ?? "?"
        return "\(version) · Build \(build)"
    }
}

enum SmartList: String, CaseIterable {
    case unplayed = "Never Played"
    case favorites = "Most Played"
    case hidden = "Hidden from Shuffle"

    var icon: String {
        switch self {
        case .unplayed: "sparkles"
        case .favorites: "chart.bar.fill"
        case .hidden: "eye.slash"
        }
    }
}

struct Songs: View {
    @ObservedObject var player: Player
    let title: String
    var names: [String]? = nil
    var playlist: String? = nil
    var loved = false
    var newest = false
    var duplicates = false
    var smart: SmartList?
    @State private var draft: PlaylistDraft?
    @State private var query = ""
    @Environment(\.openPlayer) private var open

    var songs: [URL] {
        var items = names.map(player.resolve) ?? player.tracks
        if let playlist { items = player.resolve(player.state.lists[playlist] ?? []) }
        switch smart {
        case .unplayed: items = items.filter { player.count($0) == 0 }
        case .favorites:
            items = items.filter { player.count($0) > 0 }.sorted { player.count($0) > player.count($1) }
        case .hidden: items = items.filter { player.state.hidden.contains($0.key) }
        case nil: break
        }
        if loved { items = items.filter { player.liked($0) } }
        if newest {
            let dated = items.map { ($0, (try? $0.resourceValues(forKeys: [.creationDateKey]).creationDate) ?? .distantPast) }
            items = dated.sorted { $0.1 > $1.1 }.map { $0.0 }
        }
        if duplicates {
            let map = Dictionary(grouping: items) { player.info($0).title.lowercased() }
            items = items.filter { (map[player.info($0).title.lowercased()]?.count ?? 0) > 1 }
        }
        if query.isEmpty { return items }
        return items.filter { url in
            let item = player.info(url)
            let label = [item.title, item.artist, item.album, url.key].joined(separator: " ")
            return query.split(separator: " ").allSatisfy { label.localizedStandardContains(String($0)) }
        }
    }

    var body: some View {
        let urls = songs
        List {
            if !urls.isEmpty {
                Section {
                    Button("Play all", systemImage: "play.fill") {
                        if let first = urls.first { player.shuffle = false; player.play(first, in: urls) }
                    }
                    if urls.contains(where: { !player.state.hidden.contains($0.key) }) {
                        Button("Shuffle", systemImage: "shuffle") { player.randomize(urls) }
                    }
                    Menu("More actions", systemImage: "ellipsis.circle") {
                        Button("Play next", systemImage: "text.insert") { player.enqueueAll(urls) }
                        Button("Play last", systemImage: "text.append") { player.enqueueAll(urls, last: true) }
                        Button("Save as playlist", systemImage: "plus") {
                            draft = PlaylistDraft(keys: urls.map(\.key))
                        }
                    }
                } header: { Text("\(urls.count) songs") }
                TrackRows(player: player, urls: urls, playlist: playlist)
            }
        }.overlay {
            if urls.isEmpty { ContentUnavailableView("No songs here", systemImage: "music.note") }
        }.sheet(item: $draft) { PlaylistEditor(player: player, draft: $0) }
        .navigationTitle(title).searchable(text: $query, prompt: "Songs, artists or albums")
            .safeAreaInset(edge: .bottom) { Mini(player: player, open: open) }
    }
}

struct TrackRows: View {
    @ObservedObject var player: Player
    let urls: [URL]
    var playlist: String? = nil
    @State private var deleting: URL?
    @State private var editing: URL?
    var body: some View {
        ForEach(urls, id: \.self) { url in
            let item = player.info(url)
            HStack {
                Button { player.shuffle = false; player.play(url, in: urls) } label: {
                    HStack {
                        Cover(player: player, url: url)
                        VStack(alignment: .leading) {
                            Text(item.title).foregroundStyle(player.current == url ? pear : Color.primary)
                            Text(item.artist).font(.subheadline).foregroundStyle(.secondary)
                        }.lineLimit(1)
                        Spacer()
                        if player.liked(url) { Image(systemName: "heart.fill").foregroundStyle(pear) }
                    }.contentShape(Rectangle())
                }.buttonStyle(.plain)
                Menu {
                    Button(player.liked(url) ? "Unlove" : "Love", systemImage: "heart") { player.love(url) }
                    Button("Play next", systemImage: "text.insert") { player.enqueue(url) }
                    Button("Play last", systemImage: "text.append") { player.enqueueAll([url], last: true) }
                    Button("Edit Song", systemImage: "pencil") { editing = url }
                    Menu("Add to playlist") {
                        if player.state.lists.isEmpty { Text("Create a playlist in Library first") }
                        ForEach(player.state.lists.keys.sorted(), id: \.self) { list in
                            Button(list) {
                                if player.state.lists[list]?.contains(url.key) == false {
                                    player.state.lists[list]?.append(url.key)
                                    player.save()
                                }
                            }
                        }
                    }
                    if let playlist {
                        Button("Remove from playlist") {
                            player.state.lists[playlist]?.removeAll { $0 == url.key }
                            player.save()
                        }
                    }
                    Button(player.state.hidden.contains(url.key) ? "Allow in shuffle" : "Hide from shuffle") {
                        if !player.state.hidden.insert(url.key).inserted { player.state.hidden.remove(url.key) }
                        player.save()
                    }
                    Button("Delete from phone", role: .destructive) { deleting = url }
                } label: { Image(systemName: "ellipsis").frame(width: 38, height: 44) }
            }
        }
        .sheet(isPresented: Binding(get: { editing != nil }, set: { if !$0 { editing = nil } })) {
            if let editing { SongEditor(player: player, url: editing, draft: player.info(editing)) }
        }
        .alert("Delete \(deleting?.key ?? "") from this iPhone?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } })) {
            Button("Delete", role: .destructive) { if let deleting { player.remove(deleting) } }
            Button("Cancel", role: .cancel) {}
        }
    }
}

private struct OpenKey: EnvironmentKey { static let defaultValue: () -> Void = {} }
extension EnvironmentValues {
    var openPlayer: () -> Void {
        get { self[OpenKey.self] }
        set { self[OpenKey.self] = newValue }
    }
}

private struct SongEditor: View {
    @ObservedObject var player: Player
    let url: URL
    @State var draft: Details
    @Environment(\.dismiss) private var dismiss
    @State private var photo: PhotosPickerItem?
    @State private var loading = false
    @State private var clearLyrics = false
    @State private var problem = ""

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    PhotosPicker(selection: $photo, matching: .images) {
                        HStack(spacing: 16) {
                            if let data = draft.cover, let image = UIImage(data: data) {
                                Image(uiImage: image).resizable().scaledToFill()
                                    .frame(width: 76, height: 76).clipShape(RoundedRectangle(cornerRadius: 10))
                            }
                            if loading { ProgressView() }
                            Text("Choose Artwork")
                        }
                    }
                    .task(id: photo) {
                        guard let photo else { return }
                        loading = true
                        problem = ""
                        let data = try? await photo.loadTransferable(type: Data.self)
                        guard !Task.isCancelled else { return }
                        if let data, let cover = Artwork.prepare(data) { draft.cover = cover }
                        else { problem = "Couldn't read that image. Choose another photo." }
                        loading = false
                    }
                }
                Section("Song Information") {
                    TextField("Title", text: $draft.title)
                    TextField("Artist", text: $draft.artist)
                    TextField("Album", text: $draft.album)
                }
                if draft.lyrics != nil {
                    Section {
                        Toggle("Clear saved lyrics", isOn: $clearLyrics)
                    } footer: {
                        Text("Removes saved lyrics and word timings on this phone. Open Lyrics to look for a new match.")
                    }
                }
                if !problem.isEmpty { Text(problem).foregroundStyle(.red) }
            }
            .navigationTitle("Edit Song").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") { save() }.disabled(loading || draft.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }
    }

    private func save() {
        guard player.tracks.contains(url) else { problem = "Song is no longer available."; return }
        var item = player.info(url)
        item.title = draft.title.trimmingCharacters(in: .whitespacesAndNewlines)
        item.artist = draft.artist.trimmingCharacters(in: .whitespacesAndNewlines)
        if item.artist.isEmpty { item.artist = "Unknown artist" }
        item.album = draft.album.trimmingCharacters(in: .whitespacesAndNewlines)
        if photo != nil { item.cover = draft.cover }
        if clearLyrics { item.lyrics = nil; item.lines = nil }
        do {
            try JSONEncoder().encode(item).write(to: url.sidecar, options: .atomic)
            player.details[url] = item
            player.reload()
            dismiss()
        } catch { problem = error.localizedDescription }
    }
}

private struct PlaylistEditor: View {
    @ObservedObject var player: Player
    @State var draft: PlaylistDraft
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let files = Dictionary(player.tracks.map { ($0.key, $0) }, uniquingKeysWith: { first, _ in first })
        NavigationStack {
            List {
                Section {
                    TextField("Playlist name", text: $draft.name)
                    if !draft.trimmed.isEmpty && !draft.valid(in: player.state.lists) {
                        Text("That playlist name is taken.").foregroundStyle(.red)
                    }
                    NavigationLink {
                        PlaylistPicker(player: player, draft: $draft)
                    } label: { Label("Add songs", systemImage: "plus.circle.fill") }
                }
                Section("Songs · \(draft.keys.count)") {
                    ForEach(Array(draft.keys.enumerated()), id: \.offset) { _, key in
                        if let url = files[key] {
                            PlaylistSong(player: player, url: url)
                        } else {
                            Label(key, systemImage: "icloud.slash").foregroundStyle(.secondary)
                        }
                    }
                    .onMove { draft.keys.move(fromOffsets: $0, toOffset: $1) }
                    .onDelete { draft.keys.remove(atOffsets: $0) }
                }
            }
            .navigationTitle(draft.original == nil ? "New playlist" : "Edit playlist")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        if draft.commit(to: &player.state.lists) { player.save(); dismiss() }
                    }.disabled(!draft.valid(in: player.state.lists))
                }
                ToolbarItem(placement: .bottomBar) { EditButton() }
            }
        }
        .interactiveDismissDisabled()
    }
}

private struct PlaylistSong: View {
    @ObservedObject var player: Player
    let url: URL

    var body: some View {
        let info = player.info(url)
        HStack {
            Cover(player: player, url: url, size: 40)
            VStack(alignment: .leading) {
                Text(info.title)
                Text(info.artist).font(.subheadline).foregroundStyle(.secondary)
            }.lineLimit(1)
            Spacer()
        }
    }
}

private struct PlaylistPicker: View {
    @ObservedObject var player: Player
    @Binding var draft: PlaylistDraft
    @State private var query = ""

    var body: some View {
        let selected = Set(draft.keys)
        let matches = player.tracks.filter { url in
            guard !query.isEmpty else { return true }
            let info = player.info(url)
            return [info.title, info.artist, info.album].joined(separator: " ").localizedStandardContains(query)
        }
        List {
            if !matches.isEmpty {
                Button(query.isEmpty ? "Add all songs" : "Add all matches") {
                    draft.add(matches.map(\.key))
                }.disabled(matches.allSatisfy { selected.contains($0.key) })
            }
            ForEach(matches, id: \.self) { url in
                let included = selected.contains(url.key)
                Button {
                    if included { draft.keys.removeAll { $0 == url.key } }
                    else { draft.keys.append(url.key) }
                } label: {
                    HStack {
                        PlaylistSong(player: player, url: url)
                        Image(systemName: included ? "checkmark.circle.fill" : "plus.circle")
                            .foregroundStyle(.tint)
                    }.contentShape(Rectangle())
                }.buttonStyle(.plain)
                .accessibilityValue(included ? "Selected" : "Unselected")
            }
        }
        .overlay {
            if matches.isEmpty { ContentUnavailableView("No songs found", systemImage: "music.note") }
        }
        .navigationTitle("Add songs · \(selected.count)")
        .searchable(text: $query, prompt: "Songs, artists or albums")
    }
}
