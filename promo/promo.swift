// The 30 s promo video, drawn frame by frame from real window captures.
//
// Inputs (promo/build/frames/): the settings window captures (*-light.png,
// general-dark.png), pill.png, canvas.png, region-overlay.png, icon.png, and
// promo/build/music.wav from promo/music.swift.
//
//   swiftc -O promo/promo.swift -o promo/build/Promo
//   promo/build/Promo                  # promo/screen-replay-promo.mp4 (~6 Mbit/s)
//   promo/build/Promo --github         # promo/build/screen-replay-promo-github.mp4 (< 10 MB)
//   promo/build/Promo --grab <mp4> <t1,t2,...> <outdir>   # full-size PNGs at those times
//   promo/build/Promo --info <mp4>     # duration, frames, size, codecs, bitrates
//
// Run from the repository root: input and output paths come from #filePath.
// `swift promo/promo.swift <args>` works too, but rendering is much slower interpreted.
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

let accent = color(0x4f8cff)
let warm = color(0xffb26b)

// MARK: - Easing

func clamp01(_ x: CGFloat) -> CGFloat { min(max(x, 0), 1) }
func progress(_ t: CGFloat, _ a: CGFloat, _ b: CGFloat) -> CGFloat { clamp01((t - a) / (b - a)) }
func easeInOut(_ x: CGFloat) -> CGFloat {
    x < 0.5 ? 4 * x * x * x : 1 - pow(-2 * x + 2, 3) / 2
}
func easeIn(_ x: CGFloat) -> CGFloat { x * x * x }
func easeOut(_ x: CGFloat) -> CGFloat { 1 - pow(1 - x, 3) }
func easeOutBack(_ x: CGFloat, _ c1: CGFloat = 1.9) -> CGFloat {
    let c3 = c1 + 1
    return 1 + c3 * pow(x - 1, 3) + c1 * pow(x - 1, 2)
}
/// Pulls back a little, rushes, overshoots by about 2 % and settles with zero velocity.
func easeInOutBack(_ x: CGFloat) -> CGFloat {
    let c2: CGFloat = 0.7 * 1.525
    return x < 0.5
        ? pow(2 * x, 2) * ((c2 + 1) * 2 * x - c2) / 2
        : (pow(2 * x - 2, 2) * ((c2 + 1) * (2 * x - 2) + c2) + 2) / 2
}
func lerp(_ a: CGFloat, _ b: CGFloat, _ p: CGFloat) -> CGFloat { a + (b - a) * p }
func lerp(_ a: CGRect, _ b: CGRect, _ p: CGFloat) -> CGRect {
    CGRect(x: lerp(a.minX, b.minX, p), y: lerp(a.minY, b.minY, p), width: lerp(a.width, b.width, p),
           height: lerp(a.height, b.height, p))
}
func lerp(_ a: CGColor, _ b: CGColor, _ p: CGFloat) -> CGColor {
    let x = a.converted(to: srgb, intent: .defaultIntent, options: nil)!.components!
    let y = b.converted(to: srgb, intent: .defaultIntent, options: nil)!.components!
    return CGColor(srgbRed: lerp(x[0], y[0], p), green: lerp(x[1], y[1], p), blue: lerp(x[2], y[2], p),
                   alpha: lerp(x[3], y[3], p))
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

func systemFont(_ size: CGFloat, _ weight: NSFont.Weight) -> CTFont {
    NSFont.systemFont(ofSize: size, weight: weight) as CTFont
}

struct TextLine {
    let line: CTLine
    let width, ascent, descent: CGFloat
    let size: CGFloat
    /// Where each word's slice starts: 0, then the middle of each space.
    let cuts: [CGFloat]
}

/// Lays out one line, shrinking the font until it fits `maxWidth`.
func layout(_ text: String, size: CGFloat, weight: NSFont.Weight, color c: CGColor, maxWidth: CGFloat)
    -> TextLine
{
    var size = size
    while true {
        let attr = NSAttributedString(
            string: text,
            attributes: [
                NSAttributedString.Key(kCTFontAttributeName as String): systemFont(size, weight),
                NSAttributedString.Key(kCTForegroundColorAttributeName as String): c,
            ])
        let line = CTLineCreateWithAttributedString(attr)
        var a: CGFloat = 0, d: CGFloat = 0
        let w = CGFloat(CTLineGetTypographicBounds(line, &a, &d, nil))
        if w <= maxWidth || size < 20 {
            let s = text as NSString
            let cuts = [0] + (0..<s.length).filter { s.character(at: $0) == 32 }.map {
                (CTLineGetOffsetForStringIndex(line, $0, nil) + CTLineGetOffsetForStringIndex(line, $0 + 1, nil)) / 2
            }
            return TextLine(line: line, width: w, ascent: a, descent: d, size: size, cuts: cuts)
        }
        size -= 1
    }
}

func drawLine(_ ctx: CGContext, _ l: TextLine, x: CGFloat, baseline: CGFloat) {
    ctx.saveGState()
    ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
    ctx.textPosition = CGPoint(x: x, y: baseline)
    CTLineDraw(l.line, ctx)
    ctx.restoreGState()
}

/// Draws `l` rising into place from under a mask at its baseline, word by word
/// when `byWord`. Every word is in place 0.39 s after `start`.
func reveal(
    _ ctx: CGContext, _ l: TextLine, x: CGFloat, baseline: CGFloat, t: CGFloat, start: CGFloat, byWord: Bool,
    alpha: CGFloat = 1
) {
    guard alpha > 0 else { return }
    let cuts = byWord ? l.cuts : [0]
    let step = cuts.count > 1 ? min(0.05, 0.15 / CGFloat(cuts.count - 1)) : 0
    let rise = l.ascent + l.descent + 8
    for (j, cut) in cuts.enumerated() {
        let a = start + step * CGFloat(j)
        let p = progress(t, a, a + 0.24)
        guard p > 0 else { break }
        let x0 = j == 0 ? -80 : cut
        let x1 = j + 1 < cuts.count ? cuts[j + 1] : l.width + 80
        ctx.saveGState()
        ctx.clip(to: CGRect(x: x + x0, y: baseline - l.ascent - 40, width: x1 - x0, height: l.ascent + l.descent + 46))
        ctx.setAlpha(alpha * clamp01(p * 2.5))
        drawLine(ctx, l, x: x, baseline: baseline + (1 - easeOutBack(p, 1.0)) * rise)
        ctx.restoreGState()
    }
}

// MARK: - Layout

let margin: CGFloat = 96
let titleTop: CGFloat = 84
// Where the window card lives; the text band sits above it.
let stage = CGRect(x: 80, y: 292, width: 1760, height: 748)
let pillSize = CGSize(width: 400, height: 80)
let pillRect = CGRect(x: W - 80 - pillSize.width, y: titleTop, width: pillSize.width, height: pillSize.height)

struct Caption {
    let title: TextLine
    let subtitle: TextLine

    init(_ title: String, _ subtitle: String, maxWidth: CGFloat = W - 2 * margin) {
        self.title = layout(title, size: 72, weight: .bold, color: color(0xffffff), maxWidth: maxWidth)
        self.subtitle = layout(
            subtitle, size: 34, weight: .regular, color: color(0xffffff, 0.7), maxWidth: maxWidth)
        if self.title.size < 72 || self.subtitle.size < 34 {
            print("note: shrunk \"\(title)\" to \(self.title.size) pt / \(self.subtitle.size) pt")
        }
    }

    var bottom: CGFloat {
        titleTop + title.ascent + title.descent + 14 + subtitle.ascent + subtitle.descent
    }

    /// Words rise in from `enter`; from `leave` the lines slide up and fade, the subtitle a beat later.
    func draw(_ ctx: CGContext, t: CGFloat, enter: CGFloat, leave: CGFloat) {
        let titleBase = titleTop + title.ascent
        let subBase = titleBase + title.descent + 14 + subtitle.ascent
        let lt = Caption.leaving(t, leave), ls = Caption.leaving(t, leave + 0.07)
        reveal(ctx, title, x: margin, baseline: titleBase - 40 * lt, t: t, start: enter, byWord: true, alpha: 1 - lt)
        reveal(
            ctx, subtitle, x: margin, baseline: subBase - 40 * ls, t: t, start: enter + 0.08, byWord: false,
            alpha: 1 - ls)
    }

    static func leaving(_ t: CGFloat, _ leave: CGFloat) -> CGFloat { easeIn(progress(t, leave, leave + 0.25)) }
}

// MARK: - Camera

/// Shows source point `focus` (image pixels) at screen point `at`, scaled by `k`.
struct Cam {
    var focus: CGPoint
    var at: CGPoint
    var k: CGFloat

    func map(_ p: CGPoint) -> CGPoint {
        CGPoint(x: at.x + (p.x - focus.x) * k, y: at.y + (p.y - focus.y) * k)
    }
    func map(_ r: CGRect) -> CGRect {
        let o = map(r.origin)
        return CGRect(x: o.x, y: o.y, width: r.width * k, height: r.height * k)
    }

    static func fit(_ size: CGSize) -> Cam {
        Cam(
            focus: CGPoint(x: size.width / 2, y: size.height / 2),
            at: CGPoint(x: stage.midX, y: stage.midY),
            k: min(stage.width / size.width, stage.height / size.height))
    }

    /// Centers `r` in the stage at up to `cap` zoom, then slides sideways so the
    /// card still covers the stage width when it is wide enough to.
    static func zoom(_ size: CGSize, on r: CGRect, cap: CGFloat) -> Cam {
        let pad: CGFloat = 70
        let k = min(cap, stage.width / (r.width + 2 * pad), stage.height / (r.height + 2 * pad))
        var cam = Cam(focus: CGPoint(x: r.midX, y: r.midY), at: CGPoint(x: stage.midX, y: stage.midY), k: k)
        let card = cam.map(CGRect(origin: .zero, size: size))
        if card.width >= stage.width {
            if card.minX > stage.minX { cam.at.x -= card.minX - stage.minX }
            if card.maxX < stage.maxX { cam.at.x += stage.maxX - card.maxX }
        }
        return cam
    }

    static func mix(_ a: Cam, _ b: Cam, _ p: CGFloat) -> Cam {
        Cam(
            focus: CGPoint(x: lerp(a.focus.x, b.focus.x, p), y: lerp(a.focus.y, b.focus.y, p)),
            at: CGPoint(x: lerp(a.at.x, b.at.x, p), y: lerp(a.at.y, b.at.y, p)),
            k: exp(lerp(log(a.k), log(b.k), p)))
    }
}

/// Eased moves between camera keyframes: (start, end, target).
func camera(_ t: CGFloat, from: Cam, moves: [(CGFloat, CGFloat, Cam)]) -> Cam {
    var cam = from
    for (a, b, target) in moves where t > a {
        cam = Cam.mix(cam, target, easeInOut(progress(t, a, b)))
    }
    return cam
}

// MARK: - Card and highlight

func cardPath(_ r: CGRect, k: CGFloat) -> CGPath {
    // At least the window's own corner radius (about 24 px in the captures).
    let radius = max(20, 26 * k)
    return CGPath(roundedRect: r, cornerWidth: radius, cornerHeight: radius, transform: nil)
}

/// The capture clipped to the card's rounded corners, without the shadow.
func drawCardImage(_ ctx: CGContext, _ img: CGImage, cam: Cam) {
    let r = cam.map(CGRect(x: 0, y: 0, width: img.width, height: img.height))
    ctx.saveGState()
    ctx.addPath(cardPath(r, k: cam.k))
    ctx.clip()
    drawImage(ctx, img, in: r)
    ctx.restoreGState()
}

func drawCard(_ ctx: CGContext, _ img: CGImage, cam: Cam) {
    let r = cam.map(CGRect(x: 0, y: 0, width: img.width, height: img.height))
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -26), blur: 70, color: color(0x000000, 0.55))
    ctx.addPath(cardPath(r, k: cam.k))
    ctx.setFillColor(color(0x101018))
    ctx.fillPath()
    ctx.restoreGState()
    drawCardImage(ctx, img, cam: cam)
}

/// Where a scene's highlight outline goes, in the scene's screen space.
struct Mark {
    var rect: CGRect
    var tint: CGColor
}

/// Dims the card around `element` (image pixels) and returns the outline for it.
/// The caller strokes the outline, so it can travel between scenes.
func highlight(_ ctx: CGContext, element: CGRect, imageSize: CGSize, cam: Cam, dim: CGFloat, tint: CGColor = accent)
    -> Mark
{
    let card = cam.map(CGRect(origin: .zero, size: imageSize))
    let r = cam.map(element).insetBy(dx: -7, dy: -7)
    if dim > 0 {
        ctx.saveGState()
        ctx.addPath(cardPath(card, k: cam.k))
        ctx.clip()
        ctx.addRect(card.insetBy(dx: -10, dy: -10))
        ctx.addPath(CGPath(roundedRect: r, cornerWidth: 16, cornerHeight: 16, transform: nil))
        ctx.setFillColor(color(0x000000, 0.22 * dim))
        ctx.fillPath(using: .evenOdd)
        ctx.restoreGState()
    }
    return Mark(rect: r, tint: tint)
}

/// The outline with a glow.
func strokeMark(_ ctx: CGContext, _ m: Mark, alpha: CGFloat) {
    guard alpha > 0 else { return }
    ctx.saveGState()
    ctx.setAlpha(alpha)
    ctx.setShadow(offset: .zero, blur: 26, color: m.tint.copy(alpha: 0.95)!)
    ctx.addPath(CGPath(roundedRect: m.rect, cornerWidth: 16, cornerHeight: 16, transform: nil))
    ctx.setStrokeColor(m.tint)
    ctx.setLineWidth(4)
    ctx.strokePath()
    ctx.restoreGState()
}

/// Draws a stage layer with its top faded out, so cards never run under the text.
func stageLayer(_ ctx: CGContext, _ body: () -> Void) {
    ctx.beginTransparencyLayer(auxiliaryInfo: nil)
    body()
    ctx.saveGState()
    ctx.setBlendMode(.destinationOut)
    ctx.clip(to: CGRect(x: -W, y: -100, width: 3 * W, height: stage.minY + 100))
    let g = CGGradient(
        colorsSpace: srgb, colors: [color(0, 1), color(0, 1), color(0, 0)] as CFArray,
        locations: [0, (stage.minY - 30 + 100) / (stage.minY + 100), 1])!
    ctx.drawLinearGradient(
        g, start: CGPoint(x: 0, y: -100), end: CGPoint(x: 0, y: stage.minY), options: [])
    ctx.restoreGState()
    ctx.endTransparencyLayer()
}

/// The REC pill pops in at `start` and leaves with the caption from `leave`.
func drawPill(_ ctx: CGContext, _ pill: CGImage, t: CGFloat, start: CGFloat, leave: CGFloat) {
    let p = progress(t, start, start + 0.4)
    let gone = Caption.leaving(t, leave)
    guard p > 0, gone < 1 else { return }
    let s = easeOutBack(p)
    let r = pillRect
    ctx.saveGState()
    ctx.setAlpha(clamp01(p * 3) * (1 - gone))
    ctx.translateBy(x: r.midX, y: r.midY - 40 * gone)
    ctx.scaleBy(x: s, y: s)
    ctx.setShadow(offset: CGSize(width: 0, height: -8), blur: 24, color: color(0x000000, 0.45))
    drawImage(ctx, pill, in: CGRect(x: -r.width / 2, y: -r.height / 2, width: r.width, height: r.height))
    ctx.restoreGState()
}

// MARK: - Background

func drawBackground(_ ctx: CGContext, t: CGFloat) {
    let base = CGGradient(
        colorsSpace: srgb, colors: [color(0x12122a), color(0x2b1d5c)] as CFArray, locations: [0, 1])!
    ctx.drawLinearGradient(base, start: .zero, end: CGPoint(x: W * 0.6, y: H * 1.2), options: [.drawsAfterEndLocation])

    func glow(_ c: CGColor, center: CGPoint, radius: CGFloat) {
        let g = CGGradient(
            colorsSpace: srgb, colors: [c, c.copy(alpha: 0)!] as CFArray, locations: [0, 1])!
        ctx.drawRadialGradient(g, startCenter: center, startRadius: 0, endCenter: center, endRadius: radius, options: [])
    }
    let a = t * 0.21
    glow(
        color(0x5b4bff, 0.30),
        center: CGPoint(x: W * 0.72 + cos(a) * 180, y: H * 0.62 + sin(a * 1.3) * 110), radius: 900)
    glow(
        color(0x4f8cff, 0.16),
        center: CGPoint(x: W * 0.18 + sin(a * 0.8) * 160, y: H * 0.25 + cos(a) * 90), radius: 760)
}

// MARK: - Scenes

func pixels(_ img: CGImage) -> [UInt8] {
    var buf = [UInt8](repeating: 0, count: img.width * img.height * 4)
    let ctx = CGContext(
        data: &buf, width: img.width, height: img.height, bitsPerComponent: 8, bytesPerRow: img.width * 4,
        space: srgb, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    ctx.draw(img, in: CGRect(x: 0, y: 0, width: img.width, height: img.height))
    return buf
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
    /// The open Add menu alone (with its shadow): add-menu-light.png where it differs
    /// from presets-light.png, so it can scale in over the closed state.
    let menu: CGImage

    init() {
        // The region picker was captured as its own window; put it back over the canvas.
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

// Element bounds in the 1800×1282 captures, measured from the pixels (outer edge
// of the card borders). The selection is measured in region-overlay.png.
enum Element {
    static let bufferRows = CGRect(x: 450, y: 298, width: 1262, height: 275)  // Pre-roll, Post-roll
    static let presetCards = CGRect(x: 450, y: 346, width: 1286, height: 448)
    static let addMenu = CGRect(x: 1176, y: 203, width: 560, height: 332)
    static let addButton = CGPoint(x: 1638, y: 196)  // bottom middle of the Add button
    static let hotkeyRows = CGRect(x: 450, y: 306, width: 1286, height: 412)
    static let indicatorRows = CGRect(x: 450, y: 298, width: 1262, height: 296)  // REC indicator, Corner
    static let themeRows = CGRect(x: 450, y: 242, width: 1286, height: 275)  // Theme, Language
    static let darkButton = CGPoint(x: 1618, y: 312)  // the Dark segment of the Theme control
    static let selection = CGRect(x: 1600, y: 586, width: 880, height: 790)
}

func size(_ img: CGImage) -> CGSize { CGSize(width: img.width, height: img.height) }

final class Promo {
    let a = Assets()
    let captions = [
        Caption(
            "Missed the moment?", "Screen Replay was already recording.",
            maxWidth: pillRect.minX - 48 - margin),
        Caption("Keep the minute before you hit Start", "Pre-roll and post-roll, up to 300 s each"),
        Caption("A window, a region or a whole monitor", "Save each one as a preset"),
        Caption("Drag to pick a region", "Any rectangle on any monitor"),
        Caption("Start and stop from anywhere", "Global hotkeys, all configurable"),
        Caption(
            "A REC pill that stays out of your clips", "It's excluded from screen capture",
            maxWidth: pillRect.minX - 48 - margin),
        Caption("Light or dark, English or Russian", "Switches live, no restart"),
    ]
    let outroTitle = layout("Screen Replay", size: 84, weight: .bold, color: color(0xffffff), maxWidth: W - 2 * margin)
    let outroSub = layout(
        "For Windows and macOS", size: 36, weight: .regular, color: color(0xffffff, 0.7), maxWidth: W - 2 * margin)

    // Accent times in music.wav. Each transition lands exactly on one.
    let starts: [CGFloat] = [0, 4, 8, 12, 16, 20, 24, 27]
    let push: CGFloat = 0.55
    // Themes leave for the outro by zooming through the camera.
    let zoomThrough: ClosedRange<CGFloat> = 26.5...27.0

    init() {
        for c in captions { assert(c.bottom < stage.minY, "caption runs into the stage") }
    }

    func hook(_ ctx: CGContext, _ t: CGFloat) {
        let img = a.canvas
        let cover = max(W / CGFloat(img.width), H / CGFloat(img.height))
        let k = cover * (1.0 + 0.07 * easeInOut(progress(t, 0, 4)))
        let w = CGFloat(img.width) * k, h = CGFloat(img.height) * k
        drawImage(ctx, img, in: CGRect(x: (W - w) / 2, y: (H - h) / 2, width: w, height: h))
        ctx.setFillColor(color(0x000000, 0.35))
        ctx.fill(CGRect(x: 0, y: 0, width: W, height: H))
        let shade = CGGradient(
            colorsSpace: srgb, colors: [color(0x0b0b1e, 0.55), color(0x0b0b1e, 0)] as CFArray, locations: [0, 1])!
        ctx.drawLinearGradient(shade, start: .zero, end: CGPoint(x: 0, y: 420), options: [])
    }

    /// The highlight's dim fades in while the card arrives.
    func dim(_ t: CGFloat, _ start: CGFloat) -> CGFloat { easeOut(progress(t, start - 0.3, start + 0.2)) }

    /// One window capture, pushing in toward `element` from the accent on.
    func shot(
        _ ctx: CGContext, _ t: CGFloat, start: CGFloat, end: CGFloat, img: CGImage, element: CGRect,
        cap: CGFloat = 1.05, tint: CGColor = accent
    ) -> Mark {
        let s = size(img)
        let cam = camera(t, from: .fit(s), moves: [(start, end - 0.9, .zoom(s, on: element, cap: cap))])
        drawCard(ctx, img, cam: cam)
        return highlight(ctx, element: element, imageSize: s, cam: cam, dim: dim(t, start), tint: tint)
    }

    func presets(_ ctx: CGContext, _ t: CGFloat) -> Mark {
        let s = size(a.presets)
        let cam = camera(
            t, from: .fit(s),
            moves: [
                (8.0, 9.7, .zoom(s, on: Element.presetCards, cap: 1.0)),
                (10.0, 11.3, .zoom(s, on: Element.addMenu, cap: 1.05)),
            ])
        // The menu drops out of the Add button; the rest of the window stays put.
        let open = progress(t, 10.0, 10.22)
        if open < 1 {
            drawCard(ctx, a.presets, cam: cam)
            if open > 0 {
                let anchor = cam.map(Element.addButton)
                let k = lerp(0.86, 1, easeOutBack(open, 1.2))
                ctx.saveGState()
                ctx.addPath(cardPath(cam.map(CGRect(origin: .zero, size: s)), k: cam.k))
                ctx.clip()
                ctx.setAlpha(clamp01(open * 2.2))
                ctx.translateBy(x: anchor.x, y: anchor.y)
                ctx.scaleBy(x: k, y: k)
                ctx.translateBy(x: -anchor.x, y: -anchor.y)
                drawImage(ctx, a.menu, in: cam.map(CGRect(origin: .zero, size: s)))
                ctx.restoreGState()
            }
        } else {
            drawCard(ctx, a.addMenu, cam: cam)
        }
        let element = lerp(Element.presetCards, Element.addMenu, easeInOut(progress(t, 10.03, 10.4)))
        return highlight(ctx, element: element, imageSize: s, cam: cam, dim: dim(t, 8))
    }

    func themes(_ ctx: CGContext, _ t: CGFloat) -> Mark {
        let s = size(a.generalLight)
        let cam = camera(t, from: .fit(s), moves: [(24.0, 25.2, .zoom(s, on: Element.themeRows, cap: 1.05))])
        drawCard(ctx, a.generalLight, cam: cam)
        let wipe = easeInOut(progress(t, 25.3, 25.95))
        if wipe > 0 {
            // The dark theme spreads from the Dark button in a soft circle with a glowing rim.
            let card = cam.map(CGRect(origin: .zero, size: s))
            let o = cam.map(Element.darkButton)
            let far = [card.minX, card.maxX].flatMap { x in [card.minY, card.maxY].map { hypot(x - o.x, $0 - o.y) } }
                .max()!
            let r = lerp(0, far + 40, wipe)
            let soft = min(40, 0.25 * r)
            ctx.beginTransparencyLayer(auxiliaryInfo: nil)
            drawCardImage(ctx, a.generalDark, cam: cam)
            ctx.setBlendMode(.destinationIn)
            let edge = CGGradient(
                colorsSpace: srgb, colors: [color(0, 1), color(0, 1), color(0, 0)] as CFArray,
                locations: [0, max(0, r - soft) / (r + soft), 1])!
            ctx.drawRadialGradient(
                edge, startCenter: o, startRadius: 0, endCenter: o, endRadius: r + soft,
                options: [.drawsAfterEndLocation])
            ctx.endTransparencyLayer()

            ctx.saveGState()
            ctx.addPath(cardPath(card, k: cam.k))
            ctx.clip()
            ctx.setAlpha(min(1, 6 * wipe) * min(1, 5 * (1 - wipe)))
            ctx.setShadow(offset: .zero, blur: 22, color: color(0x8fb4ff, 1))
            ctx.addEllipse(in: CGRect(x: o.x - r, y: o.y - r, width: 2 * r, height: 2 * r))
            ctx.setStrokeColor(color(0xd6e4ff, 0.9))
            ctx.setLineWidth(2.5)
            ctx.strokePath()
            ctx.restoreGState()
        }
        return highlight(ctx, element: Element.themeRows, imageSize: s, cam: cam, dim: dim(t, 24))
    }

    /// Draws scene `i`'s stage at time `t` and returns its highlight outline.
    func card(_ i: Int, _ ctx: CGContext, _ t: CGFloat) -> Mark? {
        switch i {
        case 0: hook(ctx, t); return nil
        case 1: return shot(ctx, t, start: 4, end: 8, img: a.recording, element: Element.bufferRows)
        case 2: return presets(ctx, t)
        case 3: return shot(ctx, t, start: 12, end: 16, img: a.screen, element: Element.selection, cap: 0.62, tint: warm)
        case 4: return shot(ctx, t, start: 16, end: 20, img: a.hotkeys, element: Element.hotkeyRows)
        case 5: return shot(ctx, t, start: 20, end: 24, img: a.indicators, element: Element.indicatorRows)
        default: return themes(ctx, t)
        }
    }

    /// Scene `i`'s stage on its own layer, shifted by `dx`, scaled by `k` around
    /// its center and darkened by `shade`. Returns the outline in screen space.
    func stageCard(
        _ i: Int, _ ctx: CGContext, _ t: CGFloat, dx: CGFloat = 0, k: CGFloat = 1, shade: CGFloat = 0, alpha: CGFloat = 1
    ) -> Mark? {
        guard alpha > 0 else { return nil }
        let c = i == 0 ? CGPoint(x: W / 2, y: H / 2) : CGPoint(x: stage.midX, y: stage.midY)
        let tf = CGAffineTransform(translationX: c.x + dx, y: c.y).scaledBy(x: k, y: k)
            .translatedBy(x: -c.x, y: -c.y)
        var mark: Mark?
        let body = {
            ctx.saveGState()
            ctx.concatenate(tf)
            if i == 0 {
                // The full-bleed hook becomes a card as it backs away.
                let radius = 40 * clamp01((1 - k) * 12)
                ctx.addPath(CGPath(roundedRect: CGRect(x: 0, y: 0, width: W, height: H), cornerWidth: radius,
                                   cornerHeight: radius, transform: nil))
                ctx.clip()
            }
            mark = self.card(i, ctx, t)
            if shade > 0 {
                ctx.setBlendMode(.sourceAtop)
                ctx.setFillColor(color(0x05050f, shade))
                ctx.fill(CGRect(x: -W, y: -H, width: 3 * W, height: 3 * H))
            }
            ctx.restoreGState()
        }
        ctx.saveGState()
        ctx.setAlpha(alpha)
        if i == 0 {
            ctx.beginTransparencyLayer(auxiliaryInfo: nil)
            body()
            ctx.endTransparencyLayer()
        } else {
            stageLayer(ctx, body)
        }
        ctx.restoreGState()
        return mark.map { Mark(rect: $0.rect.applying(tf), tint: $0.tint) }
    }

    /// The scene on screen at `t`, or the shuffle into the next one when its accent is near:
    /// the old card backs off, shrinks and darkens, the new one slides over it and settles
    /// on the accent, and the highlight outline travels from the old element to the new one.
    func drawStage(_ ctx: CGContext, _ t: CGFloat) {
        let i = starts.lastIndex { $0 <= t }!
        guard i < 7 else { return }
        let next = starts[i + 1]
        guard i < 6, t >= next - push else {
            let mark = stageCard(i, ctx, t)
            if let mark { stageLayer(ctx) { strokeMark(ctx, mark, alpha: 1) } }
            return
        }
        let p = progress(t, next - push, next)
        let e = easeInOutBack(p)
        let old = stageCard(
            i, ctx, t, dx: -0.3 * W * e, k: 1 - 0.1 * e, shade: 0.55 * clamp01(e),
            alpha: 1 - easeInOut(progress(p, 0.4, 0.88)))
        let new = stageCard(i + 1, ctx, t, dx: W * (1 - e), k: 1 + 0.06 * (1 - e))
        let m = easeInOut(progress(p, 0.1, 1))
        stageLayer(ctx) {
            switch (old, new) {
            case let (o?, n?): strokeMark(ctx, Mark(rect: lerp(o.rect, n.rect, m), tint: lerp(o.tint, n.tint, m)), alpha: 1)
            case let (nil, n?): strokeMark(ctx, n, alpha: m)
            default: break
            }
        }
    }

    func drawBands(_ ctx: CGContext, _ t: CGFloat) {
        for (i, c) in captions.enumerated() {
            let enter = i == 0 ? -0.12 : starts[i] - 0.04
            let leave = i == 6 ? .infinity : starts[i + 1] - 0.5
            guard t >= enter, t < leave + 0.35 else { continue }
            c.draw(ctx, t: t, enter: enter, leave: leave)
            if i == 0 { drawPill(ctx, a.pill, t: t, start: 0.3, leave: leave) }
            if i == 5 { drawPill(ctx, a.pill, t: t, start: 21.0, leave: leave) }
        }
    }

    func outro(_ ctx: CGContext, _ t: CGFloat) {
        let fadeOut = 1 - easeInOut(progress(t, 29.4, 30.0))
        let iconSide: CGFloat = 220
        let blockH = iconSide + 48 + outroTitle.ascent + outroTitle.descent + 18 + outroSub.ascent + outroSub.descent
        let top = (H - blockH) / 2
        let iconCenter = CGPoint(x: W / 2, y: top + iconSide / 2)

        // A bloom that peaks on the 27 s accent and dies away as the logo settles.
        let bloom = t < 27 ? easeIn(progress(t, 26.75, 27.0)) : exp(-(t - 27) / 0.22)
        if bloom > 0.003 {
            ctx.saveGState()
            ctx.setBlendMode(.screen)
            let g = CGGradient(
                colorsSpace: srgb, colors: [color(0xcfdcff, 0.65 * bloom), color(0x7f8cff, 0.18 * bloom),
                                            color(0x7f8cff, 0)] as CFArray,
                locations: [0, 0.35, 1])!
            ctx.drawRadialGradient(
                g, startCenter: iconCenter, startRadius: 0, endCenter: iconCenter, endRadius: 1150, options: [])
            ctx.setFillColor(color(0xffffff, 0.05 * bloom))
            ctx.fill(CGRect(x: 0, y: 0, width: W, height: H))
            ctx.restoreGState()
        }

        ctx.saveGState()
        ctx.setAlpha(easeOut(progress(t, 26.8, 27.02)) * fadeOut)
        let k = lerp(0.55, 1, easeOutBack(progress(t, 26.8, 27.4), 1.4))
        ctx.translateBy(x: iconCenter.x, y: iconCenter.y)
        ctx.scaleBy(x: k, y: k)
        ctx.setShadow(offset: CGSize(width: 0, height: -18), blur: 50, color: color(0x000000, 0.5))
        drawImage(ctx, a.icon, in: CGRect(x: -iconSide / 2, y: -iconSide / 2, width: iconSide, height: iconSide))
        ctx.restoreGState()

        let titleBase = top + iconSide + 48 + outroTitle.ascent
        reveal(
            ctx, outroTitle, x: (W - outroTitle.width) / 2, baseline: titleBase, t: t, start: 27.12, byWord: true,
            alpha: fadeOut)
        reveal(
            ctx, outroSub, x: (W - outroSub.width) / 2,
            baseline: titleBase + outroTitle.descent + 18 + outroSub.ascent, t: t, start: 27.24, byWord: false,
            alpha: fadeOut)
    }

    func render(_ ctx: CGContext, t: CGFloat) {
        drawBackground(ctx, t: t)
        if t < zoomThrough.upperBound {
            let z = easeIn(progress(t, zoomThrough.lowerBound, zoomThrough.upperBound))
            ctx.saveGState()
            ctx.translateBy(x: W / 2, y: H / 2)
            ctx.scaleBy(x: 1 + 0.45 * z, y: 1 + 0.45 * z)
            ctx.translateBy(x: -W / 2, y: -H / 2)
            ctx.setAlpha(1 - clamp01(z * 1.25))
            ctx.beginTransparencyLayer(auxiliaryInfo: nil)
            drawStage(ctx, t)
            drawBands(ctx, t)
            ctx.endTransparencyLayer()
            ctx.restoreGState()
        }
        if t >= 26.75 { outro(ctx, t) }
    }

    /// How many sub-frame renders to average at `t` for motion blur: about one per
    /// 4 px the incoming card travels while the shutter is open, so the blur has no steps.
    func blurSamples(_ t: CGFloat) -> Int {
        let h = shutter / 2 / CGFloat(fps)
        if let next = starts[1...6].first(where: { t > $0 - push - h && t < $0 + h }) {
            let x = { (t: CGFloat) in W * easeInOutBack(progress(t, next - self.push, next)) }
            let n = Int(abs(x(t + h) - x(t - h)) / 4)
            return n < 2 ? 1 : min(maxSamples, n)
        }
        return t > zoomThrough.lowerBound - h && t < 27.45 ? 16 : 1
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

    let (reader, pcm) = try pcmReader(buildDir.appendingPathComponent("music.wav"))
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
case "--github":
    // GitHub's free-plan limit for video attachments is 10 MB.
    let url = buildDir.appendingPathComponent("screen-replay-promo-github.mp4")
    try renderVideo(to: url, videoBitrate: 2_300_000, audioBitrate: 128_000)
    info(url)
case nil:
    let url = promoDir.appendingPathComponent("screen-replay-promo.mp4")
    try renderVideo(to: url, videoBitrate: 6_000_000, audioBitrate: 192_000)
    info(url)
default:
    print("usage: Promo [--github | --grab <mp4> <t1,t2,...> <outdir> | --info <mp4>]")
    exit(2)
}
