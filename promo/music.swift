// Original 30 s promo track, synthesized from scratch: 120 BPM, C major, I–V–vi–IV.
//
//   swift promo/music.swift <out.wav>            render, then run the level checks
//   swift promo/music.swift --analyze <in.wav>   run the level checks only
//
// The checks exit with status 1 if any of them fails.

import AVFoundation
import Foundation

let sampleRate = 48_000.0
let length = 30.0
let frameCount = Int(sampleRate * length)
let beat = 0.5
let bar = 2.0
// Scene changes in the video. Each one gets a hit; the half beat before it gets a fill.
let accents: [Double] = [0, 4, 8, 12, 16, 20, 24, 27]
let finalHit = 27.0
let ceilingDB = -1.5
let targetBodyRMSDB = -15.0

func midiHz(_ m: Double) -> Double { 440 * pow(2, (m - 69) / 12) }
func dB(_ x: Double) -> Double { 20 * log10(max(x, 1e-9)) }
func onePole(_ cutoff: Double) -> Float { Float(1 - exp(-2 * .pi * cutoff / sampleRate)) }

// Seeded so every render is identical.
struct Noise {
    var state: UInt64
    mutating func next() -> Float {
        state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
        return Float(Double(Int64(bitPattern: state) >> 11) / Double(1 << 52))
    }
}

var seedCounter: UInt64 = 0
func freshNoise() -> Noise {
    seedCounter += 1
    return Noise(state: seedCounter &* 0x9E37_79B9_7F4A_7C15)
}

final class Bus {
    var l = [Float](repeating: 0, count: frameCount)
    var r = [Float](repeating: 0, count: frameCount)

    /// Adds `dur` seconds of `voice(timeSinceStart)` starting at `start`, panned -1...1.
    func add(at start: Double, dur: Double, pan: Double = 0, gain: Double, _ voice: (Double) -> Float) {
        let first = Int((start * sampleRate).rounded())
        let count = Int((dur * sampleRate).rounded())
        let gl = Float(cos((pan + 1) * .pi / 4) * gain)
        let gr = Float(sin((pan + 1) * .pi / 4) * gain)
        for i in 0..<count {
            let n = first + i
            guard n >= 0, n < frameCount else { continue }
            let s = voice(Double(i) / sampleRate)
            l[n] += s * gl
            r[n] += s * gr
        }
    }
}

// One cycle of a band-limited, slightly softened sawtooth.
let tableSize = 4096
let sawTable: [Float] = (0..<tableSize).map { i in
    let x = Double(i) / Double(tableSize) * 2 * .pi
    var s = 0.0
    for k in 1...24 { s += sin(Double(k) * x) / Double(k) * exp(-Double(k) / 14) }
    return Float(s * 0.6)
}

func saw(_ phase: Double) -> Float {
    let p = (phase - floor(phase)) * Double(tableSize)
    let i = Int(p)
    let frac = Float(p - Double(i))
    return sawTable[i] * (1 - frac) + sawTable[(i + 1) % tableSize] * frac
}

// MARK: - Instruments

func kick(_ bus: Bus, at t: Double, gain: Double) {
    bus.add(at: t, dur: 0.45, gain: gain) { x in
        let phase = 48 * x + 120 * 0.035 * (1 - exp(-x / 0.035))
        let env = min(1, x / 0.002) * exp(-x / 0.22)
        return Float(sin(2 * .pi * phase) * env)
    }
}

func clap(_ bus: Bus, at t: Double, gain: Double) {
    var noise = freshNoise()
    var low: Float = 0, band: Float = 0
    let lowCoef = onePole(900), bandCoef = onePole(5000)
    bus.add(at: t, dur: 0.3, gain: gain) { x in
        let raw = noise.next()
        low += lowCoef * (raw - low)
        band += bandCoef * ((raw - low) - band)
        var env = 0.0
        for burst in [0.0, 0.011, 0.022] where x >= burst {
            env = max(env, exp(-(x - burst) / 0.004))
        }
        if x > 0.022 { env = max(env, 0.7 * exp(-(x - 0.022) / 0.09)) }
        return band * Float(env)
    }
}

func hat(_ bus: Bus, at t: Double, gain: Double, decay: Double, pan: Double) {
    var noise = freshNoise()
    var low: Float = 0
    let coef = onePole(7000)
    bus.add(at: t, dur: decay * 6, pan: pan, gain: gain) { x in
        let raw = noise.next()
        low += coef * (raw - low)
        return (raw - low) * Float(min(1, x / 0.0008) * exp(-x / decay))
    }
}

func crash(_ bus: Bus, at t: Double, gain: Double, decay: Double) {
    for pan in [-0.7, 0.7] {
        var noise = freshNoise()
        var low: Float = 0
        let coef = onePole(4000)
        bus.add(at: t, dur: decay * 5, pan: pan, gain: gain) { x in
            let raw = noise.next()
            low += coef * (raw - low)
            return (raw - low) * Float(min(1, x / 0.001) * exp(-x / decay))
        }
    }
}

func impact(_ bus: Bus, at t: Double, gain: Double, decay: Double) {
    bus.add(at: t, dur: decay * 5, gain: gain) { x in
        let phase = 38 * x + 52 * 0.08 * (1 - exp(-x / 0.08))
        return Float(sin(2 * .pi * phase) * min(1, x / 0.002) * exp(-x / decay))
    }
}

/// Filtered noise that swells over `len` seconds and stops exactly at `t`.
func riser(_ bus: Bus, endingAt t: Double, len: Double, gain: Double) {
    for pan in [-0.5, 0.5] {
        var noise = freshNoise()
        var low: Float = 0
        bus.add(at: t - len, dur: len, pan: pan, gain: gain) { x in
            let p = x / len
            low += onePole(300 + 9000 * p * p) * (noise.next() - low)
            let tail = min(1, (len - x) / 0.003)
            return low * Float(pow(p, 2.5) * tail)
        }
    }
}

func pad(_ bus: Bus, notes: [Double], at t: Double, dur: Double, gain: Double, decay: Double, cutoff: Double) {
    for note in notes {
        for (detune, pan) in [(-0.08, -0.5), (0.08, 0.5)] {
            let hz = midiHz(note + detune)
            var low: Float = 0, low2: Float = 0
            let coef = onePole(cutoff)
            bus.add(at: t, dur: dur, pan: pan, gain: gain) { x in
                low += coef * (saw(hz * x) - low)
                low2 += coef * (low - low2)
                let env = min(1, x / 0.015) * exp(-x / decay) * min(1, (dur - x) / 0.12)
                return low2 * Float(env)
            }
        }
    }
}

func bass(_ bus: Bus, note: Double, at t: Double, dur: Double, gain: Double, decay: Double) {
    let hz = midiHz(note)
    var low: Float = 0, low2: Float = 0
    let coef = onePole(650)
    bus.add(at: t, dur: dur, gain: gain) { x in
        low += coef * (saw(hz * x) - low)
        low2 += coef * (low - low2)
        let sub = Float(sin(2 * .pi * hz * x)) * 0.6
        let env = min(1, x / 0.003) * (0.7 + 0.3 * exp(-x / 0.06)) * exp(-x / decay) * min(1, (dur - x) / 0.02)
        return (low2 + sub) * Float(env)
    }
}

func pluck(_ bus: Bus, note: Double, at t: Double, gain: Double, pan: Double, decay: Double) {
    let w = 2 * .pi * midiHz(note)
    bus.add(at: t, dur: decay * 6, pan: pan, gain: gain) { x in
        let tone = sin(w * x) + 0.35 * sin(2 * w * x) * exp(-x / 0.05) + 0.12 * sin(3 * w * x) * exp(-x / 0.03)
        return Float(tone * min(1, x / 0.002) * exp(-x / decay))
    }
}

// MARK: - Arrangement

let progression: [(chord: [Double], root: Double)] = [
    ([60, 64, 67], 36),  // C
    ([59, 62, 67], 43),  // G
    ([60, 64, 69], 45),  // Am
    ([60, 65, 69], 41),  // F
]
// The hook: the same 16th-note shape over every chord. -1 is a rest.
let arpPattern = [0, 2, 1, 3, -1, 2, 1, 0, 2, -1, 3, 2, 1, -1, 2, 3]

func render() -> (l: [Float], r: [Float]) {
    let drums = Bus(), tonal = Bus(), fx = Bus()

    for i in 0..<Int(finalHit / beat) {
        let t = Double(i) * beat
        kick(drums, at: t, gain: 0.9)
        if i % 2 == 1 { clap(drums, at: t, gain: 0.55) }
        hat(drums, at: t, gain: 0.10, decay: 0.025, pan: 0.25)
        hat(drums, at: t + beat / 2, gain: 0.20, decay: 0.05, pan: 0.25)
    }

    for barIndex in 0..<Int(ceil(finalHit / bar)) {
        let start = Double(barIndex) * bar
        let end = min(start + bar, finalHit)
        let (chord, root) = progression[barIndex % 4]
        pad(tonal, notes: chord, at: start, dur: end - start, gain: 0.09, decay: 6, cutoff: 2200)

        for k in 0..<8 {
            let t = start + Double(k) * 0.25
            guard t < end else { break }
            bass(tonal, note: root + (k % 4 == 3 ? 12 : 0), at: t, dur: 0.22, gain: 0.32, decay: 1)
        }

        let tones = chord.map { $0 + 12 } + [chord[0] + 24]
        for (step, index) in arpPattern.enumerated() where index >= 0 {
            let t = start + Double(step) * 0.125
            guard t < end else { break }
            pluck(tonal, note: tones[index], at: t, gain: 0.13, pan: step % 2 == 0 ? -0.35 : 0.35, decay: 0.16)
        }
    }

    for a in accents {
        let isFinal = a == finalHit
        let chord = isFinal ? [60.0, 64, 67] : progression[Int(a / bar) % 4].chord
        impact(fx, at: a, gain: 0.55, decay: isFinal ? 0.7 : 0.4)
        crash(fx, at: a, gain: 0.16, decay: isFinal ? 1.6 : 0.9)
        pad(fx, notes: chord.map { $0 + 12 }, at: a, dur: isFinal ? 3 : 0.6, gain: 0.07,
            decay: isFinal ? 0.9 : 0.12, cutoff: 5000)
        guard a > 0 else { continue }
        riser(fx, endingAt: a, len: beat, gain: 0.10)
        for (k, g) in [0.12, 0.18, 0.26].enumerated() {
            clap(fx, at: a - 0.375 + Double(k) * 0.125, gain: g)
        }
    }

    // Final logo chord: rings out from 27.0 to the end.
    kick(fx, at: finalHit, gain: 0.9)
    pad(fx, notes: [48, 55, 60, 64, 67, 72], at: finalHit, dur: length - finalHit, gain: 0.08, decay: 1.0, cutoff: 3000)
    bass(fx, note: 36, at: finalHit, dur: length - finalHit, gain: 0.35, decay: 0.8)
    for (k, note) in [72.0, 76, 79, 84].enumerated() {
        pluck(fx, note: note, at: finalHit + Double(k) * 0.06, gain: 0.12, pan: k % 2 == 0 ? -0.3 : 0.3, decay: 0.5)
    }

    var l = [Float](repeating: 0, count: frameCount)
    var r = l
    for n in 0..<frameCount {
        let t = Double(n) / sampleRate
        let g = Float(tonalGain(t))
        l[n] = drums.l[n] + fx.l[n] + tonal.l[n] * g
        r[n] = drums.r[n] + fx.r[n] + tonal.r[n] * g
    }
    return (l, r)
}

/// Sidechain pump from the kick, plus a short dip just before each accent so the hit stands out.
func tonalGain(_ t: Double) -> Double {
    guard t < finalHit else { return 1 }
    var g = 1 - 0.45 * exp(-t.truncatingRemainder(dividingBy: beat) / 0.09)
    for a in accents where a > 0 {
        let d = a - t
        if d > 0, d <= 0.125 { g *= 0.3 + 0.7 * min(1, max(0, (d - 0.12) / 0.005)) }
    }
    return g
}

/// Look-ahead peak limiter: gain ramps down over 2 ms before a peak and recovers over 150 ms.
func limit(_ l: [Float], _ r: [Float], gain: Float) -> (l: [Float], r: [Float]) {
    let ceiling = Float(pow(10, ceilingDB / 20))
    let attack = Float(1 / (0.002 * sampleRate)), release = Float(1 / (0.15 * sampleRate))
    var g = (0..<frameCount).map { n in min(1, ceiling / max(abs(l[n] * gain), abs(r[n] * gain), 1e-9)) }
    for n in stride(from: frameCount - 2, through: 0, by: -1) { g[n] = min(g[n], g[n + 1] + attack) }
    for n in 1..<frameCount { g[n] = min(g[n], g[n - 1] + release) }
    let out = { (x: [Float]) in (0..<frameCount).map { n in max(-ceiling, min(ceiling, x[n] * gain * g[n])) } }
    return (out(l), out(r))
}

func rms(_ l: [Float], _ r: [Float], from a: Double, to b: Double) -> Double {
    let lo = max(0, Int(a * sampleRate)), hi = min(frameCount, Int(b * sampleRate))
    guard hi > lo else { return 0 }
    var sum = 0.0
    for n in lo..<hi { sum += Double(l[n] * l[n] + r[n] * r[n]) }
    return sqrt(sum / Double(2 * (hi - lo)))
}

func master(_ mix: (l: [Float], r: [Float])) -> (l: [Float], r: [Float]) {
    let target = pow(10, targetBodyRMSDB / 20)
    var gain = Float(target / rms(mix.l, mix.r, from: 0, to: 26))
    var out = limit(mix.l, mix.r, gain: gain)
    // The limiter takes a little level off; correct once for it.
    gain *= Float(target / rms(out.l, out.r, from: 0, to: 26))
    out = limit(mix.l, mix.r, gain: gain)

    let fadeIn = Int(0.010 * sampleRate), fadeOut = Int(0.8 * sampleRate)
    for n in 0..<frameCount {
        var f: Float = 1
        if n < fadeIn { f = Float(n) / Float(fadeIn) }
        let left = frameCount - 1 - n
        if left < fadeOut { f *= Float(left) / Float(fadeOut) }
        out.l[n] *= f
        out.r[n] *= f
    }
    return out
}

func writeWav(_ url: URL, _ l: [Float], _ r: [Float]) throws {
    var data = Data()
    func u32(_ v: UInt32) { withUnsafeBytes(of: v.littleEndian) { data.append(contentsOf: $0) } }
    func u16(_ v: UInt16) { withUnsafeBytes(of: v.littleEndian) { data.append(contentsOf: $0) } }
    let bytes = UInt32(frameCount * 4)
    data.append(contentsOf: Array("RIFF".utf8)); u32(36 + bytes)
    data.append(contentsOf: Array("WAVEfmt ".utf8)); u32(16)
    u16(1); u16(2); u32(UInt32(sampleRate)); u32(UInt32(sampleRate) * 4); u16(4); u16(16)
    data.append(contentsOf: Array("data".utf8)); u32(bytes)
    data.reserveCapacity(data.count + Int(bytes))
    for n in 0..<frameCount {
        for s in [l[n], r[n]] { u16(UInt16(bitPattern: Int16((s * 32767).rounded()))) }
    }
    try data.write(to: url)
}

// MARK: - Level checks

func analyze(_ url: URL) throws -> Bool {
    let file = try AVAudioFile(forReading: url)
    let format = file.processingFormat
    let frames = AVAudioFrameCount(file.length)
    guard let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: frames) else { return false }
    try file.read(into: buffer)
    let settings = file.fileFormat.settings
    let bits = settings[AVLinearPCMBitDepthKey] as? Int ?? 0
    print("File: \(url.path)")
    print(String(format: "Format: %.0f Hz, %d ch, %d-bit PCM; %lld frames = %.4f s",
                 file.fileFormat.sampleRate, format.channelCount, bits, file.length,
                 Double(file.length) / file.fileFormat.sampleRate))
    var ok = true
    func check(_ pass: Bool, _ what: String) {
        print("\(pass ? "PASS" : "FAIL"): \(what)")
        ok = ok && pass
    }
    check(file.fileFormat.sampleRate == sampleRate && format.channelCount == 2 && Int(file.length) == frameCount,
          "48 kHz stereo, exactly 30.0 s")
    guard format.channelCount == 2, Int(file.length) == frameCount, let ch = buffer.floatChannelData else {
        return false
    }
    let l = Array(UnsafeBufferPointer(start: ch[0], count: frameCount))
    let r = Array(UnsafeBufferPointer(start: ch[1], count: frameCount))

    func peak(from a: Double, to b: Double) -> Double {
        let lo = Int(a * sampleRate), hi = min(frameCount, Int(b * sampleRate))
        var p: Float = 0
        for n in lo..<hi { p = max(p, abs(l[n]), abs(r[n])) }
        return Double(p)
    }

    print("\nBar  Time         RMS dBFS  Peak dBFS")
    var barRMS: [Double] = []
    for i in 0..<15 {
        let a = Double(i) * bar
        let v = dB(rms(l, r, from: a, to: a + bar))
        if i < 13 { barRMS.append(v) }
        print(String(format: "%3d  %4.1f-%4.1f s  %8.2f  %9.2f", i + 1, a, a + bar, v, dB(peak(from: a, to: a + bar))))
    }
    let body = dB(rms(l, r, from: 0, to: 26))
    let overallPeak = dB(peak(from: 0, to: length))
    let spread = barRMS.max()! - barRMS.min()!
    let worst = barRMS.map { abs($0 - body) }.max()!
    print(String(format: "\nBody RMS (0-26 s): %.2f dBFS; bars 1-13 spread %.2f dB, max deviation from body %.2f dB",
                 body, spread, worst))
    print(String(format: "Overall peak: %.2f dBFS", overallPeak))
    print(String(format: "Last 50 ms RMS: %.1f dBFS", dB(rms(l, r, from: length - 0.05, to: length))))

    print("\nAccent  RMS 100 ms before  RMS 100 ms after  Delta")
    var accentsOK = true
    for a in accents {
        let after = dB(rms(l, r, from: a, to: a + 0.1))
        if a == 0 {
            print(String(format: "%5.1f s  %@  %16.2f    n/a", a, "n/a".padding(toLength: 17, withPad: " ", startingAt: 0), after))
            continue
        }
        let before = dB(rms(l, r, from: a - 0.1, to: a))
        accentsOK = accentsOK && after > before + 3
        print(String(format: "%5.1f s  %17.2f  %16.2f  %+5.2f", a, before, after, after - before))
    }
    print("")
    check(overallPeak <= -1.0, "peak <= -1.0 dBFS")
    check(worst <= 3, "bars 1-13 within +-3 dB of body RMS")
    check(body >= -16 && body <= -14, "body RMS in -16...-14 dBFS")
    check(accentsOK, "every accent is at least 3 dB louder than the 100 ms before it")
    return ok
}

// MARK: - Main

let args = Array(CommandLine.arguments.dropFirst())
do {
    let path: String
    if args.count == 2, args[0] == "--analyze" {
        path = args[1]
    } else if args.count == 1, !args[0].hasPrefix("-") {
        path = args[0]
        let out = master(render())
        try writeWav(URL(fileURLWithPath: path), out.l, out.r)
    } else {
        FileHandle.standardError.write("usage: swift music.swift <out.wav> | --analyze <in.wav>\n".data(using: .utf8)!)
        exit(2)
    }
    exit(try analyze(URL(fileURLWithPath: path)) ? 0 : 1)
} catch {
    FileHandle.standardError.write("error: \(error)\n".data(using: .utf8)!)
    exit(1)
}
