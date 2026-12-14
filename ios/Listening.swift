import SwiftUI

struct Mini: View {
    @ObservedObject var player: Player
    let open: () -> Void
    var body: some View {
        if #unavailable(iOS 26.1) {
            OutputBar(devices: player.devices, player: player, open: open)
        }
    }
}

struct OutputBar: View {
    @ObservedObject var devices: Devices
    @ObservedObject var player: Player
    let open: () -> Void
    var body: some View {
        if devices.active != nil {
            RemoteBar(devices: devices).padding().background(.regularMaterial)
        } else if let url = player.current {
            HStack(spacing: 12) {
                Button(action: open) {
                    HStack {
                        Cover(player: player, url: url, size: 44)
                        VStack(alignment: .leading) {
                            Text(player.info(url).title).font(.subheadline.bold())
                            Text(player.info(url).artist).font(.caption).foregroundStyle(.secondary)
                        }.lineLimit(1)
                        Spacer()
                    }.contentShape(Rectangle())
                }
                Button(player.playing ? "Pause" : "Play", systemImage: player.playing ? "pause.fill" : "play.fill") { player.toggle() }
                    .frame(width: 40, height: 44)
                Button("Next", systemImage: "forward.fill") { player.skip(1) }.frame(width: 40, height: 44)
            }.font(.title3).buttonStyle(.plain).labelStyle(.iconOnly)
                .padding(9).background(.regularMaterial)
                .overlay(alignment: .bottom) {
                    TimelineView(.periodic(from: .now, by: 0.4)) { _ in
                        ProgressView(value: min(1, player.position / max(0.01, player.duration))).allowsHitTesting(false)
                    }
                }
        }
    }
}

struct Listening: View {
    @ObservedObject var player: Player
    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var reduce
    @State private var mode = 0
    @State private var tuning = false
    @State private var saving = false
    @State private var playlist = ""
    var body: some View {
        GeometryReader { geo in
            if let url = player.current {
                ZStack {
                    Color.black.ignoresSafeArea()
                    Cover(player: player, url: url, size: max(geo.size.width, geo.size.height))
                        .blur(radius: 60).saturation(1.35).opacity(0.64)
                        .frame(width: geo.size.width, height: geo.size.height).clipped().ignoresSafeArea()
                    if mode == 3 {
                        CinemaView(player: player, url: url, exit: { mode = 0 }, showLyrics: { mode = 1 }).id(url)
                    } else if geo.size.width > geo.size.height {
                        landscape(url, geo.size)
                    } else {
                        portrait(url, geo.size)
                    }
                }
            }
        }.preferredColorScheme(.dark).tint(.white)
            .sheet(isPresented: $tuning) { Sound(player: player) }
            .onChange(of: player.current) { _, value in if value == nil { dismiss() } }
    }

    // MARK: Layouts

    func portrait(_ url: URL, _ size: CGSize) -> some View {
        VStack(spacing: 0) {
            topBar.padding(.top, 6)
            content(url, size: max(120, min(size.width - 52, size.height - 440)))
                .frame(maxWidth: .infinity, maxHeight: .infinity).padding(.vertical, 12)
            VStack(spacing: 20) {
                info(url)
                Scrubber(player: player)
            }
            controls(url).padding(.top, 22)
            PlayerModes(mode: $mode).padding(.top, 20).padding(.bottom, 8)
        }.padding(.horizontal, 26).frame(width: size.width, height: size.height)
    }

    func landscape(_ url: URL, _ size: CGSize) -> some View {
        let art = max(120, min(size.height - 24, size.width * 0.42))
        return HStack(spacing: 32) {
            VStack {
                Spacer(minLength: 0)
                Cover(player: player, url: url, size: art)
                    .shadow(color: .black.opacity(0.4), radius: 16, y: 10)
                    .scaleEffect(player.playing || reduce ? 1 : 0.92)
                    .animation(reduce ? nil : .spring(), value: player.playing)
                Spacer(minLength: 0)
            }.frame(width: art)
            VStack(spacing: 0) {
                topBar.padding(.top, 4)
                Group {
                    if mode == 2 { queue }
                    else if mode == 1 || player.info(url).lyrics != nil { Lyrics(player: player, url: url).id(url) }
                    else { Bars(player: player).frame(height: 40) }
                }.frame(maxWidth: .infinity, maxHeight: .infinity).padding(.vertical, 8)
                info(url).padding(.bottom, 10)
                Scrubber(player: player)
                controls(url).padding(.top, 12)
                PlayerModes(mode: $mode).padding(.top, 10).padding(.bottom, 4)
            }
        }.padding(.horizontal, 12).frame(width: size.width, height: size.height)
    }

    var topBar: some View {
        HStack {
            Button("Close", systemImage: "chevron.down") { dismiss() }
            Spacer()
            Text(["NOW PLAYING", "LYRICS", "PLAYING NEXT", "CINEMA"][mode]).font(.caption.bold()).tracking(1.6)
            Spacer()
            Button("Sound", systemImage: "slider.horizontal.3") { tuning = true }
        }.labelStyle(.iconOnly).glassButtons().controlSize(.large).frame(height: 44)
    }

    @ViewBuilder func content(_ url: URL, size: CGFloat) -> some View {
        switch mode {
        case 1: Lyrics(player: player, url: url).id(url)
        case 2: queue
        default:
            VStack(spacing: 16) {
                Cover(player: player, url: url, size: size)
                    .shadow(color: .black.opacity(0.4), radius: 16, y: 10)
                    .scaleEffect(player.playing || reduce ? 1 : 0.9)
                    .animation(reduce ? nil : .spring(), value: player.playing)
                Bars(player: player).frame(height: 32)
            }
        }
    }

    func info(_ url: URL) -> some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 3) {
                Text(player.info(url).title).font(.title3.weight(.bold))
                Text(player.info(url).artist).font(.body).foregroundStyle(.secondary)
            }.lineLimit(1)
            Spacer(minLength: 0)
            Button("Love", systemImage: player.liked(url) ? "heart.fill" : "heart") { player.love(url) }
                .labelStyle(.iconOnly).font(.title2).glassButtons().controlSize(.large)
        }
    }

    func controls(_ url: URL) -> some View {
        HStack {
            Button("Shuffle", systemImage: "shuffle") {
                player.shuffle.toggle()
                player.queue = player.shuffle ? [url] + player.queue.filter { $0 != url && !player.state.hidden.contains($0.key) }.shuffled() : player.tracks
                player.save()
            }.opacity(player.shuffle ? 1 : 0.52).font(.title3)
            Spacer()
            Button("Previous", systemImage: "backward.fill") { player.skip(-1) }.font(.system(size: 30))
            Spacer()
            Button(player.playing ? "Pause" : "Play", systemImage: player.playing ? "pause.fill" : "play.fill") {
                player.toggle()
            }.font(.system(size: 30, weight: .semibold)).frame(width: 68, height: 68)
                .contentTransition(.symbolEffect(.replace)).pearGlass(Circle(), interactive: true)
            Spacer()
            Button("Next", systemImage: "forward.fill") { player.skip(1) }.font(.system(size: 30))
            Spacer()
            Button("Repeat", systemImage: player.repeatMode == 2 ? "repeat.1" : "repeat") {
                player.repeatMode = (player.repeatMode + 1) % 3
            }.opacity(player.repeatMode == 0 ? 0.52 : 1).font(.title3)
        }.labelStyle(.iconOnly).padding(.horizontal, 4)
    }

    var queue: some View {
        VStack {
            HStack {
                Button("Save playlist") { saving = true }
                Spacer()
                EditButton()
            }
            List {
                ForEach(player.queue, id: \.self) { url in
                    Button { player.play(url) } label: {
                        HStack {
                            Cover(player: player, url: url, size: 38)
                            Text(player.info(url).title).lineLimit(1)
                            if player.current == url { Image(systemName: "waveform") }
                        }
                    }.listRowBackground(Color.clear)
                }.onMove { from, to in player.queue.move(fromOffsets: from, toOffset: to); player.save() }
                    .onDelete { indexes in
                        let remove = indexes.filter { player.queue[$0] != player.current }
                        player.queue.remove(atOffsets: IndexSet(remove))
                        player.save()
                    }
            }.listStyle(.plain).scrollContentBackground(.hidden)
        }.alert("Save queue", isPresented: $saving) {
            TextField("Playlist name", text: $playlist)
            Button("Save") {
                if !playlist.isEmpty && player.state.lists[playlist] == nil {
                    player.state.lists[playlist] = player.queue.map(\.key)
                    player.save()
                    playlist = ""
                }
            }
            Button("Cancel", role: .cancel) {}
        }
    }
}

struct Scrubber: View {
    @ObservedObject var player: Player
    @State private var draft: Double?
    func time(_ value: Double) -> String { String(format: "%d:%02d", Int(value)/60, Int(value)%60) }
    var body: some View {
        TimelineView(.periodic(from: .now, by: 0.3)) { _ in
            let length = max(0.01, player.duration)
            let current = min(length, draft ?? player.position)
            VStack(spacing: 0) {
                Slider(value: Binding(get: { current }, set: { draft = $0 }), in: 0...length) { active in
                    if !active, let draft { player.seek(draft); self.draft = nil }
                }.accessibilityLabel("Position")
                HStack { Text(time(current)); Spacer(); Text("−" + time(length-current)) }
                    .font(.caption.monospacedDigit()).foregroundStyle(.secondary)
            }
        }
    }
}

struct Bars: View {
    @ObservedObject var player: Player
    @Environment(\.accessibilityReduceMotion) private var reduce
    var body: some View {
        TimelineView(.animation(minimumInterval: 1/30, paused: !player.playing || reduce)) { _ in
            let values = player.meter.read()
            Canvas { ctx, size in
                let step = size.width / 32
                for i in 0..<32 {
                    let level = values.indices.contains(i) && player.playing ? values[i] : 0
                    let h = max(2, level * size.height)
                    let rect = CGRect(x: CGFloat(i)*step, y: (size.height-h)/2, width: step*0.68, height: h)
                    ctx.fill(Path(roundedRect: rect, cornerRadius: 2), with: .color(.white.opacity(0.76)))
                }
            }
        }.accessibilityHidden(true)
    }
}

struct Lyrics: View {
    @ObservedObject var player: Player
    let url: URL
    @State private var lines = [Lyric]()
    @State private var looking = false
    @State private var message = "Use lyrics from your PC or look up this title and artist on LRCLIB."
    @Environment(\.accessibilityReduceMotion) private var reduce
    var offset: Double { player.state.offsets[url.key] ?? player.info(url).offset ?? 0 }
    var body: some View {
        VStack {
            if lines.isEmpty {
                VStack(spacing: 12) {
                    Text("No timed lyrics").font(.headline)
                    Text(message).multilineTextAlignment(.center).foregroundStyle(.secondary)
                    if looking { ProgressView() }
                    else { Button("Find lyrics on LRCLIB") { Task { await lookup() } }.buttonStyle(.bordered) }
                }
            } else {
                TimelineView(.periodic(from: .now, by: 0.12)) { _ in
                    let time = player.position + offset
                    let index = lines.lastIndex { $0.time <= time } ?? 0
                    ScrollViewReader { reader in
                        ScrollView {
                            LazyVStack(alignment: .leading, spacing: 20) {
                                ForEach(lines) { line in
                                    Button { player.seek(line.time - offset) } label: {
                                        colored(line, line.id == index ? time : -1)
                                            .font(.title2.bold()).multilineTextAlignment(.leading)
                                            .opacity(line.id == index ? 1 : 0.43)
                                    }.buttonStyle(.plain).id(line.id)
                                }
                            }.padding(.vertical, 50)
                        }.onChange(of: index, initial: true) { _, value in
                            withAnimation(reduce ? nil : .easeInOut) { reader.scrollTo(value, anchor: .center) }
                        }
                    }
                }
                HStack {
                    Button("−0.1s") { adjust(-0.1) }
                    Spacer()
                    Text(String(format: "Sync %+.1fs", offset)).monospacedDigit()
                    Spacer()
                    Button("+0.1s") { adjust(0.1) }
                }.font(.caption.bold())
            }
        }.task(id: player.info(url).lyrics) { lines = Lyric.parse(player.info(url)) }
    }

    func colored(_ line: Lyric, _ time: Double) -> Text {
        let words = line.text.split(separator: " ")
        guard line.starts.count == words.count, time >= 0 else { return Text(line.text) }
        return words.enumerated().reduce(Text("")) { result, pair in
            result + Text(String(pair.element) + " ").foregroundColor(line.starts[pair.offset] <= time ? .white : .white.opacity(0.45))
        }
    }

    private struct ResultLine: Decodable {
        let syncedLyrics: String?
        let duration: Double?
    }

    private func lookup() async {
        looking = true
        defer { looking = false }
        let item = player.info(url)
        let endpoint = URL(string: "https://lrclib.net/api/search")!.appending(queryItems: [
            URLQueryItem(name: "track_name", value: item.title),
            URLQueryItem(name: "artist_name", value: item.artist)
        ])
        var request = URLRequest(url: endpoint, timeoutInterval: 12)
        request.setValue("Pear Music iOS/2.0", forHTTPHeaderField: "User-Agent")
        let seconds = player.duration
        do {
            let (data, _) = try await URLSession.shared.data(for: request)
            let matches = try JSONDecoder().decode([ResultLine].self, from: data)
            guard let lyrics = matches.first(where: {
                $0.syncedLyrics != nil && (seconds == 0 || abs(($0.duration ?? seconds) - seconds) < 6)
            })?.syncedLyrics else { message = "No synced match found for this recording."; return }
            guard player.tracks.contains(url) else { return }
            var updated = player.info(url)
            updated.lyrics = lyrics
            try JSONEncoder().encode(updated).write(to: url.sidecar, options: .atomic)
            player.details[url] = updated
        } catch { message = error.localizedDescription }
    }

    func adjust(_ amount: Double) { player.state.offsets[url.key] = offset + amount; player.save() }
}

struct Sound: View {
    @ObservedObject var player: Player
    @Environment(\.dismiss) private var dismiss
    let presets: [String:[Float]] = [
        "Flat": Array(repeating: 0, count: 10),
        "Bass": [7,6,5,3,1,0,0,0,0,0],
        "Treble": [0,0,0,0,0,1,2,4,5,6],
        "Vocal": [-3,-2,-1,1,3,4,3,1,0,-1],
        "Rock": [4,3,2,0,-1,0,2,3,4,4],
        "Electronic": [5,4,1,0,-2,1,0,2,4,5],
        "Acoustic": [3,2,1,0,1,2,3,3,2,2],
        "Jazz": [3,2,1,2,-1,-1,0,1,2,3],
        "Night": [-4,-3,-1,1,2,2,0,-1,-3,-4]
    ]
    var body: some View {
        NavigationStack {
            Form {
                Section("Playback") {
                    Text("Speed \(player.rate, specifier: "%.2f")×")
                    Slider(value: $player.rate, in: 0.5...2, step: 0.05)
                    Text("Pitch \(player.semitones, specifier: "%.0f") semitones")
                    Slider(value: $player.semitones, in: -12...12, step: 1)
                    Text("Volume")
                    Slider(value: $player.volume)
                    Button("Reset playback") { player.rate = 1; player.semitones = 0; player.volume = 1 }
                }
                Section("Equalizer") {
                    Menu("Presets") {
                        ForEach(presets.keys.sorted(), id: \.self) { key in
                            Button(key) { if let values = presets[key] { player.setEQ(values) } }
                        }
                    }
                    ForEach(0..<10, id: \.self) { i in
                        HStack {
                            Text("\(Int(player.frequencies[i])) Hz").frame(width: 76, alignment: .leading)
                            Slider(value: Binding(get: { player.state.gains[i] }, set: { gain in
                                var gains = player.state.gains
                                gains[i] = gain
                                player.setEQ(gains)
                            }), in: -12...12, step: 1)
                            Text("\(Int(player.state.gains[i]))").monospacedDigit().frame(width: 32)
                        }.font(.caption)
                    }
                }
            }.navigationTitle("Sound").toolbar { Button("Done") { dismiss() } }
        }.tint(pear)
    }
}
