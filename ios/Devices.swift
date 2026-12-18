import SwiftUI
import UIKit
import Network
import CryptoKit
import Security
import AVFoundation
import CoreMedia
import MediaPlayer

// Pear Music Connect (protocol v2): the PC is the server. Pairing happens once per PC; every later
// request is signed with the stored key. Discovery is Bonjour (_pear-music._tcp) plus the last known
// address and a manual address field.

/// A PC this phone is paired with. One Keychain item per PC (JSON).
struct PairedPC: Codable, Identifiable, Equatable {
    let pcID: String
    var name: String
    let key: String
    var host: String
    var port: Int
    var id: String { pcID }
}

/// GET /state
struct PCState: Decodable {
    let title: String
    let artist: String
    let album: String
    let file: String
    let duration: Double
    let position: Double
    let playing: Bool
    let volume: Int
    let version: UInt64
    let cover: Bool
}

/// One song from GET /library.
struct PCSong: Decodable, Identifiable, Hashable {
    let file: String
    let title: String
    let artist: String
    let album: String
    let duration: Double
    let liked: Bool
    var id: String { file }

    private enum Keys: String, CodingKey { case file, title, artist, album, duration, liked }
    init(from decoder: Decoder) throws {
        let box = try decoder.container(keyedBy: Keys.self)
        file = try box.decode(String.self, forKey: .file)
        title = try box.decodeIfPresent(String.self, forKey: .title) ?? file
        artist = try box.decodeIfPresent(String.self, forKey: .artist) ?? ""
        album = try box.decodeIfPresent(String.self, forKey: .album) ?? ""
        duration = try box.decodeIfPresent(Double.self, forKey: .duration) ?? 0
        liked = try box.decodeIfPresent(Bool.self, forKey: .liked) ?? false
    }
}

struct PCPlaylist: Decodable, Identifiable {
    let name: String
    let files: [String]
    var id: String { name }
}

/// GET /library
struct PCLibrary: Decodable {
    let songs: [PCSong]
    let playlists: [PCPlaylist]

    private enum Keys: String, CodingKey { case songs, playlists }
    init(from decoder: Decoder) throws {
        let box = try decoder.container(keyedBy: Keys.self)
        songs = try box.decodeIfPresent([PCSong].self, forKey: .songs) ?? []
        playlists = try box.decodeIfPresent([PCPlaylist].self, forKey: .playlists) ?? []
    }
}

/// Where a pairing request goes.
struct PairTarget: Identifiable {
    let pcID: String?
    let name: String
    let host: String
    let port: Int
    var id: String { "\(host):\(port)" }
}

struct HostPort: Equatable {
    let host: String
    let port: Int
}

/// A PC found by Bonjour. `address` is filled in once the endpoint resolves.
struct Nearby: Identifiable, Equatable {
    let endpoint: NWEndpoint
    let name: String
    let pcID: String?
    var address: HostPort?
    var id: NWEndpoint { endpoint }
}

enum LinkError: LocalizedError {
    case unauthorized
    case failed(String)
    case badAddress

    var errorDescription: String? {
        switch self {
        case .unauthorized: return "This PC removed your iPhone — pair again"
        case .failed(let message): return message
        case .badAddress: return "That address doesn't look right."
        }
    }
}

/// Keychain access. PCs live under `pcs` (one item each, account = pc id); the device id under `device`.
private enum Vault {
    static let pcs = "org.pearmusic.localplayer.connect.pc"
    static let device = "org.pearmusic.localplayer.connect.device"

    static func load(_ service: String) -> [Data] {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitAll
        ]
        var result: AnyObject?
        guard SecItemCopyMatching(query as CFDictionary, &result) == errSecSuccess else { return [] }
        return result as? [Data] ?? []
    }

    static func save(_ service: String, _ account: String, _ data: Data) {
        let item: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account
        ]
        let status = SecItemUpdate(item as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        if status == errSecItemNotFound {
            var add = item
            add[kSecValueData as String] = data
            add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            SecItemAdd(add as CFDictionary, nil)
        }
    }

    static func delete(_ service: String, _ account: String) {
        let item: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account
        ]
        SecItemDelete(item as CFDictionary)
    }
}

/// Resolves a Bonjour endpoint to host:port by opening a connection and reading its path. IPv4 is
/// preferred so the URL needs no interface scope. Returns nil after 5 s.
private func resolveAddress(_ endpoint: NWEndpoint) async -> HostPort? {
    await withCheckedContinuation { (continuation: CheckedContinuation<HostPort?, Never>) in
        let latch = Latch()
        let parameters = NWParameters.tcp
        if let ip = parameters.defaultProtocolStack.internetProtocol as? NWProtocolIP.Options {
            ip.version = .v4
        }
        let connection = NWConnection(to: endpoint, using: parameters)
        let finish: @Sendable (HostPort?) -> Void = { value in
            guard latch.claim() else { return }
            connection.stateUpdateHandler = nil
            connection.cancel()
            continuation.resume(returning: value)
        }
        connection.stateUpdateHandler = { state in
            switch state {
            case .ready:
                var address: HostPort?
                if case .hostPort(let host, let port)? = connection.currentPath?.remoteEndpoint {
                    address = HostPort(host: hostText(host), port: Int(port.rawValue))
                }
                finish(address)
            case .failed, .cancelled:
                finish(nil)
            default:
                break
            }
        }
        connection.start(queue: .global())
        DispatchQueue.global().asyncAfter(deadline: .now() + 5) { finish(nil) }
    }
}

private func hostText(_ host: NWEndpoint.Host) -> String {
    switch host {
    case .ipv4(let address): return "\(address)"
    case .ipv6(let address): return "\(address)"
    case .name(let name, _): return name
    @unknown default: return ""
    }
}

/// Lets exactly one caller win a race (used to resume a continuation once).
private final class Latch: @unchecked Sendable {
    private let lock = NSLock()
    private var open = true

    func claim() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        guard open else { return false }
        open = false
        return true
    }
}

/// Maps a song's Content-Type to the extension the phone imports with. Transcoded files arrive as M4A.
private func songExtension(_ mime: String, fallback: String) -> String {
    let type = mime.lowercased()
    if type.contains("mp4") || type.contains("m4a") || type.contains("aac") { return "m4a" }
    if type.contains("mpeg") || type.contains("mp3") { return "mp3" }
    if type.contains("flac") { return "flac" }
    if type.contains("wav") { return "wav" }
    if type.contains("aif") { return "aiff" }
    return Player.formats.contains(fallback) ? fallback : "m4a"
}

/// Downloads one signed GET to a file in `folder`, reporting progress. Named `base` plus the extension
/// from the response. Each transfer owns its session, which is invalidated after the task finishes.
private final class Transfer: NSObject, URLSessionDownloadDelegate, @unchecked Sendable {
    private let folder: URL
    private let base: String
    private let fallback: String
    private let onProgress: @Sendable (Double) -> Void
    private var onFinish: (@Sendable (Result<URL, Error>) -> Void)?
    private var reported = 0.0

    init(folder: URL, base: String, fallback: String,
         onProgress: @escaping @Sendable (Double) -> Void,
         onFinish: @escaping @Sendable (Result<URL, Error>) -> Void) {
        self.folder = folder
        self.base = base
        self.fallback = fallback
        self.onProgress = onProgress
        self.onFinish = onFinish
        super.init()
    }

    func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask,
                    didWriteData bytesWritten: Int64, totalBytesWritten: Int64, totalBytesExpectedToWrite: Int64) {
        guard totalBytesExpectedToWrite > 0 else { return }
        let fraction = Double(totalBytesWritten) / Double(totalBytesExpectedToWrite)
        guard fraction - reported >= 0.02 || fraction >= 1 else { return }
        reported = fraction
        onProgress(fraction)
    }

    func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask, didFinishDownloadingTo location: URL) {
        let response = downloadTask.response as? HTTPURLResponse
        let code = response?.statusCode ?? 0
        guard code == 200 else {
            finish(.failure(code == 401 ? LinkError.unauthorized : LinkError.failed("The PC answered with status \(code).")))
            return
        }
        let ext = songExtension(response?.value(forHTTPHeaderField: "Content-Type") ?? "", fallback: fallback)
        let target = folder.appending(path: base + "." + ext)
        do {
            try FileManager.default.moveItem(at: location, to: target)
            finish(.success(target))
        } catch {
            finish(.failure(error))
        }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        if let error { finish(.failure(error)) }
    }

    private func finish(_ result: Result<URL, Error>) {
        let handler = onFinish
        onFinish = nil
        handler?(result)
    }
}

@MainActor
final class Devices: ObservableObject {
    static let defaultPort = 47853
    private static let lastKey = "devices.last"
    private static let copiedKey = "devices.copied"
    private static let segmentCharacters = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-._~")

    // Discovery
    @Published private(set) var nearby: [Nearby] = []
    @Published private(set) var reachable = Set<String>()
    private var browsed = Set<NWBrowser.Result>()
    private var addresses = [NWEndpoint: HostPort]()
    private var resolving = Set<NWEndpoint>()
    private var browser: NWBrowser?
    private var autoPending = true

    // Pairing and storage
    @Published private(set) var paired: [PairedPC] = []
    @Published private(set) var removed = Set<String>()
    @Published private(set) var copied = Set<String>()
    private let deviceID: String
    private let session: URLSession = {
        let config = URLSessionConfiguration.ephemeral
        config.urlCache = nil
        config.httpShouldSetCookies = false
        config.timeoutIntervalForRequest = 10
        return URLSession(configuration: config)
    }()
    private weak var player: Player?

    // Connection, published for the UI
    @Published var active: PairedPC?
    @Published var state: PCState?
    @Published var cover: UIImage?
    @Published var together = false
    @Published var status = ""
    @Published var buffering = false
    @Published var correction = 0.0 { didSet { adjust = true } }
    private var adjust = false
    @Published var presenting = false
    @Published var busy = false
    @Published var notice = ""

    // Library copies
    @Published var library: PCLibrary?
    @Published var libraryError = ""
    @Published var copying: [String: Double] = [:]
    @Published var copyErrors: [String: String] = [:]
    private var jobs = [Job]()
    private var working = false
    private var failedOutbox = Set<String>()

    // Listen along (the PC's audio on this iPhone)
    private let listener = AVPlayer()
    private var listenFile: String?
    private var retry = Date.distantPast
    private var seekHold = Date.distantPast
    private var lastVersion: UInt64?

    private var serial = 0
    private var loop: Task<Void, Never>?
    private var syncLoop: Task<Void, Never>?

    private struct Job {
        let pc: PairedPC
        let file: String
        let outbox: Bool
    }

    private struct Outbox: Decodable { let files: [String] }
    private struct ErrorBody: Decodable { let error: String }
    private struct PairReply: Decodable {
        let pcID: String
        let pcName: String
        let key: String
        enum CodingKeys: String, CodingKey { case pcID = "pc_id", pcName = "pc_name", key }
    }
    private struct Hello: Decodable {
        let pcID: String
        let pcName: String
        enum CodingKeys: String, CodingKey { case pcID = "pc_id", pcName = "pc_name" }
    }

    init() {
        deviceID = Devices.identity()
        paired = Vault.load(Vault.pcs)
            .compactMap { try? JSONDecoder().decode(PairedPC.self, from: $0) }
            .sorted { $0.name < $1.name }
        copied = Set(UserDefaults.standard.stringArray(forKey: Devices.copiedKey) ?? [])
        startBrowsing()
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(2))
            await self?.launchConnect()
        }
    }

    /// Called by DevicePresenter so the view model can pause local playback when a PC takes over.
    func attach(_ player: Player) {
        self.player = player
    }

    // MARK: - Discovery

    private func startBrowsing() {
        let browser = NWBrowser(for: .bonjourWithTXTRecord(type: "_pear-music._tcp", domain: nil), using: .tcp)
        browser.browseResultsChangedHandler = { [weak self] results, _ in
            Task { @MainActor in self?.found(results) }
        }
        browser.stateUpdateHandler = { [weak self] state in
            guard case .failed = state else { return }
            Task { @MainActor in
                self?.notice = "Allow local network access for Pear Music in Settings, or enter the PC's address."
            }
        }
        browser.start(queue: .main)
        self.browser = browser
    }

    private func found(_ results: Set<NWBrowser.Result>) {
        browsed = results
        for result in results where addresses[result.endpoint] == nil && !resolving.contains(result.endpoint) {
            let endpoint = result.endpoint
            resolving.insert(endpoint)
            Task { [weak self] in
                let address = await resolveAddress(endpoint)
                guard let self else { return }
                self.resolving.remove(endpoint)
                if let address { self.addresses[endpoint] = address }
                self.rebuild()
            }
        }
        rebuild()
    }

    private func rebuild() {
        nearby = browsed.compactMap { result -> Nearby? in
            guard case .service(let name, _, _, _) = result.endpoint else { return nil }
            var pcID: String?
            if case .bonjour(let record) = result.metadata { pcID = record.dictionary["id"] }
            return Nearby(endpoint: result.endpoint, name: name, pcID: pcID, address: addresses[result.endpoint])
        }
        .sorted { $0.name < $1.name }
        // Keep stored addresses current when a paired PC shows up somewhere new.
        for item in nearby {
            guard let id = item.pcID, let address = item.address,
                  let saved = paired.first(where: { $0.pcID == id }),
                  saved.host != address.host || saved.port != address.port else { continue }
            var moved = saved
            moved.host = address.host
            moved.port = address.port
            remember(moved)
        }
        tryAutoConnect()
    }

    /// Bonjour sees the last-used PC: connect to it without any user action (once per launch).
    private func tryAutoConnect() {
        guard autoPending, active == nil, let saved = lastPaired, !removed.contains(saved.pcID),
              nearby.contains(where: { $0.pcID == saved.pcID && $0.address != nil }) else { return }
        connect(saved)
    }

    /// Bonjour may be blocked. Two seconds after launch, ask the last-used PC's stored address directly.
    private func launchConnect() async {
        guard autoPending, active == nil, let saved = lastPaired, !removed.contains(saved.pcID) else { return }
        if let reply = await hello(saved.host, saved.port), reply.pcID == saved.pcID { connect(saved) }
    }

    private var lastPaired: PairedPC? {
        guard let id = UserDefaults.standard.string(forKey: Devices.lastKey) else { return nil }
        return paired.first(where: { $0.pcID == id })
    }

    /// Polls GET /hello for paired PCs that Bonjour does not see. Runs only while Devices is on screen.
    func watch() async {
        while !Task.isCancelled {
            var up = Set<String>()
            for saved in paired where !nearby.contains(where: { $0.pcID == saved.pcID }) {
                if let reply = await hello(saved.host, saved.port), reply.pcID == saved.pcID { up.insert(saved.pcID) }
            }
            reachable = up
            try? await Task.sleep(for: .seconds(4))
        }
    }

    func isOnline(_ saved: PairedPC) -> Bool {
        reachable.contains(saved.pcID) || nearby.contains(where: { $0.pcID == saved.pcID })
    }

    func isPaired(_ id: String?) -> Bool {
        paired.contains(where: { $0.pcID == id })
    }

    func summary(_ saved: PairedPC) -> String {
        if removed.contains(saved.pcID) { return "This PC removed your iPhone — pair again" }
        if active?.pcID == saved.pcID { return status.isEmpty ? "Connected" : status }
        return isOnline(saved) ? "On this network" : "Not found on this network"
    }

    /// Tapping a nearby PC that is not paired yet: returns the pairing target, or nil when still resolving.
    func choose(_ found: Nearby) -> PairTarget? {
        guard let address = found.address else {
            notice = "Still finding \(found.name). Try again in a moment."
            return nil
        }
        return choose(host: address.host, port: address.port, pcID: found.pcID, name: found.name)
    }

    /// Connects when the PC is already paired, otherwise returns a pairing target.
    func choose(host: String, port: Int, pcID: String?, name: String) -> PairTarget? {
        if let pcID, !removed.contains(pcID), let saved = paired.first(where: { $0.pcID == pcID }) {
            var moved = saved
            moved.host = host
            moved.port = port
            remember(moved)
            connect(moved)
            return nil
        }
        return PairTarget(pcID: pcID, name: name, host: host, port: port)
    }

    /// Tapping a paired row: connect, or pair again when the PC removed this iPhone.
    func tap(_ saved: PairedPC) -> PairTarget? {
        if removed.contains(saved.pcID) {
            let fresh = current(saved)
            return PairTarget(pcID: saved.pcID, name: saved.name, host: fresh.host, port: fresh.port)
        }
        connect(saved)
        return nil
    }

    /// Manual address field ("192.168.1.20" or "192.168.1.20:47853"). Asks GET /hello, then connects or pairs.
    func connectAddress(_ text: String) async -> PairTarget? {
        guard let address = Devices.parseAddress(text) else {
            notice = "Enter the PC's address, like 192.168.1.20 or 192.168.1.20:47853."
            return nil
        }
        guard let reply = await hello(address.host, address.port) else {
            notice = "No Pear Music PC answered at \(address.host):\(address.port)."
            return nil
        }
        return choose(host: address.host, port: address.port, pcID: reply.pcID, name: reply.pcName)
    }

    static func parseAddress(_ text: String) -> HostPort? {
        let parts = text.trimmingCharacters(in: .whitespacesAndNewlines)
            .split(separator: ":", omittingEmptySubsequences: false)
            .map(String.init)
        guard parts.count <= 2, let host = parts.first, !host.isEmpty else { return nil }
        let raw: Int? = parts.count == 2 ? Int(parts[1]) : Devices.defaultPort
        guard let port = raw, (1...65535).contains(port) else { return nil }
        return HostPort(host: host, port: port)
    }

    // MARK: - Pairing (once per PC)

    /// POST /pair. On success the key is stored in the Keychain and the PC connects right away.
    func pair(_ target: PairTarget, code: String) async throws {
        guard let url = Devices.url(target.host, target.port, "/pair") else { throw LinkError.badAddress }
        var request = URLRequest(url: url, timeoutInterval: 8)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = try JSONEncoder().encode(["device_id": deviceID, "name": UIDevice.current.name, "code": code])
        let (data, status) = try await fetch(request)
        guard status == 200 else {
            let text = (try? JSONDecoder().decode(ErrorBody.self, from: data))?.error
            throw LinkError.failed(text ?? "The PC didn't accept that code.")
        }
        let reply = try JSONDecoder().decode(PairReply.self, from: data)
        let saved = PairedPC(pcID: reply.pcID, name: reply.pcName, key: reply.key, host: target.host, port: target.port)
        remember(saved)
        removed.remove(saved.pcID)
        connect(saved)
    }

    func forget(_ saved: PairedPC) {
        Vault.delete(Vault.pcs, saved.pcID)
        paired.removeAll { $0.pcID == saved.pcID }
        removed.remove(saved.pcID)
        if active?.pcID == saved.pcID { disconnect() }
        if UserDefaults.standard.string(forKey: Devices.lastKey) == saved.pcID {
            UserDefaults.standard.removeObject(forKey: Devices.lastKey)
        }
    }

    private func remember(_ saved: PairedPC) {
        if let data = try? JSONEncoder().encode(saved) { Vault.save(Vault.pcs, saved.pcID, data) }
        if let index = paired.firstIndex(where: { $0.pcID == saved.pcID }) { paired[index] = saved }
        else { paired.append(saved) }
        if active?.pcID == saved.pcID { active = saved }
    }

    private func markRemoved(_ saved: PairedPC) {
        removed.insert(saved.pcID)
        notice = "This PC removed your iPhone — pair again"
        if active?.pcID == saved.pcID { disconnect() }
    }

    /// The Bonjour address wins over the stored one.
    private func current(_ saved: PairedPC) -> PairedPC {
        guard let found = nearby.first(where: { $0.pcID == saved.pcID }), let address = found.address else { return saved }
        var moved = saved
        moved.host = address.host
        moved.port = address.port
        return moved
    }

    private static func identity() -> String {
        if let data = Vault.load(Vault.device).first, let id = String(data: data, encoding: .utf8), !id.isEmpty {
            return id
        }
        let id = UUID().uuidString.lowercased()
        Vault.save(Vault.device, "device", Data(id.utf8))
        return id
    }

    // MARK: - Connection

    func connect(_ saved: PairedPC) {
        disconnect()
        let target = current(saved)
        if target != saved { remember(target) }
        if let player, player.playing { player.toggle() }
        autoPending = false
        active = target
        UserDefaults.standard.set(target.pcID, forKey: Devices.lastKey)
        MPRemoteCommandCenter.shared().changePlaybackPositionCommand.isEnabled = false
        status = "Connecting…"
        let version = serial
        loop = Task { [weak self] in
            while !Task.isCancelled {
                guard let self else { return }
                await self.refresh(version)
                try? await Task.sleep(for: .seconds(1))
            }
        }
        syncLoop = Task { [weak self] in
            while !Task.isCancelled {
                guard let self else { return }
                await self.checkOutbox()
                try? await Task.sleep(for: .seconds(20))
            }
        }
    }

    func disconnect() {
        serial += 1
        autoPending = false
        loop?.cancel()
        loop = nil
        syncLoop?.cancel()
        syncLoop = nil
        jobs.removeAll()
        working = false
        copying.removeAll()
        stopListening()
        active = nil
        state = nil
        cover = nil
        lastVersion = nil
        library = nil
        libraryError = ""
        together = false
        busy = false
        status = ""
        MPRemoteCommandCenter.shared().changePlaybackPositionCommand.isEnabled = true
    }

    func listen(_ on: Bool) {
        together = on
        retry = .distantPast
        if !on { stopListening() }
    }

    /// Sends a control command: play, pause, next, previous, seek/<secs>, volume/<0-100>.
    func send(_ command: String) {
        guard !busy, let pc = active else { return }
        busy = true
        let version = serial
        Task {
            do { _ = try await self.call(pc, "POST", "/" + command) }
            catch {
                if let link = error as? LinkError, case .unauthorized = link { self.markRemoved(pc) }
                else if version == self.serial { self.status = "Control failed. Check your PC." }
            }
            if version == self.serial { self.busy = false }
        }
    }

    // MARK: - Polling

    /// Version-aware: the cover is refetched only when `version` changes. Listen-along follows the file and position.
    private func refresh(_ version: Int) async {
        guard let pc = active else { return }
        let start = ProcessInfo.processInfo.systemUptime
        do {
            let data = try await call(pc, "GET", "/state", timeout: 5)
            guard version == serial, !Task.isCancelled else { return }
            let next = try JSONDecoder().decode(PCState.self, from: data)
            state = next
            if next.version != lastVersion {
                lastVersion = next.version
                cover = nil
                if next.cover, !next.file.isEmpty {
                    loadCover(pc, next.file, stamp: next.version, serial: version)
                }
            }
            follow(next, latency: min(0.5, (ProcessInfo.processInfo.systemUptime - start) / 2))
        } catch let error as LinkError {
            guard version == serial else { return }
            if case .unauthorized = error { markRemoved(pc) } else { unavailable() }
        } catch {
            guard version == serial, !Task.isCancelled else { return }
            unavailable()
        }
    }

    private func unavailable() {
        listener.pause()
        state = nil
        status = "PC unavailable. Reconnecting…"
    }

    private func loadCover(_ pc: PairedPC, _ file: String, stamp: UInt64, serial version: Int) {
        Task {
            let data = try? await self.call(pc, "GET", "/cover/" + Devices.segment(file), timeout: 8)
            guard let data, let image = UIImage(data: data), self.serial == version, self.lastVersion == stamp else { return }
            self.cover = image
        }
    }

    private func follow(_ pc: PCState, latency: Double) {
        guard together else {
            status = "Remote control"
            return
        }
        guard !pc.file.isEmpty else {
            stopListening()
            status = "Choose a song on your PC"
            return
        }
        guard listenFile == pc.file, let item = listener.currentItem else {
            if Date() >= retry { loadListen(pc.file) } else { status = "Audio unavailable. Retrying…" }
            return
        }
        if item.status == .failed {
            listenFile = nil
            buffering = false
            retry = Date().addingTimeInterval(8)
            status = "Audio unavailable. Retrying…"
            return
        }
        guard item.status == .readyToPlay else {
            status = "Preparing audio…"
            return
        }
        buffering = false
        let target = max(0, pc.position + (pc.playing ? latency + correction : 0))
        let now = listener.currentTime().seconds
        if !now.isFinite || adjust || (abs(now - target) > 0.25 && Date() >= seekHold) {
            adjust = false
            seekHold = Date().addingTimeInterval(0.6)
            listener.seek(to: CMTime(seconds: target, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero)
        }
        if pc.playing {
            if listener.rate == 0 {
                activate()
                listener.play()
            }
            status = "Listening together"
        } else {
            if listener.rate != 0 { listener.pause() }
            status = "Paused"
        }
        MPNowPlayingInfoCenter.default().nowPlayingInfo = [
            MPMediaItemPropertyTitle: pc.title,
            MPMediaItemPropertyArtist: pc.artist,
            MPMediaItemPropertyPlaybackDuration: pc.duration,
            MPNowPlayingInfoPropertyElapsedPlaybackTime: target,
            MPNowPlayingInfoPropertyPlaybackRate: pc.playing ? 1.0 : 0.0
        ]
    }

    /// GET /audio/current with signed headers. The signature covers the path and the time, so it is made right before the asset.
    private func loadListen(_ file: String) {
        guard let pc = active,
              let request = signed(pc, "GET", "/audio/current", body: Data(), timeout: 105),
              let url = request.url,
              let headers = request.allHTTPHeaderFields else { return }
        let asset = AVURLAsset(url: url, options: ["AVURLAssetHTTPHeaderFieldsKey": headers])
        listener.pause()
        listenFile = file
        buffering = true
        status = "Preparing audio…"
        listener.replaceCurrentItem(with: AVPlayerItem(asset: asset))
    }

    private func activate() {
        try? AVAudioSession.sharedInstance().setCategory(.playback)
        try? AVAudioSession.sharedInstance().setActive(true)
    }

    private func stopListening() {
        listener.pause()
        listener.replaceCurrentItem(with: nil)
        listenFile = nil
        buffering = false
        MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
    }

    // MARK: - Library and copying

    func loadLibrary() async {
        guard let pc = active else {
            libraryError = "Connect to a PC first."
            return
        }
        do {
            let data = try await call(pc, "GET", "/library", timeout: 15)
            library = try JSONDecoder().decode(PCLibrary.self, from: data)
            libraryError = ""
        } catch {
            libraryError = error.localizedDescription
        }
    }

    func isCopied(_ file: String) -> Bool {
        guard let pc = active else { return false }
        return isCopied(pc, file)
    }

    func isCopied(_ pc: PairedPC, _ file: String) -> Bool {
        copied.contains(Devices.copyKey(pc, file))
    }

    /// Queues songs for download, one at a time. Already-copied songs are skipped.
    func copy(_ files: [String]) {
        guard let pc = active else { return }
        for file in files where copying[file] == nil && !isCopied(pc, file) {
            copyErrors[file] = nil
            enqueue(Job(pc: pc, file: file, outbox: false))
        }
    }

    /// Auto-sync: GET /outbox and queue whatever the PC user chose to send. Runs while connected.
    private func checkOutbox() async {
        guard let pc = active else { return }
        guard let data = try? await call(pc, "GET", "/outbox"),
              let box = try? JSONDecoder().decode(Outbox.self, from: data) else { return }
        for file in box.files where copying[file] == nil && !failedOutbox.contains(file) {
            enqueue(Job(pc: pc, file: file, outbox: true))
        }
    }

    private func enqueue(_ job: Job) {
        jobs.append(job)
        copying[job.file] = copying[job.file] ?? 0
        guard !working else { return }
        working = true
        Task { await self.drain() }
    }

    private func drain() async {
        let generation = serial
        while generation == serial, let job = jobs.first {
            jobs.removeFirst()
            do {
                if !isCopied(job.pc, job.file) {
                    let base = (job.file as NSString).deletingPathExtension
                    if hasLocal(base) { markCopied(job.pc, job.file) }
                    else { try await importSong(job.pc, job.file) }
                }
                if job.outbox {
                    _ = try await call(job.pc, "POST", "/outbox/done/" + Devices.segment(job.file))
                }
                copyErrors[job.file] = nil
            } catch {
                if let link = error as? LinkError, case .unauthorized = link { markRemoved(job.pc) }
                copyErrors[job.file] = error.localizedDescription
                if job.outbox { failedOutbox.insert(job.file) }
            }
            copying[job.file] = nil
        }
        if generation == serial { working = false }
    }

    /// Downloads the audio, cover and lyrics, then imports through Player.add (the same path as Files imports).
    private func importSong(_ pc: PairedPC, _ file: String) async throws {
        guard let player else { throw LinkError.failed("Open Pear Music on this iPhone, then try again.") }
        let base = (file as NSString).deletingPathExtension
        let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString, directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let progress: @Sendable (Double) -> Void = { [weak self] fraction in
            Task { @MainActor in
                guard let self, self.copying[file] != nil else { return }
                self.copying[file] = fraction
            }
        }
        let audio = try await download(pc, "/audio/" + Devices.segment(file), folder: folder, base: base,
                                       fallback: (file as NSString).pathExtension.lowercased(), progress: progress)
        let name = audio.lastPathComponent
        await player.add([audio])
        guard let track = player.tracks.first(where: { $0.key == name }) else {
            throw LinkError.failed("\(base) couldn't be saved on this iPhone.")
        }
        let song = library?.songs.first(where: { $0.file == file })
        let cover = try? await call(pc, "GET", "/cover/" + Devices.segment(file), timeout: 10)
        let lyrics = try? await call(pc, "GET", "/lyrics/" + Devices.segment(file), timeout: 10)
        applyDetails(player, track, song: song, cover: cover, lyrics: lyrics.flatMap { String(data: $0, encoding: .utf8) })
        markCopied(pc, file)
    }

    /// Writes the PC's title, artist, album, liked flag, cover and lyrics into the song's sidecar, then reloads.
    private func applyDetails(_ player: Player, _ track: URL, song: PCSong?, cover: Data?, lyrics: String?) {
        var item = player.info(track)
        if let song {
            if !song.title.isEmpty { item.title = song.title }
            if !song.artist.isEmpty { item.artist = song.artist }
            item.album = song.album
            if song.liked { item.liked = true }
        }
        if let cover, let jpeg = Artwork.prepare(cover) { item.cover = jpeg }
        if let lyrics, !lyrics.isEmpty {
            item.lyrics = lyrics
            item.lines = nil
        }
        guard let data = try? JSONEncoder().encode(item) else { return }
        try? data.write(to: track.sidecar, options: .atomic)
        player.reload()
    }

    private func hasLocal(_ base: String) -> Bool {
        guard let player else { return false }
        return player.tracks.contains(where: { ($0.key as NSString).deletingPathExtension == base })
    }

    private func markCopied(_ pc: PairedPC, _ file: String) {
        copied.insert(Devices.copyKey(pc, file))
        UserDefaults.standard.set(Array(copied), forKey: Devices.copiedKey)
    }

    private static func copyKey(_ pc: PairedPC, _ file: String) -> String {
        pc.pcID + "|" + file
    }

    private func download(_ pc: PairedPC, _ path: String, folder: URL, base: String, fallback: String,
                          progress: @escaping @Sendable (Double) -> Void) async throws -> URL {
        guard let request = signed(pc, "GET", path, body: Data(), timeout: 60) else { throw LinkError.badAddress }
        return try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<URL, Error>) in
            let transfer = Transfer(folder: folder, base: base, fallback: fallback, onProgress: progress) { result in
                continuation.resume(with: result)
            }
            let session = URLSession(configuration: .ephemeral, delegate: transfer, delegateQueue: nil)
            let task = session.downloadTask(with: request)
            task.resume()
            session.finishTasksAndInvalidate()
        }
    }

    // MARK: - HTTP

    private static func url(_ host: String, _ port: Int, _ path: String) -> URL? {
        let bracketed = host.contains(":") ? "[" + host + "]" : host
        return URL(string: "http://" + bracketed + ":" + String(port) + path)
    }

    /// Percent-encodes one path segment (library filenames can hold spaces, unicode and punctuation).
    private static func segment(_ value: String) -> String {
        value.addingPercentEncoding(withAllowedCharacters: segmentCharacters) ?? value
    }

    /// Adds X-Pear-Device, X-Pear-Time and X-Pear-Sig. The signature covers METHOD, PATH, TIME and the body hash.
    private func signed(_ pc: PairedPC, _ method: String, _ path: String, body: Data, timeout: TimeInterval) -> URLRequest? {
        guard let url = Devices.url(pc.host, pc.port, path), let key = Data(base64Encoded: pc.key) else { return nil }
        let time = String(Int(Date().timeIntervalSince1970))
        let digest = SHA256.hash(data: body).map { String(format: "%02x", $0) }.joined()
        let message = [method, path, time, digest].joined(separator: "\n")
        let mac = HMAC<SHA256>.authenticationCode(for: Data(message.utf8), using: SymmetricKey(data: key))
        var request = URLRequest(url: url, timeoutInterval: timeout)
        request.httpMethod = method
        if !body.isEmpty { request.httpBody = body }
        request.setValue(deviceID, forHTTPHeaderField: "X-Pear-Device")
        request.setValue(time, forHTTPHeaderField: "X-Pear-Time")
        request.setValue(mac.map { String(format: "%02x", $0) }.joined(), forHTTPHeaderField: "X-Pear-Sig")
        return request
    }

    private func fetch(_ request: URLRequest) async throws -> (Data, Int) {
        let (data, response) = try await session.data(for: request)
        return (data, (response as? HTTPURLResponse)?.statusCode ?? 0)
    }

    private func call(_ pc: PairedPC, _ method: String, _ path: String, body: Data = Data(), timeout: TimeInterval = 6) async throws -> Data {
        guard let request = signed(pc, method, path, body: body, timeout: timeout) else { throw LinkError.badAddress }
        let (data, status) = try await fetch(request)
        switch status {
        case 200:
            return data
        case 401:
            throw LinkError.unauthorized
        default:
            let text = (try? JSONDecoder().decode(ErrorBody.self, from: data))?.error
            throw LinkError.failed(text ?? "The PC answered with status \(status).")
        }
    }

    /// GET /hello is unsigned and is the reachability check.
    private func hello(_ host: String, _ port: Int) async -> Hello? {
        guard let url = Devices.url(host, port, "/hello") else { return nil }
        guard let reply = try? await fetch(URLRequest(url: url, timeoutInterval: 3)), reply.1 == 200 else { return nil }
        return try? JSONDecoder().decode(Hello.self, from: reply.0)
    }
}

// MARK: - Views

struct DevicesView: View {
    @ObservedObject var devices: Devices
    let player: Player
    @State private var pairing: PairTarget?
    @State private var address = ""
    @State private var seek: Double?
    @State private var volume: Double?
    @Environment(\.dismiss) private var dismiss

    private var unpairedNearby: [Nearby] {
        devices.nearby.filter { !devices.isPaired($0.pcID) }
    }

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
                    ForEach(devices.paired) { saved in
                        Button {
                            if let target = devices.tap(saved) { pairing = target }
                        } label: {
                            PCCard(devices: devices, saved: saved)
                        }
                        .listRowBackground(Color.clear.pearGlass(RoundedRectangle(cornerRadius: 20, style: .continuous)))
                        .swipeActions {
                            Button("Forget", role: .destructive) { devices.forget(saved) }
                        }
                    }
                }
                if !devices.notice.isEmpty {
                    Section {
                        Text(devices.notice).font(.footnote).foregroundStyle(.secondary)
                    }
                }
                if devices.active != nil {
                    Section {
                        HStack(spacing: 12) {
                            if let art = devices.cover {
                                Image(uiImage: art)
                                    .resizable()
                                    .scaledToFill()
                                    .frame(width: 52, height: 52)
                                    .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                            }
                            RemoteBar(devices: devices)
                        }
                        .padding(.horizontal, 14).padding(.vertical, 12).pearGlass(Capsule())
                        if let pc = devices.state {
                            if pc.duration > 0 {
                                Slider(value: Binding(get: { seek ?? min(pc.duration, pc.position) }, set: { seek = $0 }),
                                       in: 0...pc.duration) { editing in
                                    if !editing, let value = seek {
                                        devices.send("seek/\(Int(value))")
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
                        Text("The PC leads playback. Listen together plays the PC's audio on this iPhone. Keep Pear Music open for the best sync.")
                    }
                }
                Section {
                    if unpairedNearby.isEmpty {
                        Label("Looking for PCs on this network…", systemImage: "wifi")
                            .foregroundStyle(.secondary)
                    }
                    ForEach(unpairedNearby) { found in
                        Button {
                            if let target = devices.choose(found) { pairing = target }
                        } label: {
                            HStack {
                                Label(found.name, systemImage: "desktopcomputer")
                                Spacer()
                                Text(found.address == nil ? "Finding…" : "Pair").foregroundStyle(.secondary)
                            }
                        }
                    }
                } header: {
                    Text("Nearby PCs")
                } footer: {
                    Text("Pair each PC once. After that it reconnects by itself.")
                }
                Section {
                    TextField("192.168.1.20:47853", text: $address)
                        .keyboardType(.numbersAndPunctuation)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    Button("Connect to address") {
                        Task {
                            if let target = await devices.connectAddress(address) {
                                pairing = target
                                address = ""
                            }
                        }
                    }
                    .disabled(address.trimmingCharacters(in: .whitespaces).isEmpty)
                } header: {
                    Text("Enter address")
                } footer: {
                    Text("Use this when your network blocks discovery. Enter the PC's IP address, plus the port if it isn't 47853.")
                }
                Section {
                    NavigationLink {
                        PCLibraryView(devices: devices)
                    } label: {
                        Label("PC Library", systemImage: "music.note.list")
                    }
                    .disabled(devices.active == nil)
                    if !devices.copying.isEmpty {
                        Label("Copying \(devices.copying.count) song(s) from your PC…", systemImage: "arrow.down.circle")
                            .foregroundStyle(.secondary)
                    }
                } footer: {
                    Text("Copy songs from your PC to this iPhone. Songs you send from the PC arrive here automatically while connected.")
                }
            }
            .navigationTitle("Devices")
            .toolbar { Button("Done") { dismiss() } }
            .task { await devices.watch() }
            .sheet(item: $pairing) { target in
                PairSheet(devices: devices, target: target)
            }
        }
    }
}

/// One paired PC: name, status line, and online indicator.
private struct PCCard: View {
    @ObservedObject var devices: Devices
    let saved: PairedPC

    var body: some View {
        let isActive = devices.active?.pcID == saved.pcID
        HStack(spacing: 12) {
            Image(systemName: isActive ? "checkmark.seal.fill" : "desktopcomputer")
                .font(.title3)
                .foregroundStyle(isActive ? Color.accentColor : Color.secondary)
            VStack(alignment: .leading, spacing: 2) {
                Text(saved.name).font(.headline)
                Text(devices.summary(saved)).font(.caption).foregroundStyle(.secondary).lineLimit(2)
            }
            Spacer(minLength: 8)
            Image(systemName: "wifi")
                .foregroundStyle(devices.isOnline(saved) ? Color.green : Color.secondary)
        }
        .padding(.vertical, 4)
    }
}

/// Pairing sheet: 6-digit code, auto-submitted when complete.
private struct PairSheet: View {
    @ObservedObject var devices: Devices
    let target: PairTarget
    @State private var code = ""
    @State private var problem = ""
    @State private var working = false
    @FocusState private var focused: Bool
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            VStack(spacing: 18) {
                Image(systemName: "desktopcomputer")
                    .font(.system(size: 44))
                    .foregroundStyle(.secondary)
                Text(target.name).font(.headline)
                Text("Enter the code shown on your PC").foregroundStyle(.secondary)
                TextField("000000", text: $code)
                    .keyboardType(.numberPad)
                    .textContentType(.oneTimeCode)
                    .multilineTextAlignment(.center)
                    .font(.system(size: 36, weight: .semibold, design: .rounded).monospacedDigit())
                    .focused($focused)
                    .padding(.vertical, 16)
                    .pearGlass(RoundedRectangle(cornerRadius: 20, style: .continuous))
                    .disabled(working)
                    .onChange(of: code) { _, value in
                        let digits = String(value.filter { $0.isNumber }.prefix(6))
                        if digits != value {
                            code = digits
                            return
                        }
                        if digits.count == 6 { submit(digits) }
                    }
                if working { ProgressView() }
                if !problem.isEmpty {
                    Text(problem)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                }
                Spacer(minLength: 0)
            }
            .padding(24)
            .navigationTitle("Pair a PC")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
            }
            .onAppear { focused = true }
        }
        .presentationDetents([.medium])
    }

    private func submit(_ digits: String) {
        guard !working else { return }
        working = true
        problem = ""
        Task {
            do {
                try await devices.pair(target, code: digits)
                dismiss()
            } catch {
                problem = error.localizedDescription
                code = ""
            }
            working = false
        }
    }
}

/// The PC's songs and playlists. Tap a song or playlist to copy it; each row shows its download progress.
struct PCLibraryView: View {
    @ObservedObject var devices: Devices
    @State private var query = ""

    var body: some View {
        List {
            if let library = devices.library {
                if !library.playlists.isEmpty && query.isEmpty {
                    Section {
                        ForEach(library.playlists) { list in
                            Button {
                                devices.copy(list.files)
                            } label: {
                                HStack {
                                    Label(list.name, systemImage: "music.note.list")
                                    Spacer()
                                    Text("\(list.files.count)").foregroundStyle(.secondary)
                                }
                            }
                        }
                    } header: {
                        Text("Playlists")
                    }
                }
                Section {
                    ForEach(library.songs.filter { matches($0) }) { song in
                        row(song)
                    }
                } header: {
                    Text("Songs")
                } footer: {
                    Text("Copies stay on this iPhone. Songs are added to your Library.")
                }
            } else {
                Section {
                    Text(devices.libraryError.isEmpty ? "Loading your PC library…" : devices.libraryError)
                        .foregroundStyle(.secondary)
                }
            }
        }
        .searchable(text: $query, prompt: "Songs, artists, albums")
        .navigationTitle("PC Library")
        .task { await devices.loadLibrary() }
        .refreshable { await devices.loadLibrary() }
    }

    private func matches(_ song: PCSong) -> Bool {
        let text = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return true }
        return [song.title, song.artist, song.album].contains { $0.localizedCaseInsensitiveContains(text) }
    }

    private func row(_ song: PCSong) -> some View {
        Button {
            devices.copy([song.file])
        } label: {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(song.title).lineLimit(1)
                    Text(song.artist).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
                Spacer(minLength: 8)
                status(song.file)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(devices.isCopied(song.file))
    }

    @ViewBuilder private func status(_ file: String) -> some View {
        if let fraction = devices.copying[file] {
            ProgressView(value: fraction).progressViewStyle(.circular)
        } else if devices.copyErrors[file] != nil {
            Image(systemName: "exclamationmark.triangle").foregroundStyle(.orange)
        } else if devices.isCopied(file) {
            Image(systemName: "checkmark.circle.fill").foregroundStyle(.green)
        } else {
            Image(systemName: "arrow.down.circle").foregroundStyle(.tint)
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

struct DevicePresenter: View {
    let player: Player
    @ObservedObject var devices: Devices
    var body: some View {
        Color.clear.sheet(isPresented: $devices.presenting) {
            DevicesView(devices: devices, player: player)
                .presentationDetents([.fraction(0.72), .large])
                .presentationDragIndicator(.visible)
        }
        .onAppear { devices.attach(player) }
    }
}
