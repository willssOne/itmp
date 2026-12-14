import Foundation
import AVFoundation

extension Player {
    func importList(_ url: URL) {
        let access = url.startAccessingSecurityScopedResource()
        defer { if access { url.stopAccessingSecurityScopedResource() } }
        do {
            let rows = try PlaylistImport.rows(Data(contentsOf: url), json: url.pathExtension.lowercased() == "json")
            let normalize = PlaylistImport.normalized
            let titles = Dictionary(grouping: tracks) { normalize(info($0).title) }
            var songs = [String]()
            for row in rows {
                let artist = normalize(row.artist)
                let candidates = titles[normalize(row.title)] ?? []
                if let song = candidates.first(where: { artist.isEmpty || normalize(info($0).artist).contains(artist) }),
                   !songs.contains(song.key) { songs.append(song.key) }
            }
            guard !songs.isEmpty else { error = "No matching songs. Add the audio to your Library before importing the playlist."; return }
            let stem = url.deletingPathExtension().lastPathComponent
            var name = stem
            var suffix = 2
            while state.lists[name] != nil { name = "\(stem) \(suffix)"; suffix += 1 }
            state.lists[name] = songs
            save()
            error = "Created \(name) with \(songs.count) unique matches from \(rows.count) entries."
        } catch { self.error = error.localizedDescription }
    }
}

extension Details {
    static func embedded(_ url: URL) async -> Details? {
        let asset = AVURLAsset(url: url)
        guard let tags = try? await asset.load(.commonMetadata), !tags.isEmpty else { return nil }
        var result = Details(title: url.deletingPathExtension().lastPathComponent, artist: "Unknown artist")
        for tag in tags {
            switch tag.commonKey {
            case .commonKeyTitle: result.title = (try? await tag.load(.stringValue)) ?? result.title
            case .commonKeyArtist: result.artist = (try? await tag.load(.stringValue)) ?? result.artist
            case .commonKeyAlbumName: result.album = (try? await tag.load(.stringValue)) ?? ""
            case .commonKeyArtwork:
                if let data = try? await tag.load(.dataValue), data.count < 2_000_000 { result.cover = data }
            default: break
            }
        }
        return result
    }
}
