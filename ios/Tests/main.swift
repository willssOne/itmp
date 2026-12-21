import Foundation

let csv = Data("Track Name,Artist Name(s)\r\n\"Title, part 1\",Artist;Other\r\n".utf8)
let rows = try PlaylistImport.rows(csv, json: false)
precondition(rows.count == 1 && rows[0].title == "Title, part 1" && rows[0].artist == "Artist")
let export = Data(#"{"playlists":[{"items":[{"track":{"trackName":"Song","artistName":"Band"}}]}]}"#.utf8)
let items = try PlaylistImport.rows(export, json: true)
precondition(items.count == 1 && items[0].artist == "Band")
precondition(PlaylistImport.normalized("Oné - two") == "onetwo")
let json = Data(#"{"title":"Test","artist":"Band","album":"","lyrics":"[00:02.30] First line\n[00:07.00] Next","lines":[{"t":2.3,"words":[[2.3,2.4],[2.5,2.7]]}],"plays":4,"liked":true}"#.utf8)
let details = try JSONDecoder().decode(Details.self, from: json)
let lines = Lyric.parse(details)
precondition(lines.count == 2 && lines[0].starts == [2.3,2.5] && lines[1].time == 7)
let song = URL(fileURLWithPath: "/Music/Artist - Song.m4a")
precondition(song.sidecar.key == "Artist - Song.m4a.pear.json")
let saved = try JSONEncoder().encode(History())
let restored = try JSONDecoder().decode(History.self, from: saved)
precondition(restored.gains.count == 10)
precondition(splitArtists("Yeat, Drake & Future feat. Kodak") == ["Yeat", "Drake", "Future", "Kodak"])
precondition(splitArtists("Lil Uzi Vert") == ["Lil Uzi Vert"] && splitArtists("").isEmpty)
let cine = Cine.lines(details)
precondition(cine.count == 2 && cine[0].timed && cine[0].words[1].start == 2.5 && !cine[1].timed)
precondition(cine[1].words[0].start == 7 && cine[1].words[0].end > 7)
let backing = Details(title: "B", artist: "B", lyrics: "[00:01.00] one two three\n[00:02.00] (oh yeah)\n[00:08.00] later")
let echo = Cine.lines(backing)
precondition(echo[1].backing && !echo[0].backing)
let plan = Cine.schedule(echo)
precondition(plan.count == 1 && plan[0].phrase.range == 0..<2 && plan[0].lanes == 1)
precondition(Cine.active(plan, 2.5).phrases.count == 1 && Cine.active(plan, 20).phrases.isEmpty)
precondition(Cine.lead(echo, 2.5)?.index == 0 && Cine.lead(echo, 8.5)?.index == 2 && Cine.lead(echo, 30) == nil)
precondition(Cine.intro(0, first: 0.3) == 0 && Cine.intro(0, first: 4) == 0.9 && Cine.intro(38, first: 4) == 0)
precondition(Cine.fit([4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4], preferred: 80, width: 500, height: 160) < 40)
precondition(Cine.fit([2, 3], preferred: 80, width: 800, height: 400) == 80)
precondition(restored.following == nil)

precondition(Details.inferred(song).artist == "Artist")
precondition(Details.inferred(URL(fileURLWithPath: "/02-Morning-mudd.mp3")).title == "Morning mudd")
let recording = Details(title: "Kant changë", artist: "Yeat", album: "Up 2 Më")
func candidate(_ artist: String, _ album: String, _ duration: Double, _ text: String) -> Recording {
    Recording(trackName: "Kant change", artistName: artist, albumName: album, duration: duration, syncedLyrics: text)
}
let correct = candidate("Yeat", "Up 2 Me", 130, "[00:01] Yes")
let wrong = [candidate("Other", "", 129, "[00:01] No"), candidate("Yeat", "", 145, "[00:01] Live"),
             candidate("Yeat", "", 129, "untimed")]
precondition(Recording.match(wrong, for: recording, seconds: 129) == nil)
precondition(Recording.match(wrong + [candidate("Yeat", "Other", 129, "[00:01] Mix"), correct], for: recording, seconds: 129) == correct.syncedLyrics)
precondition(Recording.match([correct, candidate("Yeat", "Up 2 Me", 130, "[00:01] Other")], for: recording, seconds: 129) == nil)
print("Pear Music catalog checks passed")

var playlists = ["Road": ["a", "missing"], "Other": ["b"]]
var draft = PlaylistDraft(original: "Road", name: " Other ", keys: playlists["Road"]!)
draft.add(["a", "c", "c", "b"])
precondition(!draft.commit(to: &playlists) && playlists["Other"] == ["b"])
draft.name = "  "
precondition(!draft.commit(to: &playlists))
draft.name = " Drive "
precondition(draft.commit(to: &playlists))
precondition(playlists == ["Drive": ["a", "missing", "c", "b"], "Other": ["b"]])

let shortMix = SongMix(length: 12, skipOutro: 80, skipIntro: 20).bounded(outgoing: 9, incoming: 6)
precondition(shortMix.length == 3 && shortMix.skipIntro == 3 && shortMix.skipOutro == 6)
var mixHistory = restored
mixHistory.setMix(shortMix, from: "a", to: "b")
let mixData = try JSONEncoder().encode(mixHistory)
let loadedMix = try JSONDecoder().decode(History.self, from: mixData)
precondition(loadedMix.mixes?["a"]?["b"] == shortMix && loadedMix.mixes?["b"] == nil)
mixHistory.setMix(nil, from: "a", to: "b")
precondition(mixHistory.mixes?.isEmpty == true)
for curve in SongMix.Curve.allCases {
    precondition(curve.gain(0) == 0 && abs(curve.gain(1) - 1) < 0.001)
}

func pulseWindow(_ interval: Int) -> DJWindow {
    DJWindow((0..<1200).map { $0 % interval == 10 ? 0.6 : 0 }, tail: false)
}
let pulse = pulseWindow(50)
precondition(pulse.beat == 0.5 && pulse.phase == 0.1)
let matched = DJPlan(.auto, from: pulse, to: pulse, seconds: 5.9)
precondition(matched.style == .bass && matched.mix.length == 6)
precondition(DJPlan(.auto, from: pulse, to: pulseWindow(70), seconds: 6).style == .echo)
let quietDJ = DJWindow(Array(repeating: 0.01, count: 500), tail: true)
let loudDJ = DJWindow(Array(repeating: 0.3, count: 500), tail: false)
precondition(DJPlan(.auto, from: quietDJ, to: loudDJ, seconds: 6).style == .rise)
precondition(DJPlan(.auto, from: loudDJ, to: loudDJ, seconds: 6).style == .cut)
precondition(DJPlan(.auto, from: quietDJ, to: quietDJ, seconds: 6).style == .sweep)
