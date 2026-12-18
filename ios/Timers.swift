import SwiftUI

/// What a sleep timer waits for: a number of minutes, or the end of the song that is playing.
enum SleepChoice: Hashable {
    case minutes(Int)
    case endOfSong
}

/// A running sleep timer. `until` is nil for "End of song", which ends with the track.
struct SleepState: Equatable {
    let choice: SleepChoice
    let until: Date?
}

/// A-B loop bounds in seconds. The loop is active once both ends are set and at least half a second apart.
struct ABLoop: Equatable {
    let a: Double
    let b: Double
}

extension Player {
    /// A sleep timer fades the volume over this many seconds before it pauses playback.
    static let sleepFadeSeconds = 10.0

    /// The A-B loop in effect, if any. Scheduling and the playhead live in PearMusic.swift.
    var activeLoop: ABLoop? {
        guard let a = loopStart, let b = loopEnd, b - a >= 0.5, duration > 0 else { return nil }
        return ABLoop(a: a, b: b)
    }

    /// True when the sleep timer is waiting for the current song to finish.
    var sleepAtSongEnd: Bool { sleepTimer.map { $0.until == nil } ?? false }

    // MARK: Sleep timer

    func startSleep(_ choice: SleepChoice) {
        sleepTask?.cancel()
        var until: Date?
        if case .minutes(let minutes) = choice {
            until = Date().addingTimeInterval(Double(minutes) * 60)
        }
        sleepTimer = SleepState(choice: choice, until: until)
        sleepTask = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(200))
                guard let self, !Task.isCancelled, self.sleepTimer != nil else { return }
                self.sleepTick()
            }
        }
    }

    /// Turns the sleep timer off and restores full volume.
    func cancelSleep() {
        sleepTask?.cancel()
        sleepTask = nil
        sleepTimer = nil
        fadeGain = 1
    }

    func sleepTick() {
        guard let timer = sleepTimer else { return }
        if let until = timer.until {
            let remaining = until.timeIntervalSinceNow
            if remaining <= 0 {
                sleepFinished()
            } else {
                fade(remaining)
            }
        } else {
            fade(duration - position)
        }
    }

    /// Ramps the output down across the last `sleepFadeSeconds`. Only applies while playing locally.
    private func fade(_ remaining: Double) {
        guard playing, remaining <= Player.sleepFadeSeconds else { return }
        fadeGain = Float(max(0, remaining) / Player.sleepFadeSeconds)
    }

    /// Pauses (locally or on a paired Mac) and clears the timer.
    private func sleepFinished() {
        let audible = devices.active != nil ? devices.state?.playing == true : playing
        cancelSleep()
        if audible { toggle() }
    }

    // MARK: A-B loop

    /// Sets loop point A at the playhead. A later B that no longer sits after A is dropped.
    func setLoopStart() {
        guard duration > 0 else { return }
        let here = position
        var end = loopEnd
        if let current = end, current - here < 0.5 { end = nil }
        updateLoop(start: here, end: end)
    }

    /// Sets loop point B at the playhead. A must already be set.
    func setLoopEnd() {
        guard duration > 0 else { return }
        let here = min(position, duration)
        guard let start = loopStart else { return }
        guard here - start >= 0.5 else {
            error = "Point B has to come at least half a second after A."
            return
        }
        updateLoop(start: start, end: here)
    }

    func clearLoop() {
        updateLoop(start: nil, end: nil)
    }

    /// Stores new loop points and restarts the schedule when the loop starts, changes or stops.
    /// Playback continues from the playhead; the scheduler moves it back into the loop when needed.
    private func updateLoop(start: Double?, end: Double?) {
        let wasLooping = activeLoop != nil
        let here = position
        loopStart = start
        loopEnd = end
        guard wasLooping || activeLoop != nil else { return }
        account()
        schedule(here, run: playing)
    }
}

/// Sleep timer and A-B loop controls for the Now Playing menu.
struct PlaybackMenu: View {
    @ObservedObject var player: Player

    var body: some View {
        Menu {
            Menu {
                ForEach([15, 30, 45, 60], id: \.self) { minutes in
                    let choice = SleepChoice.minutes(minutes)
                    Button { player.startSleep(choice) } label: {
                        Label("\(minutes) minutes", systemImage: player.sleepTimer?.choice == choice ? "checkmark" : "timer")
                    }
                }
                Button { player.startSleep(.endOfSong) } label: {
                    Label("End of song", systemImage: player.sleepTimer?.choice == .endOfSong ? "checkmark" : "stop.circle")
                }
                if player.sleepTimer != nil {
                    Button(role: .destructive) { player.cancelSleep() } label: {
                        Label("Turn off", systemImage: "xmark.circle")
                    }
                }
            } label: {
                Label("Sleep timer", systemImage: "moon.zzz")
            }
            Menu {
                Button { player.setLoopStart() } label: {
                    Label("Set A here", systemImage: "a.circle")
                }
                Button { player.setLoopEnd() } label: {
                    Label("Set B here", systemImage: "b.circle")
                }
                .disabled(player.loopStart == nil)
                if player.loopStart != nil || player.loopEnd != nil {
                    Button(role: .destructive) { player.clearLoop() } label: {
                        Label("Clear loop", systemImage: "xmark.circle")
                    }
                }
            } label: {
                Label("A-B loop", systemImage: "repeat.1")
            }
        } label: {
            Image(systemName: "ellipsis.circle")
                .accessibilityLabel("Playback options")
        }
        .labelStyle(.titleAndIcon)
        .disabled(player.current == nil)
    }
}

/// Glass capsules for an armed sleep timer (with its countdown) and an active A-B loop.
struct PlaybackStatus: View {
    @ObservedObject var player: Player

    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { context in
            PearGlassGroup(spacing: 8) {
                HStack(spacing: 8) {
                    if let timer = player.sleepTimer {
                        capsule(sleepText(timer, now: context.date), icon: "moon.zzz.fill")
                    }
                    if player.activeLoop != nil {
                        capsule("A-B", icon: "repeat.1")
                    }
                }
            }
        }
    }

    private func capsule(_ text: String, icon: String) -> some View {
        Label(text, systemImage: icon)
            .font(.caption.weight(.bold))
            .monospacedDigit()
            .padding(.horizontal, 12)
            .padding(.vertical, 7)
            .pearGlass(Capsule())
    }

    private func sleepText(_ timer: SleepState, now: Date) -> String {
        guard let until = timer.until else { return "End of song" }
        let left = max(0, Int(until.timeIntervalSince(now).rounded(.up)))
        return String(format: "%d:%02d", left / 60, left % 60)
    }
}
