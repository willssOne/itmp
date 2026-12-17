import UIKit
import ImageIO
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
                let matches = candidates.filter { artist.isEmpty || normalize(info($0).artist) == artist ||
                    splitArtists(info($0).artist).map(normalize).contains(artist) }
                if matches.count == 1, let song = matches.first,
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

enum Artwork {
    static func prepare(_ data: Data) -> Data? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: 1600
        ]
        guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { return nil }
        return UIImage(cgImage: image).jpegData(compressionQuality: 0.92)
    }

    static func width(_ data: Data?) -> Int {
        guard let data, let source = CGImageSourceCreateWithData(data as CFData, nil),
              let props = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any] else { return 0 }
        return props[kCGImagePropertyPixelWidth] as? Int ?? 0
    }
}

extension Details {
    static func embedded(_ url: URL) async -> Details? {
        let asset = AVURLAsset(url: url)
        guard let tags = try? await asset.load(.commonMetadata), !tags.isEmpty else { return nil }
        var result = inferred(url)
        for tag in tags {
            if tag.commonKey == .commonKeyArtwork {
                if let data = try? await tag.load(.dataValue), Artwork.width(data) > Artwork.width(result.cover),
                   let image = Artwork.prepare(data) { result.cover = image }
                continue
            }
            guard let value = try? await tag.load(.stringValue)?.trimmingCharacters(in: .whitespacesAndNewlines),
                  !value.isEmpty else { continue }
            switch tag.commonKey {
            case .commonKeyTitle: result.title = value
            case .commonKeyArtist: result.artist = value
            case .commonKeyAlbumName: result.album = value
            default: break
            }
        }
        return result
    }
}
