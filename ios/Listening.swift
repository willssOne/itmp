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
        let shape = RoundedRectangle(cornerRadius: 22, style: .continuous)
        if devices.active != nil {
            RemoteBar(devices: devices).padding().pearGlass(shape)
        } else if let url = player.current {
            // The cover and title open Now Playing; the artist names open their own pages, so no button nests another.
            HStack(spacing: 12) {
                Button(action: open) { Cover(player: player, url: url, size: 44) }
                VStack(alignment: .leading) {
                    Button(action: open) {
                        Text(player.info(url).title).font(.subheadline.bold())
                            .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                    }
                    CreditLines(player: player, url: url, font: .caption)
                }.lineLimit(1)
                Button(player.playing ? "Pause" : "Play", systemImage: player.playing ? "pause.fill" : "play.fill") { player.toggle() }
                    .frame(width: 40, height: 44)
                Button("Next", systemImage: "forward.fill") { player.skip(1) }.frame(width: 40, height: 44)
            }.font(.title3).buttonStyle(.plain).labelStyle(.iconOnly)
                .padding(9).pearGlass(shape)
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
    @State private var pair: MixPair?
    @State private var clearing = false
    @State private var history = false
    @State private var playlist = ""
    @State private var browse: BrowseTarget?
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
            .environment(\.openBrowse, { browse = $0 })
            .sheet(isPresented: $history) { PlaybackHistory(player: player) }
            .sheet(item: $pair) { MixEditor(player: player, pair: $0) }
            .sheet(isPresented: $tuning) { Sound(player: player) }
            .sheet(item: $browse) { BrowseSheet(player: player, target: $0) }
            .onChange(of: player.current) { _, value in if value == nil { dismiss() } }
    }

    // MARK: Layouts

    func portrait(_ url: URL, _ size: CGSize) -> some View {
        VStack(spacing: 0) {
            topBar.padding(.top, 6)
            content(url, size: max(120, min(size.width - 52, size.height - 375)))
                .frame(maxWidth: .infinity, maxHeight: .infinity).padding(.vertical, 12)
            VStack(spacing: 20) {
                if player.sleepTimer != nil || player.activeLoop != nil { PlaybackStatus(player: player) }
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
                if player.sleepTimer != nil || player.activeLoop != nil {
                    PlaybackStatus(player: player).padding(.bottom, 8)
                }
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
            PearGlassGroup(spacing: 8) {
                HStack(spacing: 8) {
                    PlaybackMenu(player: player)
                    Button("Sound", systemImage: "slider.horizontal.3") { tuning = true }
                }
            }
        }.labelStyle(.iconOnly).glassButtons().controlSize(.large).frame(height: 44)
        .overlay {
            if let style = player.djActive {
                Label(style.rawValue, systemImage: "waveform")
                    .labelStyle(.titleAndIcon).font(.caption.bold())
                    .padding(.horizontal, 10).padding(.vertical, 6)
                    .background(.ultraThinMaterial, in: Capsule())
                    .accessibilityLabel("Mixing · " + style.rawValue)
            } else {
                Text(["NOW PLAYING", "LYRICS", "PLAYING NEXT", "CINEMA"][mode]).font(.caption.bold()).tracking(1.6)
            }
        }.buttonBorderShape(.circle)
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

            }
        }
    }

    func info(_ url: URL) -> some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 3) {
                Text(player.info(url).title).font(.title3.weight(.bold))
                CreditLines(player: player, url: url, font: .body, showAlbum: true, color: .white.opacity(0.7))
            }.lineLimit(1)
            Spacer(minLength: 0)
            Button("Love", systemImage: player.liked(url) ? "heart.fill" : "heart") { player.love(url) }
                .labelStyle(.iconOnly).font(.title2).glassButtons().controlSize(.large)
        }
    }

    /// Transport row. Previous, play and next are glass discs grouped so they blend on iOS 26.
    func controls(_ url: URL) -> some View {
        PearGlassGroup(spacing: 14) {
            HStack(spacing: 0) {
                Button("Shuffle", systemImage: "shuffle") {
                    player.shuffle.toggle()
                    player.queue = player.shuffle ? [url] + player.queue.filter { $0 != url && !player.state.hidden.contains($0.key) }.shuffled() : player.tracks
                    player.save()
                }.opacity(player.shuffle ? 1 : 0.52).font(.title3).frame(maxWidth: .infinity)
                Button("Previous", systemImage: "backward.fill") { player.skip(-1) }
                    .font(.system(size: 24, weight: .semibold)).frame(width: 56, height: 56)
                    .pearGlass(Circle(), interactive: true)
                Button(player.playing ? "Pause" : "Play", systemImage: player.playing ? "pause.fill" : "play.fill") {
                    player.toggle()
                }.font(.system(size: 28, weight: .semibold)).frame(width: 68, height: 68)
                    .contentTransition(.symbolEffect(.replace)).pearGlass(Circle(), interactive: true)
                Button("Next", systemImage: "forward.fill") { player.skip(1) }
                    .font(.system(size: 24, weight: .semibold)).frame(width: 56, height: 56)
                    .pearGlass(Circle(), interactive: true)
                Button("Repeat", systemImage: player.repeatMode == 2 ? "repeat.1" : "repeat") {
                    player.repeatMode = (player.repeatMode + 1) % 3
                }.opacity(player.repeatMode == 0 ? 0.52 : 1).font(.title3).frame(maxWidth: .infinity)
            }
        }.labelStyle(.iconOnly).buttonStyle(TransportStyle())
    }

    var queue: some View {
        VStack {
            HStack {
                Menu("Queue", systemImage: "ellipsis.circle") {
                    Button("Recently played", systemImage: "clock") { history = true }
                    Button("Save playlist", systemImage: "plus") { saving = true }
                    Picker("DJ transitions", selection: $player.djStyle) {
                        ForEach(DJStyle.allCases, id: \.self) { Text($0.rawValue).tag($0) }
                    }
                    Button("Crossfade settings", systemImage: "slider.horizontal.3") { tuning = true }
                    Button("Clear upcoming songs", role: .destructive) { clearing = true }
                }
                if let from = player.current, let to = player.upcomingURL(), from != to {
                    Button(player.state.mixes?[from.key]?[to.key] == nil ? "Mix" : "Edit mix",
                           systemImage: "waveform") { pair = MixPair(from: from, to: to) }
                }
                Spacer()
                Button("Mix now", systemImage: "forward.end.fill") { player.mixNow() }
                    .labelStyle(.iconOnly).disabled(!player.canMix)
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
        }
        .confirmationDialog("Clear upcoming songs?", isPresented: $clearing, titleVisibility: .visible) {
            Button("Clear upcoming songs", role: .destructive) {
                if let current = player.current, let index = player.queue.firstIndex(of: current) {
                    player.queue.removeSubrange((index + 1)...)
                    player.save()
                }
            }
        }
        .alert("Save queue", isPresented: $saving) {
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
    @State private var retry = 0
    @State private var message = "Looking for synced lyrics…"
    @State private var searching = false
    @State private var following = true
    @AppStorage("lyricsGlobalOffset") private var globalOffset: Double = 0
    @Environment(\.accessibilityReduceMotion) private var reduce
    var offset: Double { player.state.offsets[url.key] ?? player.info(url).offset ?? 0 }
    /// Per-track nudge plus the phone-wide output delay; every timing decision uses this.
    var timing: Double { offset + globalOffset }
    var body: some View {
        VStack {
            if lines.isEmpty {
                VStack(spacing: 12) {
                    Text(looking ? "Finding lyrics" : "No timed lyrics").font(.headline)
                    Text(message).multilineTextAlignment(.center).foregroundStyle(.secondary)
                    if looking { ProgressView() }
                    else {
                        HStack {
                            Button("Try again") { retry += 1 }.buttonStyle(.bordered)
                            Button("Search lyrics", systemImage: "magnifyingglass") { searching = true }
                                .buttonStyle(.bordered)
                        }
                    }
                }
            } else {
                TimelineView(.periodic(from: .now, by: 0.12)) { _ in
                    let time = player.position + timing
                    let index = lines.lastIndex { $0.time <= time } ?? 0
                    ScrollViewReader { reader in
                        ScrollView {
                            LazyVStack(alignment: .leading, spacing: 20) {
                                ForEach(lines) { line in
                                    Button { player.seek(line.time - timing) } label: {
                                        lineLabel(line, index: index, time: time)
                                    }.buttonStyle(.plain).id(line.id)
                                }
                            }.padding(.vertical, 50)
                        }
                        .modifier(DetachOnScroll(following: $following))
                        .onChange(of: index, initial: true) { _, value in
                            guard following else { return }
                            withAnimation(reduce ? nil : .easeInOut) { reader.scrollTo(value, anchor: .center) }
                        }
                        .overlay(alignment: .bottom) {
                            if !following {
                                Button {
                                    following = true
                                    withAnimation(reduce ? nil : .easeInOut) { reader.scrollTo(index, anchor: .center) }
                                } label: {
                                    Label("Sync", systemImage: "arrow.triangle.2.circlepath")
                                        .font(.subheadline.bold())
                                        .padding(.horizontal, 18).padding(.vertical, 10)
                                        .pearGlass(Capsule(), interactive: true)
                                }
                                .buttonStyle(.plain)
                                .padding(.bottom, 12)
                                .transition(.opacity)
                            }
                        }
                        .animation(reduce ? nil : .easeInOut(duration: 0.2), value: following)
                    }
                }
                VStack(spacing: 8) {
                    HStack {
                        Button("−0.1s") { adjust(-0.1) }
                        Spacer()
                        Text(String(format: "Sync %+.1fs", offset)).monospacedDigit()
                        Spacer()
                        Button("+0.1s") { adjust(0.1) }
                    }
                    HStack {
                        Button("Search lyrics", systemImage: "magnifyingglass") { searching = true }
                        Spacer()
                        Stepper(value: $globalOffset, in: -2...2, step: 0.1) {
                            Text(String(format: "Output delay %+.1fs", globalOffset)).monospacedDigit()
                        }.fixedSize()
                    }
                }.font(.caption.bold())
            }
        }.task(id: player.info(url).lookupKey + [String(retry)]) {
            lines = Lyric.parse(player.info(url))
            guard lines.isEmpty else { return }
            looking = true
            let result = await player.fetchLyrics(url)
            guard !Task.isCancelled else { return }
            message = result
            looking = false
        }
        .sheet(isPresented: $searching) {
            LyricsSearch(player: player, url: url)
        }
    }

    @ViewBuilder func lineLabel(_ line: Lyric, index: Int, time: Double) -> some View {
        if line.id == index && !reduce {
            ActiveLyricLine(player: player, line: line, end: nextTime(after: line), offset: timing, time: time)
        } else {
            colored(line, line.id == index ? time : -1)
                .font(.title.bold()).multilineTextAlignment(.leading)
                .opacity(line.id == index ? 1 : 0.43)
        }
    }

    func nextTime(after line: Lyric) -> Double {
        lines.first { $0.time > line.time }?.time ?? line.time + 3.5
    }

    func colored(_ line: Lyric, _ time: Double) -> Text {
        let words = line.text.split(separator: " ")
        guard line.starts.count == words.count, time >= 0 else { return Text(line.text) }
        return words.enumerated().reduce(Text("")) { result, pair in
            result + Text(String(pair.element) + " ").foregroundColor(line.starts[pair.offset] <= time ? .white : .white.opacity(0.45))
        }
    }

    func adjust(_ amount: Double) { player.state.offsets[url.key] = offset + amount; player.save() }
}

/// The line being sung. Each word's letters rise in (Cinema's RisingWord) as its start time passes.
struct ActiveLyricLine: View {
    let player: Player
    let line: Lyric
    let end: Double
    let offset: Double
    let time: Double
    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 30, paused: !player.playing)) { _ in
            // While paused the parent's clock is used, so a seek still redraws the line.
            let now = player.playing ? player.position + offset : time
            let words = line.text.split(separator: " ").map(String.init)
            let starts = wordStarts(words.count)
            WrapFlow(spacing: 8, lineSpacing: 6) {
                ForEach(words.indices, id: \.self) { i in
                    let started = now >= starts[i]
                    RisingWord(text: words[i], font: .title.bold(), size: 28,
                               color: started ? .white : .white.opacity(0.45),
                               progress: started ? (now - starts[i]) / 0.6 : 1)
                }
            }
        }
    }

    /// Word start times from the timing data when the counts match, otherwise spread across the line.
    func wordStarts(_ count: Int) -> [Double] {
        guard count > 0 else { return [] }
        if line.starts.count == count { return line.starts }
        let span = min(6, max(0.6, end - line.time)) * 0.82
        return (0..<count).map { line.time + span * Double($0) / Double(count) }
    }
}

/// Wraps words onto as many leading-aligned rows as the proposed width needs.
struct WrapFlow: Layout {
    var spacing: CGFloat = 0
    var lineSpacing: CGFloat = 0

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let limit = proposal.width ?? .infinity
        var x: CGFloat = 0
        var y: CGFloat = 0
        var rowHeight: CGFloat = 0
        var widest: CGFloat = 0
        for subview in subviews {
            let size = subview.sizeThatFits(.unspecified)
            if x > 0 && x + size.width > limit {
                y += rowHeight + lineSpacing
                x = 0
                rowHeight = 0
            }
            x += size.width + spacing
            widest = max(widest, x - spacing)
            rowHeight = max(rowHeight, size.height)
        }
        return CGSize(width: widest, height: y + rowHeight)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX
        var y = bounds.minY
        var rowHeight: CGFloat = 0
        for subview in subviews {
            let size = subview.sizeThatFits(.unspecified)
            if x > bounds.minX && x + size.width > bounds.maxX {
                y += rowHeight + lineSpacing
                x = bounds.minX
                rowHeight = 0
            }
            subview.place(at: CGPoint(x: x, y: y), anchor: .topLeading, proposal: ProposedViewSize(size))
            x += size.width + spacing
            rowHeight = max(rowHeight, size.height)
        }
    }
}

/// Stops auto-follow once the reader drags the lyrics; the Sync button turns it back on.
/// iOS 18+ uses the scroll phase; iOS 17 watches a simultaneous drag.
struct DetachOnScroll: ViewModifier {
    @Binding var following: Bool

    @ViewBuilder func body(content: Content) -> some View {
        if #available(iOS 18.0, *) {
            content.onScrollPhaseChange { _, phase in
                if phase == .interacting { following = false }
            }
        } else {
            content.simultaneousGesture(DragGesture(minimumDistance: 8).onChanged { _ in following = false })
        }
    }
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
    private var preset: String { presets.first { $0.value == player.state.gains }?.key ?? "Custom" }

    var body: some View {
        NavigationStack {
            List {
                Section("Vibe") { VibePicker(player: player) }
                Section("Visualizer") { VisualizerView(player: player) }
                Section("Playback") {
                    control("Speed", "speedometer", String(format: "%.2f×", player.rate), $player.rate, 0.5...2, 0.05)
                    control("Pitch", "tuningfork", String(format: "%+.0f semitones", player.semitones), $player.semitones, -12...12, 1)
                    control("Volume", "speaker.wave.2.fill", "\(Int((player.volume * 100).rounded()))%", $player.volume, 0...1, 0.01)
                    Button("Reset Playback") { player.rate = 1; player.semitones = 0; player.volume = 1 }
                }
                Section("Crossfade") { CrossfadeRow(player: player) }
                EffectsSection(player: player)
                Section("Equalizer") {
                    Menu {
                        ForEach(presets.keys.sorted(), id: \.self) { key in
                            Button { if let values = presets[key] { player.setEQ(values) } } label: {
                                if key == preset { Label(key, systemImage: "checkmark") }
                                else { Text(key) }
                            }
                        }
                    } label: {
                        HStack {
                            Label("Preset", systemImage: "waveform").foregroundStyle(.primary)
                            Spacer()
                            Text(preset)
                            Image(systemName: "chevron.up.chevron.down").font(.caption.bold())
                        }
                    }
                    ForEach(0..<10, id: \.self) { i in
                        band(i)
                    }
                    Button("Reset Equalizer") { player.setEQ(Array(repeating: 0, count: 10)) }
                }
            }.listStyle(.insetGrouped).navigationTitle("Sound")
                .toolbar { Button("Done") { dismiss() }.bold() }
        }.tint(pear).presentationDragIndicator(.visible)
    }

    private func control(_ name: String, _ icon: String, _ value: String, _ binding: Binding<Float>,
                         _ range: ClosedRange<Float>, _ step: Float) -> some View {
        VStack(spacing: 8) {
            HStack {
                Label(name, systemImage: icon).font(.headline)
                Spacer()
                Text(value).monospacedDigit().foregroundStyle(.secondary)
            }
            Slider(value: binding, in: range, step: step).accessibilityLabel(Text(name)).accessibilityValue(Text(value))
        }.padding(.vertical, 6)
    }

    private func band(_ i: Int) -> some View {
        let hz = Int(player.frequencies[i])
        let label = hz >= 1000 ? "\(hz / 1000) kHz" : "\(hz) Hz"
        let value = String(format: "%+.0f dB", player.state.gains[i])
        return HStack {
            Text(label).frame(width: 65, alignment: .leading)
            Slider(value: Binding(get: { player.state.gains[i] }, set: { gain in
                var gains = player.state.gains
                gains[i] = gain
                player.setEQ(gains)
            }), in: -12...12, step: 1).accessibilityLabel(Text(label)).accessibilityValue(Text(value))
            Text(value).foregroundStyle(.secondary).frame(width: 58, alignment: .trailing)
        }.font(.subheadline).monospacedDigit().minimumScaleFactor(0.75)
    }
}

struct TransportStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
            .opacity(configuration.isPressed ? 0.55 : 1)
    }
}

extension Player {
    func fetchLyrics(_ url: URL) async -> String {
        let item = info(url)
        guard current == url, Lyric.parse(item).isEmpty else { return "" }
        guard !item.artist.isEmpty, item.artist != "Unknown artist" else {
            return "Add artist metadata to identify this recording."
        }
        let endpoint = URL(string: "https://lrclib.net/api/search")!.appending(queryItems: [
            URLQueryItem(name: "track_name", value: item.title),
            URLQueryItem(name: "artist_name", value: item.artist)
        ])
        var request = URLRequest(url: endpoint, timeoutInterval: 12)
        request.setValue("Pear Music iOS/2.0", forHTTPHeaderField: "User-Agent")
        let seconds = duration
        do {
            let (data, _) = try await URLSession.shared.data(for: request)
            let matches = try JSONDecoder().decode([Recording].self, from: data)
            guard let lyrics = Recording.match(matches, for: item, seconds: seconds) else {
                return "No reliable synced match for this recording on LRCLIB."
            }
            guard !Task.isCancelled, current == url, tracks.contains(url),
                  info(url).lookupKey == item.lookupKey else { return "" }
            var updated = info(url)
            updated.lyrics = lyrics
            updated.lines = nil
            try JSONEncoder().encode(updated).write(to: url.sidecar, options: .atomic)
            details[url] = updated
            return ""
        } catch { return error.localizedDescription }
    }
}

private struct PlaybackHistory: View {
    @ObservedObject var player: Player
    @Environment(\.dismiss) private var dismiss
    @State private var confirming = false

    var body: some View {
        let keys = player.state.dates.sorted { $0.value > $1.value }.map(\.key)
        let songs = player.resolve(keys)
        NavigationStack {
            List {
                TrackRows(player: player, urls: songs)
            }
            .overlay {
                if songs.isEmpty { ContentUnavailableView("No recent songs", systemImage: "clock") }
            }
            .navigationTitle("Recently played")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Clear", role: .destructive) { confirming = true }.disabled(keys.isEmpty)
                }
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
            }
            .alert("Clear recently played?", isPresented: $confirming) {
                Button("Clear", role: .destructive) {
                    player.state.dates.removeAll()
                    player.save()
                }
                Button("Cancel", role: .cancel) {}
            } message: {
                Text("This also clears Recently Played on Home. Replay statistics and your queue will stay intact.")
            }
        }
    }
}
