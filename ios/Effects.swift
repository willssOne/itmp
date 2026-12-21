import SwiftUI
import AVFoundation
import Accelerate
import Foundation

// MARK: - Settings keys

/// UserDefaults keys for the effects rack. They are plain typed values, so @AppStorage can read them too.
enum FXKey {
    static let reverbMix = "fx.reverbMix"
    static let room = "fx.room"
    static let delayMix = "fx.delayMix"
    static let delayFeedback = "fx.delayFeedback"
    static let delayTime = "fx.delayTime"
    static let bassGain = "fx.bassGain"
    static let trebleGain = "fx.trebleGain"
    static let vibe = "fx.vibe"
    static let crossfade = "fx.crossfade"
    static let visualizer = "fx.visualizer"
}

/// Reads a numeric setting, using the fallback when the key was never written.
func storedNumber(_ key: String, _ fallback: Double) -> Double {
    UserDefaults.standard.object(forKey: key) == nil ? fallback : UserDefaults.standard.double(forKey: key)
}

// MARK: - Ramp

/// Moves a set of values from their current state to a target over `seconds`, in ~20 ms steps on the main actor.
/// Starting a new ramp cancels the previous one, so repeated slider drags always ramp from the live value.
@MainActor
final class Ramp {
    private var task: Task<Void, Never>?

    var isRunning: Bool { task != nil }

    func run(from start: [Float], to target: [Float], seconds: Double = 0.15,
             apply: @escaping @MainActor ([Float]) -> Void, done: (@MainActor () -> Void)? = nil) {
        task?.cancel()
        let ticks = max(1, Int((seconds / 0.02).rounded()))
        let pause = UInt64(max(0, seconds) / Double(ticks) * 1_000_000_000)
        task = Task { @MainActor in
            let startTime = ProcessInfo.processInfo.systemUptime
            while true {
                try? await Task.sleep(nanoseconds: pause)
                if Task.isCancelled { return }
                let elapsed = ProcessInfo.processInfo.systemUptime - startTime
                let t = Float(min(1, elapsed / max(0.001, seconds)))
                apply(zip(start, target).map { pair in pair.0 + (pair.1 - pair.0) * t })
                if t >= 1 { break }
            }
            self.task = nil
            done?()
        }
    }

    func cancel() {
        task?.cancel()
        task = nil
    }
}

// MARK: - Spectrum analysis

/// 2048-point Hann-windowed FFT over the newest samples, folded into 24 log-spaced bands (30 Hz to 16 kHz)
/// with a fast attack and slower release. It is fed from the mixer tap on the audio thread and read with `bands()`.
final class Spectrum: @unchecked Sendable {
    static let size = 2048
    static let bandCount = 24
    private static let log2n: vDSP_Length = 11

    private let lock = NSLock()
    private let setup: FFTSetup?
    private let window: UnsafeMutablePointer<Float>
    private let input: UnsafeMutablePointer<Float>
    private let real: UnsafeMutablePointer<Float>
    private let imag: UnsafeMutablePointer<Float>
    private let power: UnsafeMutablePointer<Float>
    private var ring = [Float](repeating: 0, count: Spectrum.size)
    private var levels = [Float](repeating: 0, count: Spectrum.bandCount)

    init() {
        let n = Spectrum.size
        setup = vDSP_create_fftsetup(Spectrum.log2n, FFTRadix(kFFTRadix2))
        window = UnsafeMutablePointer<Float>.allocate(capacity: n)
        input = UnsafeMutablePointer<Float>.allocate(capacity: n)
        real = UnsafeMutablePointer<Float>.allocate(capacity: n / 2)
        imag = UnsafeMutablePointer<Float>.allocate(capacity: n / 2)
        power = UnsafeMutablePointer<Float>.allocate(capacity: n / 2)
        for i in 0..<n {
            window[i] = Float(0.5 - 0.5 * cos(2 * Double.pi * Double(i) / Double(n)))
        }
    }

    deinit {
        if let setup { vDSP_destroy_fftsetup(setup) }
        window.deallocate()
        input.deallocate()
        real.deallocate()
        imag.deallocate()
        power.deallocate()
    }

    /// Appends the newest samples to a sliding window and recomputes the bands.
    func push(_ samples: UnsafePointer<Float>, count: Int, sampleRate: Double) {
        guard let setup, sampleRate > 0, count > 0 else { return }
        let n = Spectrum.size
        let half = n / 2
        let re = real, im = imag, pw = power, win = window, buf = input
        lock.lock()
        defer { lock.unlock() }
        if count >= n {
            for i in 0..<n { ring[i] = samples[count - n + i] }
        } else {
            for i in 0..<(n - count) { ring[i] = ring[i + count] }
            for i in 0..<count { ring[n - count + i] = samples[i] }
        }
        for i in 0..<n { buf[i] = ring[i] * win[i] }
        buf.withMemoryRebound(to: DSPComplex.self, capacity: half) { packed in
            var split = DSPSplitComplex(realp: re, imagp: im)
            vDSP_ctoz(packed, 2, &split, 1, vDSP_Length(half))
            vDSP_fft_zrip(setup, &split, 1, Spectrum.log2n, FFTDirection(kFFTDirection_Forward))
            vDSP_zvmags(&split, 1, pw, 1, vDSP_Length(half))
        }
        let binHz = sampleRate / Double(n)
        let top = min(16_000, sampleRate / 2)
        let scale = 2 / Float(n)
        for b in 0..<Spectrum.bandCount {
            let lo = 30 * pow(top / 30, Double(b) / Double(Spectrum.bandCount))
            let hi = 30 * pow(top / 30, Double(b + 1) / Double(Spectrum.bandCount))
            let first = max(1, Int(lo / binHz))
            let last = min(half - 1, max(first, Int(hi / binHz)))
            var peak: Float = 0
            var k = first
            while k <= last {
                peak = max(peak, pw[k])
                k += 1
            }
            let amplitude = sqrt(peak) * scale
            // -66 dB to -6 dB maps onto 0...1.
            let target = min(1, max(0, (20 * log10(amplitude + 1e-6) + 66) / 60))
            levels[b] += (target - levels[b]) * (target > levels[b] ? 0.6 : 0.15)
        }
    }

    /// Smoothed band levels, 0...1, low to high frequency.
    func bands() -> [Float] {
        lock.lock()
        defer { lock.unlock() }
        return levels
    }
}

// MARK: - Room and vibe

/// Reverb rooms. Each one loads an AVAudioUnitReverbPreset.
enum Room: Int, CaseIterable, Identifiable {
    case smallRoom, mediumRoom, mediumHall, largeHall, plate, cathedral

    var id: Int { rawValue }

    var title: String {
        switch self {
        case .smallRoom: return "Small Room"
        case .mediumRoom: return "Medium Room"
        case .mediumHall: return "Hall"
        case .largeHall: return "Large Hall"
        case .plate: return "Plate"
        case .cathedral: return "Cathedral"
        }
    }

    var preset: AVAudioUnitReverbPreset {
        switch self {
        case .smallRoom: return AVAudioUnitReverbPreset.smallRoom
        case .mediumRoom: return AVAudioUnitReverbPreset.mediumRoom
        case .mediumHall: return AVAudioUnitReverbPreset.mediumHall
        case .largeHall: return AVAudioUnitReverbPreset.largeHall
        case .plate: return AVAudioUnitReverbPreset.plate
        case .cathedral: return AVAudioUnitReverbPreset.cathedral
        }
    }
}

/// Everything a vibe sets at once. EQ bands are in dB, wet amounts are percentages, times are seconds.
struct VibeRecipe {
    var eq: [Float]
    var room: Room
    var reverb: Double
    var delayMix: Double
    var delayFeedback: Double
    var delayTime: Double
    var bass: Double
    var treble: Double
}

/// One-click presets that set the EQ and the effects rack together.
enum Vibe: String, CaseIterable, Identifiable {
    case off, clubBass, concertHall, loFi, vocalBoost, night

    var id: String { rawValue }

    var title: String {
        switch self {
        case .off: return "Off"
        case .clubBass: return "Club Bass"
        case .concertHall: return "Concert Hall"
        case .loFi: return "Lo-Fi"
        case .vocalBoost: return "Vocal Boost"
        case .night: return "Night"
        }
    }

    var recipe: VibeRecipe {
        switch self {
        case .off:
            return VibeRecipe(eq: [Float](repeating: 0, count: 10), room: .mediumHall, reverb: 0,
                              delayMix: 0, delayFeedback: 30, delayTime: 0.35, bass: 0, treble: 0)
        case .clubBass:
            return VibeRecipe(eq: [8, 7, 5, 3, 1, 0, 0, 0, 0, 0], room: .mediumHall, reverb: 0,
                              delayMix: 0, delayFeedback: 30, delayTime: 0.35, bass: 3, treble: 0)
        case .concertHall:
            return VibeRecipe(eq: [-1, -1, 0, 0, 0, 1, 1, 1, 0, 0], room: .largeHall, reverb: 35,
                              delayMix: 0, delayFeedback: 30, delayTime: 0.35, bass: 0, treble: 1)
        case .loFi:
            return VibeRecipe(eq: [1, 2, 2, 1, 0, -1, -3, -5, -7, -8], room: .smallRoom, reverb: 0,
                              delayMix: 14, delayFeedback: 25, delayTime: 0.18, bass: 1, treble: -6)
        case .vocalBoost:
            return VibeRecipe(eq: [-3, -2, -1, 1, 3, 4, 3, 1, 0, -1], room: .smallRoom, reverb: 10,
                              delayMix: 0, delayFeedback: 30, delayTime: 0.35, bass: -1, treble: 0)
        case .night:
            return VibeRecipe(eq: [-4, -3, -1, 1, 2, 2, 0, -1, -3, -4], room: .mediumRoom, reverb: 8,
                              delayMix: 0, delayFeedback: 30, delayTime: 0.35, bass: 1, treble: -4)
        }
    }
}

// MARK: - Player effects

extension Player {
    /// One-time setup for the effects nodes. Called from init after they are attached and connected.
    func configureEffects() {
        tone.bands[0].filterType = .lowShelf
        tone.bands[0].frequency = 120
        tone.bands[0].bypass = false
        tone.bands[1].filterType = .highShelf
        tone.bands[1].frequency = 8_000
        tone.bands[1].bypass = false
        reverb.loadFactoryPreset(room.preset)
        applyEffects(immediate: true)
    }

    /// Moves reverb, echo and tone to the stored settings over ~150 ms. `immediate` skips the ramp.
    func applyEffects(immediate: Bool = false) {
        let target: [Float] = [Float(reverbMix), Float(delayMix), Float(delayFeedback),
                               Float(delayTime), Float(bassGain), Float(trebleGain)]
        if immediate {
            fxRamp.cancel()
            setEffects(target)
            return
        }
        let now: [Float] = [reverb.wetDryMix, delay.wetDryMix, delay.feedback,
                            Float(delay.delayTime), tone.bands[0].gain, tone.bands[1].gain]
        fxRamp.run(from: now, to: target, apply: { [weak self] values in self?.setEffects(values) })
    }

    /// Writes one frame of effect values: reverb mix, echo mix, feedback, time, bass dB, treble dB.
    func setEffects(_ values: [Float]) {
        guard values.count == 6 else { return }
        reverb.wetDryMix = values[0]
        delay.wetDryMix = values[1]
        delay.feedback = values[2]
        delay.delayTime = Double(values[3])
        tone.bands[0].gain = values[4]
        tone.bands[1].gain = values[5]
    }

    /// Applies a vibe: its room, reverb, echo, tone and EQ, all ramped together.
    func applyVibe(_ vibe: Vibe) {
        let recipe = vibe.recipe
        self.vibe = vibe
        room = recipe.room
        reverbMix = recipe.reverb
        delayMix = recipe.delayMix
        delayFeedback = recipe.delayFeedback
        delayTime = recipe.delayTime
        bassGain = recipe.bass
        trebleGain = recipe.treble
        setEQ(recipe.eq)
    }

    /// Turns off reverb, echo and tone. The EQ is left alone.
    func resetEffects() {
        reverbMix = 0
        delayMix = 0
        bassGain = 0
        trebleGain = 0
        vibe = .off
    }
}

// MARK: - Visualizer

enum VisualizerMode: String, CaseIterable, Identifiable {
    case bars, mirror, wave, pulse

    var id: String { rawValue }

    var title: String {
        switch self {
        case .bars: return "Bars"
        case .mirror: return "Mirror"
        case .wave: return "Wave"
        case .pulse: return "Pulse"
        }
    }
}

/// Draws one frame of the visualizer. `bands` holds 24 values from 0 to 1.
fileprivate func drawVisualizer(_ mode: VisualizerMode, bands: [Float], time: Double,
                                into ctx: inout GraphicsContext, size: CGSize) {
    let count = bands.count
    guard count > 0, size.width > 0, size.height > 0 else { return }
    let mid = size.height / 2
    let step = size.width / CGFloat(count)
    switch mode {
    case .bars:
        for i in 0..<count {
            let h = max(3, CGFloat(bands[i]) * size.height)
            let rect = CGRect(x: CGFloat(i) * step + step * 0.16, y: size.height - h, width: step * 0.68, height: h)
            ctx.fill(Path(roundedRect: rect, cornerRadius: 3), with: .color(pear))
        }
    case .mirror:
        for i in 0..<count {
            let h = max(2, CGFloat(bands[i]) * mid)
            let rect = CGRect(x: CGFloat(i) * step + step * 0.16, y: mid - h, width: step * 0.68, height: h * 2)
            ctx.fill(Path(roundedRect: rect, cornerRadius: 3), with: .color(pear))
        }
    case .wave:
        var path = Path()
        let points = 120
        for p in 0...points {
            let fraction = Double(p) / Double(points)
            let x = CGFloat(fraction) * size.width
            let position = fraction * Double(count - 1)
            let lo = Int(position)
            let hi = min(count - 1, lo + 1)
            let t = Float(position - Double(lo))
            let amplitude = CGFloat(bands[lo] + (bands[hi] - bands[lo]) * t)
            let swing = CGFloat(sin(time * 5 + Double(p) * 0.3))
            let y = mid - amplitude * swing * mid
            if p == 0 {
                path.move(to: CGPoint(x: x, y: y))
            } else {
                path.addLine(to: CGPoint(x: x, y: y))
            }
        }
        ctx.stroke(path, with: .color(pear), style: StrokeStyle(lineWidth: 3, lineCap: .round, lineJoin: .round))
    case .pulse:
        let center = CGPoint(x: size.width / 2, y: size.height / 2)
        let base = min(size.width, size.height) * 0.12
        let bass = CGFloat(bands.prefix(4).reduce(0, +)) / 4
        let core = base * (0.8 + bass * 0.6)
        ctx.fill(Path(ellipseIn: CGRect(x: center.x - core, y: center.y - core, width: core * 2, height: core * 2)),
                 with: .color(pear))
        for ring in 0..<3 {
            let level = CGFloat(bands[min(count - 1, 4 + ring * 8)])
            let radius = base * (1.4 + CGFloat(ring) * 0.8) * (1 + level * 0.4)
            let rect = CGRect(x: center.x - radius, y: center.y - radius, width: radius * 2, height: radius * 2)
            ctx.stroke(Path(ellipseIn: rect), with: .color(pear.opacity(0.85 - Double(ring) * 0.25)), lineWidth: 3)
        }
    }
}

/// Live spectrum, drawn at up to 30 fps. It reads the band levels on the main actor and pauses when playback stops.
/// The mode is saved under `FXKey.visualizer`.
struct VisualizerView: View {
    @ObservedObject var player: Player
    @AppStorage(FXKey.visualizer) private var storedMode = VisualizerMode.bars.rawValue
    @Environment(\.accessibilityReduceMotion) private var reduce

    private var mode: VisualizerMode { VisualizerMode(rawValue: storedMode) ?? .bars }

    var body: some View {
        VStack(spacing: 12) {
            TimelineView(.animation(minimumInterval: 1 / 30, paused: !player.playing || reduce)) { timeline in
                let bands = player.meter.bands()
                let time = timeline.date.timeIntervalSinceReferenceDate
                let shape = mode
                Canvas { context, size in
                    drawVisualizer(shape, bands: bands, time: time, into: &context, size: size)
                }
            }
            .frame(height: 120)
            .accessibilityHidden(true)
            Picker("Visualizer", selection: $storedMode) {
                ForEach(VisualizerMode.allCases) { Text($0.title).tag($0.rawValue) }
            }
            .pickerStyle(.segmented)
        }
    }
}

// MARK: - Sound sheet controls

fileprivate func fxPercent(_ value: Double) -> String { "\(Int(value.rounded()))%" }

fileprivate func fxDecibels(_ value: Double) -> String { String(format: "%+.0f dB", value) }

/// Same layout as the Sound sheet's own sliders: a label and value row over a full-width slider.
fileprivate func fxSlider(_ name: String, _ icon: String, _ value: String, _ binding: Binding<Double>,
                          _ range: ClosedRange<Double>, _ step: Double) -> some View {
    VStack(spacing: 8) {
        HStack {
            Label(name, systemImage: icon).font(.headline)
            Spacer()
            Text(value).monospacedDigit().foregroundStyle(.secondary)
        }
        Slider(value: binding, in: range, step: step)
            .accessibilityLabel(Text(name))
            .accessibilityValue(Text(value))
    }
    .padding(.vertical, 6)
}

/// Reverb, echo and tone controls. Place it inside the Sound sheet's List.
struct EffectsSection: View {
    @ObservedObject var player: Player

    var body: some View {
        Section("Effects") {
            fxSlider("Reverb", "building.columns", fxPercent(player.reverbMix), $player.reverbMix, 0...100, 1)
            Picker("Room", selection: $player.room) {
                ForEach(Room.allCases) { Text($0.title).tag($0) }
            }
            fxSlider("Echo Time", "timer", String(format: "%.2f s", player.delayTime), $player.delayTime, 0...2, 0.05)
            fxSlider("Echo Repeats", "arrow.triangle.2.circlepath", fxPercent(player.delayFeedback),
                     $player.delayFeedback, 0...100, 1)
            fxSlider("Echo Mix", "speaker.wave.2", fxPercent(player.delayMix), $player.delayMix, 0...100, 1)
            fxSlider("Bass", "speaker.wave.3", fxDecibels(player.bassGain), $player.bassGain, -12...12, 1)
            fxSlider("Treble", "sparkles", fxDecibels(player.trebleGain), $player.trebleGain, -12...12, 1)
            Button("Reset Effects") { player.resetEffects() }
        }
    }
}

/// Horizontal row of one-tap vibe chips. The last applied vibe is highlighted.
struct VibePicker: View {
    @ObservedObject var player: Player

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(Vibe.allCases) { vibe in
                    let selected = player.vibe == vibe
                    Button { player.applyVibe(vibe) } label: {
                        Text(vibe.title)
                            .font(.subheadline.weight(.semibold))
                            .padding(.horizontal, 14)
                            .padding(.vertical, 8)
                            .foregroundStyle(selected ? Color.white : Color.primary)
                            .background(Capsule().fill(selected ? pear : Color.secondary.opacity(0.16)))
                            .contentShape(Capsule())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(selected ? .isSelected : [])
                }
            }
            .padding(.horizontal)
        }
    }
}

/// Crossfade length slider, 0 to 12 seconds. Zero turns crossfading off.
struct CrossfadeRow: View {
    @ObservedObject var player: Player

    var body: some View {
        let value = player.crossfade == 0 ? "Off" : String(format: "%.1f s", player.crossfade)
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Label("Crossfade", systemImage: "arrow.left.arrow.right").font(.headline)
                Spacer()
                Text(value).monospacedDigit().foregroundStyle(.secondary)
            }
            Slider(value: $player.crossfade, in: 0...12, step: 0.5)
                .accessibilityLabel(Text("Crossfade"))
                .accessibilityValue(Text(value))
            Picker("DJ transitions", selection: $player.djStyle) {
                ForEach(DJStyle.allCases, id: \.self) { Text($0.rawValue).tag($0) }
            }
            if player.djStyle != .off {
                Text("Automatic listens for tempo and energy changes. DJ mode uses a six-second mix when crossfade is off. Saved mixes take priority.")
                    .font(.caption).foregroundStyle(.secondary)
                if let style = player.djReady { Label("Up next · " + style.rawValue, systemImage: "waveform") }
            }
            Button("Mix now", systemImage: "forward.end.fill") { player.mixNow() }
                .disabled(!player.canMix)
            Text("Overlaps the end of each song with the start of the next.")
                .font(.caption)
                .foregroundStyle(.secondary)
        }
        .padding(.vertical, 6)
    }
}

struct MixPair: Identifiable {
    let id = UUID()
    let from: URL
    let to: URL
}

struct MixEditor: View {
    @ObservedObject var player: Player
    let pair: MixPair
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase
    @State private var draft = SongMix()
    @State private var preview: Task<Void, Never>?
    @State private var message: String?
    @State private var outgoing = 0.0
    @State private var incoming = 0.0

    private var saved: SongMix? { player.state.mixes?[pair.from.key]?[pair.to.key] }

    var body: some View {
        NavigationStack {
            Form {
                Section("From") {
                    song(pair.from)
                    control("Skip outro", $draft.skipOutro, 0...max(0.5, outgoing - draft.length))
                    curve("Fade out", $draft.fadeOut)
                }
                Section("Into") {
                    song(pair.to)
                    control("Skip intro", $draft.skipIntro, 0...max(0.5, incoming - draft.length))
                    curve("Fade in", $draft.fadeIn)
                }
                Section {
                    control("Overlap", $draft.length, 0.5...max(1, min(30, outgoing / 2, incoming / 2)))
                    Button(preview == nil ? "Preview mix" : "Stop preview",
                           systemImage: preview == nil ? "play.fill" : "stop.fill") {
                        if preview != nil { stop() } else { audition() }
                    }.disabled(outgoing < 2 || incoming < 2 || player.devices.active != nil)
                    if let message { Text(message).foregroundStyle(.secondary) }
                } footer: {
                    Text("Preview pauses playback and uses normal speed. Saved mixes override crossfade for this song order, even when crossfade is off.")
                }
                if saved != nil {
                    Button("Remove mix", role: .destructive) { store(nil) }
                }
            }
            .navigationTitle("Mix editor")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") { store(draft) }.disabled(outgoing < 2 || incoming < 2)
                }
            }
        }
        .onAppear {
            outgoing = (try? AVAudioPlayer(contentsOf: pair.from).duration) ?? 0
            incoming = (try? AVAudioPlayer(contentsOf: pair.to).duration) ?? 0
            guard outgoing >= 2, incoming >= 2 else {
                message = "Both songs must be readable and at least two seconds long."
                return
            }
            draft = (saved ?? SongMix()).bounded(outgoing: outgoing, incoming: incoming)
        }
        .onChange(of: draft) { _, value in
            stop()
            draft = value.bounded(outgoing: outgoing, incoming: incoming)
        }
        .onChange(of: player.playing) { _, playing in if playing { stop() } }
        .onChange(of: phase) { _, value in if value != .active { stop() } }
        .onDisappear { stop() }
    }

    private func song(_ url: URL) -> some View {
        HStack {
            Cover(player: player, url: url, size: 44)
            VStack(alignment: .leading) {
                Text(player.info(url).title).font(.headline)
                Text(player.info(url).artist).foregroundStyle(.secondary)
            }
        }
    }

    private func curve(_ label: String, _ value: Binding<SongMix.Curve>) -> some View {
        Picker(label, selection: value) {
            ForEach(SongMix.Curve.allCases, id: \.self) { Text($0.rawValue).tag($0) }
        }
    }

    private func control(_ label: String, _ value: Binding<Double>, _ range: ClosedRange<Double>) -> some View {
        VStack {
            LabeledContent(label, value: String(format: "%.1f s", value.wrappedValue))
            Slider(value: value, in: range, step: 0.5).accessibilityLabel(label)
        }
    }

    private func store(_ mix: SongMix?) {
        player.state.setMix(mix, from: pair.from.key, to: pair.to.key)
        player.save()
        dismiss()
    }

    private func stop() {
        preview?.cancel()
        preview = nil
    }

    private func audition() {
        message = nil
        if player.playing { player.toggle() }
        preview = Task { @MainActor in
            defer { if !Task.isCancelled { preview = nil } }
            do {
                let a = try AVAudioPlayer(contentsOf: pair.from)
                let b = try AVAudioPlayer(contentsOf: pair.to)
                defer { a.stop(); b.stop() }
                try AVAudioSession.sharedInstance().setActive(true)
                a.currentTime = max(0, outgoing - draft.skipOutro - draft.length)
                b.currentTime = draft.skipIntro
                a.volume = player.volume
                b.volume = 0
                a.prepareToPlay()
                b.prepareToPlay()
                let start = a.deviceCurrentTime + 0.1
                guard a.play(atTime: start), b.play(atTime: start) else { throw URLError(.cannotDecodeContentData) }
                while true {
                    let t = Float((a.deviceCurrentTime - start) / draft.length)
                    a.volume = player.volume * draft.fadeOut.gain(1 - t)
                    b.volume = player.volume * draft.fadeIn.gain(t)
                    if t >= 1 { break }
                    try await Task.sleep(for: .milliseconds(20))
                }
            } catch is CancellationError {
            } catch { message = error.localizedDescription }
        }
    }
}
