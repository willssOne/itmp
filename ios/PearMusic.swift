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
    func bass() -> CGFloat {
        lock.lock()
        defer { lock.unlock() }
        return bassLevel
    }
    func sample(_ buffer: AVAudioPCMBuffer) {
        guard let data = buffer.floatChannelData?[0] else { return }
        let count = Int(buffer.frameLength)
        guard count >= 32 else { return }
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
    @Published var volume: Float = 1 { didSet { node.volume = volume } }
    let folder = URL.documentsDirectory.appending(path: "Music")
    let devices = Devices()
    let meter = Meter()
    let frequencies: [Float] = [31,62,125,250,500,1000,2000,4000,8000,16000]
    private let engine = AVAudioEngine()
    private let node = AVAudioPlayerNode()
    private let eq = AVAudioUnitEQ(numberOfBands: 10)
    private let pitch = AVAudioUnitTimePitch()
    private var file: AVAudioFile?
    private var base = 0.0
    private var generation = 0
    private var started: Date?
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
        engine.attach(node)
        engine.attach(eq)
        engine.attach(pitch)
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
        guard let time = node.lastRenderTime, let value = node.playerTime(forNodeTime: time),
              value.sampleRate > 0 else { return base }
        return min(duration, max(0, base + Double(value.sampleTime) / value.sampleRate))
    }

    func play(_ url: URL, in selection: [URL]? = nil, from start: Double = 0) {
        do {
            let next = try AVAudioFile(forReading: url)
            guard next.length > 0, next.length <= Int64(UInt32.max) else { throw URLError(.cannotDecodeContentData) }
            if devices.active != nil { devices.disconnect() }
            let session = AVAudioSession.sharedInstance()
            try session.setCategory(.playback)
            try session.setActive(true)
            account()
            generation += 1
            node.stop()
            engine.stop()
            playing = false
            file = next
            current = url
            if let selection { queue = selection }
            if !queue.contains(url) { queue = tracks }
            let format = next.processingFormat
            engine.connect(node, to: eq, format: format)
            engine.connect(eq, to: pitch, format: format)
            engine.connect(pitch, to: engine.mainMixerNode, format: format)
            try engine.start()
            schedule(start, run: true)
            state.counts[url.key, default: 0] += 1
            state.dates[url.key] = Date()
            save()
        } catch { self.error = "\(url.key) — \(error.localizedDescription)" }
    }

    private func schedule(_ seconds: Double, run: Bool) {
        guard let file else { return }
        generation += 1
        let token = generation
        node.stop()
        base = max(0, min(seconds, duration - 0.01))
        let frame = AVAudioFramePosition(base * file.processingFormat.sampleRate)
        node.scheduleSegment(file, startingFrame: frame, frameCount: AVAudioFrameCount(file.length - frame),
                             at: nil, completionCallbackType: .dataPlayedBack) { [weak self] _ in
            Task { @MainActor in
                guard let self, self.generation == token, self.playing else { return }
                self.finish()
            }
        }
        playing = run
        if run { node.play(); started = Date() }
        publish()
    }

    private func account() {
        if let started { state.seconds += max(0, Date().timeIntervalSince(started)) }
        started = nil
    }

    private func finish() {
        account()
        if repeatMode == 2, let current { play(current) }
        else if repeatMode == 1 || current != queue.last { skip(1) }
        else { schedule(0, run: false); save() }
    }

    func clear() {
        generation += 1
        account()
        node.stop()
        engine.stop()
        playing = false
        current = nil
        file = nil
        base = 0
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
            node.pause()
            playing = false
        } else if file == nil || !engine.isRunning {
            play(current, from: position)
            return
        } else {
            do {
                try AVAudioSession.sharedInstance().setActive(true)
                node.play()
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

    func setEQ(_ gains: [Float]) {
        state.gains = gains
        for (i, band) in eq.bands.enumerated() { band.gain = gains[i] }
        eq.globalGain = -max(0, gains.max() ?? 0)
        save()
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
