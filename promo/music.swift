// Original 30 s promo track, synthesized from scratch: dusk synthwave in F# minor at 120 BPM,
// half-time drums with a gated snare on 3, i–VI–III–VII (F#m add9, Dmaj9, A add9, Esus2),
// pulsing reese octave bass, detuned pad, and an FM-bell motif through a ping-pong delay.
//
//   swift -O promo/music.swift promo/build/music.wav            render, then run the level checks
//   swift -O promo/music.swift --analyze promo/build/music.wav  run the level checks only
//
// The checks exit with status 1 if any of them fails.

import AVFoundation
import Foundation

let sampleRate = 48_000.0
let length = 30.0
let frameCount = Int(sampleRate * length)
let beat = 0.5
let bar = 2.0
let finalHit = 27.0
let ceilingDB = -1.5
let targetBodyRMSDB = -15.0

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

    /// Adds `dur` seconds of the stereo `voice(timeSinceStart)` starting at `start`.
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

    /// Mono voice, panned -1...1.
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
    for k in 1...32 { s += sin(Double(k) * x) / Double(k) * exp(-Double(k) / 18) }
    return s * 0.6
}

func saw(_ phase: Double) -> Double {
    let p = (phase - floor(phase)) * Double(tableSize)
    let i = Int(p)
    let frac = p - Double(i)
    return sawTable[i] * (1 - frac) + sawTable[(i + 1) % tableSize] * frac
}

// MARK: - Drums

func kick(_ bus: Bus, at t: Double, gain: Double) {
    bus.add(at: t, dur: 0.6, pan: 0, gain: gain) { x in
        let phase = 44 * x + 110 * 0.045 * (1 - exp(-x / 0.045))
        let body = tanh(1.8 * sin(2 * .pi * phase) * exp(-x / 0.28))
        let click = sin(2 * .pi * 2400 * x) * exp(-x / 0.003) * 0.25
        return (body + click) * min(1, x / 0.001)
    }
}

/// Snare with a gated "room": a dense, flat noise tail cut off hard at 0.22 s.
func snare(_ bus: Bus, at t: Double, gain: Double) {
    var nl = freshNoise(), nr = freshNoise()
    var crackF = SVF(), tailL = SVF(), tailR = SVF()
    bus.add(at: t, dur: 0.26, gain: gain) { x in
        let a = nl.next(), b = nr.next()
        let crack = crackF.run(a + b, cutoff: 1900, q: 0.9).band * exp(-x / 0.025) * 1.4
        let tone = sin(2 * .pi * 185 * x) * exp(-x / 0.05) + 0.5 * sin(2 * .pi * 330 * x) * exp(-x / 0.03)
        let gate = 0.75 * exp(-x / 0.4) * (x < 0.22 ? 1 : max(0, 1 - (x - 0.22) / 0.018))
        let attack = min(1, x / 0.0008)
        let body = (crack + tone) * attack
        return (body + tailL.run(a, cutoff: 5500, q: 0.7).low * gate * attack,
                body + tailR.run(b, cutoff: 5500, q: 0.7).low * gate * attack)
    }
}

func hat(_ bus: Bus, at t: Double, gain: Double, decay: Double, pan: Double) {
    var noise = freshNoise()
    var f = SVF()
    bus.add(at: t, dur: decay * 6, pan: pan, gain: gain) { x in
        f.run(noise.next(), cutoff: 8500, q: 0.8).high * min(1, x / 0.0006) * exp(-x / decay)
    }
}

func shaker(_ bus: Bus, at t: Double, gain: Double) {
    var noise = freshNoise()
    var f = SVF()
    bus.add(at: t, dur: 0.18, pan: -0.45, gain: gain) { x in
        f.run(noise.next(), cutoff: 6500, q: 1.2).band * min(1, x / 0.018) * exp(-x / 0.045)
    }
}

// MARK: - Accent sounds

/// Sub "boom" whose pitch drops from `fromHz` to 38 Hz.
func impact(_ bus: Bus, at t: Double, fromHz: Double, decay: Double, gain: Double) {
    bus.add(at: t, dur: decay * 5, pan: 0, gain: gain) { x in
        let phase = 38 * x + (fromHz - 38) * 0.1 * (1 - exp(-x / 0.1))
        return tanh(1.5 * sin(2 * .pi * phase)) * min(1, x / 0.0015) * exp(-x / decay)
    }
}

func crash(_ bus: Bus, at t: Double, decay: Double, cutoff: Double, gain: Double) {
    var nl = freshNoise(), nr = freshNoise()
    var fl = SVF(), fr = SVF()
    bus.add(at: t, dur: decay * 5, gain: gain) { x in
        let env = min(1, x / 0.001) * (0.6 * exp(-x / 0.05) + 0.4 * exp(-x / decay))
        return (fl.run(nl.next(), cutoff: cutoff, q: 0.6).high * env, fr.run(nr.next(), cutoff: cutoff, q: 0.6).high * env)
    }
}

/// Short wide noise blast on the downbeat.
func burst(_ bus: Bus, at t: Double, gain: Double) {
    var nl = freshNoise(), nr = freshNoise()
    var fl = SVF(), fr = SVF()
    bus.add(at: t, dur: 0.4, gain: gain) { x in
        let env = min(1, x / 0.001) * exp(-x / 0.07)
        return (fl.run(nl.next(), cutoff: 9000, q: 0.7).low * env, fr.run(nr.next(), cutoff: 9000, q: 0.7).low * env)
    }
}

/// Reverse cymbal: noise whose level and brightness rise over `len` seconds and stop at `end`.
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

// MARK: - Tonal voices

/// Three detuned saws per note through a low-pass whose cutoff follows the song clock.
func pad(_ bus: Bus, notes: [Double], at t: Double, dur: Double, release: Double, gain: Double,
         cutoff: @escaping (Double) -> Double) {
    for (i, note) in notes.enumerated() {
        let hz = midiHz(note), hzL = midiHz(note - 0.12), hzR = midiHz(note + 0.12)
        var fl = SVF(), fr = SVF()
        let offset = Double(i) * 0.29
        bus.add(at: t, dur: dur + release, gain: gain) { x in
            let c = 0.6 * saw(hz * x + offset)
            let env = min(1, x / 0.05) * (x < dur ? 1 : max(0, 1 - (x - dur) / release))
            let fc = cutoff(t + x)
            return (fl.run(saw(hzL * x + offset + 0.31) + c, cutoff: fc, q: 0.9).low * env,
                    fr.run(saw(hzR * x + offset + 0.67) + c, cutoff: fc, q: 0.9).low * env)
        }
    }
}

/// Two slightly detuned saws (a reese) through a resonant low-pass, saturated.
func bass(_ bus: Bus, note: Double, at t: Double, dur: Double, gain: Double, cutoff: @escaping (Double) -> Double) {
    let hz = midiHz(note)
    var f = SVF()
    bus.add(at: t, dur: dur, pan: 0, gain: gain) { x in
        let s = saw(hz * 0.996 * x) + saw(hz * 1.004 * x + 0.5)
        let env = min(1, x / 0.003) * min(1, max(0, dur - x) / 0.015)
        return tanh(1.4 * f.run(s, cutoff: cutoff(x), q: 1.6).low) * env
    }
}

func sub(_ bus: Bus, note: Double, at t: Double, dur: Double, gain: Double) {
    let w = 2 * .pi * midiHz(note)
    bus.add(at: t, dur: dur, pan: 0, gain: gain) { x in
        sin(w * x) * min(1, x / 0.005) * min(1, max(0, dur - x) / 0.02)
    }
}

/// FM bell: a 3.5:1 modulator gives the glassy, slightly inharmonic attack.
func bell(_ bus: Bus, note: Double, at t: Double, gain: Double, pan: Double, decay: Double) {
    let w = 2 * .pi * midiHz(note)
    bus.add(at: t, dur: decay * 5, pan: pan, gain: gain) { x in
        let index = 2.4 * exp(-x / 0.18) + 0.25
        let glass = sin(w * x + index * sin(3.5 * w * x)) * exp(-x / decay)
        let body = 0.3 * sin(w * x + 0.6 * sin(w * x)) * exp(-x / (decay * 0.5))
        return (glass + body) * min(1, x / 0.0015)
    }
}

func lead(_ bus: Bus, note: Double, at t: Double, dur: Double, gain: Double, pan: Double) {
    let hz = midiHz(note)
    var phase = 0.0
    var f = SVF()
    bus.add(at: t, dur: dur + 0.3, pan: pan, gain: gain) { x in
        let vibrato = 1 + 0.005 * sin(2 * .pi * 5.2 * x) * min(1, max(0, (x - 0.2) / 0.3))
        phase += hz * vibrato / sampleRate
        let s = saw(phase) + 0.7 * saw(phase * 1.004 + 0.4) + 0.6 * sin(2 * .pi * phase)
        let env = min(1, x / 0.04) * (x < dur ? 1 : max(0, 1 - (x - dur) / 0.3))
        return f.run(s, cutoff: 1300 + 1800 * exp(-x / 0.25), q: 0.8).low * env
    }
}

// MARK: - Effects

/// Dotted-eighth ping-pong: the left tap feeds the right and back, darker on every repeat.
func pingPong(_ l: [Float], _ r: [Float], time: Double, feedback: Float) -> (l: [Float], r: [Float]) {
    let d = Int(time * sampleRate)
    var wl = [Float](repeating: 0, count: frameCount), wr = wl
    var dampL: Float = 0, dampR: Float = 0
    let coef = Float(1 - exp(-2 * .pi * 3500 / sampleRate))
    for n in d..<frameCount {
        dampL += coef * (wr[n - d] - dampL)
        dampR += coef * (wl[n - d] - dampR)
        wl[n] = 0.5 * (l[n - d] + r[n - d]) + feedback * dampL
        wr[n] = feedback * dampR
    }
    return (wl, wr)
}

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
            store = y * 0.7 + store * 0.3
            buf[i] = x[n] + store * 0.84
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

// MARK: - Arrangement

struct Chord {
    let pad: [Double]
    let root: Double
}

let fSharpMinorAdd9 = Chord(pad: [54, 57, 61, 68], root: 30)
let dMajor9 = Chord(pad: [50, 54, 61, 64], root: 26)
let aAdd9 = Chord(pad: [52, 57, 61, 71], root: 33)
let eSus2 = Chord(pad: [52, 59, 64, 66], root: 28)
let cycle = [fSharpMinorAdd9, dMajor9, aAdd9, eSus2]

/// Two-bar sections; the layers change at every scene cut.
enum Section {
    case intro, groove, lead, leadPercussion, reese, full, lift

    init(bar: Int) {
        switch bar {
        case 0, 1: self = .intro
        case 2, 3: self = .groove
        case 4, 5: self = .lead
        case 6, 7: self = .leadPercussion
        case 8, 9: self = .reese
        case 10, 11: self = .full
        default: self = .lift
        }
    }
}

/// The lift turns the last cycle into VI–VII so the final hit lands on i.
func chord(bar: Int) -> Chord {
    switch bar {
    case 12: dMajor9
    case 13: eSus2
    default: cycle[bar % 4]
    }
}

// The hook, as (beat within a four-bar cycle, note). It sits an octave up on the bell.
let motif: [(Double, Double)] = [
    (0, 73), (0.75, 76), (1.5, 78), (3, 76), (3.5, 73),
    (4, 69), (4.75, 73), (5.5, 74), (7, 73),
    (8, 76), (8.75, 73), (9.5, 71), (11, 69), (11.5, 71),
    (12, 68), (12.75, 71), (13.5, 73), (14.5, 68),
]

// Long lead notes per cycle bar, as (beat in bar, length in beats, note).
let leadLine: [[(Double, Double, Double)]] = [
    [(0, 1.5, 73), (1.5, 0.5, 71), (2, 2, 69)],
    [(0, 3, 66), (3, 1, 69)],
    [(0, 1.5, 64), (1.5, 0.5, 66), (2, 2, 69)],
    [(0, 3, 71), (3, 1, 68)],
]

let hatVelocity: [Double] = [0, 0.25, 0.6, 0.3, 0.15, 0.3, 0.75, 0.35, 0, 0.25, 0.6, 0.3, 0.2, 0.45, 0.8, 0.4]

/// One scene-cut hit. Each mixes the same ingredients in different amounts so no two sound alike.
struct Hit {
    let t: Double
    let swell: Double  // reverse-cymbal length before the hit, 0 for none
    let dropFromHz: Double
    let crashDecay: Double
    let crashCutoff: Double
    let burst: Bool
}

let hits = [
    Hit(t: 0, swell: 0, dropFromHz: 120, crashDecay: 0.9, crashCutoff: 4000, burst: false),
    Hit(t: 4, swell: 1.0, dropFromHz: 95, crashDecay: 0.8, crashCutoff: 5000, burst: false),
    Hit(t: 8, swell: 0, dropFromHz: 150, crashDecay: 0.6, crashCutoff: 3000, burst: true),
    Hit(t: 12, swell: 1.5, dropFromHz: 90, crashDecay: 1.0, crashCutoff: 4500, burst: false),
    Hit(t: 16, swell: 0.5, dropFromHz: 130, crashDecay: 0.7, crashCutoff: 6000, burst: true),
    Hit(t: 20, swell: 1.0, dropFromHz: 100, crashDecay: 0.9, crashCutoff: 4000, burst: false),
    Hit(t: 24, swell: 2.0, dropFromHz: 110, crashDecay: 1.3, crashCutoff: 3500, burst: true),
    Hit(t: finalHit, swell: 0, dropFromHz: 85, crashDecay: 2.0, crashCutoff: 3000, burst: true),
]
let accents = hits.map(\.t)
// The music dips for this long before every hit so the hit lands in a gap.
let preHitGap = 0.09

func padCutoff(_ t: Double) -> Double {
    let lfo = 1100 + 600 * sin(2 * .pi * t / 8)
    if t < 4 { return 250 + (lfo - 250) * t / 4 }
    if t >= 24 { return lfo + 2500 * (t - 24) / 3 }
    return lfo
}

func render() -> (l: [Float], r: [Float]) {
    let drums = Bus(), snares = Bus(), bassBus = Bus(), pads = Bus(), leads = Bus(), bells = Bus(), fx = Bus()
    var kicks: [(t: Double, depth: Double)] = []
    func kickAt(_ t: Double, _ gain: Double) {
        kick(drums, at: t, gain: gain)
        kicks.append((t, 0.55 * gain))
    }

    for b in 0..<14 {
        let start = Double(b) * bar
        let end = min(start + bar, finalHit)
        let section = Section(bar: b)
        let c = chord(bar: b)

        // Half-time drums: kick on 1, syncopated ghost kick, snare on 3.
        kickAt(start, 1)
        if section != .reese { kickAt(start + 0.75, 0.45) }
        if b % 2 == 0, section != .intro, section != .reese { kickAt(start + 1.75, 0.5) }
        snare(snares, at: start + 1, gain: 0.8)
        switch b {
        case 12:
            for (k, g) in [0.25, 0.32, 0.4].enumerated() { snare(snares, at: start + 1.25 + Double(k) * 0.25, gain: g) }
        case 13:
            for k in 0..<7 { snare(snares, at: start + Double(k) * 0.125, gain: 0.25 + 0.06 * Double(k)) }
        default: break
        }

        for k in 0..<16 {
            let t = start + Double(k) * 0.125 + (k % 2 == 1 ? 0.018 : 0)
            guard t < end - preHitGap else { break }
            switch section {
            case .intro:
                if k % 4 == 2 { hat(drums, at: t, gain: 0.3, decay: 0.02, pan: 0.3) }
            case .reese:
                if k % 2 == 0, hatVelocity[k] > 0 { hat(drums, at: t, gain: 0.35 * hatVelocity[k], decay: 0.025, pan: 0.3) }
            default:
                if hatVelocity[k] > 0 { hat(drums, at: t, gain: 0.35 * hatVelocity[k], decay: 0.022, pan: 0.3) }
                if section == .full || section == .lift, k == 14 { hat(drums, at: t, gain: 0.18, decay: 0.12, pan: -0.2) }
            }
            if section == .leadPercussion || section == .full, k % 4 == 2 { shaker(drums, at: t, gain: 0.35) }
        }

        // Bass: pulsing octave eighths (sixteenths in the last half bar), a held reese in the breakdown.
        sub(bassBus, note: c.root, at: start, dur: end - start, gain: 0.35)
        if section == .reese {
            bass(bassBus, note: c.root + 12, at: start, dur: end - start, gain: 0.36) { x in 380 + 260 * sin(2 * .pi * 0.75 * x) }
        } else {
            let stepLength = b == 13 ? 0.125 : 0.25
            for e in 0..<Int(bar / stepLength) {
                let t = start + Double(e) * stepLength
                guard t < end else { break }
                let open = section == .intro ? 150 + 1300 * t / 4 : 1500 + (section == .lift ? 800 : 0)
                bass(bassBus, note: c.root + (e % 2 == 0 ? 12 : 24), at: t, dur: stepLength * 0.85, gain: 0.32) { x in
                    170 + open * exp(-x / 0.07)
                }
            }
        }

        pad(pads, notes: c.pad, at: start, dur: end - start, release: 0.25,
            gain: section == .reese ? 0.13 : 0.09, cutoff: padCutoff)

        if (4...11).contains(b) {
            for (beatInBar, beats, note) in leadLine[b % 4] {
                let t = start + beatInBar * beat
                lead(leads, note: note, at: t, dur: beats * beat - 0.04, gain: 0.07, pan: 0)
                if section == .full { lead(leads, note: note - 12, at: t, dur: beats * beat - 0.04, gain: 0.05, pan: 0) }
            }
        }
    }

    // The bell motif: full in 0-24 s (an octave lower and longer in the breakdown), then a climb into the final hit.
    for cycleStart in [0.0, 8, 16] {
        for (k, (beatInCycle, note)) in motif.enumerated() {
            let t = cycleStart + beatInCycle * beat
            let breakdown = Section(bar: Int(t / bar)) == .reese
            bell(bells, note: note + (breakdown ? 0 : 12), at: t, gain: breakdown ? 0.16 : 0.11,
                 pan: k % 2 == 0 ? -0.3 : 0.3, decay: breakdown ? 0.6 : 0.35)
        }
    }
    for (k, (beatInCycle, note)) in motif.prefix(5).enumerated() {
        bell(bells, note: note + 12, at: 24 + beatInCycle * beat, gain: 0.11, pan: k % 2 == 0 ? -0.3 : 0.3, decay: 0.35)
    }
    for (k, note) in [71.0, 73, 76, 78].enumerated() {
        bell(bells, note: note + 12, at: 26 + Double(k) * 0.25, gain: 0.1, pan: k % 2 == 0 ? -0.3 : 0.3, decay: 0.3)
    }

    for hit in hits {
        let isFinal = hit.t == finalHit
        impact(fx, at: hit.t, fromHz: hit.dropFromHz, decay: isFinal ? 0.8 : 0.35, gain: 0.6)
        crash(fx, at: hit.t, decay: hit.crashDecay, cutoff: hit.crashCutoff, gain: 0.2)
        if hit.burst { burst(fx, at: hit.t, gain: 0.25) }
        if hit.swell > 0 { swell(fx, endingAt: hit.t - preHitGap, len: hit.swell, gain: 0.3) }
    }

    // Final logo chord: F#m add9 rings out from 27.0 to the end.
    kick(fx, at: finalHit, gain: 1)
    pad(fx, notes: [42, 54, 57, 61, 68, 73], at: finalHit, dur: 0.4, release: length - finalHit - 0.4, gain: 0.08) { t in
        3500 - 2600 * min(1, (t - finalHit) / 2.5)
    }
    sub(fx, note: 30, at: finalHit, dur: length - finalHit, gain: 0.3)
    for (k, note) in [78.0, 85, 90, 92].enumerated() {
        bell(fx, note: note, at: finalHit + Double(k) * 0.07, gain: 0.1, pan: k % 2 == 0 ? -0.35 : 0.35, decay: 0.7)
    }

    let echo = pingPong(bells.l, bells.r, time: 0.375, feedback: 0.42)
    let side = sidechain(kicks)
    let gate = musicGate()
    var l = [Float](repeating: 0, count: frameCount), r = l
    var send = l
    for n in 0..<frameCount {
        let bl = bells.l[n] + 0.55 * echo.l[n], br = bells.r[n] + 0.55 * echo.r[n]
        let g = gate[n], s = side[n]
        let ml = ((bassBus.l[n] + pads.l[n] + leads.l[n] + bl) * s + drums.l[n] + snares.l[n]) * g
        let mr = ((bassBus.r[n] + pads.r[n] + leads.r[n] + br) * s + drums.r[n] + snares.r[n]) * g
        l[n] = ml + fx.l[n]
        r[n] = mr + fx.r[n]
        send[n] = (0.5 * (snares.l[n] + snares.r[n]) + 0.6 * (bl + br) + 0.35 * (leads.l[n] + leads.r[n])
            + 0.25 * (pads.l[n] + pads.r[n])) * g + 0.3 * (fx.l[n] + fx.r[n])
    }
    let wetL = reverb(send, spread: 0), wetR = reverb(send, spread: 23)
    for n in 0..<frameCount {
        l[n] += wetL[n]
        r[n] += wetR[n]
    }
    return (l, r)
}

/// Kick-triggered duck for the tonal layers.
func sidechain(_ kicks: [(t: Double, depth: Double)]) -> [Float] {
    var g = [Float](repeating: 1, count: frameCount)
    for k in kicks {
        let first = Int(k.t * sampleRate)
        for i in 0..<Int(0.5 * sampleRate) where first + i < frameCount {
            let x = Double(i) / sampleRate
            g[first + i] = min(g[first + i], Float(1 - k.depth * min(1, x / 0.004) * exp(-x / 0.13)))
        }
    }
    return g
}

/// Dips the music just before each hit and cuts it under the final chord.
func musicGate() -> [Float] {
    var g = [Float](repeating: 1, count: frameCount)
    for a in accents where a > 0 {
        for n in Int((a - preHitGap) * sampleRate)..<Int(a * sampleRate) {
            let into = Double(n) / sampleRate - (a - preHitGap)
            g[n] = Float(1 - 0.7 * min(1, into / 0.01))
        }
    }
    for n in Int(finalHit * sampleRate)..<frameCount {
        g[n] = Float(0.3 * exp(-(Double(n) / sampleRate - finalHit) / 0.03))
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
