import SwiftUI
import CryptoKit
import Security
import VisionKit
import AVFoundation
import MediaPlayer

struct PairCode: Codable, Identifiable {
    let name: String
    let host: String
    let port: Int
    let pin: String
    let token: String
    var id: String { pin }

    static func parse(_ text: String) -> Self? {
        guard let code = try? JSONDecoder().decode(Self.self, from: Data(text.utf8)),
              (1...65535).contains(code.port), code.name.count < 128,
              [code.token, code.pin].allSatisfy({ $0.count == 64 && $0.allSatisfy(\.isHexDigit) }) else { return nil }
        let bytes = code.host.components(separatedBy: ".").compactMap { UInt8($0) }
        guard bytes.count == 4, bytes.map({ String($0) }).joined(separator: ".") == code.host,
              bytes[0] == 10 || (bytes[0] == 192 && bytes[1] == 168) ||
                (bytes[0] == 172 && (16...31).contains(bytes[1])) else { return nil }
        return code
    }
}

struct PCState: Decodable {
    let id: String
    let title: String
    let artist: String
    let playing: Bool
    let seconds: Double
    let duration: Double
    let volume: Int
    let rate: Double
    let delay: Double
}

private final class TrustPin: NSObject, URLSessionTaskDelegate, @unchecked Sendable {
    let pin: String
    init(_ pin: String) { self.pin = pin }

    func urlSession(_ session: URLSession, didReceive challenge: URLAuthenticationChallenge,
                    completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        guard challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust,
              let trust = challenge.protectionSpace.serverTrust,
              let certs = SecTrustCopyCertificateChain(trust) as? [SecCertificate], let leaf = certs.first,
              SHA256.hash(data: SecCertificateCopyData(leaf) as Data).map({ String(format: "%02x", $0) }).joined() == pin
        else { completionHandler(.cancelAuthenticationChallenge, nil); return }
        completionHandler(.useCredential, URLCredential(trust: trust))
    }

    func urlSession(_ session: URLSession, task: URLSessionTask,
                    willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
                    completionHandler: @escaping (URLRequest?) -> Void) { completionHandler(nil) }
}

@MainActor
final class Devices: ObservableObject {
    @Published var computers = [PairCode]()
    @Published var active: PairCode?
    @Published var state: PCState?
    @Published var together = false
    @Published var status = ""
    @Published var buffering = false
    @Published var correction = 0.0 { didSet { adjust = true } }
    private var adjust = false
    @Published var presenting = false
    @Published var busy = false
    private var session: URLSession?
    private var loop: Task<Void, Never>?
    private var fetch: Task<Void, Never>?
    private var speaker: AVAudioPlayer?
    private var loadedID: String?
    private var pendingID: String?
    private var retry = Date.distantPast
    private var serial = 0

    func select(_ pc: PairCode, player: Player) {
        disconnect()
        if player.playing { player.toggle() }
        MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
        if !computers.contains(where: { $0.pin == pc.pin }) { computers.append(pc) }
        active = pc
        MPRemoteCommandCenter.shared().changePlaybackPositionCommand.isEnabled = false
        let config = URLSessionConfiguration.ephemeral
        config.urlCache = nil
        config.httpShouldSetCookies = false
        session = URLSession(configuration: config, delegate: TrustPin(pc.pin), delegateQueue: nil)
        status = "Connecting…"
        let version = serial
        loop = Task { [weak self] in
            while !Task.isCancelled {
                await self?.refresh(version)
                try? await Task.sleep(for: .milliseconds(500))
            }
        }
    }

    func disconnect() {
        serial += 1
        loop?.cancel()
        session?.invalidateAndCancel()
        session = nil
        stopSpeaker()
        active = nil
        MPRemoteCommandCenter.shared().changePlaybackPositionCommand.isEnabled = true
        state = nil
        together = false
        busy = false
        status = ""
    }

    func listen(_ on: Bool) {
        together = on
        retry = .distantPast
        if !on { stopSpeaker() }
    }

    private func stopSpeaker() {
        fetch?.cancel()
        pendingID = nil
        loadedID = nil
        speaker?.stop()
        speaker = nil
        buffering = false
        MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
    }

    private func request(_ path: String, post: Bool = false) async throws -> Data {
        guard let pc = active, let session,
              let url = URL(string: "https://\(pc.host):\(pc.port)/\(path)") else { throw URLError(.badURL) }
        var req = URLRequest(url: url, timeoutInterval: path.hasPrefix("audio/") ? 105 : 5)
        req.setValue("Bearer " + pc.token, forHTTPHeaderField: "Authorization")
        req.httpMethod = post ? "POST" : "GET"
        let (data, response) = try await session.data(for: req)
        guard (response as? HTTPURLResponse)?.statusCode == 200 else { throw URLError(.badServerResponse) }
        return data
    }

    func send(_ command: String) {
        guard !busy, active != nil else { return }
        busy = true
        let version = serial
        Task {
            do { _ = try await request(command, post: true) }
            catch { if version == serial { status = "Control failed. Check your PC." } }
            if version == serial { busy = false }
        }
    }

    private func refresh(_ version: Int) async {
        let start = ProcessInfo.processInfo.systemUptime
        do {
            let data = try await request("state")
            guard version == serial, !Task.isCancelled else { return }
            let pc = try JSONDecoder().decode(PCState.self, from: data)
            let elapsed = ProcessInfo.processInfo.systemUptime - start
            state = pc
            if !together { status = "Remote control"; return }
            if pc.id.isEmpty {
                stopSpeaker()
                status = "Choose a song on your PC"
                return
            }
            if loadedID != pc.id || speaker == nil {
                if pendingID != pc.id, Date() >= retry {
                    stopSpeaker()
                    if pc.playing { prepare(pc.id, version) }
                    else { status = "Paused" }
                }
                return
            }
            guard let audio = speaker else { return }
            let latency = min(0.5, max(0, elapsed - pc.delay) / 2)
            let target = max(0, pc.seconds + (pc.playing ? (latency + correction) * pc.rate : 0))
            audio.rate = Float(min(2, max(0.5, pc.rate)))
            if !pc.playing {
                audio.pause()
                status = "Paused"
            } else if target < audio.duration - 0.05 {
                if adjust || !audio.isPlaying || abs(audio.currentTime - target) > 0.16 {
                    audio.currentTime = target
                    adjust = false
                }
                if !audio.isPlaying {
                    try AVAudioSession.sharedInstance().setActive(true)
                    guard audio.play() else { throw URLError(.cannotDecodeContentData) }
                }
                status = "Listening together"
            }
            MPNowPlayingInfoCenter.default().nowPlayingInfo = [
                MPMediaItemPropertyTitle: pc.title, MPMediaItemPropertyArtist: pc.artist,
                MPMediaItemPropertyPlaybackDuration: pc.duration,
                MPNowPlayingInfoPropertyElapsedPlaybackTime: target,
                MPNowPlayingInfoPropertyPlaybackRate: pc.playing ? pc.rate : 0
            ]
        } catch {
            guard version == serial, !Task.isCancelled else { return }
            speaker?.pause()
            state = nil
            status = "PC unavailable. Reconnecting…"
        }
    }

    private func prepare(_ id: String, _ version: Int) {
        pendingID = id
        buffering = true
        status = "Preparing audio…"
        fetch = Task {
            defer {
                if serial == version && pendingID == id { buffering = false; pendingID = nil }
            }
            do {
                let data = try await request("audio/" + id)
                guard !Task.isCancelled, serial == version, together, state?.id == id else { return }
                let audio = try AVAudioPlayer(data: data, fileTypeHint: AVFileType.m4a.rawValue)
                try AVAudioSession.sharedInstance().setCategory(.playback)
                audio.enableRate = true
                guard audio.prepareToPlay() else { throw URLError(.cannotDecodeContentData) }
                speaker = audio
                loadedID = id
            } catch {
                guard !Task.isCancelled, serial == version else { return }
                retry = Date().addingTimeInterval(8)
                status = "Audio unavailable. Retrying…"
            }
        }
    }
}

struct DevicesView: View {
    @ObservedObject var devices: Devices
    let player: Player
    @State private var scan = false
    @State private var problem = ""
    @State private var seek: Double?
    @State private var volume: Double?
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        NavigationStack {
            List {
                Section("Playback") {
                    Button {
                        devices.disconnect()
                        player.publish()
                    } label: {
                        Label("This iPhone", systemImage: devices.active == nil ? "checkmark.circle.fill" : "iphone")
                    }
                    ForEach(devices.computers) { pc in
                        Button {
                            devices.select(pc, player: player)
                        } label: {
                            Label(pc.name, systemImage: devices.active?.pin == pc.pin ? "checkmark.circle.fill" : "desktopcomputer")
                        }.swipeActions {
                            Button("Forget", role: .destructive) {
                                if pc.pin == devices.active?.pin { devices.disconnect() }
                                devices.computers.removeAll { $0.pin == pc.pin }
                            }
                        }
                    }
                }
                if devices.active != nil {
                    Section {
                        RemoteBar(devices: devices)
                            .padding(.horizontal, 14).padding(.vertical, 12).pearGlass(Capsule())
                        if let pc = devices.state {
                            if pc.duration > 0 {
                                Slider(value: Binding(get: { seek ?? min(pc.duration, pc.seconds) }, set: { seek = $0 }),
                                       in: 0...pc.duration) { editing in
                                    if !editing, let value = seek {
                                        devices.send("seek/\(Int(value * 1000))")
                                        seek = nil
                                    }
                                }.accessibilityLabel("PC position")
                            }
                            HStack {
                                Image(systemName: "speaker.wave.2")
                                Slider(value: Binding(get: { volume ?? Double(pc.volume) }, set: { volume = $0 }),
                                       in: 0...100, step: 1) { editing in
                                    if !editing, let value = volume {
                                        devices.send("volume/\(Int(value))")
                                        volume = nil
                                    }
                                }.accessibilityLabel("PC volume")
                                Text("\(Int(volume ?? Double(pc.volume)))%").monospacedDigit()
                            }
                        }
                        Toggle("Listen together", isOn: Binding(get: { devices.together }, set: devices.listen))
                        if devices.together {
                            VStack {
                                Text("Phone timing: \(Int((devices.correction * 1000).rounded())) ms").font(.caption)
                                Slider(value: $devices.correction, in: -1...1, step: 0.025)
                                    .accessibilityLabel("Phone timing")
                            }
                        }
                        Text(devices.status).font(.footnote).foregroundStyle(.secondary)
                    } footer: {
                        Text("The PC leads playback. New songs take a moment to load. Keep Pear Music open for the best sync.")
                    }
                }
                Section {
                    Button("Pair PC", systemImage: "qrcode.viewfinder") {
                        Task {
                            guard await AVCaptureDevice.requestAccess(for: .video),
                                  DataScannerViewController.isSupported, DataScannerViewController.isAvailable else {
                                problem = "Enable camera access in Settings and try again."
                                return
                            }
                            scan = true
                        }
                    }
                    .glassButtons().controlSize(.large).frame(maxWidth: .infinity)
                    if !problem.isEmpty { Text(problem).foregroundStyle(.secondary) }
                } footer: {
                    Text("Open Pear Music Connect on Linux and scan its QR code on the same local network. Pairing lasts for this session.")
                }
            }.navigationTitle("Devices").toolbar { Button("Done") { dismiss() } }
                .sheet(isPresented: $scan) {
                    Scanner { text in
                        scan = false
                        guard let pc = PairCode.parse(text) else { problem = "Invalid Pear Music code."; return }
                        problem = ""
                        devices.select(pc, player: player)
                    }.ignoresSafeArea()
                }
        }
    }
}

struct RemoteBar: View {
    @ObservedObject var devices: Devices
    var body: some View {
        HStack(spacing: 18) {
            Button { devices.presenting = true } label: {
                VStack(alignment: .leading) {
                    Text(devices.state?.title.nonempty ?? devices.active?.name ?? "PC").font(.headline)
                    Text(devices.state?.artist.nonempty ?? devices.status).font(.caption).foregroundStyle(.secondary)
                }.lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
            }
            Button("Previous", systemImage: "backward.fill") { devices.send("previous") }
            Button("Play or pause", systemImage: devices.state?.playing == true ? "pause.fill" : "play.fill") {
                devices.send(devices.state?.playing == true ? "pause" : "play")
            }
            Button("Next", systemImage: "forward.fill") { devices.send("next") }
        }.buttonStyle(.borderless).labelStyle(.iconOnly).disabled(devices.busy)
    }
}

private extension String { var nonempty: String? { isEmpty ? nil : self } }

private struct Scanner: UIViewControllerRepresentable {
    let result: (String) -> Void
    class Coordinator: NSObject, DataScannerViewControllerDelegate {
        let result: (String) -> Void
        var done = false
        init(_ result: @escaping (String) -> Void) { self.result = result }
        func dataScanner(_ scanner: DataScannerViewController, didAdd items: [RecognizedItem], allItems: [RecognizedItem]) {
            for item in items {
                if case .barcode(let barcode) = item, let text = barcode.payloadStringValue, !done {
                    done = true
                    scanner.stopScanning()
                    result(text)
                }
            }
        }
    }
    func makeCoordinator() -> Coordinator { Coordinator(result) }
    func makeUIViewController(context: Context) -> DataScannerViewController {
        let scanner = DataScannerViewController(recognizedDataTypes: [.barcode(symbologies: [.qr])],
                                               isHighlightingEnabled: true)
        scanner.delegate = context.coordinator
        return scanner
    }
    func updateUIViewController(_ scanner: DataScannerViewController, context: Context) {
        if !scanner.isScanning { try? scanner.startScanning() }
    }
}

struct DevicePresenter: View {
    let player: Player
    @ObservedObject var devices: Devices
    var body: some View {
        Color.clear.sheet(isPresented: $devices.presenting) {
            DevicesView(devices: devices, player: player)
                .presentationDetents([.fraction(0.72), .large])
                .presentationDragIndicator(.visible)
        }
    }
}
