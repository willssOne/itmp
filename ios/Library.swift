import SwiftUI
import UniformTypeIdentifiers

let pear = Color(red: 0.99, green: 0.19, blue: 0.32)

struct Cover: View {
    @ObservedObject var player: Player
    let url: URL
    var size: CGFloat = 50
    var body: some View {
        Group {
            if let picture = player.art(url) { Image(uiImage: picture).resizable() }
            else { Image("PearCover").resizable() }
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
    @State private var usb = false
    @State private var query = ""
    @State private var listName = ""
    @State private var importingList = false
    @State private var creating = false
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
                OnlineSearch(query: query, player: player)
                    .navigationTitle("Search").searchable(text: $query, prompt: "Song or artist")
                    .safeAreaInset(edge: .bottom) { mini }
            }.tabItem { Label("Search", systemImage: "magnifyingglass") }.tag(2)
            NavigationStack {
                settings.navigationTitle("Replay & Settings").safeAreaInset(edge: .bottom) { mini }
            }.tabItem { Label("Replay", systemImage: "chart.bar.fill") }.tag(3)
        }
        .preferredColorScheme(appearance == 0 ? nil : appearance == 1 ? .light : .dark)
        .tint([pear, Color.teal, Color.indigo, Color.orange][accent])
        .environmentObject(player)
        .background(DevicePresenter(player: player, devices: player.devices))
        .environment(\.openPlayer, { detail = true })
        .sheet(isPresented: $detail) { Listening(player: player) }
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
        .alert("New playlist", isPresented: $creating) {
            TextField("Playlist name", text: $listName)
            Button("Create") {
                let name = listName.trimmingCharacters(in: .whitespacesAndNewlines)
                if !name.isEmpty && player.state.lists[name] == nil {
                    player.state.lists[name] = []
                    player.save()
                }
                listName = ""
            }
            Button("Cancel", role: .cancel) {}
        }
        .alert("Pear Music", isPresented: Binding(get: { player.error != nil }, set: { if !$0 { player.error = nil } })) {
            Button("OK", role: .cancel) {}
        } message: { Text(player.error ?? "") }
        .onChange(of: phase) { _, value in
            if value == .active { player.reload() } else { player.save() }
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
            Button("USB transfer", systemImage: "desktopcomputer") { usb = true }
            Button("Import audio", systemImage: "plus") { picker = true }.disabled(player.importing)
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
            VStack(alignment: .leading, spacing: 22) {
                if let song = player.current ?? recent.first ?? player.tracks.first {
                    Button {
                        if player.current != song { player.play(song) }
                        detail = true
                    } label: {
                        HStack(spacing: 16) {
                            Cover(player: player, url: song, size: 112).shadow(radius: 8, y: 4)
                            VStack(alignment: .leading, spacing: 6) {
                                Text(player.playing ? "NOW PLAYING" : "LISTEN NOW").font(.caption.bold())
                                Text(player.info(song).title).font(.title2.bold()).lineLimit(2)
                                Text(player.info(song).artist).lineLimit(1)
                            }
                            Spacer()
                        }.foregroundStyle(.white).padding(18)
                            .background(LinearGradient(colors: [pear, .purple.opacity(0.9)], startPoint: .topLeading, endPoint: .bottomTrailing),
                                        in: RoundedRectangle(cornerRadius: 22))
                    }.buttonStyle(.plain)
                    HStack {
                        Button("Play all", systemImage: "play.fill") {
                            player.shuffle = false
                            if let first = player.tracks.first { player.play(first, in: player.tracks) }
                        }
                        Button("Shuffle", systemImage: "shuffle") { player.randomize(player.tracks) }
                    }.buttonStyle(.bordered).controlSize(.large)
                    shelf("Recently played", recent)
                    shelf("Heavy rotation", top)
                    shelf("Loved songs", player.tracks.filter { player.liked($0) })
                    shelf("All songs", player.tracks)
                } else {
                    ContentUnavailableView("Start your library", systemImage: "music.note",
                        description: Text("Bring music from your PC, import audio from Files or search for a song."))
                    VStack(spacing: 16) {
                        Button("Import from Files", systemImage: "folder") { picker = true }
                        Button("Connect a PC", systemImage: "desktopcomputer") { usb = true }
                        Button("Search online", systemImage: "magnifyingglass") { tab = 2 }
                    }.buttonStyle(.bordered).frame(maxWidth: .infinity)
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
                                    Cover(player: player, url: url, size: 138)
                                    Text(player.info(url).title).font(.subheadline.weight(.medium))
                                    Text(player.info(url).artist).foregroundStyle(.secondary).font(.caption)
                                }.lineLimit(1).frame(width: 138, alignment: .leading)
                            }.buttonStyle(.plain)
                        }
                    }
                }
            }
        }
    }

    var collections: some View {
        List {
            Section {
                NavigationLink { Songs(player: player, title: "Songs") } label: {
                    Label("Songs  ·  \(player.tracks.count)", systemImage: "music.note")
                }
                ForEach(["Artists", "Albums"], id: \.self) { name in
                    NavigationLink { Groups(player: player, artists: name == "Artists") } label: {
                        Label(name, systemImage: name == "Artists" ? "music.mic" : "square.stack")
                    }
                }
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
            Section("Playlists") {
                Button("New playlist", systemImage: "plus") { creating = true }
                Button("Import CSV or Spotify JSON", systemImage: "square.and.arrow.down") { importingList = true }
                    .fileImporter(isPresented: $importingList, allowedContentTypes: [.commaSeparatedText, .json]) { result in
                        do { player.importList(try result.get()) }
                        catch { player.error = error.localizedDescription }
                    }
                ForEach(player.state.lists.keys.sorted(), id: \.self) { name in
                    NavigationLink { Songs(player: player, title: name, playlist: name) } label: {
                        Label(name, systemImage: "music.note.list")
                    }.swipeActions {
                        Button("Delete", role: .destructive) { player.state.lists[name] = nil; player.save() }
                    }
                }
            }
            Section("Your music") {
                TrackRows(player: player, urls: player.tracks)
            }
        }.refreshable { player.reload() }
    }

    var settings: some View {
        List {
            Section("Listening") {
                LabeledContent("Minutes on this iPhone", value: "\(Int(player.state.seconds / 60))")
                LabeledContent("Songs", value: "\(player.tracks.count)")
                LabeledContent("Loved", value: "\(player.tracks.filter { player.liked($0) }.count)")
            }
            Section("Most played · including PC") {
                ForEach(Array(top.prefix(10)), id: \.self) { url in
                    Button { player.play(url, in: top) } label: {
                        LabeledContent(player.info(url).title, value: "\(player.count(url))")
                    }
                }
            }
            Section("Appearance") {
                Picker("Mode", selection: $appearance) {
                    Text("System").tag(0); Text("Light").tag(1); Text("Dark").tag(2)
                }
                Picker("Accent", selection: $accent) {
                    Text("Pear").tag(0); Text("Teal").tag(1); Text("Indigo").tag(2); Text("Orange").tag(3)
                }
                LabeledContent("Pear Music", value: "2.1 · Build 5")
            }
        }
    }
}

struct Groups: View {
    @ObservedObject var player: Player
    let artists: Bool
    @State private var filter = ""
    var body: some View {
        let groups = Dictionary(grouping: player.tracks) { song in
            let item = player.info(song)
            return artists ? item.artist : (item.album.isEmpty ? "Unknown album" : item.album)
        }
        List(groups.keys.sorted().filter { filter.isEmpty || $0.localizedStandardContains(filter) }, id: \.self) { key in
            let songs = groups[key] ?? []
            NavigationLink { Songs(player: player, title: key, names: songs.map(\.key)) } label: {
                HStack {
                    if let first = songs.first { Cover(player: player, url: first) }
                    Text(key)
                    Spacer()
                    Text("\(songs.count)").foregroundStyle(.secondary)
                }
            }
        }.navigationTitle(artists ? "Artists" : "Albums").searchable(text: $filter)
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
    @State private var query = ""
    @Environment(\.openPlayer) private var open

    var songs: [URL] {
        var items = names.map(player.resolve) ?? player.tracks
        if let playlist { items = player.resolve(player.state.lists[playlist] ?? []) }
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
                Button("Shuffle", systemImage: "shuffle") { player.randomize(urls) }
                TrackRows(player: player, urls: urls, playlist: playlist)
            }
        }.overlay {
            if urls.isEmpty { ContentUnavailableView("No songs here", systemImage: "music.note") }
        }.navigationTitle(title).searchable(text: $query, prompt: "Songs, artists or albums")
            .safeAreaInset(edge: .bottom) { Mini(player: player, open: open) }
    }
}

struct TrackRows: View {
    @ObservedObject var player: Player
    let urls: [URL]
    var playlist: String? = nil
    @State private var deleting: URL?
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
