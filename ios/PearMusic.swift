import SwiftUI
import AVFoundation
import UniformTypeIdentifiers

@main
struct PearMusic: App {
    var body: some Scene {
        WindowGroup { Library() }
    }
}

@MainActor
final class Player: NSObject, ObservableObject, AVAudioPlayerDelegate {
    @Published var tracks: [URL] = []
    @Published var current: URL?
    @Published var error: String?
    @Published var importing = false
    private var audio: AVAudioPlayer?
    private let folder = URL.documentsDirectory.appending(path: "Music")

    override init() {
        super.init()
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            reload()
        } catch { self.error = error.localizedDescription }
    }

    private func reload() {
        do {
            tracks = try FileManager.default.contentsOfDirectory(
                at: folder, includingPropertiesForKeys: nil, options: .skipsHiddenFiles
            ).sorted { $0.lastPathComponent.localizedStandardCompare($1.lastPathComponent) == .orderedAscending }
        } catch { self.error = error.localizedDescription }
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
                    let target = destination.appendingPathComponent(url.lastPathComponent)
                    try FileManager.default.copyItem(at: url, to: target)
                } catch { failures.append("\(url.lastPathComponent) — \(error.localizedDescription)") }
            }
            return failures
        }.value
        reload()
        importing = false
        if !failures.isEmpty { error = failures.joined(separator: "\n") }
    }

    func play(_ url: URL) {
        do {
            let next = try AVAudioPlayer(contentsOf: url)
            next.delegate = self
            let session = AVAudioSession.sharedInstance()
            try session.setCategory(.playback)
            try session.setActive(true)
            guard next.play() else { error = "Cannot play \(url.lastPathComponent)"; return }
            audio?.stop()
            audio = next
            current = url
        } catch { self.error = "\(url.lastPathComponent) — \(error.localizedDescription)" }
    }

    func remove(_ offsets: IndexSet) {
        for index in offsets {
            let url = tracks[index]
            do {
                try FileManager.default.removeItem(at: url)
                if current == url {
                    audio?.stop()
                    audio = nil
                    current = nil
                    try AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
                }
            } catch { self.error = error.localizedDescription }
        }
        reload()
    }

    var playing: Bool { audio?.isPlaying == true }
    var duration: Double { audio?.duration ?? 0 }
    var position: Double { audio?.currentTime ?? 0 }

    func seek(_ seconds: Double) { audio?.currentTime = seconds }

    func toggle() {
        if playing { audio?.pause() }
        else if audio?.play() != true, let current { play(current) }
    }

    func skip(_ delta: Int) {
        guard let current, let index = tracks.firstIndex(of: current) else { return }
        play(tracks[(index + delta + tracks.count) % tracks.count])
    }

    nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully flag: Bool) {
        let id = ObjectIdentifier(player)
        Task { @MainActor in
            guard let audio = self.audio, ObjectIdentifier(audio) == id else { return }
            audio.currentTime = 0
            if !flag { self.error = "Playback interrupted." }
            else if self.current != self.tracks.last { self.skip(1) }
            else { try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation) }
        }
    }
}

struct Library: View {
    @StateObject private var player = Player()
    @State private var picker = false

    var body: some View {
        NavigationStack {
            List {
                ForEach(player.tracks, id: \.self) { url in
                    Button { player.play(url) } label: {
                        Label(url.deletingPathExtension().lastPathComponent,
                              systemImage: player.current == url ? "waveform" : "music.note")
                            .foregroundStyle(player.current == url ? Color.green : Color.primary)
                    }
                }.onDelete(perform: player.remove)
            }
            .overlay {
                if player.importing { ProgressView("Importing…") }
                else if player.tracks.isEmpty {
                    ContentUnavailableView("Your library is empty", systemImage: "music.note.list",
                                           description: Text("Tap + to import audio from Files."))
                }
            }
            .navigationTitle("Pear Music")
            .toolbar {
                Button("Import audio", systemImage: "plus") { picker = true }
                    .disabled(player.importing)
            }
            .safeAreaInset(edge: .bottom) {
                if let url = player.current {
                    TimelineView(.periodic(from: .now, by: 0.4)) { _ in
                        VStack {
                            Text(url.deletingPathExtension().lastPathComponent).bold().lineLimit(1)
                            Slider(value: Binding(get: { player.position }, set: player.seek),
                                   in: 0...max(0.01, player.duration))
                                .accessibilityLabel("Playback position")
                            HStack {
                                Text(time(player.position))
                                Spacer()
                                Button("Previous", systemImage: "backward.fill") { player.skip(-1) }
                                Button(player.playing ? "Pause" : "Play",
                                       systemImage: player.playing ? "pause.fill" : "play.fill") {
                                    player.toggle()
                                }.padding(.horizontal)
                                Button("Next", systemImage: "forward.fill") { player.skip(1) }
                                Spacer()
                                Text(time(player.duration))
                            }.monospacedDigit().labelStyle(.iconOnly).buttonStyle(.borderless)
                        }.padding().background(.regularMaterial)
                    }
                }
            }
            .fileImporter(isPresented: $picker, allowedContentTypes: [.audio],
                          allowsMultipleSelection: true) { result in
                do {
                    let urls = try result.get()
                    Task { await player.add(urls) }
                } catch { player.error = error.localizedDescription }
            }
            .alert("Pear Music", isPresented: Binding(get: { player.error != nil },
                                                      set: { if !$0 { player.error = nil } })) {
                Button("OK") { player.error = nil }
            } message: { Text(player.error ?? "") }
        }.tint(.green)
    }

    private func time(_ seconds: Double) -> String {
        String(format: "%d:%02d", Int(seconds) / 60, Int(seconds) % 60)
    }
}
