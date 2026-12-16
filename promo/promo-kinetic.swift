// The 30 s promo video in the kinetic-typography style: full-screen words slam, flip and
// slide in on solid colour fields, and the real settings window follows as proof.
//
// Inputs (promo/build/frames/): the window captures, pill.png, canvas.png, region-overlay.png,
// icon.png, and promo/build/music-kinetic.wav from promo/music-kinetic.swift.
//
//   swiftc -O promo/promo-kinetic.swift -o promo/build/Promo-kinetic
//   promo/build/Promo-kinetic                  # promo/screen-replay-promo-kinetic.mp4 (~6 Mbit/s)
//   promo/build/Promo-kinetic --github         # promo/build/screen-replay-promo-kinetic-github.mp4 (< 10 MB)
//   promo/build/Promo-kinetic --grab <mp4> <t1,t2,...> <outdir>   # full-size PNGs at those times
//   promo/build/Promo-kinetic --info <mp4>     # duration, frames, size, codecs, bitrates
import AVFoundation
import AppKit
import CoreText

let promoDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
let buildDir = promoDir.appendingPathComponent("build")
let framesDir = buildDir.appendingPathComponent("frames")

let W: CGFloat = 1920, H: CGFloat = 1080
let fps: Int32 = 30
/// Motion-blur exposure, in frames.
let shutter: CGFloat = 0.5
let frameTotal = 900
let srgb = CGColorSpace(name: CGColorSpace.sRGB)!

// Scene changes, and the word slams that get a brass stab in music-kinetic.swift (same lists).
let accents: [CGFloat] = [0, 4, 8, 12, 16, 20, 24, 27]
let slams: [CGFloat] = [0.5, 2.5, 4.5, 5, 8.5, 9, 11, 13, 16.5, 20.5, 21, 21.5, 24.5, 25, 26]
let keyTicks: [CGFloat] = [17, 17.125, 17.25]

// MARK: - Assets

func loadImage(_ name: String) -> CGImage {
    let url = framesDir.appendingPathComponent(name)
    guard let src = CGImageSourceCreateWithURL(url as CFURL, nil),
        let img = CGImageSourceCreateImageAtIndex(src, 0, nil)
    else { fatalError("cannot read \(url.path)") }
    return img
}

func color(_ hex: UInt32, _ a: CGFloat = 1) -> CGColor {
    CGColor(
        srgbRed: CGFloat((hex >> 16) & 0xff) / 255, green: CGFloat((hex >> 8) & 0xff) / 255,
        blue: CGFloat(hex & 0xff) / 255, alpha: a)
}

let ink = color(0x111827)
let red = color(0xE5383B)
let blue = color(0x2F6BFF)
let cream = color(0xF4EFE6)
let white = color(0xFFFFFF)

// MARK: - Easing

func clamp01(_ x: CGFloat) -> CGFloat { min(max(x, 0), 1) }
func progress(_ t: CGFloat, _ a: CGFloat, _ b: CGFloat) -> CGFloat { clamp01((t - a) / (b - a)) }
func easeInOut(_ x: CGFloat) -> CGFloat {
    x < 0.5 ? 4 * x * x * x : 1 - pow(-2 * x + 2, 3) / 2
}
func easeIn(_ x: CGFloat) -> CGFloat { x * x * x }
func easeOut(_ x: CGFloat) -> CGFloat { 1 - pow(1 - x, 3) }
/// Overshoots and settles with zero speed.
func easeOutBack(_ x: CGFloat, _ c1: CGFloat = 1.9) -> CGFloat {
    let c3 = c1 + 1
    return 1 + c3 * pow(x - 1, 3) + c1 * pow(x - 1, 2)
}
func easeInOutBack(_ x: CGFloat) -> CGFloat {
    let c2: CGFloat = 0.7 * 1.525
    return x < 0.5
        ? pow(2 * x, 2) * ((c2 + 1) * 2 * x - c2) / 2
        : (pow(2 * x - 2, 2) * ((c2 + 1) * (2 * x - 2) + c2) + 2) / 2
}
func lerp(_ a: CGFloat, _ b: CGFloat, _ p: CGFloat) -> CGFloat { a + (b - a) * p }
func lerp(_ a: CGPoint, _ b: CGPoint, _ p: CGFloat) -> CGPoint { CGPoint(x: lerp(a.x, b.x, p), y: lerp(a.y, b.y, p)) }
func lerp(_ a: CGRect, _ b: CGRect, _ p: CGFloat) -> CGRect {
    CGRect(x: lerp(a.minX, b.minX, p), y: lerp(a.minY, b.minY, p), width: lerp(a.width, b.width, p),
           height: lerp(a.height, b.height, p))
}

// MARK: - Drawing helpers (the context is flipped: origin top-left, y down)

func drawImage(_ ctx: CGContext, _ img: CGImage, in r: CGRect) {
    ctx.saveGState()
    ctx.translateBy(x: r.minX, y: r.maxY)
    ctx.scaleBy(x: 1, y: -1)
    ctx.interpolationQuality = .high
    ctx.draw(img, in: CGRect(origin: .zero, size: r.size))
    ctx.restoreGState()
}

func font(_ size: CGFloat, _ weight: NSFont.Weight, monoDigits: Bool = false) -> CTFont {
    (monoDigits ? NSFont.monospacedDigitSystemFont(ofSize: size, weight: weight)
        : NSFont.systemFont(ofSize: size, weight: weight)) as CTFont
}

struct Text {
    let line: CTLine
    let width, ascent, descent: CGFloat

    init(_ s: String, _ f: CTFont, _ c: CGColor, kern: CGFloat = 0) {
        let attr = NSAttributedString(
            string: s,
            attributes: [
                NSAttributedString.Key(kCTFontAttributeName as String): f,
                NSAttributedString.Key(kCTForegroundColorAttributeName as String): c,
                NSAttributedString.Key(kCTKernAttributeName as String): kern,
            ])
        line = CTLineCreateWithAttributedString(attr)
        var a: CGFloat = 0, d: CGFloat = 0
        width = CGFloat(CTLineGetTypographicBounds(line, &a, &d, nil)) - kern
        ascent = a
        descent = d
    }

    func draw(_ ctx: CGContext, x: CGFloat, baseline: CGFloat) {
        ctx.saveGState()
        ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
        ctx.textPosition = CGPoint(x: x, y: baseline)
        CTLineDraw(line, ctx)
        ctx.restoreGState()
    }
}

func roundRect(_ r: CGRect, _ radius: CGFloat) -> CGPath {
    CGPath(roundedRect: r, cornerWidth: min(radius, r.width / 2), cornerHeight: min(radius, r.height / 2),
           transform: nil)
}

// MARK: - Words

enum Entry {
    case slam, flip, slide, rise

    /// The window around the beat `t` in which the word arrives; it is in place
    /// (overshooting) on the beat and settles with zero speed after it.
    func window(_ t: CGFloat) -> (CGFloat, CGFloat) {
        switch self {
        case .slam: (t - 0.1, t + 0.12)
        case .flip: (t - 0.08, t + 0.16)
        case .slide: (t - 0.12, t + 0.14)
        case .rise: (t - 0.06, t + 0.18)
        }
    }
}

enum Paint { case text, red, blue }

let heroWeight = NSFont.Weight.heavy
let heroKern: (CGFloat) -> CGFloat = { -0.025 * $0 }

struct Word {
    let text: String
    let t: CGFloat
    let entry: Entry
    let size: CGFloat
    /// The word in the scene's colours and in the inverted ones.
    let normal, inverted: Text
    let shade: Text
    var hero = CGPoint.zero  // x, baseline
    var compact = CGPoint.zero
    var compactScale: CGFloat = 1

    var width: CGFloat { normal.width }
    var capHeight: CGFloat { 0.72 * size }
}

/// One line of the hero layout: a size and groups of words that arrive together.
struct LineSpec {
    let size: CGFloat
    let groups: [(String, CGFloat, Entry, Paint)]
}

let compactColumn = CGRect(x: 84, y: 0, width: 560, height: H)
let cardWidth: CGFloat = 1160
let cardCenter = CGPoint(x: W - 70 - cardWidth / 2, y: 540)
let heroX: CGFloat = 140
let clipFrame = CGRect(x: 1360, y: 400, width: 440, height: 286)

final class Scene {
    let start, end: CGFloat
    let field, ink: CGColor
    let invertAt: CGFloat?
    var words: [Word] = []
    var subtitle: [(Text, Text, CGPoint)] = []
    let compactAt: CGFloat
    /// When the proof card has landed.
    let land: CGFloat
    var heroBottom: CGFloat = 0

    init(start: CGFloat, end: CGFloat, field: CGColor, ink: CGColor, invertAt: CGFloat? = nil, lines: [LineSpec],
         subtitle: String, compactAt: CGFloat, land: CGFloat, maxWidth: CGFloat = W - 2 * heroX,
         extraBelow: CGFloat = 0, lead: CGFloat = 1.06)
    {
        self.start = start
        self.end = end
        self.field = field
        self.ink = ink
        self.invertAt = invertAt
        self.compactAt = compactAt
        self.land = land

        func paint(_ p: Paint, inverted: Bool) -> CGColor {
            switch p {
            case .text: inverted ? field : ink
            case .red: red
            case .blue: blue
            }
        }

        // Hero layout: each line shrinks until it fits, the block is centred vertically.
        var placed: [[Word]] = []
        var sizes: [CGFloat] = []
        for spec in lines {
            let pieces = spec.groups.flatMap { g in g.0.split(separator: " ").map { (String($0), g.1, g.2, g.3) } }
            func lineWidth(_ size: CGFloat) -> CGFloat {
                let f = font(size, heroWeight)
                let space = Text(" ", f, ink).width
                return pieces.map { Text($0.0, f, ink, kern: heroKern(size)).width }.reduce(0, +)
                    + space * CGFloat(pieces.count - 1)
            }
            var size = spec.size
            while lineWidth(size) > maxWidth { size -= 2 }
            if size < spec.size { print("note: hero line shrunk from \(spec.size) to \(size)") }
            sizes.append(size)
            let f = font(size, heroWeight)
            let space = Text(" ", f, ink).width
            var row: [Word] = []
            var x = heroX
            for (piece, t, entry, p) in pieces {
                let w = Word(
                    text: piece, t: t, entry: entry, size: size,
                    normal: Text(piece, f, paint(p, inverted: false), kern: heroKern(size)),
                    inverted: Text(piece, f, paint(p, inverted: true), kern: heroKern(size)),
                    shade: Text(piece, f, color(0x000000), kern: heroKern(size)),
                    hero: CGPoint(x: x, y: 0))
                row.append(w)
                x += w.width + space
            }
            placed.append(row)
        }
        let blockH = sizes.reduce(0) { $0 + $1 * lead } + extraBelow
        var y = (H - blockH) / 2
        for (i, row) in placed.enumerated() {
            let baseline = y + sizes[i] * 0.86
            words += row.map { var w = $0; w.hero.y = baseline; return w }
            y += sizes[i] * lead
            heroBottom = baseline + sizes[i] * 0.2
        }

        // Compact layout: the same words reflowed into the left column, with the subtitle under them.
        var cs: CGFloat = 84
        while true {
            let space = Text(" ", font(cs, heroWeight), ink).width
            let pos = balancedFlow(words.map { $0.width * cs / $0.size }, space: space, width: compactColumn.width)
            let row = pos.last!.1
            let subFont = font(36, .medium)
            let subLines = wrap(subtitle, subFont, compactColumn.width)
            let titleH = CGFloat(row + 1) * cs * 1.04
            let subGap: CGFloat = 30
            let subH = CGFloat(subLines.count) * 36 * 1.3
            let total = titleH + subGap + subH
            if total > 620, cs > 50 { cs -= 2; continue }
            let top = (H - total) / 2
            for (i, (x, r)) in pos.enumerated() {
                words[i].compact = CGPoint(x: compactColumn.minX + x, y: top + CGFloat(r) * cs * 1.04 + cs * 0.86)
                words[i].compactScale = cs / words[i].size
            }
            var sy = top + titleH + subGap + 36 * 0.95
            for s in subLines {
                self.subtitle.append(
                    (Text(s, subFont, ink.copy(alpha: 0.86)!), Text(s, subFont, field.copy(alpha: 0.86)!),
                     CGPoint(x: compactColumn.minX, y: sy)))
                sy += 36 * 1.3
            }
            break
        }
    }

    /// The inversion snaps on the frame of the beat: all its sub-frame samples are inverted.
    func inverted(_ t: CGFloat) -> Bool { invertAt.map { t >= $0 - shutter / CGFloat(fps) } ?? false }
    func fieldColor(_ t: CGFloat) -> CGColor { inverted(t) ? ink : field }
    func inkColor(_ t: CGFloat) -> CGColor { inverted(t) ? field : ink }

    /// How far the hero words have left: they shrink and fade in place, quickly.
    func heroOut(_ t: CGFloat) -> CGFloat { progress(t, compactAt, compactAt + 0.12) }

    /// Word `j` rises into its place in the column from a mask, a moment after the hero words go.
    func compactIn(_ j: Int, _ t: CGFloat) -> CGFloat {
        let a = compactAt + 0.05 + 0.02 * CGFloat(j)
        return progress(t, a, a + 0.2)
    }

    func drawWords(_ ctx: CGContext, _ t: CGFloat) {
        let inv = inverted(t)
        let out = heroOut(t)
        for (j, w) in words.enumerated() {
            let text = inv ? w.inverted : w.normal
            let q = compactIn(j, t)
            if q > 0 {
                ctx.saveGState()
                ctx.translateBy(x: w.compact.x, y: w.compact.y)
                ctx.scaleBy(x: w.compactScale, y: w.compactScale)
                ctx.clip(to: CGRect(x: -20, y: -w.size * 1.1, width: w.width + 40, height: w.size * 1.36))
                text.draw(ctx, x: 0, baseline: (1 - easeOutBack(q, 1.2)) * w.size * 1.2)
                ctx.restoreGState()
            }
            guard out < 1 else { continue }
            let (a, b) = w.entry.window(w.t)
            let p = progress(t, a, b)
            guard p > 0 else { continue }
            let mid = CGPoint(x: w.width / 2, y: -w.capHeight / 2)
            let k = 1 - 0.12 * easeIn(out)
            ctx.saveGState()
            ctx.setAlpha(1 - out)
            ctx.translateBy(x: w.hero.x + mid.x, y: w.hero.y + mid.y)
            ctx.scaleBy(x: k, y: k)
            ctx.translateBy(x: -mid.x, y: -mid.y)
            ctx.beginTransparencyLayer(auxiliaryInfo: nil)
            switch w.entry {
            case .slam:
                let s = lerp(1.6, 1, easeOutBack(p, 2.2))
                ctx.setAlpha(clamp01(p * 4))
                ctx.translateBy(x: mid.x, y: mid.y)
                ctx.scaleBy(x: s, y: s)
                ctx.translateBy(x: -mid.x, y: -mid.y)
                text.draw(ctx, x: 0, baseline: 0)
            case .flip:
                // A rotation about the word's horizontal axis: squash it and shade it while it is edge-on.
                let angle = (1 - easeOutBack(p, 1.6)) * .pi / 2
                let sy = max(0.02, cos(angle))
                ctx.setAlpha(clamp01(p * 3))
                ctx.translateBy(x: mid.x, y: mid.y)
                ctx.scaleBy(x: 1 + 0.06 * (1 - sy), y: sy)
                ctx.translateBy(x: -mid.x, y: -mid.y)
                ctx.beginTransparencyLayer(auxiliaryInfo: nil)
                text.draw(ctx, x: 0, baseline: 0)
                ctx.setAlpha(0.55 * (1 - sy))
                w.shade.draw(ctx, x: 0, baseline: 0)
                ctx.endTransparencyLayer()
            case .slide:
                ctx.setAlpha(clamp01(p * 3))
                text.draw(ctx, x: (1 - easeOutBack(p, 1.3)) * 1100, baseline: 0)
            case .rise:
                ctx.clip(to: CGRect(x: -40, y: -w.size * 1.1, width: w.width + 80, height: w.size * 1.4))
                text.draw(ctx, x: 0, baseline: (1 - easeOutBack(p, 1.0)) * w.size * 1.15)
            }
            ctx.endTransparencyLayer()
            ctx.restoreGState()
        }
        // The subtitle rises line by line once the words have moved into the column.
        for (i, (normal, invertedText, at)) in subtitle.enumerated() {
            let p = progress(t, compactAt + 0.16 + 0.05 * CGFloat(i), compactAt + 0.36 + 0.05 * CGFloat(i))
            guard p > 0 else { continue }
            ctx.saveGState()
            ctx.clip(to: CGRect(x: at.x - 20, y: at.y - 44, width: compactColumn.width + 40, height: 58))
            (inv ? invertedText : normal).draw(ctx, x: at.x, baseline: at.y + (1 - easeOutBack(p, 1.0)) * 50)
            ctx.restoreGState()
        }
    }

    /// The centre of the last word on screen: the next colour wipes out from here.
    func lastWordCenter(_ t: CGFloat) -> CGPoint {
        let w = words.last!
        let (o, k) = t < compactAt ? (w.hero, 1) : (w.compact, w.compactScale)
        return CGPoint(x: o.x + w.width / 2 * k, y: o.y - w.capHeight / 2 * k)
    }

    /// Decorations leave as the words move into the column.
    func decorAlpha(_ t: CGFloat) -> CGFloat { 1 - progress(t, compactAt, compactAt + 0.12) }
}

/// Greedy line breaks at the narrowest width that still gives the fewest lines, so the
/// lines come out even and no word is left alone on the last one. Returns (x, row) per item.
func balancedFlow(_ widths: [CGFloat], space: CGFloat, width: CGFloat) -> [(CGFloat, Int)] {
    func flow(_ limit: CGFloat) -> [(CGFloat, Int)] {
        var x: CGFloat = 0, row = 0
        var pos: [(CGFloat, Int)] = []
        for w in widths {
            if x > 0, x + w > limit { x = 0; row += 1 }
            pos.append((x, row))
            x += w + space
        }
        return pos
    }
    let rows = flow(width).last!.1
    var limit = width
    while limit > 40, flow(limit - 4).last!.1 == rows { limit -= 4 }
    return flow(limit)
}

func wrap(_ s: String, _ f: CTFont, _ width: CGFloat) -> [String] {
    let words = s.split(separator: " ").map(String.init)
    let pos = balancedFlow(words.map { Text($0, f, ink).width }, space: Text(" ", f, ink).width, width: width)
    return (0...pos.last!.1).map { r in zip(words, pos).filter { $0.1.1 == r }.map(\.0).joined(separator: " ") }
}

// MARK: - Cards

func pixels(_ img: CGImage) -> [UInt8] {
    var buf = [UInt8](repeating: 0, count: img.width * img.height * 4)
    let ctx = CGContext(
        data: &buf, width: img.width, height: img.height, bitsPerComponent: 8, bytesPerRow: img.width * 4,
        space: srgb, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    ctx.draw(img, in: CGRect(x: 0, y: 0, width: img.width, height: img.height))
    return buf
}

// Element bounds in the 1800×1282 captures, measured from the pixels. The selection is
// measured in region-overlay.png (3024×1964).
enum Element {
    static let bufferRows = CGRect(x: 450, y: 298, width: 1262, height: 275)
    static let presetCards = CGRect(x: 450, y: 346, width: 1286, height: 448)
    static let addMenu = CGRect(x: 1176, y: 203, width: 560, height: 332)
    static let addButton = CGPoint(x: 1638, y: 196)
    static let hotkeyRows = CGRect(x: 450, y: 306, width: 1286, height: 412)
    static let indicatorRows = CGRect(x: 450, y: 298, width: 1262, height: 296)
    static let themeRows = CGRect(x: 450, y: 242, width: 1286, height: 275)
    static let darkButton = CGPoint(x: 1618, y: 312)
    static let selection = CGRect(x: 1600, y: 586, width: 880, height: 790)
    /// Where the REC pill sits on the canvas screen in the hook: top right, at its real size
    /// (pill.png and canvas.png are both 2× captures).
    static let pillOnScreen = CGRect(x: 3024 - 48 - 400, y: 48, width: 400, height: 80)
}

struct Assets {
    let presets = loadImage("presets-light.png")
    let addMenu = loadImage("add-menu-light.png")
    let recording = loadImage("recording-light.png")
    let indicators = loadImage("indicators-light.png")
    let hotkeys = loadImage("hotkeys-light.png")
    let generalLight = loadImage("general-light.png")
    let generalDark = loadImage("general-dark.png")
    let pill = loadImage("pill.png")
    let canvas = loadImage("canvas.png")
    let icon = loadImage("icon.png")
    let screen: CGImage
    /// The open Add menu alone: add-menu-light.png where it differs from presets-light.png.
    let menu: CGImage

    init() {
        let overlay = loadImage("region-overlay.png")
        let ctx = CGContext(
            data: nil, width: canvas.width, height: canvas.height, bitsPerComponent: 8, bytesPerRow: 0,
            space: srgb, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        let full = CGRect(x: 0, y: 0, width: canvas.width, height: canvas.height)
        ctx.draw(canvas, in: full)
        ctx.draw(overlay, in: full)
        screen = ctx.makeImage()!

        let w = addMenu.width
        var open = pixels(addMenu)
        let closed = pixels(presets)
        for i in stride(from: 0, to: open.count, by: 4) {
            let x = (i / 4) % w, y = (i / 4) / w
            if Element.addMenu.contains(CGPoint(x: x, y: y)) { continue }
            let d = (0..<3).map { abs(Int(open[i + $0]) - Int(closed[i + $0])) }.max()!
            if d <= 3 { open.replaceSubrange(i..<i + 4, with: [0, 0, 0, 0]) }
        }
        let layer = CGContext(
            data: &open, width: w, height: addMenu.height, bitsPerComponent: 8, bytesPerRow: w * 4, space: srgb,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        menu = layer.makeImage()!
    }
}

func size(_ img: CGImage) -> CGSize { CGSize(width: img.width, height: img.height) }

/// Image pixels → screen for a proof card that slides and tilts in, lands at `land`
/// and then pushes in slowly until `end`. Nil before it starts to move.
func cardTransform(_ s: CGSize, t: CGFloat, land: CGFloat, end: CGFloat) -> CGAffineTransform? {
    let p = progress(t, land - 0.34, land)
    guard p > 0 else { return nil }
    let e = easeOutBack(p, 1.25)
    let push = 1 + 0.025 * easeInOut(progress(t, land, end))
    let k = cardWidth / s.width * push * (1 + 0.08 * (1 - e))
    return CGAffineTransform(translationX: cardCenter.x + 900 * (1 - e), y: cardCenter.y + 60 * (1 - e))
        .rotated(by: 0.16 * (1 - e))
        .scaledBy(x: k, y: k)
        .translatedBy(x: -s.width / 2, y: -s.height / 2)
}

/// Draws the card with its shadow under `tf`; `body` draws the image(s) inside the rounded clip.
func drawCard(_ ctx: CGContext, _ s: CGSize, _ tf: CGAffineTransform, body: () -> Void) {
    let r = CGRect(origin: .zero, size: s)
    let radius: CGFloat = 26
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -28), blur: 60, color: color(0x000000, 0.4))
    ctx.concatenate(tf)
    ctx.addPath(roundRect(r, radius))
    ctx.setFillColor(color(0x202020))
    ctx.fillPath()
    ctx.restoreGState()
    ctx.saveGState()
    ctx.concatenate(tf)
    ctx.addPath(roundRect(r, radius))
    ctx.clip()
    body()
    ctx.restoreGState()
}

/// Dims the card around `element` and outlines it, under the card's transform.
func highlight(_ ctx: CGContext, _ s: CGSize, _ tf: CGAffineTransform, element: CGRect, alpha: CGFloat,
               tint: CGColor = red)
{
    guard alpha > 0 else { return }
    let k = hypot(tf.a, tf.b)
    let r = element.insetBy(dx: -12, dy: -12)
    ctx.saveGState()
    ctx.concatenate(tf)
    ctx.saveGState()
    ctx.addPath(roundRect(CGRect(origin: .zero, size: s), 26))
    ctx.clip()
    ctx.addRect(CGRect(origin: .zero, size: s))
    ctx.addPath(roundRect(r, 22))
    ctx.setFillColor(color(0x000000, 0.2 * alpha))
    ctx.fillPath(using: .evenOdd)
    ctx.restoreGState()
    ctx.setAlpha(alpha)
    ctx.setShadow(offset: .zero, blur: 22, color: tint.copy(alpha: 0.9)!)
    ctx.addPath(roundRect(r, 22))
    ctx.setStrokeColor(tint)
    ctx.setLineWidth(5 / k)
    ctx.strokePath()
    ctx.restoreGState()
}

// MARK: - Promo

final class Promo {
    let a = Assets()
    let scenes: [Scene]
    let outroTitle = Text("Screen Replay", font(150, heroWeight), ink, kern: heroKern(150))
    let outroSub = Text("For Windows and macOS", font(54, .medium), ink.copy(alpha: 0.78)!)
    let outroField = cream
    let ruler = font(64, .bold, monoDigits: true)
    let keyFont = font(84, .semibold)
    let toggleFont = font(34, .bold)

    init() {
        scenes = [
            Scene(
                start: 0, end: 4, field: ink, ink: white,
                lines: [
                    LineSpec(size: 230, groups: [("Missed", 0, .slam, .text)]),
                    LineSpec(size: 200, groups: [("the", 0.5, .slam, .text), ("moment?", 0.5, .slam, .red)]),
                ],
                subtitle: "Screen Replay was already recording.", compactAt: 2.0, land: 2.3),
            Scene(
                start: 4, end: 8, field: blue, ink: white,
                lines: [
                    LineSpec(size: 210, groups: [("Keep", 4, .slam, .text), ("the minute", 4.5, .slam, .text)]),
                    LineSpec(size: 120, groups: [("before you hit Start", 5, .slide, .text)]),
                ],
                subtitle: "Pre-roll and post-roll, up to 300 s each", compactAt: 5.75, land: 6.05, extraBelow: 230),
            Scene(
                start: 8, end: 12, field: cream, ink: ink,
                lines: [
                    LineSpec(size: 165, groups: [("A", 8, .slam, .text), ("window,", 8, .slam, .blue)]),
                    LineSpec(size: 165, groups: [("a", 8.5, .flip, .text), ("region", 8.5, .flip, .red)]),
                    LineSpec(size: 165, groups: [("or a whole", 9, .rise, .text), ("monitor", 9, .rise, .blue)]),
                ],
                subtitle: "Save each one as a preset", compactAt: 9.75, land: 10.05),
            Scene(
                start: 12, end: 16, field: red, ink: white,
                lines: [
                    LineSpec(size: 240, groups: [("Drag", 12, .slam, .text)]),
                    LineSpec(size: 130, groups: [("to pick a region", 13, .rise, .text)]),
                ],
                subtitle: "Any rectangle on any monitor", compactAt: 13.75, land: 14.05, lead: 1.32),
            Scene(
                start: 16, end: 20, field: ink, ink: white,
                lines: [
                    LineSpec(size: 170, groups: [("Start", 16, .slam, .red), ("and stop", 16, .slam, .text)]),
                    LineSpec(size: 170, groups: [("from anywhere", 16.5, .flip, .text)]),
                ],
                subtitle: "Global hotkeys, all configurable", compactAt: 18.0, land: 18.3, extraBelow: 200),
            Scene(
                start: 20, end: 24, field: blue, ink: white,
                lines: [
                    LineSpec(size: 150, groups: [("A REC pill", 20, .slam, .text)]),
                    LineSpec(size: 150, groups: [("that stays out", 20.5, .flip, .text)]),
                    LineSpec(size: 150, groups: [("of your clips", 21, .slam, .text)]),
                ],
                subtitle: "It's excluded from screen capture", compactAt: 22.0, land: 22.3,
                maxWidth: clipFrame.minX - 70 - heroX),
            Scene(
                start: 24, end: 27, field: cream, ink: ink, invertAt: 24.5,
                lines: [
                    LineSpec(size: 210, groups: [("Light", 24, .slam, .text), ("or dark,", 24.5, .slam, .red)]),
                    LineSpec(size: 120, groups: [("English or Russian", 25, .slide, .text)]),
                ],
                subtitle: "Switches live, no restart", compactAt: 25.25, land: 25.5,
                maxWidth: W - 2 * heroX - 280),
        ]
    }

    // MARK: Proof cards

    func proof(_ i: Int, _ ctx: CGContext, _ t: CGFloat) {
        let sc = scenes[i]
        let lit = progress(t, sc.land + 0.05, sc.land + 0.3)
        func shot(_ img: CGImage, _ element: CGRect, tint: CGColor = red) {
            let s = size(img)
            guard let tf = cardTransform(s, t: t, land: sc.land, end: sc.end) else { return }
            drawCard(ctx, s, tf) { drawImage(ctx, img, in: CGRect(origin: .zero, size: s)) }
            highlight(ctx, s, tf, element: element, alpha: lit, tint: tint)
        }
        switch i {
        case 0:
            // The screen with the REC pill popping into its top-right corner at its real size;
            // then the camera inside the card zooms into that corner, as far as the screen allows.
            let s = size(a.canvas)
            guard let tf = cardTransform(s, t: t, land: sc.land, end: sc.end) else { return }
            let pop = progress(t, 2.4, 2.62)
            let z = lerp(1, 2.6, easeInOut(progress(t, 2.62, 3.3)))
            let pc = CGPoint(x: Element.pillOnScreen.midX, y: Element.pillOnScreen.midY)
            let inner = CGAffineTransform(
                translationX: min(0, max(s.width * (1 - z), s.width / 2 - z * pc.x)),
                y: min(0, max(s.height * (1 - z), s.height / 2 - z * pc.y))
            ).scaledBy(x: z, y: z)
            drawCard(ctx, s, tf) {
                ctx.concatenate(inner)
                drawImage(ctx, a.canvas, in: CGRect(origin: .zero, size: s))
                guard pop > 0 else { return }
                let r = Element.pillOnScreen
                let k = easeOutBack(pop, 2.0)
                ctx.saveGState()
                ctx.setAlpha(clamp01(pop * 3))
                ctx.translateBy(x: r.midX, y: r.midY)
                ctx.scaleBy(x: k, y: k)
                drawImage(ctx, a.pill, in: CGRect(x: -r.width / 2, y: -r.height / 2, width: r.width, height: r.height))
                ctx.restoreGState()
            }
            highlight(ctx, s, tf, element: Element.pillOnScreen.applying(inner), alpha: progress(t, 3.0, 3.25), tint: white)
        case 1: shot(a.recording, Element.bufferRows)
        case 2:
            let s = size(a.presets)
            guard let tf = cardTransform(s, t: t, land: sc.land, end: sc.end) else { return }
            // The Add menu drops out of the Add button on the beat.
            let open = progress(t, 10.92, 11.14)
            drawCard(ctx, s, tf) {
                drawImage(ctx, open < 1 ? a.presets : a.addMenu, in: CGRect(origin: .zero, size: s))
                guard open > 0, open < 1 else { return }
                let anchor = Element.addButton
                let k = lerp(0.8, 1, easeOutBack(open, 1.4))
                ctx.saveGState()
                ctx.setAlpha(clamp01(open * 2.5))
                ctx.translateBy(x: anchor.x, y: anchor.y)
                ctx.scaleBy(x: k, y: k)
                ctx.translateBy(x: -anchor.x, y: -anchor.y)
                drawImage(ctx, a.menu, in: CGRect(origin: .zero, size: s))
                ctx.restoreGState()
            }
            let element = lerp(Element.presetCards, Element.addMenu, easeInOut(progress(t, 10.95, 11.3)))
            highlight(ctx, s, tf, element: element, alpha: lit)
        case 3: shot(a.screen, Element.selection, tint: cream)
        case 4: shot(a.hotkeys, Element.hotkeyRows)
        case 5: shot(a.indicators, Element.indicatorRows)
        default:
            let s = size(a.generalLight)
            guard let tf = cardTransform(s, t: t, land: sc.land, end: sc.end) else { return }
            let wipe = easeInOut(progress(t, 26.0, 26.45))
            drawCard(ctx, s, tf) {
                drawImage(ctx, a.generalLight, in: CGRect(origin: .zero, size: s))
                guard wipe > 0 else { return }
                // The dark theme spreads from the Dark button in a soft circle.
                let o = Element.darkButton
                let far = hypot(o.x, s.height - o.y) + 40
                let r = lerp(0, far, wipe)
                let soft = min(50, 0.25 * r)
                ctx.beginTransparencyLayer(auxiliaryInfo: nil)
                drawImage(ctx, a.generalDark, in: CGRect(origin: .zero, size: s))
                ctx.setBlendMode(.destinationIn)
                let edge = CGGradient(
                    colorsSpace: srgb, colors: [color(0, 1), color(0, 1), color(0, 0)] as CFArray,
                    locations: [0, max(0, r - soft) / (r + soft), 1])!
                ctx.drawRadialGradient(
                    edge, startCenter: o, startRadius: 0, endCenter: o, endRadius: r + soft,
                    options: [.drawsAfterEndLocation])
                ctx.endTransparencyLayer()
            }
            highlight(ctx, s, tf, element: Element.themeRows, alpha: lit)
        }
    }

    // MARK: Decorations

    /// Scene 0: a REC light pulsing on every beat after "Missed".
    func recDot(_ ctx: CGContext, _ t: CGFloat) {
        let sc = scenes[0]
        let w = sc.words[0]
        let alpha = sc.decorAlpha(t) * clamp01((t + 0.1) / 0.1)
        guard alpha > 0 else { return }
        let c = CGPoint(x: w.hero.x + w.width + 110, y: w.hero.y - w.capHeight / 2)
        let phase = (t + 1).truncatingRemainder(dividingBy: 0.5) / 0.5
        let r: CGFloat = 46 * (1 + 0.14 * exp(-phase / 0.18))
        ctx.saveGState()
        ctx.setAlpha(alpha)
        let ring = 46 + 90 * easeOut(phase)
        ctx.setStrokeColor(red.copy(alpha: 0.6 * pow(1 - phase, 2))!)
        ctx.setLineWidth(6)
        ctx.strokeEllipse(in: CGRect(x: c.x - ring, y: c.y - ring, width: 2 * ring, height: 2 * ring))
        ctx.setShadow(offset: .zero, blur: 40, color: red.copy(alpha: 0.8)!)
        ctx.setFillColor(red)
        ctx.fillEllipse(in: CGRect(x: c.x - r, y: c.y - r, width: 2 * r, height: 2 * r))
        ctx.restoreGState()
    }

    /// Scene 1: a timeline ruler rewinding under the words, with a "−60 s" counter.
    func rewind(_ ctx: CGContext, _ t: CGFloat) {
        let sc = scenes[1]
        let alpha = sc.decorAlpha(t) * progress(t, 4.4, 4.6)
        guard alpha > 0 else { return }
        let back = easeOut(progress(t, 4.5, 5.5))
        let band = CGRect(x: heroX, y: sc.heroBottom + 120, width: W - 2 * heroX, height: 90)
        ctx.saveGState()
        ctx.setAlpha(alpha)
        ctx.saveGState()
        ctx.clip(to: band)
        let shift = (900 * back).truncatingRemainder(dividingBy: 150)
        var x = band.minX - 150 + shift
        var n = 0
        while x < band.maxX + 150 {
            for j in 0..<5 {
                let xx = x + CGFloat(j) * 30
                let h: CGFloat = j == 0 ? 56 : 26
                ctx.setFillColor(white.copy(alpha: j == 0 ? 0.9 : 0.5)!)
                ctx.fill(CGRect(x: xx - 2, y: band.maxY - h, width: 4, height: h))
            }
            x += 150
            n += 1
        }
        ctx.restoreGState()
        // The window kept before Start: from the playhead back to the left edge.
        let head = band.minX + 760
        ctx.setFillColor(white.copy(alpha: 0.16)!)
        ctx.fill(CGRect(x: band.minX, y: band.minY + 10, width: (head - band.minX) * back, height: band.height - 10))
        ctx.setFillColor(ink)
        ctx.fill(CGRect(x: head - 4, y: band.minY - 4, width: 8, height: band.height + 8))
        let label = Text("\u{2212}\(Int((60 * back).rounded())) s", ruler, white)
        label.draw(ctx, x: head + 26, baseline: band.minY - 18)
        ctx.restoreGState()
    }

    /// Scene 3: a selection rectangle dragged out around "Drag", with the pointer at its corner.
    func dragRect(_ ctx: CGContext, _ t: CGFloat) {
        let sc = scenes[3]
        let w = sc.words[0]
        let alpha = sc.decorAlpha(t) * progress(t, 12.12, 12.2)
        guard alpha > 0 else { return }
        let full = CGRect(x: w.hero.x - 40, y: w.hero.y - w.capHeight - 30, width: w.width + 80,
                          height: w.capHeight + 0.22 * w.size + 50)
        let p = easeInOut(progress(t, 12.2, 12.75))
        let corner = CGPoint(x: lerp(full.minX + 8, full.maxX, p), y: lerp(full.minY + 8, full.maxY, p))
        let r = CGRect(x: full.minX, y: full.minY, width: corner.x - full.minX, height: corner.y - full.minY)
        ctx.saveGState()
        ctx.setAlpha(alpha)
        ctx.setFillColor(white.copy(alpha: 0.1)!)
        ctx.fill(r)
        ctx.setStrokeColor(white)
        ctx.setLineWidth(5)
        ctx.setLineDash(phase: -t * 80, lengths: [22, 14])
        ctx.stroke(r)
        ctx.setLineDash(phase: 0, lengths: [])
        let handles = progress(t, 12.7, 12.8)
        if handles > 0 {
            for pt in [CGPoint(x: r.minX, y: r.minY), CGPoint(x: r.maxX, y: r.minY), CGPoint(x: r.minX, y: r.maxY),
                       CGPoint(x: r.maxX, y: r.maxY)] {
                let s = 18 * easeOutBack(handles)
                ctx.setFillColor(white)
                ctx.fill(CGRect(x: pt.x - s / 2, y: pt.y - s / 2, width: s, height: s))
            }
        }
        // The pointer: an arrow with its tip on the dragged corner.
        let arrow = CGMutablePath()
        let pts: [CGPoint] = [(0, 0), (0, 40), (10, 31), (17, 47), (24, 44), (17, 28), (31, 28)].map {
            CGPoint(x: corner.x + $0.0 * 1.3, y: corner.y + $0.1 * 1.3)
        }
        arrow.addLines(between: pts)
        arrow.closeSubpath()
        ctx.setShadow(offset: CGSize(width: 0, height: -4), blur: 10, color: color(0x000000, 0.35))
        ctx.addPath(arrow)
        ctx.setFillColor(white)
        ctx.fillPath()
        ctx.setShadow(offset: .zero, blur: 0, color: nil)
        ctx.addPath(arrow)
        ctx.setStrokeColor(ink)
        ctx.setLineWidth(2.5)
        ctx.setLineJoin(.round)
        ctx.strokePath()
        ctx.restoreGState()
    }

    /// Scene 4: ⌘ ⇧ F9 drop in as keycaps, a quarter-beat apart.
    func keycaps(_ ctx: CGContext, _ t: CGFloat) {
        let sc = scenes[4]
        let leave = progress(t, sc.compactAt, sc.compactAt + 0.12)
        guard leave < 1 else { return }
        var x = heroX
        let top = sc.heroBottom + 40
        for (j, (glyph, width)) in [("\u{2318}", 160.0), ("\u{21E7}", 160.0), ("F9", 220.0)].enumerated() {
            let w = CGFloat(width)
            let p = progress(t, keyTicks[j] - 0.06, keyTicks[j] + 0.16)
            defer { x += w + 30 }
            guard p > 0 else { continue }
            let dy = -(1 - easeOutBack(p, 1.8)) * 260 + 120 * easeIn(leave)
            let r = CGRect(x: x, y: top + dy, width: w, height: 150)
            ctx.saveGState()
            ctx.setAlpha(clamp01(p * 4) * (1 - leave))
            ctx.addPath(roundRect(r.offsetBy(dx: 0, dy: 12), 28))
            ctx.setFillColor(color(0xC9C1B2))
            ctx.fillPath()
            ctx.addPath(roundRect(r, 28))
            ctx.setFillColor(cream)
            ctx.fillPath()
            let label = Text(glyph, keyFont, ink)
            label.draw(ctx, x: r.midX - label.width / 2, baseline: r.midY + (label.ascent - label.descent) / 2 - 4)
            ctx.restoreGState()
        }
    }

    /// Scene 5: a clip frame with the REC pill on it; the pill is cut out and lifts off the clip.
    func clipCut(_ ctx: CGContext, _ t: CGFloat) {
        let sc = scenes[5]
        let alpha = sc.decorAlpha(t)
        let p = progress(t, 19.92, 20.14)
        guard alpha > 0, p > 0 else { return }
        let f = clipFrame
        ctx.saveGState()
        ctx.setAlpha(alpha * clamp01(p * 4))
        let k = lerp(1.25, 1, easeOutBack(p, 1.8))
        ctx.translateBy(x: f.midX, y: f.midY)
        ctx.scaleBy(x: k, y: k)
        ctx.translateBy(x: -f.midX, y: -f.midY)
        ctx.saveGState()
        ctx.addPath(roundRect(f, 10))
        ctx.clip()
        drawImage(ctx, a.canvas, in: f)
        ctx.restoreGState()
        // Viewfinder brackets.
        ctx.setStrokeColor(white)
        ctx.setLineWidth(7)
        ctx.setLineCap(.round)
        let o = f.insetBy(dx: -22, dy: -22)
        let l: CGFloat = 54
        for (cx, cy, sx, sy) in [(o.minX, o.minY, 1.0, 1.0), (o.maxX, o.minY, -1.0, 1.0), (o.minX, o.maxY, 1.0, -1.0),
                                 (o.maxX, o.maxY, -1.0, -1.0)] {
            ctx.move(to: CGPoint(x: cx + sx * l, y: cy))
            ctx.addLine(to: CGPoint(x: cx, y: cy))
            ctx.addLine(to: CGPoint(x: cx, y: cy + sy * l))
        }
        ctx.strokePath()
        // The pill: first on the clip, then cut out along a dashed line and lifted off it.
        let slot = CGRect(x: f.maxX - 20 - 200, y: f.minY + 18, width: 200, height: 40)
        let cut = progress(t, 21.3, 21.45)
        let lift = easeOutBack(progress(t, 21.42, 21.66), 1.6)
        if cut > 0 {
            ctx.saveGState()
            ctx.setAlpha(cut * (1 - progress(t, 21.8, 21.95)))
            ctx.setStrokeColor(white)
            ctx.setLineWidth(3)
            ctx.setLineDash(phase: -t * 40, lengths: [10, 7])
            ctx.addPath(roundRect(slot.insetBy(dx: -8, dy: -8), 24))
            ctx.strokePath()
            ctx.restoreGState()
        }
        let pillAt = slot.offsetBy(dx: 70 * lift, dy: -(slot.minY - f.minY + 40 + 60) * lift)
        let pop = easeOutBack(progress(t, 19.94, 20.16), 2.0)
        ctx.translateBy(x: pillAt.midX, y: pillAt.midY)
        ctx.scaleBy(x: pop * (1 + 0.15 * lift), y: pop * (1 + 0.15 * lift))
        ctx.setShadow(offset: CGSize(width: 0, height: -10 * lift), blur: 24 * lift, color: color(0x000000, 0.45))
        drawImage(ctx, a.pill, in: CGRect(x: -100, y: -20, width: 200, height: 40))
        ctx.restoreGState()
    }

    /// Scene 6: a small EN / RU switch next to "English or Russian".
    func languageToggle(_ ctx: CGContext, _ t: CGFloat) {
        let sc = scenes[6]
        let line = sc.words.suffix(3)
        guard let last = line.last, let first = line.first else { return }
        let (a, _) = Entry.slide.window(25)
        let p = progress(t, a + 0.06, a + 0.3)
        let alpha = sc.decorAlpha(t) * p
        guard alpha > 0 else { return }
        let r = CGRect(x: last.hero.x + last.width + 60, y: first.hero.y - first.capHeight / 2 - 40, width: 210,
                       height: 80)
        let knob = easeInOutBack(progress(t, 25.08, 25.2))
        ctx.saveGState()
        ctx.setAlpha(alpha)
        ctx.translateBy(x: (1 - easeOutBack(p, 1.3)) * 600, y: 0)
        ctx.addPath(roundRect(r, 40))
        ctx.setStrokeColor(sc.inkColor(t))
        ctx.setLineWidth(4)
        ctx.strokePath()
        let half = r.width / 2
        ctx.addPath(roundRect(CGRect(x: r.minX + 8 + knob * (half - 8), y: r.minY + 8, width: half - 8,
                                     height: r.height - 16), 32))
        ctx.setFillColor(red)
        ctx.fillPath()
        for (j, s) in ["EN", "RU"].enumerated() {
            let label = Text(s, toggleFont, sc.inkColor(t))
            label.draw(ctx, x: r.minX + half * (CGFloat(j) + 0.5) - label.width / 2,
                       baseline: r.midY + (label.ascent - label.descent) / 2)
        }
        ctx.restoreGState()
    }

    // MARK: Frame

    func drawScene(_ i: Int, _ ctx: CGContext, _ t: CGFloat) {
        let sc = scenes[i]
        ctx.setFillColor(sc.fieldColor(t))
        ctx.fill(CGRect(x: 0, y: 0, width: W, height: H))
        switch i {
        case 0: recDot(ctx, t)
        case 1: rewind(ctx, t)
        case 4: keycaps(ctx, t)
        case 5: clipCut(ctx, t)
        case 6: languageToggle(ctx, t)
        default: break
        }
        proof(i, ctx, t)
        sc.drawWords(ctx, t)
        if i == 3 { dragRect(ctx, t) }
    }

    func outro(_ ctx: CGContext, _ t: CGFloat) {
        ctx.setFillColor(outroField)
        ctx.fill(CGRect(x: 0, y: 0, width: W, height: H))
        let iconSide: CGFloat = 240
        let blockH = iconSide + 56 + outroTitle.ascent + outroTitle.descent + 22 + outroSub.ascent + outroSub.descent
        let top = (H - blockH) / 2
        let iconCenter = CGPoint(x: W / 2, y: top + iconSide / 2)

        let p = progress(t, 26.92, 27.2)
        ctx.saveGState()
        ctx.setAlpha(clamp01(p * 4))
        let k = lerp(0.35, 1, easeOutBack(p, 2.0))
        ctx.translateBy(x: iconCenter.x, y: iconCenter.y)
        ctx.scaleBy(x: k, y: k)
        drawImage(ctx, a.icon, in: CGRect(x: -iconSide / 2, y: -iconSide / 2, width: iconSide, height: iconSide))
        ctx.restoreGState()

        let titleBase = top + iconSide + 56 + outroTitle.ascent
        let q = progress(t, 26.95, 27.2)
        ctx.saveGState()
        ctx.setAlpha(clamp01(q * 4))
        let s = lerp(1.5, 1, easeOutBack(q, 2.2))
        ctx.translateBy(x: W / 2, y: titleBase - outroTitle.ascent / 2)
        ctx.scaleBy(x: s, y: s)
        outroTitle.draw(ctx, x: -outroTitle.width / 2, baseline: outroTitle.ascent / 2)
        ctx.restoreGState()

        let r = progress(t, 27.44, 27.7)
        if r > 0 {
            let base = titleBase + outroTitle.descent + 22 + outroSub.ascent
            ctx.saveGState()
            ctx.clip(to: CGRect(x: 0, y: base - outroSub.ascent - 6, width: W, height: outroSub.ascent + outroSub.descent + 12))
            outroSub.draw(ctx, x: (W - outroSub.width) / 2, baseline: base + (1 - easeOutBack(r, 1.0)) * 70)
            ctx.restoreGState()
        }
    }

    func render(_ ctx: CGContext, t: CGFloat) {
        // Sub-frame samples switch scenes half a shutter early, so the frame on an accent
        // shows only the new scene and the frame before it only the old one.
        let h = shutter / 2 / CGFloat(fps)
        let i = accents.lastIndex { $0 <= t + h } ?? 0
        if i == 7 {
            outro(ctx, t)
            return
        }
        drawScene(i, ctx, t)
        // The next colour field wipes out in a circle from the last word, closing on the accent.
        let next = accents[i + 1]
        let p = progress(t, next - 0.3, next - h)
        guard p > 0 else { return }
        let o = scenes[i].lastWordCenter(next - 0.3)
        let far = [0, W].flatMap { x in [0, H].map { hypot(x - o.x, $0 - o.y) } }.max()! + 10
        let r = far * easeIn(p)
        let nextField = i + 1 < scenes.count ? scenes[i + 1].fieldColor(next) : outroField
        ctx.setFillColor(nextField)
        ctx.fillEllipse(in: CGRect(x: o.x - r, y: o.y - r, width: 2 * r, height: 2 * r))
    }

    /// Sub-frame renders to average at `t`: many while type, cards or the wipe move fast, one otherwise.
    func blurSamples(_ t: CGFloat) -> Int {
        let h = shutter / 2 / CGFloat(fps)
        var n = 1
        func during(_ a: CGFloat, _ b: CGFloat, _ k: Int) { if t > a - h, t < b + h { n = max(n, k) } }
        for sc in scenes {
            for w in sc.words {
                let (a, b) = w.entry.window(w.t)
                during(a, b, w.entry == .slide ? 32 : 16)
            }
            during(sc.compactAt, sc.compactAt + 0.5, 8)
            during(sc.land - 0.34, sc.land, 32)
        }
        for a in accents.dropFirst() { during(a - 0.3, a, 12) }
        for k in keyTicks { during(k - 0.06, k + 0.16, 16) }
        during(2.62, 3.3, 8)
        during(19.92, 20.16, 12)
        during(21.42, 21.66, 12)
        during(26.92, 27.2, 16)
        return min(n, maxSamples)
    }
}


// MARK: - Encoding

func pcmReader(_ url: URL) throws -> (AVAssetReader, AVAssetReaderTrackOutput) {
    let asset = AVURLAsset(url: url)
    let reader = try AVAssetReader(asset: asset)
    guard let track = asset.tracks(withMediaType: .audio).first else { fatalError("no audio in \(url.path)") }
    let out = AVAssetReaderTrackOutput(
        track: track,
        outputSettings: [
            AVFormatIDKey: kAudioFormatLinearPCM, AVLinearPCMBitDepthKey: 16, AVLinearPCMIsFloatKey: false,
            AVLinearPCMIsBigEndianKey: false, AVLinearPCMIsNonInterleaved: false, AVSampleRateKey: 48_000,
            AVNumberOfChannelsKey: 2,
        ])
    reader.add(out)
    return (reader, out)
}

func bitmap(_ data: UnsafeMutableRawPointer?, bytesPerRow: Int) -> CGContext {
    let ctx = CGContext(
        data: data, width: Int(W), height: Int(H), bitsPerComponent: 8, bytesPerRow: bytesPerRow, space: srgb,
        bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)!
    ctx.translateBy(x: 0, y: H)
    ctx.scaleBy(x: 1, y: -1)
    return ctx
}

let maxSamples = 48
let scratch = (0..<maxSamples).map { _ in bitmap(nil, bytesPerRow: Int(W) * 4) }

/// Renders frame time `t`. Where things move fast it averages sub-frame renders over
/// a half-frame shutter, so moving content gets directional blur and still content stays sharp.
func renderFrame(_ promo: Promo, t: CGFloat, into base: UnsafeMutableRawPointer, bytesPerRow: Int) {
    let n = promo.blurSamples(t)
    guard n > 1 else {
        promo.render(bitmap(base, bytesPerRow: bytesPerRow), t: t)
        return
    }
    DispatchQueue.concurrentPerform(iterations: n) { j in
        let ctx = scratch[j]
        ctx.saveGState()
        promo.render(ctx, t: t + ((CGFloat(j) + 0.5) / CGFloat(n) - 0.5) * shutter / CGFloat(fps))
        ctx.restoreGState()
    }
    let rowBytes = Int(W) * 4
    let samples = scratch[0..<n].map { $0.data!.assumingMemoryBound(to: UInt8.self) }
    DispatchQueue.concurrentPerform(iterations: Int(H)) { y in
        var sum = [UInt32](repeating: UInt32(n / 2), count: rowBytes)
        for s in samples {
            let row = s + y * rowBytes
            for x in 0..<rowBytes { sum[x] += UInt32(row[x]) }
        }
        let out = (base + y * bytesPerRow).assumingMemoryBound(to: UInt8.self)
        for x in 0..<rowBytes { out[x] = UInt8(sum[x] / UInt32(n)) }
    }
}

func renderVideo(to url: URL, videoBitrate: Int, audioBitrate: Int) throws {
    try? FileManager.default.removeItem(at: url)
    let promo = Promo()
    let writer = try AVAssetWriter(outputURL: url, fileType: .mp4)
    let video = AVAssetWriterInput(
        mediaType: .video,
        outputSettings: [
            AVVideoCodecKey: AVVideoCodecType.h264, AVVideoWidthKey: Int(W), AVVideoHeightKey: Int(H),
            AVVideoColorPropertiesKey: [
                AVVideoColorPrimariesKey: AVVideoColorPrimaries_ITU_R_709_2,
                AVVideoTransferFunctionKey: AVVideoTransferFunction_ITU_R_709_2,
                AVVideoYCbCrMatrixKey: AVVideoYCbCrMatrix_ITU_R_709_2,
            ],
            AVVideoCompressionPropertiesKey: [
                AVVideoAverageBitRateKey: videoBitrate,
                AVVideoProfileLevelKey: AVVideoProfileLevelH264HighAutoLevel,
                AVVideoExpectedSourceFrameRateKey: Int(fps),
                AVVideoMaxKeyFrameIntervalKey: 60,
                AVVideoAllowFrameReorderingKey: true,
                AVVideoH264EntropyModeKey: AVVideoH264EntropyModeCABAC,
            ],
        ])
    video.expectsMediaDataInRealTime = false
    let adaptor = AVAssetWriterInputPixelBufferAdaptor(
        assetWriterInput: video,
        sourcePixelBufferAttributes: [
            kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
            kCVPixelBufferWidthKey as String: Int(W), kCVPixelBufferHeightKey as String: Int(H),
        ])
    let audio = AVAssetWriterInput(
        mediaType: .audio,
        outputSettings: [
            AVFormatIDKey: kAudioFormatMPEG4AAC, AVSampleRateKey: 48_000, AVNumberOfChannelsKey: 2,
            AVEncoderBitRateKey: audioBitrate,
        ])
    audio.expectsMediaDataInRealTime = false
    writer.add(video)
    writer.add(audio)

    let (reader, pcm) = try pcmReader(buildDir.appendingPathComponent("music-kinetic.wav"))
    reader.startReading()
    guard writer.startWriting() else { throw writer.error! }
    writer.startSession(atSourceTime: .zero)

    let group = DispatchGroup()
    group.enter()
    var frame = 0
    video.requestMediaDataWhenReady(on: DispatchQueue(label: "video")) {
        while video.isReadyForMoreMediaData {
            if frame == frameTotal {
                video.markAsFinished()
                group.leave()
                return
            }
            var buffer: CVPixelBuffer?
            CVPixelBufferPoolCreatePixelBuffer(nil, adaptor.pixelBufferPool!, &buffer)
            let pb = buffer!
            CVBufferSetAttachment(pb, kCVImageBufferColorPrimariesKey, kCVImageBufferColorPrimaries_ITU_R_709_2, .shouldPropagate)
            CVBufferSetAttachment(pb, kCVImageBufferTransferFunctionKey, kCVImageBufferTransferFunction_ITU_R_709_2, .shouldPropagate)
            CVBufferSetAttachment(pb, kCVImageBufferYCbCrMatrixKey, kCVImageBufferYCbCrMatrix_ITU_R_709_2, .shouldPropagate)
            CVPixelBufferLockBaseAddress(pb, [])
            renderFrame(
                promo, t: CGFloat(frame) / CGFloat(fps), into: CVPixelBufferGetBaseAddress(pb)!,
                bytesPerRow: CVPixelBufferGetBytesPerRow(pb))
            CVPixelBufferUnlockBaseAddress(pb, [])
            adaptor.append(pb, withPresentationTime: CMTime(value: CMTimeValue(frame), timescale: fps))
            frame += 1
            if frame % 150 == 0 { print("frame \(frame)/\(frameTotal)") }
        }
    }
    group.enter()
    audio.requestMediaDataWhenReady(on: DispatchQueue(label: "audio")) {
        while audio.isReadyForMoreMediaData {
            guard let sample = pcm.copyNextSampleBuffer() else {
                audio.markAsFinished()
                group.leave()
                return
            }
            audio.append(sample)
        }
    }
    group.wait()
    let done = DispatchSemaphore(value: 0)
    writer.finishWriting { done.signal() }
    done.wait()
    if writer.status != .completed { throw writer.error ?? NSError(domain: "promo", code: 1) }
    print("wrote \(url.path)")
}

// MARK: - Checks

func grab(_ url: URL, times: [Double], into dir: URL) throws {
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let gen = AVAssetImageGenerator(asset: AVURLAsset(url: url))
    gen.requestedTimeToleranceBefore = .zero
    gen.requestedTimeToleranceAfter = .zero
    gen.appliesPreferredTrackTransform = true
    for t in times {
        var actual = CMTime.zero
        let img = try gen.copyCGImage(at: CMTime(seconds: t, preferredTimescale: 600), actualTime: &actual)
        let out = dir.appendingPathComponent(String(format: "t%05.2f.png", t))
        let dest = CGImageDestinationCreateWithURL(out as CFURL, "public.png" as CFString, 1, nil)!
        CGImageDestinationAddImage(dest, img, nil)
        CGImageDestinationFinalize(dest)
        print(String(format: "%@  (asked %.3f s, got %.3f s, %dx%d)", out.path, t, actual.seconds, img.width, img.height))
    }
}

func info(_ url: URL) {
    let asset = AVURLAsset(url: url)
    let bytes = (try? FileManager.default.attributesOfItem(atPath: url.path)[.size] as? Int) ?? 0
    print("file: \(url.path)")
    print(String(format: "size: %d bytes (%.2f MB)", bytes, Double(bytes) / 1_000_000))
    print(String(format: "duration: %.3f s", asset.duration.seconds))
    for track in asset.tracks {
        let desc = track.formatDescriptions.first.map { $0 as! CMFormatDescription }
        let sub = desc.map { CMFormatDescriptionGetMediaSubType($0) } ?? 0
        let fourcc = String(bytes: withUnsafeBytes(of: sub.bigEndian) { Array($0) }, encoding: .ascii) ?? "?"
        var line = String(
            format: "%@ track: codec %@, %.3f s, %.0f kbit/s", track.mediaType.rawValue, fourcc,
            track.timeRange.duration.seconds, track.estimatedDataRate / 1000)
        if track.mediaType == .video {
            let reader = try! AVAssetReader(asset: asset)
            let out = AVAssetReaderTrackOutput(track: track, outputSettings: nil)
            reader.add(out)
            reader.startReading()
            var frames = 0
            while let s = out.copyNextSampleBuffer() { frames += CMSampleBufferGetNumSamples(s) }
            line += String(
                format: ", %.0fx%.0f, %.3f fps nominal, %d frames", track.naturalSize.width, track.naturalSize.height,
                track.nominalFrameRate, frames)
            if let d = desc, let ext = CMFormatDescriptionGetExtensions(d) as? [String: Any] {
                line += ", primaries \(ext[kCVImageBufferColorPrimariesKey as String] ?? "-")"
                line += ", matrix \(ext[kCVImageBufferYCbCrMatrixKey as String] ?? "-")"
                if let atoms = ext["SampleDescriptionExtensionAtoms"] as? [String: Any], let avcC = atoms["avcC"] as? Data,
                    avcC.count > 3
                {
                    line += ", profile_idc \(avcC[1]) level \(avcC[3])"
                }
            }
        } else if let d = desc, let asbd = CMAudioFormatDescriptionGetStreamBasicDescription(d)?.pointee {
            line += String(format: ", %.0f Hz, %d ch", asbd.mSampleRate, asbd.mChannelsPerFrame)
        }
        print(line)
    }
}

// MARK: - Main

let args = Array(CommandLine.arguments.dropFirst())
switch args.first {
case "--grab" where args.count == 4:
    let times = args[2].split(separator: ",").compactMap { Double($0) }
    try grab(URL(fileURLWithPath: args[1]), times: times, into: URL(fileURLWithPath: args[3]))
case "--info" where args.count == 2:
    info(URL(fileURLWithPath: args[1]))
case "--frame" where args.count == 3:
    // Renders single frames without encoding: --frame <t1,t2,...> <outdir>
    let promo = Promo()
    let dir = URL(fileURLWithPath: args[2])
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    for t in args[1].split(separator: ",").compactMap({ Double($0) }) {
        let ctx = bitmap(nil, bytesPerRow: Int(W) * 4)
        renderFrame(promo, t: CGFloat(t), into: ctx.data!, bytesPerRow: Int(W) * 4)
        let out = dir.appendingPathComponent(String(format: "f%05.2f.png", t))
        let dest = CGImageDestinationCreateWithURL(out as CFURL, "public.png" as CFString, 1, nil)!
        CGImageDestinationAddImage(dest, ctx.makeImage()!, nil)
        CGImageDestinationFinalize(dest)
    }
case "--github":
    // GitHub's free-plan limit for video attachments is 10 MB.
    let url = buildDir.appendingPathComponent("screen-replay-promo-kinetic-github.mp4")
    try renderVideo(to: url, videoBitrate: 2_300_000, audioBitrate: 128_000)
    info(url)
case nil:
    let url = promoDir.appendingPathComponent("screen-replay-promo-kinetic.mp4")
    try renderVideo(to: url, videoBitrate: 6_000_000, audioBitrate: 192_000)
    info(url)
default:
    print("usage: Promo-kinetic [--github | --grab <mp4> <t1,t2,...> <outdir> | --frame <t1,...> <outdir> | --info <mp4>]")
    exit(2)
}
