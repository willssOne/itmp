import SwiftUI

/// An artist or album page reached from Now Playing or the mini player. Those surfaces sit outside the tab
/// navigation stacks, so the page opens in a sheet that wraps the existing ArtistPage / AlbumPage.
enum BrowseTarget: Hashable, Identifiable {
    case artist(String)
    case album(String)

    var id: String {
        switch self {
        case .artist(let key): return "artist:" + key
        case .album(let key): return "album:" + key
        }
    }
}

private struct OpenBrowseKey: EnvironmentKey {
    static let defaultValue: (BrowseTarget) -> Void = { _ in }
}

extension EnvironmentValues {
    /// Opens a browse target. Library presents it from the tabs; Now Playing presents it over itself.
    var openBrowse: (BrowseTarget) -> Void {
        get { self[OpenBrowseKey.self] }
        set { self[OpenBrowseKey.self] = newValue }
    }
}

/// The page sheet. Taps on credits inside it swap the page instead of stacking another sheet.
struct BrowseSheet: View {
    @ObservedObject var player: Player
    @State var target: BrowseTarget
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Group {
                switch target {
                case .artist(let id): ArtistPage(player: player, artistID: id)
                case .album(let id): AlbumPage(player: player, albumID: id)
                }
            }
            .id(target)
            .toolbar { Button("Done") { dismiss() }.bold() }
        }
        .environment(\.openBrowse, { target = $0 })
        .tint(pear)
        .presentationDragIndicator(.visible)
    }
}

/// Artist and album names for a track. Each name opens its page when the library has one; otherwise it is plain text.
struct CreditLines: View {
    @ObservedObject var player: Player
    let url: URL
    var font: Font = .body
    var showAlbum = false
    var color: Color = .secondary
    @Environment(\.openBrowse) private var openBrowse

    var body: some View {
        let item = player.info(url)
        VStack(alignment: .leading, spacing: 2) {
            artistLine(item.artist)
            if showAlbum { albumLine(item) }
        }
        .font(font)
        .foregroundStyle(color)
        .lineLimit(1)
    }

    @ViewBuilder private func artistLine(_ artist: String) -> some View {
        let names = splitArtists(artist).filter { !$0.isEmpty && $0 != "Unknown artist" }
        if names.isEmpty {
            Text(artist)
        } else {
            HStack(spacing: 0) {
                ForEach(names.indices, id: \.self) { index in
                    let name = names[index]
                    let id = PlaylistImport.normalized(name)
                    if index > 0 { Text(", ") }
                    if player.index.artistByID[id] != nil {
                        Button { openBrowse(.artist(id)) } label: {
                            Text(name).foregroundStyle(.tint)
                        }
                        .buttonStyle(.plain)
                    } else {
                        Text(name)
                    }
                }
            }
        }
    }

    @ViewBuilder private func albumLine(_ item: Details) -> some View {
        let title = item.album.trimmingCharacters(in: .whitespacesAndNewlines)
        if !title.isEmpty {
            if let key = albumKey(item), player.index.albumByID[key] != nil {
                Button { openBrowse(.album(key)) } label: {
                    Text(title).foregroundStyle(.tint)
                }
                .buttonStyle(.plain)
            } else {
                Text(title)
            }
        }
    }
}

/// Same key as Player.rebuildIndex uses for albums: the lead artist plus the album title.
private func albumKey(_ item: Details) -> String? {
    let album = item.album.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !album.isEmpty else { return nil }
    let lead = splitArtists(item.artist).first { $0 != "Unknown artist" } ?? ""
    return PlaylistImport.normalized(lead) + "\u{1f}" + PlaylistImport.normalized(album)
}
