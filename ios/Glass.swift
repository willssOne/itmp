import SwiftUI

extension View {
    @ViewBuilder func pearGlass<S: Shape>(_ shape: S, interactive: Bool = false) -> some View {
        if #available(iOS 26.0, *) {
            if interactive { glassEffect(.regular.interactive(), in: shape) }
            else { glassEffect(.regular, in: shape) }
        } else {
            background(.thinMaterial, in: shape)
        }
    }

    @ViewBuilder func glassButtons() -> some View {
        if #available(iOS 26.0, *) { buttonStyle(.glass) }
        else { buttonStyle(.bordered) }
    }

    /// The primary action in a group: prominent glass on iOS 26, a prominent bordered button before that.
    @ViewBuilder func glassPrimary() -> some View {
        if #available(iOS 26.0, *) { buttonStyle(.glassProminent) }
        else { buttonStyle(.borderedProminent) }
    }
}

/// Clusters neighbouring glass controls in a GlassEffectContainer on iOS 26, so their glass blends and morphs.
/// Before iOS 26 it is a plain container and each control keeps its own material.
struct PearGlassGroup<Content: View>: View {
    let spacing: CGFloat
    let content: Content

    init(spacing: CGFloat = 12, @ViewBuilder content: () -> Content) {
        self.spacing = spacing
        self.content = content()
    }

    var body: some View {
        if #available(iOS 26.0, *) {
            GlassEffectContainer(spacing: spacing) { content }
        } else {
            content
        }
    }
}

struct Accessory: ViewModifier {
    @ObservedObject var player: Player
    @ObservedObject var devices: Devices
    let open: () -> Void

    @ViewBuilder func body(content: Content) -> some View {
        if #available(iOS 26.1, *) {
            content.tabBarMinimizeBehavior(.onScrollDown)
                .tabViewBottomAccessory(isEnabled: player.current != nil || devices.active != nil) {
                    CompactTransport(player: player, devices: devices, open: open)
                }
        } else {
            content
        }
    }
}

@available(iOS 26.0, *)
struct CompactTransport: View {
    @Environment(\.tabViewBottomAccessoryPlacement) private var placement
    @ObservedObject var player: Player
    @ObservedObject var devices: Devices
    let open: () -> Void
    var inline: Bool { placement == .inline }

    var body: some View {
        HStack(spacing: inline ? 6 : 12) {
            if let pc = devices.active {
                Button { devices.presenting = true } label: {
                    HStack {
                        Image(systemName: devices.together ? "hifispeaker.2.fill" : "desktopcomputer")
                            .foregroundStyle(.tint)
                        VStack(alignment: .leading) {
                            Text(devices.state?.title.isEmpty == false ? devices.state?.title ?? pc.name : pc.name)
                                .font(.subheadline.weight(.semibold))
                            if !inline { Text(pc.name + " · " + devices.status).font(.caption).foregroundStyle(.secondary) }
                        }.lineLimit(1)
                        Spacer(minLength: 0)
                    }.contentShape(Rectangle())
                }
                Button("Play or pause", systemImage: devices.state?.playing == true ? "pause.fill" : "play.fill") {
                    player.toggle()
                }.frame(width: 38, height: 44)
                if !inline {
                    Button("Next", systemImage: "forward.fill") { player.skip(1) }.frame(width: 38, height: 44)
                }
            } else if let url = player.current {
                // Cover and title open Now Playing; the artist names open their own pages (no nested buttons).
                HStack(spacing: 10) {
                    Button(action: open) { Cover(player: player, url: url, size: inline ? 30 : 38) }
                    VStack(alignment: .leading, spacing: 1) {
                        Button(action: open) {
                            Text(player.info(url).title).font(.subheadline.weight(.semibold))
                                .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                        }
                        if !inline { CreditLines(player: player, url: url, font: .caption) }
                    }.lineLimit(1)
                }
                Button(player.playing ? "Pause" : "Play", systemImage: player.playing ? "pause.fill" : "play.fill") {
                    player.toggle()
                }.frame(width: 38, height: 44).contentTransition(.symbolEffect(.replace))
                if !inline {
                    Button("Next", systemImage: "forward.fill") { player.skip(1) }.frame(width: 38, height: 44)
                }
            }
        }.buttonStyle(.plain).labelStyle(.iconOnly).font(.title3)
            .padding(.horizontal, inline ? 8 : 14)
    }
}

struct Spotlight: View {
    @ObservedObject var player: Player
    let song: URL
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            ZStack(alignment: .bottomLeading) {
                GeometryReader { geo in
                    Group {
                        if let art = player.art(song) { Image(uiImage: art).resizable() }
                        else { Image("PearCover").resizable() }
                    }.scaledToFill().frame(width: geo.size.width, height: geo.size.height).clipped()
                }
                LinearGradient(stops: [
                    .init(color: .black.opacity(0.06), location: 0),
                    .init(color: .clear, location: 0.3),
                    .init(color: .black.opacity(0.82), location: 1)
                ], startPoint: .top, endPoint: .bottom)
                HStack(alignment: .center, spacing: 12) {
                    VStack(alignment: .leading, spacing: 3) {
                        Text(player.info(song).title).font(.title.bold()).lineLimit(2)
                        Text(player.info(song).artist).font(.headline.weight(.medium))
                            .foregroundStyle(.white.opacity(0.8)).lineLimit(1)
                    }
                    Spacer(minLength: 0)
                    Image(systemName: player.playing ? "waveform" : "play.fill")
                        .font(.title2.bold()).frame(width: 52, height: 52)
                        .pearGlass(Circle(), interactive: true)
                }.padding(20)
            }
            .aspectRatio(1.26, contentMode: .fit)
            .overlay(alignment: .topLeading) {
                Label(player.playing ? "Now Playing" : "Listen Now", systemImage: "music.note")
                    .font(.caption.weight(.bold)).padding(.horizontal, 12).padding(.vertical, 8)
                    .pearGlass(Capsule()).padding(16)
            }
            .foregroundStyle(.white).environment(\.colorScheme, .dark)
            .clipShape(RoundedRectangle(cornerRadius: 28, style: .continuous))
            .shadow(color: .black.opacity(0.14), radius: 14, y: 7)
        }.buttonStyle(.plain)
    }
}

struct PlayerModes: View {
    @Binding var mode: Int
    @Namespace private var selection
    @Environment(\.accessibilityReduceMotion) private var reduce
    let labels = ["Cover", "Lyrics", "Queue", "Cinema"]
    let icons = ["music.note", "quote.bubble", "list.bullet", "film"]
    var body: some View {
        HStack(spacing: 0) {
            ForEach(labels.indices, id: \.self) { i in
                Button {
                    withAnimation(reduce ? nil : .snappy) { mode = i }
                } label: {
                    VStack(spacing: 3) {
                        Image(systemName: icons[i]).font(.system(size: 17, weight: .semibold))
                        Text(labels[i]).font(.caption2.weight(.semibold))
                    }.frame(maxWidth: .infinity, minHeight: 46)
                        .background {
                            if mode == i {
                                Capsule().fill(.white.opacity(0.18)).matchedGeometryEffect(id: "selection", in: selection)
                            }
                        }.contentShape(Capsule())
                }.buttonStyle(.plain).accessibilityAddTraits(mode == i ? .isSelected : [])
            }
        }.padding(5).pearGlass(Capsule())
    }
}
