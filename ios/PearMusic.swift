import SwiftUI
import AVFoundation
import MediaPlayer

@main
struct PearMusic: App {
    init() { Fonts.register() }
    var body: some Scene { WindowGroup { Library() } }
}

final class Meter: @unchecked Sendable {
    private let lock = NSLock()
    private var levels = [CGFloat]()
    private var bassLevel: CGFloat = 0
    private var lowpass: Float = 0
    /// vDSP spectrum (24 log bands) for the visualizer; see Effects.swift.
    let spectrum = Spectrum()
    func bass() -> CGFloat {
        lock.lock()
        defer { lock.unlock() }
        return bassLevel
    }
    func bands() -> [Float] { spectrum.bands() }
    func sample(_ buffer: AVAudioPCMBuffer) {
        guard let data = buffer.floatChannelData?[0] else { return }
        let count = Int(buffer.frameLength)
        guard count >= 32 else { return }
        spectrum.push(data, count: count, sampleRate: buffer.format.sampleRate)
        let alpha = Float(1 - exp(-2 * Double.pi * 150 / max(8000, buffer.format.sampleRate)))
        var low = lowpass
        var energy: Float = 0
        for i in 0..<count {
            low += alpha * (data[i] - low)
            energy += low * low
        }
        let bass = CGFloat(min(1, sqrt(sqrt(energy / Float(count))) * 1.5))
        let step = count / 32
        var peaks = [CGFloat]()
        for bin in 0..<32 {
            var peak: Float = 0
            for i in bin*step..<(bin+1)*step { peak = max(peak, abs(data[i])) }
            peaks.append(CGFloat(min(1, sqrt(peak))))
        }
        lock.lock()
        levels = peaks
        bassLevel = bass
        lowpass = low
        lock.unlock()
    }
    func read() -> [CGFloat] {
        lock.lock()
        defer { lock.unlock() }
        return levels
    }
}

@MainActor
final class Player: NSObject, ObservableObject {
    @Published var tracks: [URL] = []
    @Published var current: URL?
    @Published var error: String?
    @Published var importing = false
    @Published var downloading: Set<String> = []
    @Published var details = [URL:Details]()
    @Published var state = History()
    @Published var queue = [URL]()
    @Published var index = LibIndex()
    @Published var playing = false
    @Published var shuffle = false
    @Published var repeatMode = 0
    @Published var rate: Float = 1 { didSet { pitch.rate = rate; publish() } }
    @Published var semitones: Float = 0 { didSet { pitch.pitch = semitones * 100 } }
    @Published var volume: Float = 1 { didSet { deckMix.outputVolume = volume * fadeGain } }
    /// Multiplies `volume` while a sleep timer fades out (Timers.swift). Not shown in the Sound sheet.
    var fadeGain: Float = 1 { didSet { deckMix.outputVolume = volume * fadeGain } }
    // Effects rack, tone, vibe and crossfade. Persisted under FXKey (Effects.swift).
    @Published var reverbMix: Double = storedNumber(FXKey.reverbMix, 0) {
        didSet { UserDefaults.standard.set(reverbMix, forKey: FXKey.reverbMix); applyEffects() }
    }
    @Published var room: Room = Room(rawValue: Int(storedNumber(FXKey.room, Double(Room.mediumHall.rawValue)))) ?? .mediumHall {
        didSet { UserDefaults.standard.set(room.rawValue, forKey: FXKey.room); reverb.loadFactoryPreset(room.preset); applyEffects() }
    }
    @Published var delayMix: Double = storedNumber(FXKey.delayMix, 0) {
        didSet { UserDefaults.standard.set(delayMix, forKey: FXKey.delayMix); applyEffects() }
    }
    @Published var delayFeedback: Double = storedNumber(FXKey.delayFeedback, 30) {
        didSet { UserDefaults.standard.set(delayFeedback, forKey: FXKey.delayFeedback); applyEffects() }
    }
    @Published var delayTime: Double = storedNumber(FXKey.delayTime, 0.35) {
        didSet { UserDefaults.standard.set(delayTime, forKey: FXKey.delayTime); applyEffects() }
    }
    @Published var bassGain: Double = storedNumber(FXKey.bassGain, 0) {
        didSet { UserDefaults.standard.set(bassGain, forKey: FXKey.bassGain); applyEffects() }
    }
    @Published var trebleGain: Double = storedNumber(FXKey.trebleGain, 0) {
        didSet { UserDefaults.standard.set(trebleGain, forKey: FXKey.trebleGain); applyEffects() }
    }
    @Published var vibe: Vibe = Vibe(rawValue: UserDefaults.standard.string(forKey: FXKey.vibe) ?? "") ?? .off {
        didSet { UserDefaults.standard.set(vibe.rawValue, forKey: FXKey.vibe) }
    }
    /// Seconds of overlap between tracks at the end of each song (0 = off).
    @Published var crossfade: Double = storedNumber(FXKey.crossfade, 0) {
        didSet { UserDefaults.standard.set(crossfade, forKey: FXKey.crossfade) }
    }
    /// Sleep timer state (Timers.swift). `sleepTask` polls it while a timer is armed.
    @Published var sleepTimer: SleepState?
    var sleepTask: Task<Void, Never>?
    /// A-B loop points in seconds (Timers.swift). The loop plays once both are set.
    @Published var loopStart: Double?
    @Published var loopEnd: Double?
    let folder = URL.documentsDirectory.appending(path: "Music")
    let devices = Devices()
    let meter = Meter()
    /// Last.fm and ListenBrainz (Scrobble.swift). Fed from play, pause, seek and finish.
    let scrobbler = Scrobbler()
    let frequencies: [Float] = [31,62,125,250,500,1000,2000,4000,8000,16000]
    private static let graph = AVAudioFormat(standardFormatWithSampleRate: 44_100, channels: 2)!
    private let engine = AVAudioEngine()
    /// Two player nodes feed `deckMix` so the next track can start under the current one.
    /// `live` is the deck carrying the current track; `connected` remembers each deck's input format.
    private let decks = [AVAudioPlayerNode(), AVAudioPlayerNode()]
    private let djDecks = [DJDeck(), DJDeck()]
    @Published var djStyle = DJStyle(rawValue: UserDefaults.standard.string(forKey: "dj.style") ?? "") ?? .off {
        didSet { UserDefaults.standard.set(djStyle.rawValue, forKey: "dj.style") }
    }
    @Published private(set) var djActive: DJStyle?
    @Published private(set) var djReady: DJStyle?
    private var analyzing: [URL] = []
    private var analysis: Task<Void, Never>?
    private var windows: (DJWindow, DJWindow)?
    private let deckMix = AVAudioMixerNode()
    private var live = 0
    private var connected = [AVAudioFormat?](repeating: nil, count: 2)
    private var fading = false
    private var attempted: URL?
    private var watchdog: Task<Void, Never>?
    private let eqRamp = Ramp()
    let fxRamp = Ramp()
    private let fader = Ramp()
    private let eq = AVAudioUnitEQ(numberOfBands: 10)
    let tone = AVAudioUnitEQ(numberOfBands: 2)
    let reverb = AVAudioUnitReverb()
    let delay = AVAudioUnitDelay()
    private let pitch = AVAudioUnitTimePitch()
    private var file: AVAudioFile?
    private var base = 0.0
    private var generation = 0
    private var started: Date?
    /// Where the loop's repeating passes begin, on the deck's clock. Set whenever a loop is scheduled.
    private var loopPhase = 0.0
    private var stamps = [URL:String]()
    private var decoded = [URL:String]()
    private var embeddedKeys = Set<String>()
    private var scanned = Set<String>()
    private let artCache = NSCache<NSURL,UIImage>()

    override init() {
        super.init()
        if let data = UserDefaults.standard.data(forKey: "library"),
           let history = try? JSONDecoder().decode(History.self, from: data) { state = history }
        artCache.countLimit = 64
        artCache.totalCostLimit = 64 * 1024 * 1024
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            reload()
        } catch { self.error = error.localizedDescription }
        for deck in decks { engine.attach(deck) }
        engine.attach(deckMix)
        engine.attach(eq)
        engine.attach(tone)
        engine.attach(reverb)
        engine.attach(delay)
        engine.attach(pitch)
        let graph = Player.graph
        for rack in djDecks { rack.install(engine, bus: deckMix, format: graph) }
        engine.connect(deckMix, to: eq, format: graph)
        engine.connect(eq, to: tone, format: graph)
        engine.connect(tone, to: reverb, format: graph)
        engine.connect(reverb, to: delay, format: graph)
        engine.connect(delay, to: pitch, format: graph)
        engine.connect(pitch, to: engine.mainMixerNode, format: graph)
        configureEffects()
        for (i, band) in eq.bands.enumerated() {
            band.filterType = .parametric
            band.frequency = frequencies[i]
            band.bandwidth = 1
            band.bypass = false
            band.gain = state.gains[i]
        }
        eq.globalGain = -max(0, state.gains.max() ?? 0)
        let monitor = meter
        engine.mainMixerNode.installTap(onBus: 0, bufferSize: 1024, format: nil) { buffer, _ in
            monitor.sample(buffer)
        }
        registerControls()
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(interrupted), name: AVAudioSession.interruptionNotification, object: nil)
        center.addObserver(self, selector: #selector(routeChanged), name: AVAudioSession.routeChangeNotification, object: nil)
        queue = resolve(state.queue)
        if let last = tracks.first(where: { $0.key == state.last }) {
            current = last
            base = state.position
        }
        watchCrossfade()
    }

    func resolve(_ names: [String]) -> [URL] {
        let index = Dictionary(tracks.map { ($0.key, $0) }, uniquingKeysWith: { first, _ in first })
        return names.compactMap { index[$0] }
    }

    func save() {
        state.queue = queue.map(\.key)
        state.last = current?.key
        state.position = position
        if let data = try? JSONEncoder().encode(state) { UserDefaults.standard.set(data, forKey: "library") }
    }

    func info(_ url: URL) -> Details {
        details[url] ?? Details.inferred(url)
    }

    func art(_ url: URL) -> UIImage? {
        if let cached = artCache.object(forKey: url as NSURL) { return cached }
        guard let data = details[url]?.cover, let image = UIImage(data: data) else { return nil }
        artCache.setObject(image, forKey: url as NSURL, cost: Int(image.size.width * image.size.height) * 4)
        return image
    }

    func liked(_ url: URL) -> Bool { state.likes[url.key] ?? details[url]?.liked ?? false }
    func count(_ url: URL) -> Int { (state.counts[url.key] ?? 0) + (details[url]?.plays ?? 0) }
    func love(_ url: URL) { state.likes[url.key] = !liked(url); save() }

    nonisolated static let formats = ["mp3","aac","m4a","wav","aif","aiff","caf","flac","alac"]

    func reload() {
        do {
            let keys: [URLResourceKey] = [.fileSizeKey, .contentModificationDateKey]
            let all = try FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: keys, options: .skipsHiddenFiles)
            let files = all.filter { Self.formats.contains($0.pathExtension.lowercased()) }
                .sorted { $0.key.localizedStandardCompare($1.key) == .orderedAscending }
            var seen = [URL:String]()
            for extra in all where extra.key.hasSuffix(".pear.json") {
                let values = try? extra.resourceValues(forKeys: Set(keys))
                seen[extra] = "\(values?.fileSize ?? 0)-\(values?.contentModificationDate?.timeIntervalSince1970 ?? 0)"
            }
            if seen != stamps || files != tracks {
                scanned.formIntersection(files.map(\.key))
                stamps = seen
                var next = [URL:Details]()
                for url in files {
                    guard let stamp = seen[url.sidecar] else {
                        if embeddedKeys.contains(url.key), let kept = details[url] { next[url] = kept }
                        continue
                    }
                    if let known = details[url], decoded[url] == stamp { next[url] = known; continue }
                    if let data = try? Data(contentsOf: url.sidecar), let item = try? JSONDecoder().decode(Details.self, from: data) {
                        artCache.removeObject(forKey: url as NSURL)
                        scanned.remove(url.key)
                        next[url] = item
                        decoded[url] = stamp
                        embeddedKeys.remove(url.key)
                    } else {
                        stamps[url.sidecar] = nil   // still being written: decode again on the next refresh
                    }
                }
                details = next
                tracks = files
                queue.removeAll { !files.contains($0) }
                if let current, !files.contains(current) { clear() }
                if file != nil { publish() }
                rebuildIndex()
                scanEmbedded(files.filter { url in
                    guard !scanned.contains(url.key) else { return false }
                    return next[url]?.artist == "Unknown artist" || Artwork.width(next[url]?.cover) < 800
                })
            }
        } catch { self.error = error.localizedDescription }
    }

    /// Songs copied without a sidecar still get their title, artist and cover from embedded tags.
    private func scanEmbedded(_ urls: [URL]) {
        let pending = urls.filter { !scanned.contains($0.key) }
        guard !pending.isEmpty else { return }
        scanned.formUnion(pending.map(\.key))
        Task { [weak self] in
            for url in pending {
                guard let found = await Details.embedded(url), let self else { continue }
                guard self.tracks.contains(url) else { continue }
                var item = self.info(url)
                if item.artist == "Unknown artist" || item.artist.isEmpty { item.artist = found.artist }
                if item.title == url.deletingPathExtension().lastPathComponent { item.title = found.title }
                if item.album.isEmpty { item.album = found.album }
                if Artwork.width(found.cover) > Artwork.width(item.cover) {
                    item.cover = found.cover
                    self.artCache.removeObject(forKey: url as NSURL)
                }
                self.details[url] = item
                if self.stamps[url.sidecar] == nil { self.embeddedKeys.insert(url.key) }
                if self.current == url { self.publish() }
            }
            self?.rebuildIndex()
        }
    }

    func add(_ urls: [URL]) async {
        importing = true
        let destination = folder
        let failures = await Task.detached(priority: .userInitiated) {
            var failures = [String]()
            for url in urls {
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                do {
                    let ext = url.pathExtension.lowercased()
                    guard Self.formats.contains(ext) else {
                        failures.append("\(url.key) — unsupported format")
                        continue
                    }
                    let manager = FileManager.default
                    var target = destination.appendingPathComponent(url.key)
                    var suffix = 2
                    while manager.fileExists(atPath: target.path) || manager.fileExists(atPath: target.sidecar.path) {
                        if manager.contentsEqual(atPath: url.path, andPath: target.path) { break }
                        target = destination.appendingPathComponent("\(url.deletingPathExtension().lastPathComponent) (\(suffix)).\(ext)")
                        suffix += 1
                    }
                    if manager.fileExists(atPath: target.path) { continue }
                    let staging = destination.appendingPathComponent(".import-\(UUID().uuidString).\(ext)")
                    defer { try? manager.removeItem(at: staging) }
                    try manager.copyItem(at: url, to: staging)
                    _ = try AVAudioFile(forReading: staging)
                    let metadata = await Details.embedded(staging) ?? Details.inferred(url)
                    var item = metadata
                    let fallback = Details.inferred(url)
                    if item.title == staging.deletingPathExtension().lastPathComponent { item.title = fallback.title }
                    if item.artist == "Unknown artist" { item.artist = fallback.artist }
                    try JSONEncoder().encode(item).write(to: target.sidecar, options: .atomic)
                    do { try manager.moveItem(at: staging, to: target) }
                    catch { try? manager.removeItem(at: target.sidecar); throw error }
                } catch { failures.append("\(url.key) — \(error.localizedDescription)") }
            }
            return failures
        }.value
        reload()
        importing = false
        if !failures.isEmpty { error = failures.joined(separator: "\n") }
    }

    func remove(_ url: URL) {
        do {
            try FileManager.default.removeItem(at: url)
            try? FileManager.default.removeItem(at: url.sidecar)
            embeddedKeys.remove(url.key)
            artCache.removeObject(forKey: url as NSURL)
            for name in Array(state.lists.keys) { state.lists[name]?.removeAll { $0 == url.key } }
            reload()
            save()
        } catch { self.error = error.localizedDescription }
    }

    var duration: Double {
        guard let file else { return 0 }
        return Double(file.length) / file.processingFormat.sampleRate
    }

    var position: Double {
        let deck = decks[live]
        guard let time = deck.lastRenderTime, let value = deck.playerTime(forNodeTime: time),
              value.sampleRate > 0 else { return base }
        let elapsed = Double(value.sampleTime) / value.sampleRate
        // Inside an A-B loop the deck clock keeps running past B, so wrap it back into [A, B).
        if let loop = activeLoop, elapsed >= loopPhase {
            return loop.a + (elapsed - loopPhase).truncatingRemainder(dividingBy: loop.b - loop.a)
        }
        return min(duration, max(0, base + elapsed))
    }

    /// Starts a track now. Stops whatever is playing, but leaves the engine running, so there is no engine restart gap.
    func play(_ url: URL, in selection: [URL]? = nil, from start: Double = 0) {
        do {
            let next = try AVAudioFile(forReading: url)
            guard next.length > 0, next.length <= Int64(UInt32.max) else { throw URLError(.cannotDecodeContentData) }
            if devices.active != nil { devices.disconnect() }
            let session = AVAudioSession.sharedInstance()
            try session.setCategory(.playback)
            try session.setActive(true)
            account()
            // Resuming the same song from a cold engine keeps its loop and its scrobble session.
            let resuming = url == current && start > 0
            if !resuming { loopStart = nil; loopEnd = nil }
            fadeGain = 1
            generation += 1
            cancelFade()
            decks.forEach { $0.stop() }
            playing = false
            attempted = nil
            file = next
            current = url
            if let selection { queue = selection }
            if !queue.contains(url) { queue = tracks }
            connect(live, format: next.processingFormat)
            if !engine.isRunning { try engine.start() }
            schedule(start, run: true)
            startedTrack(url, scrobble: !resuming)
        } catch { self.error = "\(url.key) — \(error.localizedDescription)" }
    }

    /// Wires a deck into the mixer using the file's format. The graph is only touched when that format changes.
    private func connect(_ index: Int, format: AVAudioFormat) {
        if let known = connected[index], known.sampleRate == format.sampleRate,
           known.channelCount == format.channelCount { return }
        engine.disconnectNodeOutput(decks[index])
        engine.connect(decks[index], to: djDecks[index].input, format: format)
        connected[index] = format
    }

    private func startedTrack(_ url: URL, scrobble: Bool = true) {
        state.counts[url.key, default: 0] += 1
        state.dates[url.key] = Date()
        save()
        if scrobble {
            let item = info(url)
            scrobbler.begin(title: item.title, artist: item.artist, album: item.album, duration: duration, at: Date())
        }
    }

    func schedule(_ seconds: Double, run: Bool) {
        guard let file else { return }
        if let loop = activeLoop {
            scheduleLoop(loop, from: seconds, run: run)
            return
        }
        cancelFade()
        generation += 1
        let token = generation
        let deck = decks[live]
        deck.stop()
        deck.volume = 1
        base = max(0, min(seconds, duration - 0.01))
        let frame = AVAudioFramePosition(base * file.processingFormat.sampleRate)
        deck.scheduleSegment(file, startingFrame: frame, frameCount: AVAudioFrameCount(file.length - frame),
                             at: nil, completionCallbackType: .dataPlayedBack) { [weak self] _ in
            Task { @MainActor in
                guard let self, self.generation == token, self.playing else { return }
                self.finish()
            }
        }
        playing = run
        if run { deck.play(); started = Date() }
        publish()
    }

    // MARK: A-B loop

    /// Plays the A-B loop without a gap. The first pass runs from `seconds` to B (or from A when `seconds` is outside
    /// the loop). Full passes are queued two deep: each finished pass queues the next, so the deck never runs dry.
    private func scheduleLoop(_ loop: ABLoop, from seconds: Double, run: Bool) {
        guard let file else { return }
        cancelFade()
        generation += 1
        let token = generation
        let deck = decks[live]
        deck.stop()
        deck.volume = 1
        let rate = file.processingFormat.sampleRate
        let start = seconds >= loop.a && seconds < loop.b - 0.05 ? seconds : loop.a
        base = start
        loopPhase = loop.b - start
        let first = AVAudioFramePosition(start * rate)
        let count = AVAudioFramePosition(loop.b * rate) - first
        if count > 0 {
            deck.scheduleSegment(file, startingFrame: first, frameCount: AVAudioFrameCount(count), at: nil,
                                 completionCallbackType: .dataPlayedBack) { [weak self] _ in
                Task { @MainActor in self?.queueLoopPass(loop, token) }
            }
        }
        queueLoopPass(loop, token)
        playing = run
        if run { deck.play(); started = Date() }
        publish()
    }

    /// Queues one full pass of the loop. Its completion queues the next pass; a newer schedule retires old passes.
    private func queueLoopPass(_ loop: ABLoop, _ token: Int) {
        guard let file, generation == token else { return }
        let rate = file.processingFormat.sampleRate
        let first = AVAudioFramePosition(loop.a * rate)
        let count = AVAudioFramePosition(loop.b * rate) - first
        guard count > 0 else { return }
        decks[live].scheduleSegment(file, startingFrame: first, frameCount: AVAudioFrameCount(count), at: nil,
                                    completionCallbackType: .dataPlayedBack) { [weak self] _ in
            Task { @MainActor in
                guard let self, self.generation == token else { return }
                self.queueLoopPass(loop, token)
            }
        }
    }

    // MARK: Crossfade

    /// Ends any fade in progress. The outgoing deck is stopped and the live deck returns to full volume.
    private func cancelFade() {
        immediateMix = nil
        fader.cancel()
        if fading {
            fading = false
            decks[1 - live].stop()
            decks[1 - live].volume = 1
            for rack in djDecks { rack.clear() }
            djActive = nil
        }
        decks[live].volume = 1
    }

    /// Use a tighter poll near DJ cues, especially the short cut transition.
    private func watchCrossfade() {
        watchdog = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                let precise = self?.nearDJCue == true
                try? await Task.sleep(nanoseconds: precise ? 15_000_000 : 100_000_000)
                guard let self else { return }
                self.scrobbleCheck()
                self.crossfadeTick()
            }
        }
    }

    /// Scrobbles once the session has played long enough. Time since the last start counts while playing.
    private func scrobbleCheck() {
        let live = playing ? (started.map { Date().timeIntervalSince($0) } ?? 0) : 0
        scrobbler.check(extra: live)
    }

    private var nearDJCue: Bool {
        djStyle != .off && playing && !fading && duration - position < 17
    }

    private func prepareDJ(_ pair: [URL]) {
        guard analyzing != pair else { return }
        analyzing = pair
        windows = nil
        djReady = nil
        analysis?.cancel()
        analysis = Task.detached(priority: .utility) { [weak self] in
            let a = DJAnalysis.read(pair[0], tail: true)
            guard !Task.isCancelled else { return }
            let b = DJAnalysis.read(pair[1], tail: false)
            guard !Task.isCancelled else { return }
            await self?.receiveDJ(pair, a, b)
        }
    }

    private func receiveDJ(_ pair: [URL], _ a: DJWindow, _ b: DJWindow) {
        if analyzing == pair { windows = (a, b) }
    }

    private var immediateMix: [URL]?

    var canMix: Bool {
        playing && !fading && devices.active == nil && activeLoop == nil && !sleepAtSongEnd &&
        file != nil && upcomingURL() != nil && upcomingURL() != current
    }

    func mixNow() {
        guard canMix, let current, let next = upcomingURL() else { return }
        immediateMix = [current, next]
        crossfadeTick()
    }

    private func crossfadeTick() {
        guard canMix, let current, let url = upcomingURL(), immediateMix != nil || url != attempted else {
            immediateMix = nil
            if djReady != nil { djReady = nil }
            return
        }
        let now = immediateMix == [current, url]
        if !now { immediateMix = nil }
        let custom = state.mixes?[current.key]?[url.key]
        var dj: DJPlan?
        if custom == nil && (djStyle != .off || now) {
            prepareDJ([current, url])
            if now && windows == nil && duration - position > 1 { return }
            let empty = DJWindow([], tail: false)
            dj = DJPlan(djStyle == .off ? .auto : djStyle, from: windows?.0 ?? empty,
                        to: windows?.1 ?? empty, seconds: crossfade > 0 ? max(2, crossfade) : 6)
        }
        let ready = windows == nil ? nil : dj?.style
        if djReady != ready { djReady = ready }
        guard custom != nil || dj != nil || crossfade > 0 else { return }
        let mix = custom ?? dj?.mix ?? SongMix(length: crossfade, fadeOut: .linear, fadeIn: .linear)
        let overlap = min(mix.length, duration / 2)
        let remaining = duration - position
        let tail = min(mix.skipOutro, duration - overlap)
        guard now || remaining <= overlap + tail, remaining > 0 else { return }
        immediateMix = nil
        if !beginCrossfade(url, mix: mix, remaining: remaining, dj: dj) { attempted = url }
    }

    /// The track that follows the current one, or nil when playback would stop or repeat the same song.
    func upcomingURL() -> URL? {
        guard repeatMode != 2, let current, let index = queue.firstIndex(of: current), !queue.isEmpty else { return nil }
        if repeatMode == 0 && index == queue.count - 1 { return nil }
        return queue[(index + 1) % queue.count]
    }

    /// Starts `url` on the idle deck and ramps the two decks' volumes over the overlap.
    private func beginCrossfade(_ url: URL, mix: SongMix, remaining: Double, dj: DJPlan?) -> Bool {
        guard let next = try? AVAudioFile(forReading: url), next.length > 0,
              next.length <= Int64(UInt32.max) else { return false }
        let hz = next.processingFormat.sampleRate
        let plan = mix.bounded(outgoing: duration, incoming: Double(next.length) / hz)
        let offset = AVAudioFramePosition(plan.skipIntro * hz)
        let overlap = min(plan.length, remaining)
        let seconds = overlap / Double(max(rate, 0.25))
        let outgoing = live
        let incoming = 1 - live
        account()
        generation += 1
        let token = generation
        live = incoming
        let deck = decks[incoming]
        deck.stop()
        connect(incoming, format: next.processingFormat)
        let style = dj?.style ?? .off
        let oldRack = djDecks[outgoing]
        let newRack = djDecks[incoming]
        if let dj, style == .echo {
            oldRack.echo.reset()
            oldRack.echo.delayTime = min(2, dj.beat / Double(max(rate, 0.25)))
            oldRack.echo.bypass = false
        }
        newRack.render(style, incoming: true, t: 0, gain: 0)
        deck.volume = 1
        deck.scheduleSegment(next, startingFrame: offset, frameCount: AVAudioFrameCount(next.length - offset),
                             at: nil, completionCallbackType: .dataPlayedBack) { [weak self] _ in
            Task { @MainActor in
                guard let self, self.generation == token, self.playing else { return }
                self.finish()
            }
        }
        deck.play()
        file = next
        current = url
        base = Double(offset) / hz
        started = Date()
        fading = true
        djActive = dj?.style
        djReady = nil
        attempted = nil
        startedTrack(url)
        fader.run(from: [0], to: [1], seconds: seconds,
                  apply: { [weak self] levels in
                      let t = levels[0]
                      oldRack.render(style, incoming: false, t: t, gain: plan.fadeOut.gain(1 - t))
                      newRack.render(style, incoming: true, t: t, gain: plan.fadeIn.gain(t))
                      if style == .echo { self?.decks[outgoing].volume = max(0, 1 - t * 1.8) }
                  },
                  done: { [weak self] in
                      self?.decks[outgoing].stop()
                      self?.decks[outgoing].volume = 1
                      oldRack.clear()
                      newRack.clear()
                      self?.fading = false
                      self?.djActive = nil
                  })
        publish()
        return true
    }

    func account() {
        if let started {
            let seconds = max(0, Date().timeIntervalSince(started))
            state.seconds += seconds
            scrobbler.accrue(seconds)
        }
        started = nil
    }

    private func finish() {
        account()
        scrobbler.check(extra: 0)
        if sleepAtSongEnd {
            // "End of song": this track was the last one to play. Stop at its start rather than moving on.
            cancelSleep()
            schedule(0, run: false)
            save()
            return
        }
        if repeatMode == 2, let current { play(current) }
        else if repeatMode == 1 || current != queue.last { skip(1) }
        else { schedule(0, run: false); save() }
    }

    func clear() {
        generation += 1
        account()
        cancelFade()
        decks.forEach { $0.stop() }
        engine.stop()
        playing = false
        current = nil
        file = nil
        base = 0
        loopStart = nil
        loopEnd = nil
        MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }

    func seek(_ seconds: Double) {
        guard file != nil else { return }
        account()
        schedule(seconds, run: playing)
        save()
    }

    func toggle() {
        if devices.active != nil {
            devices.send(devices.state?.playing == true ? "pause" : "play")
            return
        }
        guard let current else { return }
        if playing {
            account()
            cancelFade()
            decks[live].pause()
            playing = false
        } else if file == nil || !engine.isRunning {
            play(current, from: position)
            return
        } else {
            do {
                try AVAudioSession.sharedInstance().setActive(true)
                decks[live].play()
                playing = true
                started = Date()
            } catch { self.error = error.localizedDescription }
        }
        publish()
        save()
    }

    func skip(_ delta: Int) {
        if devices.active != nil { devices.send(delta > 0 ? "next" : "previous"); return }
        guard let current, let index = queue.firstIndex(of: current), !queue.isEmpty else { return }
        play(queue[(index + delta + queue.count) % queue.count])
    }

    func randomize(_ urls: [URL]) {
        let eligible = urls.filter { !state.hidden.contains($0.key) }.shuffled()
        guard let first = eligible.first else { error = "No songs available to shuffle."; return }
        shuffle = true
        play(first, in: eligible)
    }

    func enqueue(_ url: URL) {
        guard let current else { play(url); return }
        guard current != url else { return }
        queue.removeAll { $0 == url }
        let index = queue.firstIndex(of: current) ?? -1
        queue.insert(url, at: index + 1)
        save()
    }

    /// Ramps the EQ to `gains` over ~150 ms. The global headroom is ramped with it.
    func setEQ(_ gains: [Float]) {
        state.gains = gains
        let target = gains + [-max(0, gains.max() ?? 0)]
        eqRamp.run(from: eqValues(), to: target, apply: { [weak self] values in self?.applyEQ(values) })
        save()
    }

    /// Ten band gains followed by the global gain.
    private func eqValues() -> [Float] {
        eq.bands.map { $0.gain } + [eq.globalGain]
    }

    private func applyEQ(_ values: [Float]) {
        guard values.count == 11 else { return }
        for (i, band) in eq.bands.enumerated() { band.gain = values[i] }
        eq.globalGain = values[10]
    }

    func publish() {
        guard devices.active == nil, let current, file != nil else { return }
        let item = info(current)
        var values: [String:Any] = [
            MPMediaItemPropertyTitle: item.title, MPMediaItemPropertyArtist: item.artist,
            MPMediaItemPropertyAlbumTitle: item.album, MPMediaItemPropertyPlaybackDuration: duration,
            MPNowPlayingInfoPropertyElapsedPlaybackTime: position,
            MPNowPlayingInfoPropertyPlaybackRate: playing ? Double(rate) : 0.0,
            MPNowPlayingInfoPropertyDefaultPlaybackRate: 1.0,
            MPNowPlayingInfoPropertyPlaybackQueueCount: queue.count,
            MPNowPlayingInfoPropertyPlaybackQueueIndex: queue.firstIndex(of: current) ?? 0
        ]
        if let image = art(current) ?? UIImage(named: "PearCover") {
            values[MPMediaItemPropertyArtwork] = MPMediaItemArtwork(boundsSize: image.size) { _ in image }
        }
        MPNowPlayingInfoCenter.default().nowPlayingInfo = values
    }

    private func registerControls() {
        let commands = MPRemoteCommandCenter.shared()
        func bind(_ command: MPRemoteCommand, _ action: @escaping @MainActor (Player) -> Void) {
            command.isEnabled = true
            command.addTarget { [weak self] _ in
                Task { @MainActor in if let self { action(self) } }
                return .success
            }
        }
        bind(commands.playCommand) { if $0.devices.active != nil { $0.devices.send("play") } else if !$0.playing { $0.toggle() } }
        bind(commands.pauseCommand) { if $0.devices.active != nil { $0.devices.send("pause") } else if $0.playing { $0.toggle() } }
        bind(commands.togglePlayPauseCommand) { $0.toggle() }
        bind(commands.nextTrackCommand) { $0.skip(1) }
        bind(commands.previousTrackCommand) { $0.skip(-1) }
        commands.changePlaybackPositionCommand.isEnabled = true
        commands.changePlaybackPositionCommand.addTarget { [weak self] event in
            guard let seek = event as? MPChangePlaybackPositionCommandEvent else { return .commandFailed }
            let time = seek.positionTime
            Task { @MainActor in self?.seek(time) }
            return .success
        }
    }

    @objc nonisolated func interrupted(_ note: Notification) {
        guard let kind = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
              kind == AVAudioSession.InterruptionType.began.rawValue else { return }
        Task { @MainActor in if self.devices.together { self.devices.listen(false) } else if self.playing { self.toggle() } }
    }

    @objc nonisolated func routeChanged(_ note: Notification) {
        guard let reason = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt,
              reason == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue else { return }
        Task { @MainActor in if self.devices.together { self.devices.listen(false) } else if self.playing { self.toggle() } }
    }
}
