import CryptoKit
import Foundation
import Security
import SwiftUI

/// One listen as queued for, and sent to, Last.fm or ListenBrainz.
struct Listen: Codable, Equatable {
    var title: String
    var artist: String
    var album: String
    /// Seconds; 0 when unknown.
    var duration: Int
    /// Unix time the track started.
    var startedAt: Int
}

/// Listens still waiting to be sent, kept per service.
struct ScrobbleQueue: Codable {
    var lastfm: [Listen] = []
    var listenbrainz: [Listen] = []
}

/// A failed request. `retry` keeps the listens queued; `reauth` means the account has to be signed in again.
struct ScrobbleError: LocalizedError {
    let message: String
    var retry = false
    var reauth = false
    var errorDescription: String? { message }
}

private enum ScrobbleService: CaseIterable {
    case lastfm, listenbrainz

    /// Largest number of listens sent in one request.
    var batchLimit: Int { self == .lastfm ? 50 : 100 }
}

private struct LastFMReply: Decodable {
    let error: Int?
    let message: String?
}

private struct MobileSessionReply: Decodable {
    struct Session: Decodable {
        let name: String
        let key: String
    }
    let session: Session
}

private struct ValidateReply: Decodable {
    let valid: Bool
    let userName: String?

    enum CodingKeys: String, CodingKey {
        case valid
        case userName = "user_name"
    }
}

/// Keychain storage for the Last.fm shared secret and session key, and the ListenBrainz token.
private enum SecretStore {
    static let service = "org.pearmusic.localplayer.scrobble"

    static func read(_ account: String) -> String? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne
        ]
        var item: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &item) == errSecSuccess,
              let data = item as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }

    /// Replaces the stored value. A nil or empty value just removes it.
    static func write(_ value: String?, _ account: String) {
        let key: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account
        ]
        SecItemDelete(key as CFDictionary)
        guard let value, !value.isEmpty else { return }
        var item = key
        item[kSecValueData as String] = Data(value.utf8)
        item[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlock
        SecItemAdd(item as CFDictionary, nil)
    }
}

/// RFC 3986 unreserved characters are the only ones left unescaped in form bodies.
private let formSafe = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~")

private func formEncode(_ text: String) -> String {
    text.addingPercentEncoding(withAllowedCharacters: formSafe) ?? ""
}

private func formBody(_ fields: [String: String]) -> Data {
    let body = fields.sorted { $0.key < $1.key }
        .map { formEncode($0.key) + "=" + formEncode($0.value) }
        .joined(separator: "&")
    return Data(body.utf8)
}

/// Lowercase hex MD5 with CryptoKit. Last.fm signatures are MD5 by definition.
private func md5Hex(_ text: String) -> String {
    Insecure.MD5.hash(data: Data(text.utf8)).map { String(format: "%02x", $0) }.joined()
}

/// The first credited artist, skipping placeholders. Both services take one artist per listen.
private func primaryArtist(_ raw: String) -> String {
    splitArtists(raw).first { !$0.isEmpty && $0 != "Unknown artist" } ?? ""
}

/// Last.fm and ListenBrainz scrobbling, following the desktop app: a Now Playing ping when a track starts, a scrobble
/// once it has played half its length or four minutes (tracks of 30 seconds or more), and an offline queue that is
/// saved to disk and retried.
@MainActor
final class Scrobbler: ObservableObject {
    static let maxQueued = 500
    static let lastfmURL = URL(string: "https://ws.audioscrobbler.com/2.0/")!
    static let listenBrainzURL = URL(string: "https://api.listenbrainz.org/1/submit-listens")!
    static let validateURL = URL(string: "https://api.listenbrainz.org/1/validate-token")!

    @Published private(set) var queue = ScrobbleQueue()
    @Published private(set) var lastfmUser = ""
    @Published private(set) var listenBrainzUser = ""
    /// The last problem worth showing in Settings, such as a rejected listen or an expired sign-in.
    @Published var notice: String?

    private struct Session {
        let listen: Listen
        let threshold: Double
        let eligible: Bool
        var listened = 0.0
        var submitted = false
    }

    private enum Keys {
        static let lastfmKey = "scrobble.lastfm.apiKey"
        static let lastfmUser = "scrobble.lastfm.user"
        static let listenBrainzUser = "scrobble.listenbrainz.user"
        static let queue = "scrobble.queue"
    }

    private var session: Session?
    private var lastfmKey = ""
    private var lastfmSecret = ""
    private var lastfmSession = ""
    private var listenBrainzToken = ""
    private var flushing = false
    private var needsLogin = Set<ScrobbleService>()
    private var retryTask: Task<Void, Never>?

    init() {
        let defaults = UserDefaults.standard
        lastfmKey = defaults.string(forKey: Keys.lastfmKey) ?? ""
        lastfmUser = defaults.string(forKey: Keys.lastfmUser) ?? ""
        listenBrainzUser = defaults.string(forKey: Keys.listenBrainzUser) ?? ""
        lastfmSecret = SecretStore.read("lastfm.secret") ?? ""
        lastfmSession = SecretStore.read("lastfm.session") ?? ""
        listenBrainzToken = SecretStore.read("listenbrainz.token") ?? ""
        if let data = defaults.data(forKey: Keys.queue),
           let saved = try? JSONDecoder().decode(ScrobbleQueue.self, from: data) {
            queue = saved
        }
    }

    var lastfmConnected: Bool { !lastfmKey.isEmpty && !lastfmSecret.isEmpty && !lastfmSession.isEmpty }
    var listenBrainzConnected: Bool { !listenBrainzToken.isEmpty }

    /// Listens waiting to be sent, across both services.
    var waiting: Int { queue.lastfm.count + queue.listenbrainz.count }

    var summary: String {
        var names: [String] = []
        if lastfmConnected { names.append("Last.fm") }
        if listenBrainzConnected { names.append("ListenBrainz") }
        return names.isEmpty ? "Off" : names.joined(separator: ", ")
    }

    // MARK: Playback hooks

    /// A track started. Sends Now Playing and opens a session; the listen is queued once it has played long enough.
    func begin(title: String, artist: String, album: String, duration: Double, at start: Date) {
        check(extra: 0)
        session = nil
        let name = primaryArtist(artist)
        guard !title.isEmpty, !name.isEmpty, lastfmConnected || listenBrainzConnected else { return }
        let listen = Listen(title: title, artist: name,
                            album: album.trimmingCharacters(in: .whitespacesAndNewlines),
                            duration: Int(duration.rounded()),
                            startedAt: Int(start.timeIntervalSince1970))
        session = Session(listen: listen, threshold: min(duration / 2, 240), eligible: duration >= 30)
        Task { await nowPlaying(listen) }
    }

    /// Adds seconds of playback to the current session.
    func accrue(_ seconds: Double) {
        session?.listened += seconds
    }

    /// Queues the current listen once it has played long enough. `extra` is playback time not yet added by `accrue`.
    func check(extra: Double) {
        guard let current = session, current.eligible, !current.submitted,
              current.listened + extra >= current.threshold else { return }
        session?.submitted = true
        enqueue(current.listen)
        Task { await flush() }
    }

    // MARK: Queue

    private func enqueue(_ listen: Listen) {
        if lastfmConnected {
            queue.lastfm = Array((queue.lastfm + [listen]).suffix(Scrobbler.maxQueued))
        }
        if listenBrainzConnected {
            queue.listenbrainz = Array((queue.listenbrainz + [listen]).suffix(Scrobbler.maxQueued))
        }
        saveQueue()
    }

    /// Sends queued listens to each connected service, oldest first. Failures that may clear up stay queued and
    /// are retried in a minute.
    func flush() async {
        guard !flushing else { return }
        flushing = true
        defer { flushing = false }
        var retry = false
        for service in ScrobbleService.allCases where !needsLogin.contains(service) {
            if await drain(service) { retry = true }
        }
        if retry { scheduleRetry() }
    }

    /// Returns true when the rest of the queue should be retried later.
    private func drain(_ service: ScrobbleService) async -> Bool {
        guard connected(service) else { return false }
        while true {
            let batch = Array(pending(service).prefix(service.batchLimit))
            guard !batch.isEmpty else { return false }
            do {
                try await submit(batch, to: service)
                notice = nil
            } catch let failure as ScrobbleError where failure.reauth {
                needsLogin.insert(service)
                notice = failure.message
                return false
            } catch let failure as ScrobbleError where failure.retry {
                notice = failure.message
                return true
            } catch {
                // Rejected by the service. Drop the batch so it cannot block everything behind it.
                notice = error.localizedDescription
            }
            remove(batch.count, from: service)
        }
    }

    private func scheduleRetry() {
        retryTask?.cancel()
        retryTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(60))
            guard !Task.isCancelled, let self else { return }
            await self.flush()
        }
    }

    private func pending(_ service: ScrobbleService) -> [Listen] {
        service == .lastfm ? queue.lastfm : queue.listenbrainz
    }

    private func connected(_ service: ScrobbleService) -> Bool {
        service == .lastfm ? lastfmConnected : listenBrainzConnected
    }

    private func remove(_ count: Int, from service: ScrobbleService) {
        switch service {
        case .lastfm: queue.lastfm.removeFirst(min(count, queue.lastfm.count))
        case .listenbrainz: queue.listenbrainz.removeFirst(min(count, queue.listenbrainz.count))
        }
        saveQueue()
    }

    private func saveQueue() {
        if let data = try? JSONEncoder().encode(queue) { UserDefaults.standard.set(data, forKey: Keys.queue) }
    }

    // MARK: Requests

    private func submit(_ batch: [Listen], to service: ScrobbleService) async throws {
        switch service {
        case .lastfm:
            guard lastfmConnected else { throw ScrobbleError(message: "Sign in to Last.fm again.", reauth: true) }
            var fields = ["method": "track.scrobble", "api_key": lastfmKey, "sk": lastfmSession]
            for (index, listen) in batch.enumerated() {
                fields["artist[\(index)]"] = listen.artist
                fields["track[\(index)]"] = listen.title
                fields["timestamp[\(index)]"] = String(listen.startedAt)
                if !listen.album.isEmpty { fields["album[\(index)]"] = listen.album }
                if listen.duration > 0 { fields["duration[\(index)]"] = String(listen.duration) }
            }
            let (data, status) = try await send(lastFMRequest(fields, secret: lastfmSecret))
            try lastFMOutcome(data, status: status)
        case .listenbrainz:
            guard listenBrainzConnected else { throw ScrobbleError(message: "Connect ListenBrainz again.", reauth: true) }
            let payload: [[String: Any]] = batch.map { listen -> [String: Any] in
                ["listened_at": listen.startedAt, "track_metadata": listenBrainzMetadata(listen)]
            }
            let body: [String: Any] = [
                "listen_type": batch.count == 1 ? "single" : "import",
                "payload": payload
            ]
            let (_, status) = try await send(listenBrainzRequest(body))
            try listenBrainzOutcome(status)
        }
    }

    /// Now Playing is best effort: nothing is queued for it, so failures are ignored.
    private func nowPlaying(_ listen: Listen) async {
        if lastfmConnected {
            var fields = ["method": "track.updateNowPlaying", "api_key": lastfmKey, "sk": lastfmSession,
                          "artist": listen.artist, "track": listen.title]
            if !listen.album.isEmpty { fields["album"] = listen.album }
            if listen.duration > 0 { fields["duration"] = String(listen.duration) }
            do {
                let (data, status) = try await send(lastFMRequest(fields, secret: lastfmSecret))
                try lastFMOutcome(data, status: status)
            } catch {}
        }
        if listenBrainzConnected {
            let body: [String: Any] = [
                "listen_type": "playing_now",
                "payload": [["track_metadata": listenBrainzMetadata(listen)]]
            ]
            do {
                let (_, status) = try await send(listenBrainzRequest(body))
                try listenBrainzOutcome(status)
            } catch {}
        }
    }

    private func send(_ request: URLRequest) async throws -> (Data, Int) {
        do {
            let (data, response) = try await URLSession.shared.data(for: request)
            return (data, (response as? HTTPURLResponse)?.statusCode ?? 0)
        } catch {
            throw ScrobbleError(message: "Can't reach the service right now.", retry: true)
        }
    }

    /// A signed Last.fm POST. The signature covers every field in sorted key order, then the secret.
    private func lastFMRequest(_ fields: [String: String], secret: String) -> URLRequest {
        var signed = fields
        let base = fields.sorted { $0.key < $1.key }.map { $0.key + $0.value }.joined()
        signed["api_sig"] = md5Hex(base + secret)
        signed["format"] = "json"
        var request = URLRequest(url: Scrobbler.lastfmURL, timeoutInterval: 20)
        request.httpMethod = "POST"
        request.setValue("application/x-www-form-urlencoded; charset=utf-8", forHTTPHeaderField: "Content-Type")
        request.httpBody = formBody(signed)
        return request
    }

    private func lastFMOutcome(_ data: Data, status: Int) throws {
        let reply = try? JSONDecoder().decode(LastFMReply.self, from: data)
        if let code = reply?.error {
            throw ScrobbleError(message: reply?.message ?? "Last.fm error \(code)",
                                retry: [11, 16, 29].contains(code), reauth: code == 9)
        }
        if status == 0 || status == 429 || status >= 500 {
            throw ScrobbleError(message: "Last.fm is busy. Will try again.", retry: true)
        }
        guard (200..<300).contains(status) else {
            throw ScrobbleError(message: "Last.fm rejected the request (HTTP \(status)).")
        }
    }

    private func listenBrainzRequest(_ body: [String: Any]) throws -> URLRequest {
        var request = URLRequest(url: Scrobbler.listenBrainzURL, timeoutInterval: 20)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.setValue("Token \(listenBrainzToken)", forHTTPHeaderField: "Authorization")
        request.httpBody = try JSONSerialization.data(withJSONObject: body)
        return request
    }

    private func listenBrainzOutcome(_ status: Int) throws {
        switch status {
        case 200..<300:
            return
        case 401:
            throw ScrobbleError(message: "ListenBrainz didn't accept the token. Connect again.", reauth: true)
        case 0, 429, 500...:
            throw ScrobbleError(message: "ListenBrainz is busy. Will try again.", retry: true)
        default:
            throw ScrobbleError(message: "ListenBrainz rejected the listens (HTTP \(status)).")
        }
    }

    private func listenBrainzMetadata(_ listen: Listen) -> [String: Any] {
        var info: [String: Any] = ["media_player": "Pear Music", "submission_client": "Pear Music iOS"]
        if listen.duration > 0 { info["duration_ms"] = listen.duration * 1000 }
        var metadata: [String: Any] = [
            "artist_name": listen.artist,
            "track_name": listen.title,
            "additional_info": info
        ]
        if !listen.album.isEmpty { metadata["release_name"] = listen.album }
        return metadata
    }

    // MARK: Accounts

    /// Signs in with a username and password. The password is used once for a mobile session key and never stored.
    func connectLastFM(apiKey: String, secret: String, username: String, password: String) async throws {
        let key = apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
        let sharedSecret = secret.trimmingCharacters(in: .whitespacesAndNewlines)
        let user = username.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !key.isEmpty, !sharedSecret.isEmpty, !user.isEmpty, !password.isEmpty else {
            throw ScrobbleError(message: "Enter your API key, shared secret, username and password.")
        }
        let fields = ["method": "auth.getMobileSession", "api_key": key, "username": user, "password": password]
        let (data, status) = try await send(lastFMRequest(fields, secret: sharedSecret))
        try lastFMOutcome(data, status: status)
        guard let reply = try? JSONDecoder().decode(MobileSessionReply.self, from: data) else {
            throw ScrobbleError(message: "Last.fm sent an unexpected reply.")
        }
        SecretStore.write(sharedSecret, "lastfm.secret")
        SecretStore.write(reply.session.key, "lastfm.session")
        UserDefaults.standard.set(key, forKey: Keys.lastfmKey)
        UserDefaults.standard.set(reply.session.name, forKey: Keys.lastfmUser)
        lastfmKey = key
        lastfmSecret = sharedSecret
        lastfmSession = reply.session.key
        lastfmUser = reply.session.name
        needsLogin.remove(.lastfm)
        notice = nil
        Task { await flush() }
    }

    func disconnectLastFM() {
        SecretStore.write(nil, "lastfm.secret")
        SecretStore.write(nil, "lastfm.session")
        UserDefaults.standard.removeObject(forKey: Keys.lastfmKey)
        UserDefaults.standard.removeObject(forKey: Keys.lastfmUser)
        lastfmKey = ""
        lastfmSecret = ""
        lastfmSession = ""
        lastfmUser = ""
        queue.lastfm = []
        needsLogin.remove(.lastfm)
        saveQueue()
    }

    /// Checks the token with ListenBrainz before saving it.
    func connectListenBrainz(token: String) async throws {
        let value = token.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !value.isEmpty else { throw ScrobbleError(message: "Paste your ListenBrainz user token.") }
        var request = URLRequest(url: Scrobbler.validateURL, timeoutInterval: 20)
        request.setValue("Token \(value)", forHTTPHeaderField: "Authorization")
        let (data, status) = try await send(request)
        guard status == 200, let reply = try? JSONDecoder().decode(ValidateReply.self, from: data), reply.valid else {
            throw ScrobbleError(message: status == 401 ? "ListenBrainz didn't accept that token."
                                : "Couldn't check the token (HTTP \(status)).")
        }
        SecretStore.write(value, "listenbrainz.token")
        UserDefaults.standard.set(reply.userName ?? "", forKey: Keys.listenBrainzUser)
        listenBrainzToken = value
        listenBrainzUser = reply.userName ?? ""
        needsLogin.remove(.listenbrainz)
        notice = nil
        Task { await flush() }
    }

    func disconnectListenBrainz() {
        SecretStore.write(nil, "listenbrainz.token")
        UserDefaults.standard.removeObject(forKey: Keys.listenBrainzUser)
        listenBrainzToken = ""
        listenBrainzUser = ""
        queue.listenbrainz = []
        needsLogin.remove(.listenbrainz)
        saveQueue()
    }
}

/// The Scrobbling row in Settings → Accounts. Opens ScrobbleSettings.
struct ScrobbleRow: View {
    @ObservedObject var scrobbler: Scrobbler

    var body: some View {
        NavigationLink {
            ScrobbleSettings(scrobbler: scrobbler)
        } label: {
            LabeledContent {
                Text(scrobbler.summary)
            } label: {
                Label("Scrobbling", systemImage: "dot.radiowaves.left.and.right")
            }
        }
    }
}

/// Last.fm and ListenBrainz sign-in, plus the offline queue.
struct ScrobbleSettings: View {
    @ObservedObject var scrobbler: Scrobbler
    @State private var apiKey = ""
    @State private var secret = ""
    @State private var username = ""
    @State private var password = ""
    @State private var token = ""
    @State private var working = false
    @State private var problem = ""

    var body: some View {
        Form {
            Section {
                if scrobbler.lastfmConnected {
                    LabeledContent("Signed in as", value: scrobbler.lastfmUser)
                    Button("Sign Out", role: .destructive) { scrobbler.disconnectLastFM() }
                } else {
                    TextField("API key", text: $apiKey)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                    SecureField("Shared secret", text: $secret)
                    TextField("Username", text: $username)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                    SecureField("Password", text: $password)
                    Button { signInLastFM() } label: {
                        Label(working ? "Signing in…" : "Sign In", systemImage: "person.crop.circle")
                            .frame(maxWidth: .infinity)
                    }
                    .glassPrimary()
                    .disabled(working)
                }
            } header: {
                Text("Last.fm")
            } footer: {
                Text("Get a free API key and shared secret at last.fm/api/account/create. Your password is used once to get a session key and is not stored.")
            }

            Section {
                if scrobbler.listenBrainzConnected {
                    LabeledContent("Signed in as", value: scrobbler.listenBrainzUser)
                    Button("Disconnect", role: .destructive) { scrobbler.disconnectListenBrainz() }
                } else {
                    SecureField("User token", text: $token)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                    Button("Connect") { connectListenBrainz() }
                        .disabled(working || token.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            } header: {
                Text("ListenBrainz")
            } footer: {
                Text("Paste your user token from listenbrainz.org/settings.")
            }

            Section {
                LabeledContent("Waiting to send", value: "\(scrobbler.waiting)")
                Button("Send Now", systemImage: "arrow.up.circle") {
                    Task { await scrobbler.flush() }
                }
                .disabled(scrobbler.waiting == 0)
            } footer: {
                Text("Listens played offline stay on this iPhone and are sent when a connection returns.")
            }

            if !problem.isEmpty || scrobbler.notice != nil {
                Section {
                    Text(problem.isEmpty ? (scrobbler.notice ?? "") : problem)
                        .foregroundStyle(.secondary)
                }
            }
        }
        .navigationTitle("Scrobbling")
    }

    private func signInLastFM() {
        working = true
        problem = ""
        Task {
            do {
                try await scrobbler.connectLastFM(apiKey: apiKey, secret: secret, username: username, password: password)
                secret = ""
                password = ""
            } catch {
                problem = error.localizedDescription
            }
            working = false
        }
    }

    private func connectListenBrainz() {
        working = true
        problem = ""
        Task {
            do {
                try await scrobbler.connectListenBrainz(token: token)
                token = ""
            } catch {
                problem = error.localizedDescription
            }
            working = false
        }
    }
}
