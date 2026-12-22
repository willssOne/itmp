import SwiftUI
import UIKit
import CoreText

/// Fonts shipped with the desktop app (SIL OFL), used by the Cinema "Edit" look.
enum Fonts {
    static let sans = "Poppins-ExtraBold"
    static let serif = "DMSerifDisplay-Italic"

    static func register() {
        for name in [sans, serif] {
            if let url = Bundle.main.url(forResource: name, withExtension: "ttf") {
                CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
            }
        }
    }

    static func ui(_ name: String, _ size: CGFloat) -> UIFont {
        UIFont(name: name, size: size) ?? .systemFont(ofSize: size, weight: .heavy)
    }

    /// Width of a lowercase word in ems, as the desktop measures it at 64 px.
    static func em(_ text: String, serif accent: Bool) -> Double {
        let font = ui(accent ? serif : sans, 64)
        let width = (text.lowercased() as NSString).size(withAttributes: [.font: font]).width
        return Double(width) / 64 * (accent ? 1.14 : 1)
    }
}

let accents: [Color] = [pear, .teal, .indigo, .orange]

extension Color {
    /// HSL lightening used for the desktop's tinted accent words.
    func lightened(_ k: Double) -> Color {
        var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
        UIColor(self).getRed(&r, green: &g, blue: &b, alpha: &a)
        let hi = max(r, g, b), lo = min(r, g, b)
        let l = Double(hi + lo) / 2
        let d = Double(hi - lo)
        var h = 0.0, s = 0.0
        if d > 0 {
            s = d / (1 - abs(2 * l - 1))
            if hi == r { h = (Double(g - b) / d).truncatingRemainder(dividingBy: 6) }
            else if hi == g { h = Double(b - r) / d + 2 }
            else { h = Double(r - g) / d + 4 }
            h /= 6
            if h < 0 { h += 1 }
        }
        let ns = min(0.85, s * 0.9)
        let nl = l + (0.97 - l) * k
        let v = nl + ns * min(nl, 1 - nl)
        return Color(hue: h, saturation: v == 0 ? 0 : 2 * (1 - nl / v), brightness: v)
    }
}

enum Grain {
    /// A tileable film-grain sprite: white and black specks in alpha, made once.
    static let image: UIImage = {
        let n = 384
        var pixels = [UInt8](repeating: 0, count: n * n * 4)
        var s: UInt32 = 0x2545_f491
        for i in 0..<n * n {
            s ^= s << 13
            s ^= s >> 17
            s ^= s << 5
            let v = Double(s & 0xff) / 255
            let alpha = UInt8(min(255, pow(abs(v - 0.5) * 2, 2.2) * 70))
            let c = v > 0.5 ? Double(alpha) : 0
            pixels[i * 4] = UInt8(c)
            pixels[i * 4 + 1] = UInt8(c)
            pixels[i * 4 + 2] = UInt8(c)
            pixels[i * 4 + 3] = alpha
        }
        guard let provider = CGDataProvider(data: Data(pixels) as CFData),
              let cg = CGImage(width: n, height: n, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: n * 4,
                               space: CGColorSpaceCreateDeviceRGB(),
                               bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
                               provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent)
        else { return UIImage() }
        return UIImage(cgImage: cg)
    }()
}

enum Soften {
    /// The blurred backdrop plate behind the cover.
    static func plate(_ image: UIImage) -> UIImage {
        let side: CGFloat = 96
        let small = UIGraphicsImageRenderer(size: CGSize(width: side, height: side)).image { _ in
            image.draw(in: CGRect(x: 0, y: 0, width: side, height: side))
        }
        guard let input = CIImage(image: small), let filter = CIFilter(name: "CIGaussianBlur") else { return small }
        filter.setValue(input.clampedToExtent(), forKey: kCIInputImageKey)
        filter.setValue(6, forKey: kCIInputRadiusKey)
        guard let output = filter.outputImage?.cropped(to: input.extent),
              let cg = CIContext().createCGImage(output, from: input.extent) else { return small }
        return UIImage(cgImage: cg)
    }
}

/// Wraps and centres words like the desktop's flex-wrap row.
struct CineFlow: Layout {
    var horizontal: CGFloat
    var vertical: CGFloat
    var limit: CGFloat

    private func rows(_ subviews: Subviews) -> [[(index: Int, size: CGSize)]] {
        var result = [[(index: Int, size: CGSize)]]()
        var row = [(index: Int, size: CGSize)]()
        var used: CGFloat = 0
        for (index, subview) in subviews.enumerated() {
            let size = subview.sizeThatFits(.unspecified)
            if !row.isEmpty && used + size.width > limit {
                result.append(row)
                row = []
                used = 0
            }
            row.append((index, size))
            used += size.width + horizontal
        }
        if !row.isEmpty { result.append(row) }
        return result
    }

    private func width(_ row: [(index: Int, size: CGSize)]) -> CGFloat {
        row.reduce(0) { $0 + $1.size.width } + horizontal * CGFloat(max(0, row.count - 1))
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let all = rows(subviews)
        let height = all.reduce(0) { $0 + ($1.map(\.size.height).max() ?? 0) } + vertical * CGFloat(max(0, all.count - 1))
        return CGSize(width: all.map(width).max() ?? 0, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var y = bounds.minY
        for row in rows(subviews) {
            var x = bounds.midX - width(row) / 2
            let tall = row.map(\.size.height).max() ?? 0
            for item in row {
                subviews[item.index].place(at: CGPoint(x: x, y: y + (tall - item.size.height) / 2), anchor: .topLeading,
                                           proposal: ProposedViewSize(item.size))
                x += item.size.width + horizontal
            }
            y += tall + vertical
        }
    }
}

/// A word whose letters rise in one at a time while its full width stays reserved.
/// `size` only sets how far each letter travels; pass the font's point size.
struct RisingWord: View {
    let text: String
    let font: Font
    let size: Double
    let color: Color
    let progress: Double
    var body: some View {
        if progress >= 1 {
            Text(text).font(font).foregroundStyle(color).lineLimit(1).fixedSize()
        } else {
            let letters = Array(text)
            ZStack(alignment: .leading) {
                Text(text).font(font).opacity(0)
                HStack(spacing: 0) {
                    ForEach(letters.indices, id: \.self) { i in
                        let delay = 0.42 * Double(i) / Double(max(1, letters.count - 1))
                        let t = Cine.smooth((progress - delay) / 0.58)
                        Text(String(letters[i])).font(font).foregroundStyle(color)
                            .opacity(t).offset(y: size * 0.29 * (1 - t))
                    }
                }
            }.lineLimit(1).fixedSize()
        }
    }
}

/// Per-frame motion state: a class so updating it never invalidates the view.
final class CineFx {
    var last = Date()
    var bassAvg = 0.0
    var punch = 0.0
    var flash = 0.0
    var lastPunch = Date.distantPast
    var line: Int?
    var frame = 0
    var playhead = 0.0
    var leadKey = -1
    var leadWords = [CineWord]()
    var accent: Int?
    var widths = [Double]()
}

struct CineFrame {
    var pos: Double
    var t: Double
    var punch: Double
    var flash: Double
    var vw: Double
    var vh: Double
    var scale: Double
    var frame: Int
}

private enum CineLook: String, CaseIterable {
    case auto = "Auto", film = "Film", clean = "Clean", dream = "Dream", vhs = "VHS", noir = "Noir"
}

private enum CineType: String, CaseIterable {
    case auto = "Auto", pop = "Pop", slam = "Slam", flow = "Flow", float = "Float", type = "Type"
}

private struct CinePalette {
    var light = Color(red: 1, green: 0.54, blue: 0.21)
    var deep = Color(red: 0.12, green: 0.39, blue: 0.82)

    init(_ image: UIImage? = nil) {
        guard let cg = image?.cgImage else { return }
        var pixels = [UInt8](repeating: 0, count: 8 * 8 * 4)
        pixels.withUnsafeMutableBytes { raw in
            guard let context = CGContext(data: raw.baseAddress, width: 8, height: 8, bitsPerComponent: 8,
                bytesPerRow: 32, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return }
            context.interpolationQuality = .high
            context.draw(cg, in: CGRect(x: 0, y: 0, width: 8, height: 8))
        }
        var best: CGFloat = 0
        for i in stride(from: 0, to: pixels.count, by: 4) {
            let sample = UIColor(red: CGFloat(pixels[i])/255, green: CGFloat(pixels[i+1])/255,
                                 blue: CGFloat(pixels[i+2])/255, alpha: 1)
            var h: CGFloat = 0, saturation: CGFloat = 0, v: CGFloat = 0
            guard sample.getHue(&h, saturation: &saturation, brightness: &v, alpha: nil),
                  saturation * v > max(0.12, best) else { continue }
            best = saturation * v
            light = Color(hue: Double(h), saturation: Double(min(0.84, saturation)), brightness: 1)
            deep = Color(hue: Double((h+0.57).truncatingRemainder(dividingBy: 1)), saturation: 0.74, brightness: 0.82)
        }
    }
}

struct CinemaView: View {
    @ObservedObject var player: Player
    let url: URL
    let exit: () -> Void
    let showLyrics: () -> Void
    @AppStorage("accent") private var accentIndex = 0
    @AppStorage("letterRise") private var letterRise = true
    @AppStorage("lyricsGlobalOffset") private var globalOffset: Double = 0
    @Environment(\.accessibilityReduceMotion) private var still
    @State private var lines = [CineLine]()
    @State private var plan = [(lanes: Int, phrase: CinePhrase)]()
    @State private var plate: UIImage?
    @State private var lookupMessage = ""
    @State private var hud = true
    @State private var hudTask = 0
    @State private var fx = CineFx()
    @State private var palette = CinePalette()
    @State private var seed = 0
    @AppStorage("cinemaScene") private var selection = CinemaScene.auto
    @AppStorage("cinemaLook") private var look = CineLook.auto
    @AppStorage("cinemaType") private var style = CineType.auto
    @AppStorage("cinemaWide") private var wide = false
    @Environment(\.scenePhase) private var phase

    private var accent: Color { accents[min(accentIndex, accents.count - 1)] }
    private var tint: Color { accent.lightened(0.45) }
    private var letters: Bool { letterRise && !still }
    private var offset: Double { player.state.offsets[url.key] ?? player.info(url).offset ?? 0 }

    var body: some View {
        GeometryReader { geo in
            let vw = Double(geo.size.width), vh = Double(geo.size.height)
            ZStack(alignment: .top) {
                TimelineView(.animation(minimumInterval: 1.0 / 30, paused: !player.playing || phase != .active)) { context in
                    let f = advance(context.date, vw: vw, vh: vh)
                    let scene = selection.resolve(seed: seed, seconds: f.t, lines: lines, reduced: still)
                    picture(f, scene)
                }
                chrome.padding(.top, geo.safeAreaInsets.top)
                VStack {
                    Spacer()
                    transport.padding(.bottom, max(geo.safeAreaInsets.bottom, 12))
                }
            }.frame(width: geo.size.width, height: geo.size.height)
                .contentShape(Rectangle())
                .onTapGesture { withAnimation(.easeInOut(duration: 0.2)) { hud.toggle() }; hudTask += 1 }
        }.ignoresSafeArea().background(Color.black)
            .task(id: player.info(url).lookupKey) {
                let item = player.info(url)
                seed = CinemaScene.seed(url.key)
                lines = Cine.lines(item)
                plan = Cine.schedule(lines)
                fx.leadKey = -1
                fx.line = nil
                if lines.isEmpty {
                    lookupMessage = ""
                    let result = await player.fetchLyrics(url)
                    if !Task.isCancelled { lookupMessage = result }
                }
            }
            .task(id: player.info(url).cover) {
                let source = player.art(url) ?? UIImage(named: "PearCover")
                if let source {
                    let image = await Task.detached(priority: .utility) { Soften.plate(source) }.value
                    if !Task.isCancelled { plate = image; palette = CinePalette(image) }
                }
            }
            .onChange(of: selection) { _, _ in hudTask += 1 }
            .onChange(of: player.playing) { _, playing in
                if !playing { hud = true }
                hudTask += 1
            }
            .task(id: hudTask) {
                try? await Task.sleep(for: .seconds(4))
                if !Task.isCancelled && player.playing { withAnimation(.easeInOut(duration: 0.3)) { hud = false } }
            }
    }

    // MARK: Frame state

    func advance(_ now: Date, vw: Double, vh: Double) -> CineFrame {
        let dt = player.playing ? min(0.1, max(0, now.timeIntervalSince(fx.last))) : 0
        fx.last = now
        if player.playing && !still { fx.frame += 1 }
        let bass = Double(player.meter.bass())
        let rise = bass - fx.bassAvg
        fx.bassAvg += (bass - fx.bassAvg) * (1 - exp(-dt * 3.5))
        if !still && player.playing && rise > 0.14 && bass > 0.38 && now.timeIntervalSince(fx.lastPunch) > 0.3 {
            fx.punch = 1
            fx.lastPunch = now
        }
        fx.punch *= exp(-dt * 11)
        fx.flash *= exp(-dt * 16)
        fx.playhead = player.position
        let pos = fx.playhead + offset + globalOffset
        let lead = Cine.lead(lines, pos)
        let current = lead?.index
        if current != fx.line {
            if current != nil && !still && player.playing {
                fx.punch = max(fx.punch, 0.55)
                if bass > 0.55 { fx.flash = 1 }
            }
            fx.line = current
        }
        if let current, fx.leadKey != current, let lead {
            fx.leadKey = current
            fx.leadWords = lead.words
            fx.accent = Cine.accent(lead.words, lines[current].text)
            fx.widths = lead.words.indices.map { Fonts.em(lead.words[$0].text, serif: fx.accent == $0) }
        }
        return CineFrame(pos: pos, t: fx.playhead, punch: fx.punch, flash: fx.flash, vw: vw, vh: vh,
                         scale: min(1.6, max(0.55, min(vw / 1600, vh / 1000))), frame: fx.frame)
    }

    private func picture(_ f: CineFrame, _ scene: CinemaScene) -> some View {
        let grade: CineLook = look == .auto ? (scene == .broadcast ? .vhs : .film) : look
        return ZStack {
            if scene == .footage { backdrop(f) }
            else {
                scenery(f, scene).id(scene)
                    .transition(still ? .identity : .opacity)
            }
            if lines.isEmpty {
                title(f, opacity: 1).shadow(color: .black, radius: 5)
                if hud {
                    Button(lookupMessage.isEmpty ? "Finding lyrics…" : "Lyrics", systemImage: "quote.bubble", action: showLyrics)
                        .glassButtons().offset(y: f.vh * 0.16)
                }
            } else {
                stage(f, scene)
                    .distortionEffect(ShaderLibrary.pearLetterWave(.float(Float(f.t)), .float(Float(f.punch)),
                                                                  .float(Float(scene.rawValue))),
                                      maxSampleOffset: CGSize(width: 6, height: 6),
                                      isEnabled: !still && (scene == .mercury || scene == .wetPaint || scene == .broadcast))
            }
            if !still && player.playing && fx.flash > 0.02 { Color.white.opacity(fx.flash * 0.16) }
            if grade == .vhs {
                Canvas { context, size in
                    for y in stride(from: CGFloat(0), to: size.height, by: 3) {
                        context.fill(Path(CGRect(x: 0, y: y, width: size.width, height: 1)), with: .color(.black.opacity(0.2)))
                    }
                }.allowsHitTesting(false)
            }
            if wide {
                VStack(spacing: 0) {
                    Color.black.frame(height: f.vh * 0.075)
                    Spacer()
                    Color.black.frame(height: f.vh * 0.075)
                }.allowsHitTesting(false)
            }
        }
        .frame(width: f.vw, height: f.vh).clipped()
        .animation(still ? nil : .easeInOut(duration: 0.42), value: scene)
        .saturation(grade == .noir ? 0 : grade == .dream ? 1.32 : 1)
        .contrast(grade == .film ? 1.12 : grade == .dream ? 0.88 : 1)
    }

    private func scenery(_ f: CineFrame, _ scene: CinemaScene) -> some View {
        let time = still ? 0 : f.t
        let pulse = still ? 0 : f.punch
        let shader = ShaderLibrary.pearCinema(.float2(Float(f.vw), Float(f.vh)),
            .float(Float(time)), .float(Float(pulse)), .float(Float(scene.rawValue)),
            .color(palette.light), .color(palette.deep))
        let side = min(f.vw, f.vh)
        return ZStack {
            Rectangle().fill(.white).colorEffect(shader)
                .scaleEffect(still ? 1 : 1 + 0.025 * pulse)
            if let cover = player.art(url) {
                if scene.paper {
                    Image(uiImage: cover).resizable().scaledToFill()
                        .frame(width: side * 0.42, height: side * 0.48).clipped()
                        .saturation(0).contrast(1.7).padding(5).background(.white)
                        .rotationEffect(.degrees(scene == .xerox ? 9 : -7))
                        .offset(x: f.vw * 0.27, y: f.vh * 0.22)
                } else if scene == .broadcast || scene == .nightDrive {
                    Image(uiImage: cover).resizable().scaledToFit()
                        .frame(width: side * 0.28).opacity(0.72)
                        .offset(x: f.vw * 0.32, y: -f.vh * 0.24)
                }
            }
            if scene.paper {
                Text(player.info(url).title.uppercased()).font(.system(size: 12, weight: .black, design: .monospaced))
                    .lineLimit(1).padding(5).foregroundStyle(.black).background(.white)
                    .frame(maxWidth: f.vw * 0.55).rotationEffect(.degrees(-3))
                    .offset(x: -f.vw * 0.16, y: f.vh * 0.28)
            }
            Color.black.opacity(scene.paper ? (style == .auto || style == .slam ? 0.12 : 0.48) : 0.18)
        }.frame(width: f.vw, height: f.vh).clipped().allowsHitTesting(false)
    }

    // MARK: Background: the cover is the footage

    func backdrop(_ f: CineFrame) -> some View {
        let kb = still ? 0 : sin(f.t * 0.035) * 0.5 + 0.5
        let zoom = 1.08 + 0.07 * kb + 0.035 * f.punch
        let drift = still ? (x: 0.0, y: 0.0) : (x: sin(f.t * 0.021) * 0.018 * f.vw, y: cos(f.t * 0.017) * 0.012 * f.vh)
        let j = still ? 0.0 : Double(((UInt64(f.frame) &* 2654435761) >> 7) % 97)
        let k = still ? 0.0 : Double(((UInt64(f.frame) &* 40503) >> 5) % 89)
        return ZStack {
            Color(red: 0.02, green: 0.02, blue: 0.024)
            if let plate {
                Image(uiImage: plate).resizable().interpolation(.high).scaledToFill()
                    .frame(width: f.vw, height: f.vh).clipped().saturation(1.35)
                    .scaleEffect(zoom + 0.06).offset(x: drift.x, y: drift.y)
            }
            Group {
                if let art = player.art(url) { Image(uiImage: art).resizable().interpolation(.high) } else { Image("PearCover").resizable() }
            }.scaledToFit().frame(width: f.vw, height: f.vh).opacity(0.82)
                .scaleEffect(zoom).offset(x: drift.x, y: drift.y)
            LinearGradient(colors: [.black.opacity(0.30), .black.opacity(0.58)], startPoint: .top, endPoint: .bottom)
            LinearGradient(stops: [.init(color: accent.opacity(0.22), location: 0), .init(color: accent.opacity(0), location: 0.7)],
                           startPoint: .topLeading, endPoint: .bottomTrailing)
            vignette
            Image(uiImage: Grain.image).resizable(resizingMode: .tile).opacity(0.3)
                .frame(width: f.vw + 120, height: f.vh + 120).offset(x: -j, y: -k).allowsHitTesting(false)
        }.frame(width: f.vw, height: f.vh).clipped()
    }

    var vignette: some View {
        ZStack {
            edge(.black.opacity(0.55), .top, .bottom)
            edge(.black.opacity(0.55), .bottom, .top)
            edge(.black.opacity(0.42), .leading, .trailing)
            edge(.black.opacity(0.42), .trailing, .leading)
        }.allowsHitTesting(false)
    }

    func edge(_ color: Color, _ from: UnitPoint, _ to: UnitPoint) -> some View {
        LinearGradient(stops: [.init(color: color, location: 0), .init(color: .clear, location: 0.26)], startPoint: from, endPoint: to)
    }

    // MARK: Lyrics stage

    func stage(_ f: CineFrame, _ scene: CinemaScene) -> some View {
        let active = Cine.active(plan, f.pos)
        let lead = fx.line.flatMap { _ in fx.leadWords }
        let intro = lines.first.map { Cine.intro(f.pos, first: $0.time) } ?? 0
        return ZStack {
            RoundedRectangle(cornerRadius: 400).fill(Color.black.opacity(0.42))
                .frame(width: f.vw * 0.6, height: f.vh * 0.24).blur(radius: 110 * f.scale)
            if let lead, !lead.isEmpty { leadText(lead, f, scene).frame(width: f.vw, height: f.vh * 0.55)
                .clipped().position(x: f.vw / 2, y: f.vh * (0.08 + 0.275)) }
            else if intro > 0 && active.phrases.isEmpty { title(f, opacity: intro) }
            ForEach(Array(active.phrases.enumerated()), id: \.offset) { _, phrase in backing(phrase, lanes: active.lanes, f) }
        }.frame(width: f.vw, height: f.vh).allowsHitTesting(false)
    }

    func title(_ f: CineFrame, opacity: Double) -> some View {
        let item = player.info(url)
        return VStack(spacing: 6 * f.scale) {
            Text(item.artist.lowercased()).font(.custom(Fonts.serif, fixedSize: 30 * f.scale)).foregroundStyle(tint)
            Text(item.title.lowercased()).font(.custom(Fonts.sans, fixedSize: 64 * f.scale)).foregroundStyle(.white)
                .multilineTextAlignment(.center).minimumScaleFactor(0.4)
        }.padding(.horizontal, 24).opacity(opacity).lineLimit(2)
    }

    func leadText(_ words: [CineWord], _ f: CineFrame, _ scene: CinemaScene) -> some View {
        let chars = words.reduce(0) { $0 + $1.text.count + 1 }
        let preferred = (chars <= 14 ? 148.0 : chars <= 26 ? 116 : chars <= 42 ? 88 : 68) * f.scale
        let type: CineType = style == .auto ? (scene.paper ? .slam : scene == .tide ? .float : .pop) : style
        let factor = type == .slam ? 1.42 : type == .type ? 1.15 : 1.0
        let base = max(9, Cine.fit(fx.widths.map { $0 * factor }, preferred: preferred,
                                    width: f.vw * 0.80, height: max(1, f.vh - 64) * 0.49).rounded())
        return CineFlow(horizontal: base * 0.24, vertical: base * 0.14, limit: f.vw * 0.84) {
            ForEach(words.indices, id: \.self) { k in cell(words[k], accented: fx.accent == k, base: base, f, scene, type) }
        }.frame(width: f.vw)
    }

    @ViewBuilder private func cell(_ word: CineWord, accented: Bool, base: Double, _ f: CineFrame,
                           _ scene: CinemaScene, _ type: CineType) -> some View {
        let shown = min(1, max(0, (f.pos - (word.start - 0.06)) / 0.16))
        let pop = still ? shown : Cine.easeOutBack(shown)
        let dy = still ? 0 : (1 - pop) * base * 0.22
        let focus = min(1, max(0, 1 - (f.pos - word.end - 0.08) / 0.36))
        let glow = focus * shown
        let size = accented ? (base * 1.14).rounded() : base
        let name = accented ? Fonts.serif : Fonts.sans
        let text = word.text.lowercased()
        let color = accented ? tint : Color.white
        let progress = (f.pos - word.start + 0.09) / 0.27
        if (scene.paper && style == .auto) || type == .slam {
            let paper = scene.paper
            let ink = scene == .flyPoster ? Color.red : Color.black
            Text(word.text.uppercased()).font(.custom(name, fixedSize: base * 0.94))
                .lineLimit(1).fixedSize().padding(.horizontal, paper ? base * 0.07 : 0)
                .foregroundStyle(paper && !accented ? Color.black : Color.white)
                .background(paper ? (accented ? ink : Color.white) : Color.clear)
                .rotationEffect(.degrees(paper ? sin(word.start * 13) * 4 : 0))
                .scaleEffect(still ? 1 : 0.94 + 0.06 * pop).opacity(shown)
        } else if type == .type {
            Text(word.text).font(.system(size: base * 0.88, weight: .bold, design: .monospaced))
                .foregroundStyle(.white).lineLimit(1).fixedSize().padding(2).background(.black.opacity(0.78))
                .opacity(shown)
        } else if type == .flow || type == .float {
            let lift = type == .float && !still ? sin(f.t * 1.6 + word.start) * base * 0.07 : 0
            Text(text).font(.custom(name, fixedSize: size)).lineLimit(1).fixedSize()
                .foregroundStyle(accented ? tint : Color.white)
                .shadow(color: .black, radius: 3).offset(y: dy + lift)
                .opacity(type == .flow ? 0.33 + 0.67 * shown : shown)
        } else if accented && letters && progress < 1 {
            RisingWord(text: text, font: .custom(name, fixedSize: size), size: size, color: color, progress: progress)
                .frame(height: size * 1.18)
        } else {
            let lag = 1 - shown
            let bloom = (accented ? accent : tint).opacity((accented ? 0.5 : 0.28) * glow * 0.9)
            Text(text).font(.custom(name, fixedSize: size)).foregroundStyle(color).lineLimit(1).fixedSize()
                .shadow(color: .black.opacity(0.42), radius: 0, x: 0, y: size * 0.03)
                .frame(height: size * 1.18)
                .background {
                    Capsule().fill(bloom).blur(radius: size * 0.34).padding(.vertical, size * 0.12).padding(.horizontal, -size * 0.04)
                }
                .background {
                    if !still && shown > 0 && shown < 1 {
                        Text(text).font(.custom(name, fixedSize: size)).foregroundStyle(tint).lineLimit(1).fixedSize()
                            .offset(x: -size * 0.045 * lag, y: size * 0.14 * lag).opacity(0.65 * lag)
                    }
                }
                .offset(y: dy).opacity(shown * (0.72 + 0.28 * focus))
        }
    }

    func backing(_ phrase: CinePhrase, lanes: Int, _ f: CineFrame) -> some View {
        let words = Array(lines[phrase.line].words[phrase.range])
        let ems = words.reduce(0.0) { $0 + serifEm($1.text) + 0.32 }
        let band = 0.30 / Double(max(lanes, 1))
        let height = max(1, f.vh - 64)
        let size = max(14, min(58 * f.scale, height * band * 0.59, f.vw * 0.82 / max(ems, 0.1)).rounded())
        let fade = Cine.smooth((phrase.finish - f.pos) / 0.28)
        return HStack(spacing: size * 0.32) {
            ForEach(words.indices, id: \.self) { i in
                let progress = (f.pos - words[i].start + 0.12) / 0.30
                let enter = letters ? 1 : Cine.smooth(progress)
                let lift = still ? 0 : (1 - enter) * size * 0.18
                Group {
                    if letters {
                        RisingWord(text: words[i].text.lowercased(), font: .custom(Fonts.serif, fixedSize: size), size: size,
                                   color: tint, progress: progress)
                    } else {
                        Text(words[i].text.lowercased()).font(.custom(Fonts.serif, fixedSize: size)).foregroundStyle(tint)
                            .lineLimit(1).fixedSize()
                    }
                }.offset(y: lift).opacity(enter * fade)
            }
        }.frame(width: f.vw, height: f.vh * band)
            .position(x: f.vw / 2, y: f.vh * (0.65 + band * Double(phrase.lane)) + f.vh * band / 2)
    }

    func serifEm(_ text: String) -> Double { Fonts.em(text, serif: true) / 1.14 }

    // MARK: Chrome

    var chrome: some View {
        HStack(spacing: 10) {
            Button("Exit Cinema", systemImage: "chevron.down") { exit() }
            Text(player.info(url).title + " — " + player.info(url).artist)
                .font(.caption).foregroundStyle(.white.opacity(0.75)).lineLimit(1)
            Spacer(minLength: 0)
            Menu {
                Picker("Scene", selection: $selection) {
                    ForEach(CinemaScene.allCases, id: \.self) { scene in
                        Text(scene.name).tag(scene)
                    }
                }.pickerStyle(.menu)
                Picker("Lyrics", selection: $style) {
                    ForEach(CineType.allCases, id: \.self) { Text($0.rawValue).tag($0) }
                }.pickerStyle(.menu)
                Picker("Look", selection: $look) {
                    ForEach(CineLook.allCases, id: \.self) { Text($0.rawValue).tag($0) }
                }.pickerStyle(.menu)
                Toggle("Widescreen", isOn: $wide)
                Button("Lyrics", systemImage: "quote.bubble", action: showLyrics)
            } label: {
                Label("Cinema settings, " + selection.name, systemImage: "film.stack")
            }
            if !still {
                Button(letterRise ? "Letter rise on" : "Letter rise off", systemImage: letterRise ? "textformat.abc" : "textformat.abc.dottedunderline") {
                    letterRise.toggle()
                }
            }
        }.labelStyle(.iconOnly).glassButtons().controlSize(.regular).padding(.horizontal, 14).padding(.vertical, 8)
            .background(LinearGradient(colors: [.black.opacity(0.55), .clear], startPoint: .top, endPoint: .bottom).ignoresSafeArea())
            .opacity(hud ? 1 : 0).allowsHitTesting(hud)
    }

    private func stepScene(_ delta: Int) {
        let options = CinemaScene.allCases
        let current = selection.resolve(seed: seed, seconds: player.position, lines: lines, reduced: still)
        let count = options.count - 1
        selection = options[1 + (current.rawValue - 1 + delta + count) % count]
    }

    var transport: some View {
        VStack(spacing: 8) {
            HStack(spacing: 10) {
                Button("Previous scene", systemImage: "chevron.left") { stepScene(-1) }
                Menu {
                    Picker("Scene", selection: $selection) {
                        ForEach(CinemaScene.allCases, id: \.self) { Text($0.name).tag($0) }
                    }.pickerStyle(.inline)
                } label: {
                    Text(selection.name).font(.subheadline.weight(.semibold))
                        .frame(minWidth: 98, minHeight: 36)
                }
                Button("Next scene", systemImage: "chevron.right") { stepScene(1) }
            }.labelStyle(.iconOnly).glassButtons()
            Scrubber(player: player)
            HStack(spacing: 34) {
                Button("Previous", systemImage: "backward.fill") { player.skip(-1) }
                Button(player.playing ? "Pause" : "Play", systemImage: player.playing ? "pause.fill" : "play.fill") { player.toggle() }
                    .font(.system(size: 28, weight: .semibold)).frame(width: 56, height: 56).pearGlass(Circle(), interactive: true)
                Button("Next", systemImage: "forward.fill") { player.skip(1) }
            }.labelStyle(.iconOnly).font(.title2).buttonStyle(.plain)
        }.padding(.horizontal, 28).padding(.top, 20)
            .background(LinearGradient(colors: [.clear, .black.opacity(0.6)], startPoint: .top, endPoint: .bottom).ignoresSafeArea())
            .opacity(hud ? 1 : 0).allowsHitTesting(hud)
    }

}
