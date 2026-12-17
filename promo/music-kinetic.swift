// Original 30 s track for the kinetic-typography promo, synthesized from scratch:
// nu-disco / funk in E Dorian at 120 BPM. Em9 – A13 vamp with a Cmaj7 – B7#9 turnaround
// into the 24 s and 27 s accents; four-on-the-floor kick, off-beat open hats, 16th shaker,
// slap-style octave bass, clavinet-ish 16th chops, synth-brass stabs on the word slams,
// and rising disco-string runs into 12 s and 24 s.
//
//   swift -O promo/music-kinetic.swift promo/build/music-kinetic.wav            render, then check
//   swift -O promo/music-kinetic.swift --analyze promo/build/music-kinetic.wav  checks only
//
// The checks exit with status 1 if any of them fails.

import AVFoundation
import Foundation

let sampleRate = 48_000.0
let length = 30.0
let frameCount = Int(sampleRate * length)
let beat = 0.5
let bar = 2.0
let step = 0.125
let finalHit = 27.0
let ceilingDB = -1.5
let targetBodyRMSDB = -15.0

// Scene changes. The video cuts exactly here.
let accents: [Double] = [0, 4, 8, 12, 16, 20, 24, 27]
// Word slams and other on-screen hits that get a brass stab. promo-kinetic.swift uses the
// same times; keep the two lists equal.
let slams: [Double] = [0.5, 2.5, 4.5, 5, 8.5, 9, 11, 13, 16.5, 20.5, 21, 21.5, 24.5, 25, 26]
// Keycaps dropping in, a quarter-beat apart: short high stabs.
let keyTicks: [Double] = [17, 17.125, 17.25]

func midiHz(_ m: Double) -> Double { 440 * pow(2, (m - 69) / 12) }
func dB(_ x: Double) -> Double { 20 * log10(max(x, 1e-9)) }

// Seeded so every render is identical.
struct Noise {
    var state: UInt64
    mutating func next() -> Double {
        state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
        return Double(Int64(bitPattern: state) >> 11) / Double(1 << 52)
    }
}

var seedCounter: UInt64 = 0
func freshNoise() -> Noise {
    seedCounter += 1
    return Noise(state: seedCounter &* 0x9E37_79B9_7F4A_7C15)
}

/// Topology-preserving state-variable filter; stays stable while the cutoff moves every sample.
struct SVF {
    var ic1 = 0.0, ic2 = 0.0
    mutating func run(_ x: Double, cutoff: Double, q: Double) -> (low: Double, band: Double, high: Double) {
        let g = tan(.pi * min(cutoff, 0.45 * sampleRate) / sampleRate)
        let k = 1 / q
        let a1 = 1 / (1 + g * (g + k)), a2 = g * a1, a3 = g * a2
        let v3 = x - ic2
        let v1 = a1 * ic1 + a2 * v3
        let v2 = ic2 + a2 * ic1 + a3 * v3
        ic1 = 2 * v1 - ic1
        ic2 = 2 * v2 - ic2
        return (v2, v1, x - k * v1 - v2)
    }
}

final class Bus {
    var l = [Float](repeating: 0, count: frameCount)
    var r = [Float](repeating: 0, count: frameCount)

    func add(at start: Double, dur: Double, gain: Double, _ voice: (Double) -> (Double, Double)) {
        let first = Int((start * sampleRate).rounded())
        for i in 0..<Int((dur * sampleRate).rounded()) {
            let n = first + i
            guard n >= 0, n < frameCount else { continue }
            let (a, b) = voice(Double(i) / sampleRate)
            l[n] += Float(a * gain)
            r[n] += Float(b * gain)
        }
    }

    func add(at start: Double, dur: Double, pan: Double, gain: Double, _ voice: (Double) -> Double) {
        let gl = cos((pan + 1) * .pi / 4), gr = sin((pan + 1) * .pi / 4)
        add(at: start, dur: dur, gain: gain) { x in
            let s = voice(x)
            return (s * gl, s * gr)
        }
    }
}

// One cycle of a band-limited, slightly softened sawtooth.
let tableSize = 4096
let sawTable: [Double] = (0..<tableSize).map { i in
    let x = Double(i) / Double(tableSize) * 2 * .pi
    var s = 0.0
    for k in 1...40 { s += sin(Double(k) * x) / Double(k) * exp(-Double(k) / 24) }
    return s * 0.6
}

func saw(_ phase: Double) -> Double {
    let p = (phase - floor(phase)) * Double(tableSize)
    let i = Int(p)
    let frac = p - Double(i)
    return sawTable[i] * (1 - frac) + sawTable[(i + 1) % tableSize] * frac
}

/// Band-limited pulse of width `duty`, as the difference of two saws.
func pulse(_ phase: Double, duty: Double) -> Double { saw(phase) - saw(phase + duty) }

// MARK: - Drums

func kick(_ bus: Bus, at t: Double, gain: Double) {
    bus.add(at: t, dur: 0.45, pan: 0, gain: gain) { x in
        let phase = 48 * x + 150 * 0.03 * (1 - exp(-x / 0.03))
        let body = tanh(2.0 * sin(2 * .pi * phase) * exp(-x / 0.2))
        let click = sin(2 * .pi * 3200 * x) * exp(-x / 0.002) * 0.3
        return (body + click) * min(1, x / 0.0008)
    }
}

/// Disco snare: a tuned body, a noise crack and a short clap layer of three quick bursts.
func snare(_ bus: Bus, at t: Double, gain: Double) {
    var nl = freshNoise(), nr = freshNoise()
    var fl = SVF(), fr = SVF()
    bus.add(at: t, dur: 0.3, gain: gain) { x in
        let tone = 0.6 * sin(2 * .pi * 200 * x) * exp(-x / 0.04)
        let claps = [0.0, 0.009, 0.019].reduce(0.0) { acc, o in acc + (x >= o ? exp(-(x - o) / 0.006) : 0) }
        let env = 0.8 * exp(-x / 0.11) + 0.6 * claps
        let a = fl.run(nl.next(), cutoff: 2200, q: 0.8).band, b = fr.run(nr.next(), cutoff: 2200, q: 0.8).band
        let att = min(1, x / 0.0006)
        return ((tone + 1.8 * a * env) * att, (tone + 1.8 * b * env) * att)
    }
}

func hat(_ bus: Bus, at t: Double, gain: Double, decay: Double, pan: Double) {
    var noise = freshNoise()
    var f = SVF()
    bus.add(at: t, dur: decay * 6, pan: pan, gain: gain) { x in
        f.run(noise.next(), cutoff: 9000, q: 0.7).high * min(1, x / 0.0006) * exp(-x / decay)
    }
}

func shaker(_ bus: Bus, at t: Double, gain: Double) {
    var noise = freshNoise()
    var f = SVF()
    bus.add(at: t, dur: 0.12, pan: 0.45, gain: gain) { x in
        f.run(noise.next(), cutoff: 7000, q: 1.4).band * min(1, x / 0.012) * exp(-x / 0.03)
    }
}

func crash(_ bus: Bus, at t: Double, decay: Double, gain: Double) {
    var nl = freshNoise(), nr = freshNoise()
    var fl = SVF(), fr = SVF()
    bus.add(at: t, dur: decay * 5, gain: gain) { x in
        let env = min(1, x / 0.001) * (0.6 * exp(-x / 0.04) + 0.4 * exp(-x / decay))
        return (fl.run(nl.next(), cutoff: 4500, q: 0.6).high * env, fr.run(nr.next(), cutoff: 4500, q: 0.6).high * env)
    }
}

/// Reverse cymbal into a hit.
func swell(_ bus: Bus, endingAt end: Double, len: Double, gain: Double) {
    var nl = freshNoise(), nr = freshNoise()
    var fl = SVF(), fr = SVF()
    bus.add(at: end - len, dur: len, gain: gain) { x in
        let p = x / len
        let c = 1500 + 9000 * p * p
        let env = pow(p, 3) * min(1, (len - x) / 0.004)
        return (fl.run(nl.next(), cutoff: c, q: 0.9).band * env, fr.run(nr.next(), cutoff: c, q: 0.9).band * env)
    }
}

/// A short pitched-down sub thump under the scene accents.
func thump(_ bus: Bus, at t: Double, gain: Double, decay: Double) {
    bus.add(at: t, dur: decay * 5, pan: 0, gain: gain) { x in
        let phase = 41 * x + 80 * 0.08 * (1 - exp(-x / 0.08))
        return tanh(1.4 * sin(2 * .pi * phase)) * min(1, x / 0.0015) * exp(-x / decay)
    }
}

// MARK: - Tonal voices

/// Slap bass: saw + square through a low-pass that snaps shut, a thumb click, a sine sub.
/// Popped (octave-up) notes are brighter.
func slapBass(_ bus: Bus, note: Double, at t: Double, dur: Double, gain: Double, popped: Bool) {
    let hz = midiHz(note)
    var f = SVF()
    var noise = freshNoise()
    var nf = SVF()
    let bright = popped ? 3800.0 : 2400
    bus.add(at: t, dur: dur + 0.03, pan: 0, gain: gain) { x in
        let osc = saw(hz * x) + 0.5 * pulse(hz * x + 0.1, duty: 0.5)
        let fc = 160 + hz * 1.5 + bright * exp(-x / (popped ? 0.035 : 0.05))
        let body = f.run(osc, cutoff: fc, q: 1.3).low
        let click = nf.run(noise.next(), cutoff: 3000, q: 0.7).high * exp(-x / 0.004) * (popped ? 0.9 : 0.5)
        let sub = 0.7 * sin(2 * .pi * hz * x) * (popped ? 0.3 : 1)
        let env = min(1, x / 0.0015) * (0.35 + 0.65 * exp(-x / 0.18)) * min(1, max(0, dur + 0.03 - x) / 0.02)
        return tanh(1.6 * (body + sub) + click) * env
    }
}

/// Clavinet-ish chop: a narrow pulse through a resonant band-pass that follows the envelope.
func clav(_ bus: Bus, notes: [Double], at t: Double, gain: Double, pan: Double) {
    for (i, note) in notes.enumerated() {
        let hz = midiHz(note)
        var f = SVF()
        let o = Double(i) * 0.21
        bus.add(at: t, dur: 0.09, pan: pan + Double(i) * 0.05, gain: gain) { x in
            let env = min(1, x / 0.0008) * exp(-x / 0.035) * min(1, max(0, 0.09 - x) / 0.01)
            let s = pulse(hz * x + o, duty: 0.22)
            return f.run(s, cutoff: 900 + 2600 * exp(-x / 0.03), q: 2.6).band * env
        }
    }
}

/// Synth brass: four detuned saws per note, a filter envelope that opens fast and settles.
func brass(_ bus: Bus, notes: [Double], at t: Double, dur: Double, release: Double, gain: Double, open: Double) {
    for (i, note) in notes.enumerated() {
        let detune = [-0.09, -0.03, 0.04, 0.1]
        let hz = detune.map { midiHz(note + $0) }
        var fl = SVF(), fr = SVF()
        let o = Double(i) * 0.37
        bus.add(at: t, dur: dur + release, gain: gain) { x in
            let a = saw(hz[0] * x + o) + saw(hz[2] * x + o + 0.5)
            let b = saw(hz[1] * x + o + 0.25) + saw(hz[3] * x + o + 0.75)
            let fc = 700 + open * (0.35 + 0.65 * exp(-x / 0.07)) * min(1, x / 0.008)
            let env = min(1, x / 0.004) * (x < dur ? 1 - 0.25 * x / dur : max(0, 0.75 * (1 - (x - dur) / release)))
            return (fl.run(a, cutoff: fc, q: 0.9).low * env, fr.run(b, cutoff: fc, q: 0.9).low * env)
        }
    }
}

/// Disco strings: two lightly detuned saws per note with a soft attack.
func strings(_ bus: Bus, notes: [Double], at t: Double, dur: Double, release: Double, gain: Double,
             attack: Double, cutoff: @escaping (Double) -> Double) {
    for (i, note) in notes.enumerated() {
        let hl = midiHz(note - 0.06), hr = midiHz(note + 0.06)
        var fl = SVF(), fr = SVF()
        let o = Double(i) * 0.29
        bus.add(at: t, dur: dur + release, gain: gain) { x in
            let vib = 1 + 0.003 * sin(2 * .pi * 5.5 * x)
            let env = min(1, x / attack) * (x < dur ? 1 : max(0, 1 - (x - dur) / release))
            let fc = cutoff(x)
            return (fl.run(saw(hl * vib * x + o), cutoff: fc, q: 0.7).low * env,
                    fr.run(saw(hr * vib * x + o + 0.5), cutoff: fc, q: 0.7).low * env)
        }
    }
}

// MARK: - Effects

/// A small Freeverb: eight damped combs into four allpasses, with a different spread per side.
func reverb(_ x: [Float], spread: Int) -> [Float] {
    let scale = sampleRate / 44_100
    var out = [Float](repeating: 0, count: frameCount)
    for len in [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617] {
        let size = Int(Double(len + spread) * scale)
        var buf = [Float](repeating: 0, count: size)
        var i = 0
        var store: Float = 0
        for n in 0..<frameCount {
            let y = buf[i]
            store = y * 0.6 + store * 0.4
            buf[i] = x[n] + store * 0.8
            out[n] += y
            i = i + 1 == size ? 0 : i + 1
        }
    }
    for len in [556, 441, 341, 225] {
        let size = Int(Double(len + spread) * scale)
        var buf = [Float](repeating: 0, count: size)
        var i = 0
        for n in 0..<frameCount {
            let b = buf[i]
            buf[i] = out[n] + b * 0.5
            out[n] = b - out[n]
            i = i + 1 == size ? 0 : i + 1
        }
    }
    return out.map { $0 * 0.06 }
}

// MARK: - Harmony

struct Chord {
    let voicing: [Double]  // mid register, for clav, brass and strings
    let root: Double  // bass register
}

let em9 = Chord(voicing: [55, 59, 62, 66], root: 28)  // G B D F#
let a13 = Chord(voicing: [55, 61, 66, 71], root: 33)  // G C# F# B
let cmaj7 = Chord(voicing: [55, 59, 64, 71], root: 36)  // G B E B
let b7sharp9 = Chord(voicing: [57, 63, 69, 74], root: 35)  // A D# A D (the #9)

/// Em9 – A13 a bar each, with a Cmaj7 – B7#9 turnaround into 24 s and into 27 s.
func chord(at t: Double) -> Chord {
    switch t {
    case 22..<23, 26..<26.5: cmaj7
    case 23..<24, 26.5..<27: b7sharp9
    case 24..<25: em9
    case 25..<26: a13
    default: t >= finalHit || Int(t / bar) % 2 == 0 ? em9 : a13
    }
}

// Slap pattern over one bar of 16ths: (step, semitones over the root, length in steps, popped).
let bassPattern: [(Int, Double, Double, Bool)] = [
    (0, 0, 1.6, false), (2, 0, 0.5, false), (3, 12, 0.8, true), (5, 0, 0.6, false), (6, 12, 0.8, true),
    (8, 0, 1.4, false), (10, 12, 0.8, true), (11, 10, 0.7, true), (12, 0, 0.6, false), (13, 7, 0.7, false),
    (14, 12, 0.8, true), (15, 10, 0.6, true),
]
// Clav chops over one bar: velocity per 16th (0 = rest).
let clavPattern: [Double] = [0.9, 0, 0.5, 0.8, 0, 0.6, 0.35, 0.8, 0.9, 0, 0.5, 0.8, 0.3, 0.7, 0, 0.6]

enum Section {
    case intro, groove, strings, breakdown, full, turnaround, finale

    init(_ t: Double) {
        switch t {
        case ..<4: self = .intro
        case ..<8: self = .groove
        case ..<12: self = .strings
        case ..<16: self = .breakdown
        case ..<20: self = .full
        case ..<24: self = .turnaround
        default: self = .finale
        }
    }
}

// The music dips for this long before every accent so the hit lands in a gap.
let preHitGap = 0.09

func render() -> (l: [Float], r: [Float]) {
    let drums = Bus(), bassBus = Bus(), keys = Bus(), stabs = Bus(), strs = Bus(), fx = Bus()
    var kicks: [Double] = []

    for s in 0..<Int(finalHit / step) {
        let t = Double(s) * step
        let k = s % 16
        let section = Section(t)
        let c = chord(at: t)

        if k % 4 == 0 {
            kick(drums, at: t, gain: 1)
            kicks.append(t)
            if k == 4 || k == 12 { snare(drums, at: t, gain: section == .breakdown ? 0.45 : 0.6) }
        }
        let beforeAccent = accents.contains { $0 > t && $0 - t <= preHitGap + 0.001 }
        if k % 4 == 2, !beforeAccent {
            hat(drums, at: t, gain: section == .breakdown ? 0.22 : 0.3, decay: section == .breakdown ? 0.03 : 0.1, pan: 0.25)
        }
        if section != .intro, section != .breakdown, !beforeAccent {
            shaker(drums, at: t + (s % 2 == 1 ? 0.012 : 0), gain: k % 4 == 2 ? 0.32 : 0.2)
        }

        if let (_, interval, len, popped) = bassPattern.first(where: { $0.0 == k }) {
            slapBass(bassBus, note: c.root + interval + (section == .breakdown && popped ? 12 : 0), at: t,
                     dur: len * step, gain: popped ? 0.26 : 0.34, popped: popped)
        }

        let v = clavPattern[k]
        if v > 0, section != .breakdown || k % 4 == 3 {
            clav(keys, notes: c.voicing.map { $0 + 12 }, at: t, gain: 0.11 * v, pan: -0.35)
            if section == .full || section == .turnaround || section == .finale {
                clav(keys, notes: c.voicing.prefix(3).map { $0 + 24 }, at: t + 0.004, gain: 0.05 * v, pan: 0.4)
            }
        }
    }

    // A disco tom fill into 16 s and 20 s.
    for end in [16.0, 20.0] {
        for (i, hz) in [220.0, 180, 150, 120].enumerated() {
            let t = end - 0.5 + Double(i) * 0.1
            drums.add(at: t, dur: 0.25, pan: 0.3 - 0.2 * Double(i), gain: 0.4) { x in
                sin(2 * .pi * (hz * x + hz * 0.3 * 0.03 * (1 - exp(-x / 0.03)))) * exp(-x / 0.09) * min(1, x / 0.001)
            }
        }
    }

    // Sustained strings in the presets scene and under the turnaround.
    for (a, b) in [(8.0, 12.0), (20.0, 24.0)] {
        var t = a
        while t < b - 0.001 {
            let len = min(t >= 22 ? 1 : 2, b - t)
            strings(strs, notes: chord(at: t).voicing.map { $0 + 12 }, at: t, dur: len - 0.02, release: 0.12,
                    gain: 0.032, attack: 0.12) { _ in 2600 }
            t += len
        }
    }
    // Rising string runs into 12 s (over A13) and 24 s (over B7#9).
    for (start, notes) in [(11.0, [69.0, 71, 73, 74, 76, 78, 79, 81]), (23.0, [71.0, 73, 75, 76, 78, 79, 81, 83])] {
        for (i, n) in notes.enumerated() {
            let t = start + Double(i) * step
            strings(strs, notes: [n, n + 12], at: t, dur: step * 0.95, release: 0.04, gain: 0.05 + 0.006 * Double(i),
                    attack: 0.01) { _ in 1800 + 600 * Double(i) }
        }
    }

    // Brass stabs on the word slams, short high ones on the keycaps, big ones on the accents.
    for t in slams {
        brass(stabs, notes: chord(at: t).voicing.map { $0 + 12 }, at: t, dur: 0.14, release: 0.1, gain: 0.05, open: 4200)
    }
    for t in keyTicks {
        brass(stabs, notes: chord(at: t).voicing.suffix(2).map { $0 + 24 }, at: t, dur: 0.06,
              release: 0.05, gain: 0.045, open: 5000)
    }
    for a in accents {
        let isFinal = a == finalHit
        let c = chord(at: a)
        brass(stabs, notes: [c.voicing[0]] + c.voicing.map { $0 + 12 }, at: a, dur: isFinal ? 0.5 : 0.22,
              release: isFinal ? 1.6 : 0.15, gain: 0.06, open: 5200)
        crash(fx, at: a, decay: isFinal ? 1.8 : 0.8, gain: 0.22)
        thump(fx, at: a, gain: 0.45, decay: isFinal ? 0.6 : 0.25)
        if a > 0 { kick(fx, at: a, gain: 0.5) }
    }
    for (end, len) in [(4.0, 0.75), (12.0, 1.0), (20.0, 0.5), (24.0, 1.0), (27.0, 0.5)] {
        swell(fx, endingAt: end - preHitGap, len: len, gain: 0.25)
    }

    // The final Em9 rings out from 27 s on strings and bass.
    strings(fx, notes: [52, 55, 59, 62, 66, 71], at: finalHit, dur: 0.3, release: length - finalHit - 0.35, gain: 0.05,
            attack: 0.01) { x in 3800 - 2900 * min(1, x / 2.5) }
    slapBass(fx, note: 28, at: finalHit, dur: 2.6, gain: 0.32, popped: false)
    kick(fx, at: finalHit, gain: 0.6)

    let side = sidechain(kicks)
    let gate = musicGate()
    var l = [Float](repeating: 0, count: frameCount), r = l
    var send = l
    for n in 0..<frameCount {
        let g = gate[n], s = side[n]
        let ml = ((bassBus.l[n] + keys.l[n] + strs.l[n]) * s + drums.l[n] + stabs.l[n]) * g
        let mr = ((bassBus.r[n] + keys.r[n] + strs.r[n]) * s + drums.r[n] + stabs.r[n]) * g
        l[n] = ml + fx.l[n]
        r[n] = mr + fx.r[n]
        send[n] = (0.4 * (stabs.l[n] + stabs.r[n]) + 0.5 * (strs.l[n] + strs.r[n]) + 0.15 * (keys.l[n] + keys.r[n])
            + 0.1 * (drums.l[n] + drums.r[n])) * g + 0.3 * (fx.l[n] + fx.r[n])
    }
    let wetL = reverb(send, spread: 0), wetR = reverb(send, spread: 23)
    for n in 0..<frameCount {
        l[n] += wetL[n]
        r[n] += wetR[n]
    }
    return (l, r)
}

/// Kick-triggered duck for the bass, keys and strings.
func sidechain(_ kicks: [Double]) -> [Float] {
    var g = [Float](repeating: 1, count: frameCount)
    for k in kicks {
        let first = Int(k * sampleRate)
        for i in 0..<Int(0.4 * sampleRate) where first + i < frameCount {
            let x = Double(i) / sampleRate
            g[first + i] = min(g[first + i], Float(1 - 0.35 * min(1, x / 0.003) * exp(-x / 0.09)))
        }
    }
    return g
}

/// Dips the music just before each accent and cuts the groove under the final chord.
func musicGate() -> [Float] {
    var g = [Float](repeating: 1, count: frameCount)
    for a in accents where a > 0 {
        for n in Int((a - preHitGap) * sampleRate)..<Int(a * sampleRate) {
            let into = Double(n) / sampleRate - (a - preHitGap)
            g[n] = Float(1 - 0.75 * min(1, into / 0.01))
        }
    }
    for n in Int(finalHit * sampleRate)..<frameCount {
        g[n] = Float(0.3 * exp(-(Double(n) / sampleRate - finalHit) / 0.03))
    }
    return g
}

/// Look-ahead peak limiter: gain ramps down over 2 ms before a peak and recovers over 150 ms.
func limit(_ l: [Float], _ r: [Float], gain: Float) -> (l: [Float], r: [Float], acting: Double) {
    let ceiling = Float(pow(10, ceilingDB / 20))
    let attack = Float(1 / (0.002 * sampleRate)), release = Float(1 / (0.15 * sampleRate))
    var g = (0..<frameCount).map { n in min(1, ceiling / max(abs(l[n] * gain), abs(r[n] * gain), 1e-9)) }
    for n in stride(from: frameCount - 2, through: 0, by: -1) { g[n] = min(g[n], g[n + 1] + attack) }
    for n in 1..<frameCount { g[n] = min(g[n], g[n - 1] + release) }
    let acting = Double(g.filter { $0 < 0.999 }.count) / Double(frameCount)
    let out = { (x: [Float]) in (0..<frameCount).map { n in max(-ceiling, min(ceiling, x[n] * gain * g[n])) } }
    return (out(l), out(r), acting)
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
    gain *= Float(target / rms(out.l, out.r, from: 0, to: 26))
    out = limit(mix.l, mix.r, gain: gain)
    print(String(format: "limiter acts on %.1f %% of samples", 100 * out.acting))

    let fadeIn = Int(0.010 * sampleRate), fadeOut = Int(0.8 * sampleRate)
    for n in 0..<frameCount {
        var f: Float = 1
        if n < fadeIn { f = Float(n) / Float(fadeIn) }
        let left = frameCount - 1 - n
        if left < fadeOut { f *= Float(left) / Float(fadeOut) }
        out.l[n] *= f
        out.r[n] *= f
    }
    return (out.l, out.r)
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
    let bits = file.fileFormat.settings[AVLinearPCMBitDepthKey] as? Int ?? 0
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
    let worst = barRMS.map { abs($0 - body) }.max()!
    print(String(format: "\nBody RMS (0-26 s): %.2f dBFS; bars 1-13 spread %.2f dB, max deviation from body %.2f dB",
                 body, barRMS.max()! - barRMS.min()!, worst))
    print(String(format: "Overall peak: %.2f dBFS", overallPeak))
    print(String(format: "Last 50 ms RMS: %.1f dBFS", dB(rms(l, r, from: length - 0.05, to: length))))

    print("\nAccent  RMS 100 ms before  RMS 100 ms after  Delta")
    var accentsOK = true
    for a in accents {
        let after = dB(rms(l, r, from: a, to: a + 0.1))
        if a == 0 {
            print(String(format: "%5.1f s  %17@  %16.2f    n/a", a, "n/a", after))
            continue
        }
        let before = dB(rms(l, r, from: a - 0.1, to: a))
        accentsOK = accentsOK && after > before + 3
        print(String(format: "%5.1f s  %17.2f  %16.2f  %+5.2f", a, before, after, after - before))
    }
    print("\nWord-slam stabs (s): " + slams.map { String(format: "%g", $0) }.joined(separator: ", "))
    print("Keycap ticks (s): " + keyTicks.map { String(format: "%g", $0) }.joined(separator: ", "))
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
        FileHandle.standardError.write("usage: swift music-kinetic.swift <out.wav> | --analyze <in.wav>\n".data(using: .utf8)!)
        exit(2)
    }
    exit(try analyze(URL(fileURLWithPath: path)) ? 0 : 1)
} catch {
    FileHandle.standardError.write("error: \(error)\n".data(using: .utf8)!)
    exit(1)
}
