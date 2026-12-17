// Original 30 s track for the live-desktop promo, synthesized from scratch: lo-fi chillhop in
// A-flat major at 120 BPM read as a laid-back swung boom-bap (kick on 1 and the and-of-2, soft
// snare on 3 per 2 s bar, swung 16th hats), ii–V–I–vi colours (B♭m9, E♭13, A♭maj9, Fm9) on an
// FM electric piano with tremolo, a round upright-ish bass with slides, a vinyl-crackle bed, a
// muted-trumpet-ish filtered-saw motif, and quiet UI clicks on the video's cursor clicks.
//
//   swift -O promo/music-desktop.swift promo/build/music-desktop.wav            render, then check
//   swift -O promo/music-desktop.swift --analyze promo/build/music-desktop.wav  check only
//
// The checks exit with status 1 if any of them fails. promo-desktop.swift reads `clickTimes` and
// `keyTimes` from this file, so the cursor and the click sounds share one list.

import AVFoundation
import Foundation

let sampleRate = 48_000.0
let length = 30.0
let frameCount = Int(sampleRate * length)
let beat = 0.5
let bar = 2.0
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

// Cursor clicks and key presses in the video, in seconds. promo-desktop.swift parses these two lines.
let clickTimes: [Double] = [3.1, 4.0, 8.0, 9.6, 12.0, 13.0, 14.4, 16.0, 20.0, 24.0, 25.2]
let keyTimes: [Double] = [2.2, 15.0, 18.8]

// MARK: - Drums

/// Soft, round lo-fi kick: a sine dropping from 110 Hz with almost no click.
func kick(_ bus: Bus, at t: Double, gain: Double) {
    bus.add(at: t, dur: 0.5, pan: 0, gain: gain) { x in
        let phase = 48 * x + 70 * 0.04 * (1 - exp(-x / 0.04))
        let body = tanh(1.6 * sin(2 * .pi * phase) * exp(-x / 0.22))
        let knock = sin(2 * .pi * 900 * x) * exp(-x / 0.004) * 0.12
        return (body + knock) * min(1, x / 0.002)
    }
}

/// Dusty snare: band-passed noise and a low tone, short and soft.
func snare(_ bus: Bus, at t: Double, gain: Double) {
    var nl = freshNoise(), nr = freshNoise()
    var fl = SVF(), fr = SVF()
    bus.add(at: t, dur: 0.3, gain: gain) { x in
        let tone = sin(2 * .pi * 190 * x) * exp(-x / 0.04) * 0.7
        let env = min(1, x / 0.002) * exp(-x / 0.085)
        return ((fl.run(nl.next(), cutoff: 2200, q: 0.8).band * 1.6 + tone) * env,
                (fr.run(nr.next(), cutoff: 2000, q: 0.8).band * 1.6 + tone) * env)
    }
}

func rim(_ bus: Bus, at t: Double, gain: Double) {
    bus.add(at: t, dur: 0.06, pan: -0.25, gain: gain) { x in
        (sin(2 * .pi * 1650 * x) + 0.6 * sin(2 * .pi * 820 * x)) * exp(-x / 0.009) * min(1, x / 0.0005)
    }
}

func hat(_ bus: Bus, at t: Double, gain: Double, decay: Double, pan: Double) {
    var noise = freshNoise()
    var f = SVF(), g = SVF()
    bus.add(at: t, dur: decay * 6, pan: pan, gain: gain) { x in
        // Darker than a clean hat: high-passed, then rolled off at 9 kHz.
        g.run(f.run(noise.next(), cutoff: 6500, q: 0.7).high, cutoff: 9000, q: 0.6).low
            * min(1, x / 0.0008) * exp(-x / decay)
    }
}

// MARK: - Tonal voices

/// FM electric piano: 1:1 modulator for the body, a fast 14:1 "tine" on the attack, and
/// tremolo that also pans a little, Rhodes-style.
func rhodes(_ bus: Bus, note: Double, at t: Double, dur: Double, gain: Double, bright: Double = 1,
            decay: Double = 1.6) {
    let w = 2 * .pi * midiHz(note)
    let release = 0.18
    bus.add(at: t, dur: dur + release, gain: gain) { x in
        let index = bright * (1.1 * exp(-x / 0.3) + 0.35)
        let body = sin(w * x + index * sin(w * x))
        let tine = 0.12 * bright * sin(14 * w * x) * exp(-x / 0.012)
        let env = min(1, x / 0.003) * exp(-x / decay) * (x < dur ? 1 : max(0, 1 - (x - dur) / release))
        let trem = 0.22 * sin(2 * .pi * 4.6 * (t + x))
        let s = (body + tine) * env
        return (s * (1 + trem), s * (1 - trem))
    }
}

/// Round upright-ish bass: sine plus a little 2nd and 3rd harmonic, a plucked envelope,
/// and an optional slide from `slideFrom` semitones away over the first 70 ms.
func bass(_ bus: Bus, note: Double, at t: Double, dur: Double, gain: Double, slideFrom: Double = 0) {
    var phase = 0.0
    var f = SVF()
    bus.add(at: t, dur: dur, pan: 0, gain: gain) { x in
        let glide = slideFrom * exp(-x / 0.035)
        phase += midiHz(note + glide) / sampleRate
        let p = 2 * .pi * phase
        let s = sin(p) + 0.35 * sin(2 * p) + 0.12 * sin(3 * p)
        let env = min(1, x / 0.006) * (0.45 + 0.55 * exp(-x / 0.18)) * min(1, max(0, dur - x) / 0.03)
        return tanh(1.3 * f.run(s, cutoff: 900, q: 0.7).low) * env
    }
}

/// Muted-trumpet-ish lead: two saws and a sine through a band-pass "mute", delayed vibrato.
func horn(_ bus: Bus, note: Double, at t: Double, dur: Double, gain: Double, pan: Double) {
    let hz = midiHz(note)
    var phase = 0.0
    var bp = SVF(), lp = SVF()
    bus.add(at: t, dur: dur + 0.15, pan: pan, gain: gain) { x in
        let vibrato = 1 + 0.006 * sin(2 * .pi * 5.4 * x) * min(1, max(0, (x - 0.15) / 0.25))
        let scoop = 1 - 0.03 * exp(-x / 0.03)
        phase += hz * vibrato * scoop / sampleRate
        let s = saw(phase) + 0.5 * saw(phase * 1.003 + 0.3) + 0.5 * sin(2 * .pi * phase)
        let env = min(1, x / 0.035) * (x < dur ? 1 - 0.25 * min(1, x / 0.6) : 0.75 * max(0, 1 - (x - dur) / 0.15))
        let mute = bp.run(s, cutoff: 1250 + 500 * exp(-x / 0.08), q: 1.4).band
        return lp.run(mute * 1.6 + 0.25 * s, cutoff: 3200, q: 0.6).low * env
    }
}

// MARK: - Texture and accents

/// Vinyl bed: sparse crackle pops over a quiet, dark hiss, for the whole track.
func vinyl(_ bus: Bus, gain: Double) {
    var noise = freshNoise(), pops = freshNoise(), amp = freshNoise()
    var hiss = SVF(), popF = SVF()
    var popEnv = 0.0
    bus.add(at: 0, dur: length, gain: gain) { _ in
        if pops.next() > 0.9992 { popEnv = 0.3 + 0.7 * abs(amp.next()) }
        popEnv *= 0.82
        let crack = popF.run(noise.next() * popEnv, cutoff: 2500, q: 0.7).high
        let bed = hiss.run(noise.next(), cutoff: 3500, q: 0.5).low * 0.08
        return (crack * 1.4 + bed, crack * 1.1 + bed)
    }
}

/// Reverse swell into a hit: band-passed noise rising in level and brightness, stopping at `end`.
func swell(_ bus: Bus, endingAt end: Double, len: Double, gain: Double) {
    var nl = freshNoise(), nr = freshNoise()
    var fl = SVF(), fr = SVF()
    bus.add(at: end - len, dur: len, gain: gain) { x in
        let p = x / len
        let c = 900 + 5000 * p * p
        let env = pow(p, 3) * min(1, (len - x) / 0.004)
        return (fl.run(nl.next(), cutoff: c, q: 1.1).band * env, fr.run(nr.next(), cutoff: c, q: 1.1).band * env)
    }
}

/// UI click: a short filtered-noise tick for the press and a quieter one for the release.
func uiClick(_ bus: Bus, at t: Double, gain: Double, center: Double) {
    for (offset, level) in [(0.0, 1.0), (0.075, 0.55)] {
        var noise = freshNoise()
        var f = SVF()
        bus.add(at: t + offset, dur: 0.03, pan: 0.15, gain: gain * level) { x in
            f.run(noise.next(), cutoff: center * (offset == 0 ? 1 : 1.25), q: 2.2).band
                * min(1, x / 0.0004) * exp(-x / 0.0045)
        }
    }
}

// MARK: - Harmony

struct Chord {
    let keys: [Double]
    let root: Double
}

let bbm9 = Chord(keys: [61, 65, 68, 72], root: 34)  // B♭m9: D♭ F A♭ C over B♭
let eb13 = Chord(keys: [61, 65, 67, 72], root: 39)  // E♭13: D♭ F G C over E♭
let abMaj9 = Chord(keys: [60, 63, 67, 70], root: 32)  // A♭maj9: C E♭ G B♭ over A♭
let fm9 = Chord(keys: [56, 63, 67, 72], root: 41)  // Fm9: A♭ E♭ G C over F
let cycle = [bbm9, eb13, abMaj9, fm9]

/// Two-bar sections; the layers change at the scene cuts.
enum Section {
    case intro, horn, hornRim, mellow, full, fullOpen, lift

    init(bar: Int) {
        switch bar {
        case 0, 1: self = .intro
        case 2, 3: self = .horn
        case 4, 5: self = .hornRim
        case 6, 7: self = .mellow
        case 8, 9: self = .full
        case 10, 11: self = .fullOpen
        default: self = .lift
        }
    }
}

// The hook, as (beat within a two-bar phrase, length in beats, note): A♭ pentatonic, swung.
let motif: [(Double, Double, Double)] = [
    (0.5, 0.4, 75), (1, 0.4, 77), (1.5, 1.2, 80), (3.25, 0.4, 82), (3.5, 1.5, 80),
    (5, 0.4, 77), (5.5, 0.4, 75), (6, 1.6, 72),
]
let answer: [(Double, Double, Double)] = [
    (0.5, 0.4, 72), (1, 0.4, 75), (1.5, 0.9, 77), (2.5, 0.4, 75), (3, 1.4, 80),
    (5, 0.4, 82), (5.5, 0.4, 80), (6, 1.6, 77),
]

// Rhodes comping per bar, swung: (beat, length in beats, velocity).
let comp: [(Double, Double, Double)] = [(0, 1.4, 1), (1.75, 0.6, 0.55), (2.5, 1.2, 0.8), (3.5, 0.4, 0.5)]

let hatVelocity: [Double] = [0.8, 0.3, 0.55, 0.35, 0.75, 0.3, 0.55, 0.4, 0.8, 0.3, 0.55, 0.35, 0.75, 0.3, 0.6, 0.45]
/// Swing: every second 16th is late by this much.
let swing = 0.04

let finalHit = 27.0
let accents: [Double] = [0, 4, 8, 12, 16, 20, 24, finalHit]
let swellLengths: [Double] = [0, 0.9, 0.6, 1.4, 0.6, 1.0, 1.6, 0]
/// The music dips for this long before every hit so the hit lands in a gap.
let preHitGap = 0.1

func chord(bar: Int) -> Chord { cycle[bar % 4] }

func render() -> (l: [Float], r: [Float]) {
    let drums = Bus(), bassBus = Bus(), keys = Bus(), horns = Bus(), dust = Bus(), fx = Bus(), ui = Bus()
    var kicks: [(t: Double, depth: Double)] = []
    func kickAt(_ t: Double, _ gain: Double) {
        kick(drums, at: t, gain: gain)
        kicks.append((t, 0.35 * gain))
    }
    let s16 = { (k: Int) in Double(k) * 0.125 + (k % 2 == 1 ? swing : 0) }

    for b in 0..<14 {
        let start = Double(b) * bar
        let end = min(start + bar, finalHit)
        let section = Section(bar: b)
        let c = chord(bar: b)

        // Boom-bap: kick on 1 and the and-of-2, snare on 3, a ghost kick before bar ends in fuller parts.
        if start < finalHit {
            kickAt(start, 0.9)
            kickAt(start + 0.75, 0.7)
            if start + 1 < end { snare(drums, at: start + 1, gain: 0.55) }
            if [.full, .fullOpen, .lift].contains(section), start + s16(13) < end - preHitGap {
                kickAt(start + s16(13), 0.45)
            }
            if [.hornRim, .fullOpen].contains(section) {
                for k in [6, 14] where start + s16(k) < end - preHitGap { rim(drums, at: start + s16(k), gain: 0.22) }
            }
        }
        if section == .lift, b == 12 {
            for k in [9, 11, 13, 14, 15] { snare(drums, at: start + 1 + s16(k - 8), gain: 0.18 + 0.03 * Double(k - 9)) }
        }

        for k in 0..<16 {
            let t = start + s16(k)
            guard t < end - preHitGap else { break }
            let v = hatVelocity[k] * (section == .mellow ? 0.75 : 1)
            hat(drums, at: t, gain: 0.3 * v, decay: 0.02, pan: 0.3)
            if section == .fullOpen || section == .lift, k == 6 || k == 14 {
                hat(drums, at: t, gain: 0.12, decay: 0.09, pan: -0.25)
            }
        }

        // Bass: root, a push on the and-of-2, the fifth, then a slide into the next bar.
        let next = chord(bar: b + 1)
        let fifth = c.root + 7
        let line: [(Double, Double, Double, Double)] = section == .mellow
            ? [(0, 1.4, c.root, -2), (1.5, 0.45, fifth, 0)]
            : [(0, 0.65, c.root, -2), (0.75, 0.4, c.root, 0), (1.25 + swing, 0.4, fifth, 0),
               (1.75, 0.22, next.root + (next.root > c.root ? -1 : 1), 0)]
        for (at, len, note, slide) in line where start + at < end - preHitGap {
            bass(bassBus, note: note, at: start + at, dur: min(len, end - preHitGap - start - at), gain: 0.42,
                 slideFrom: slide)
        }

        // Electric piano comping; the mellow section holds whole chords instead.
        let pattern: [(Double, Double, Double)] = section == .mellow ? [(0, 3.6, 0.9)] : comp
        for (beatAt, beats, vel) in pattern {
            let t = start + beatAt * beat
            guard t < end - preHitGap else { continue }
            for (i, n) in c.keys.enumerated() {
                rhodes(keys, note: n, at: t + Double(i) * 0.008, dur: min(beats * beat, end - preHitGap - t),
                       gain: 0.085 * vel, bright: section == .mellow ? 0.7 : 1)
            }
        }
    }

    // The horn motif: question in 4-8 s, answer in 8-12 s, back in 16-24 s, an octave down in the mellow part.
    for (phraseStart, phrase, shift) in [(4.0, motif, 0.0), (8, answer, 0), (12, motif, -12), (16, motif, 0),
                                         (20, answer, 0)] {
        for (beatAt, beats, note) in phrase {
            let t = phraseStart + beatAt * beat
            guard t + beats * beat < phraseStart + 4 - preHitGap else { continue }
            horn(horns, note: note + shift, at: t, dur: beats * beat - 0.05, gain: shift < 0 ? 0.11 : 0.085, pan: 0.1)
        }
    }
    // Climb into the final hit.
    for (k, note) in [75.0, 77, 80, 82].enumerated() {
        horn(horns, note: note, at: 24.5 + Double(k) * 0.5, dur: 0.38, gain: 0.08, pan: 0.1)
    }

    vinyl(dust, gain: 0.05)

    for (a, swellLen) in zip(accents, swellLengths) {
        let isFinal = a == finalHit
        kick(fx, at: a, gain: 0.7)
        let stab = isFinal ? abMaj9 : chord(bar: Int(a / bar))
        for (i, n) in (stab.keys + [stab.keys[1] + 12]).enumerated() {
            rhodes(fx, note: n + 12, at: a + Double(i) * 0.006, dur: isFinal ? 2.6 : 0.45, gain: 0.055, bright: 1.8,
                   decay: isFinal ? 1.4 : 0.6)
        }
        if swellLen > 0 { swell(fx, endingAt: a - preHitGap, len: swellLen, gain: 0.22) }
    }
    // Final chord: A♭maj9 with the bass and a low piano ringing out from 27.0.
    for n in [44.0, 56] + abMaj9.keys { rhodes(fx, note: n, at: finalHit, dur: 2.6, gain: 0.07, decay: 1.5) }
    bass(fx, note: 32, at: finalHit, dur: 2.6, gain: 0.4, slideFrom: -2)

    for t in clickTimes { uiClick(ui, at: t, gain: 0.32, center: 4200) }
    for t in keyTimes {
        for (k, dt) in [0.0, 0.06, 0.12].enumerated() { uiClick(ui, at: t + dt, gain: 0.26, center: 1900 + 300 * Double(k)) }
    }

    let echo = pingPong(horns.l, horns.r, time: 0.375, feedback: 0.35)
    let side = sidechain(kicks)
    let gate = musicGate()
    var l = [Float](repeating: 0, count: frameCount), r = l
    var send = l
    for n in 0..<frameCount {
        let hl = horns.l[n] + 0.4 * echo.l[n], hr = horns.r[n] + 0.4 * echo.r[n]
        let g = gate[n], s = side[n]
        let ml = ((bassBus.l[n] + keys.l[n] + hl) * s + drums.l[n] + dust.l[n]) * g
        let mr = ((bassBus.r[n] + keys.r[n] + hr) * s + drums.r[n] + dust.r[n]) * g
        l[n] = ml + fx.l[n] + ui.l[n]
        r[n] = mr + fx.r[n] + ui.r[n]
        send[n] = (0.3 * (drums.l[n] + drums.r[n]) + 0.5 * (hl + hr) + 0.4 * (keys.l[n] + keys.r[n])) * g
            + 0.35 * (fx.l[n] + fx.r[n])
    }
    let wetL = reverb(send, spread: 0), wetR = reverb(send, spread: 23)
    for n in 0..<frameCount {
        l[n] += wetL[n]
        r[n] += wetR[n]
    }
    return (l, r)
}

/// Kick-triggered duck for the tonal layers: a gentle lo-fi pump.
func sidechain(_ kicks: [(t: Double, depth: Double)]) -> [Float] {
    var g = [Float](repeating: 1, count: frameCount)
    for k in kicks {
        let first = Int(k.t * sampleRate)
        for i in 0..<Int(0.5 * sampleRate) where first + i < frameCount {
            let x = Double(i) / sampleRate
            g[first + i] = min(g[first + i], Float(1 - k.depth * min(1, x / 0.006) * exp(-x / 0.16)))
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
            g[n] = Float(1 - 0.75 * min(1, into / 0.012))
        }
    }
    for n in Int(finalHit * sampleRate)..<frameCount {
        g[n] = Float(0.25 * exp(-(Double(n) / sampleRate - finalHit) / 0.05))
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
    let acting = g.filter { $0 < 0.999 }.count
    print(String(format: "Limiter: gain reduction on %.2f %% of samples, deepest %.2f dB", 100 * Double(acting) / Double(frameCount), dB(Double(g.min()!))))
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
        FileHandle.standardError.write("usage: swift music-desktop.swift <out.wav> | --analyze <in.wav>\n".data(using: .utf8)!)
        exit(2)
    }
    print("Cursor clicks (s): " + clickTimes.map { String(format: "%.2f", $0) }.joined(separator: ", "))
    print("Key presses (s): " + keyTimes.map { String(format: "%.2f", $0) }.joined(separator: ", "))
    exit(try analyze(URL(fileURLWithPath: path)) ? 0 : 1)
} catch {
    FileHandle.standardError.write("error: \(error)\n".data(using: .utf8)!)
    exit(1)
}
