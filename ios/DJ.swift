import AVFoundation
import SwiftUI

enum DJAnalysis {
    static func read(_ url: URL, tail: Bool) -> DJWindow {
        let empty = DJWindow([], tail: tail)
        guard let file = try? AVAudioFile(forReading: url) else { return empty }
        let format = file.processingFormat
        let count = min(file.length, Int64(format.sampleRate * 16))
        guard count > 0, let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: UInt32(count)) else { return empty }
        if tail { file.framePosition = file.length - count }
        do { try file.read(into: buffer, frameCount: UInt32(count)) } catch { return empty }
        guard let samples = buffer.floatChannelData else { return empty }
        var levels = [Double]()
        let size = max(1, Int(format.sampleRate / 100))
        let channels = min(2, Int(format.channelCount))
        for start in stride(from: 0, to: Int(buffer.frameLength) - size + 1, by: size) {
            var sum: Float = 0
            for channel in 0..<channels {
                let data = samples[channel]
                for i in start..<(start + size) { sum += data[i] * data[i] }
            }
            levels.append(sqrt(Double(sum) / Double(size * channels)))
        }
        return DJWindow(levels, tail: tail)
    }
}

/// Convert each deck to the shared stereo format before applying its own filters and delay.
final class DJDeck {
    let input = AVAudioMixerNode()
    let filter = AVAudioUnitEQ(numberOfBands: 2)
    let echo = AVAudioUnitDelay()
    let output = AVAudioMixerNode()

    func install(_ engine: AVAudioEngine, bus: AVAudioMixerNode, format: AVAudioFormat) {
        engine.attach(input)
        engine.attach(filter)
        engine.attach(echo)
        engine.attach(output)
        engine.connect(input, to: filter, format: format)
        engine.connect(filter, to: echo, format: format)
        engine.connect(echo, to: output, format: format)
        engine.connect(output, to: bus, format: format)
        filter.bands[0].filterType = .highPass
        filter.bands[1].filterType = .lowPass
        echo.feedback = 36
        echo.lowPassCutoff = 5200
        clear()
    }

    func clear() {
        output.outputVolume = 1
        for band in filter.bands { band.bypass = true }
        echo.wetDryMix = 0
        echo.bypass = true
    }

    func render(_ style: DJStyle, incoming: Bool, t: Float, gain: Float) {
        var high: Float = 20
        var low: Float = 20000
        var level = gain
        switch style {
        case .bass:
            let swap = min(1, max(0, (t - 0.43) / 0.14))
            high = 20 * pow(14, incoming ? 1 - swap : swap)
        case .sweep:
            if incoming { low = 550 * pow(36, t) }
            else { high = 20 * pow(95, t) }
        case .rise:
            let drop = min(1, max(0, (t - 0.72) / 0.12))
            if incoming {
                high = 20 * pow(28, 1 - drop)
                level *= 0.55 + 0.45 * drop
            } else {
                high = 20 * pow(120, min(1, t / 0.8))
                level = (1 - drop) * (1 - 0.3 * t)
            }
        case .echo:
            if !incoming {
                echo.wetDryMix = min(100, t * 180)
                high = 20 * pow(20, t)
            }
        default: break
        }
        filter.bands[0].frequency = high
        filter.bands[0].bypass = high <= 20
        filter.bands[1].frequency = low
        filter.bands[1].bypass = low >= 19999
        output.outputVolume = level
    }
}
