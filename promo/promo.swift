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
func easeOut(_ x: CGFloat) -> CGFloat { 1 - pow(1 - x, 3) }
func easeOutBack(_ x: CGFloat) -> CGFloat {
    let c1: CGFloat = 1.9, c3 = c1 + 1
    return 1 + c3 * pow(x - 1, 3) + c1 * pow(x - 1, 2)
}
func lerp(_ a: CGFloat, _ b: CGFloat, _ p: CGFloat) -> CGFloat { a + (b - a) * p }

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
            return TextLine(line: line, width: w, ascent: a, descent: d, size: size)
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

    func draw(_ ctx: CGContext, t: CGFloat, start: CGFloat) {
        let p1 = easeOut(progress(t, start + 0.3, start + 0.75))
        let p2 = easeOut(progress(t, start + 0.42, start + 0.87))
        let titleBase = titleTop + title.ascent
        ctx.saveGState()
        ctx.setAlpha(p1)
        drawLine(ctx, title, x: margin, baseline: titleBase + (1 - p1) * 28)
        ctx.setAlpha(p2)
        drawLine(
            ctx, subtitle, x: margin,
            baseline: titleBase + title.descent + 14 + subtitle.ascent + (1 - p2) * 28)
        ctx.restoreGState()
    }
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

func drawCard(_ ctx: CGContext, _ img: CGImage, cam: Cam, alpha: CGFloat = 1) {
    let r = cam.map(CGRect(x: 0, y: 0, width: img.width, height: img.height))
    let path = cardPath(r, k: cam.k)
    ctx.saveGState()
    ctx.setAlpha(alpha)
    ctx.setShadow(offset: CGSize(width: 0, height: -26), blur: 70, color: color(0x000000, 0.55))
    ctx.addPath(path)
    ctx.setFillColor(color(0x101018))
    ctx.fillPath()
    ctx.restoreGState()

    ctx.saveGState()
    ctx.setAlpha(alpha)
    ctx.addPath(path)
    ctx.clip()
    drawImage(ctx, img, in: r)
    ctx.restoreGState()
}

/// Outline with a glow around `element` (image pixels), plus a light dim of the
/// rest of the card. Both follow the camera, so they stay on the element.
func drawHighlight(
    _ ctx: CGContext, element: CGRect, imageSize: CGSize, cam: Cam, alpha: CGFloat, tint: CGColor = accent
) {
    guard alpha > 0 else { return }
    let card = cam.map(CGRect(origin: .zero, size: imageSize))
    let r = cam.map(element).insetBy(dx: -7, dy: -7)
    let hole = CGPath(roundedRect: r, cornerWidth: 16, cornerHeight: 16, transform: nil)

    ctx.saveGState()
    ctx.addPath(cardPath(card, k: cam.k))
    ctx.clip()
    ctx.addRect(card.insetBy(dx: -10, dy: -10))
    ctx.addPath(hole)
    ctx.setFillColor(color(0x000000, 0.22 * alpha))
    ctx.fillPath(using: .evenOdd)
    ctx.restoreGState()

    ctx.saveGState()
    ctx.setAlpha(alpha)
    ctx.setShadow(offset: .zero, blur: 26, color: tint.copy(alpha: 0.95)!)
    ctx.addPath(hole)
    ctx.setStrokeColor(tint)
    ctx.setLineWidth(4)
    ctx.strokePath()
    ctx.restoreGState()
}

/// Draws the card layer with its top faded out, so it never runs under the text.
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

func drawPill(_ ctx: CGContext, _ pill: CGImage, t: CGFloat, start: CGFloat) {
    let p = progress(t, start, start + 0.4)
    guard p > 0 else { return }
    let s = easeOutBack(p)
    let r = pillRect
    ctx.saveGState()
    ctx.setAlpha(clamp01(p * 3))
    ctx.translateBy(x: r.midX, y: r.midY)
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
    }
}

// Element bounds in the 1800×1282 captures, measured from the pixels (outer edge
// of the card borders). The selection is measured in region-overlay.png.
enum Element {
    static let bufferRows = CGRect(x: 450, y: 298, width: 1262, height: 275)  // Pre-roll, Post-roll
    static let presetCards = CGRect(x: 450, y: 346, width: 1286, height: 448)
    static let addMenu = CGRect(x: 1176, y: 203, width: 560, height: 332)
    static let hotkeyRows = CGRect(x: 450, y: 306, width: 1286, height: 412)
    static let indicatorRows = CGRect(x: 450, y: 298, width: 1262, height: 296)  // REC indicator, Corner
    static let themeRows = CGRect(x: 450, y: 242, width: 1286, height: 275)  // Theme, Language
    static let selection = CGRect(x: 1600, y: 586, width: 880, height: 790)
}

func size(_ img: CGImage) -> CGSize { CGSize(width: img.width, height: img.height) }

final class Promo {
    let a = Assets()
    let hookCaption = Caption(
        "Missed the moment?", "Screen Replay was already recording.",
        maxWidth: pillRect.minX - 48 - margin)
    let rollCaption = Caption("Keep the minute before you hit Start", "Pre-roll and post-roll, up to 300 s each")
    let presetCaption = Caption("A window, a region or a whole monitor", "Save each one as a preset")
    let regionCaption = Caption("Drag to pick a region", "Any rectangle on any monitor")
    let hotkeyCaption = Caption("Start and stop from anywhere", "Global hotkeys, all configurable")
    let pillCaption = Caption(
        "A REC pill that stays out of your clips", "It's excluded from screen capture",
        maxWidth: pillRect.minX - 48 - margin)
    let themeCaption = Caption("Light or dark, English or Russian", "Switches live, no restart")
    let outroTitle = layout("Screen Replay", size: 84, weight: .bold, color: color(0xffffff), maxWidth: W - 2 * margin)
    let outroSub = layout(
        "For Windows and macOS", size: 36, weight: .regular, color: color(0xffffff, 0.7), maxWidth: W - 2 * margin)

    init() {
        for c in [rollCaption, presetCaption, regionCaption, hotkeyCaption, pillCaption, themeCaption] {
            assert(c.bottom < stage.minY, "caption runs into the stage")
        }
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
        // The hook's text starts moving on frame 0 instead of after the usual delay.
        hookCaption.draw(ctx, t: t, start: -0.5)
        drawPill(ctx, a.pill, t: t, start: 0.3)
    }

    /// One window capture: push in toward `element`, then highlight it.
    func windowShot(
        _ ctx: CGContext, _ t: CGFloat, start: CGFloat, end: CGFloat, img: CGImage, element: CGRect,
        caption: Caption, cap: CGFloat = 1.05
    ) {
        let s = size(img)
        let cam = camera(
            t, from: .fit(s), moves: [(start + 0.15, end - 0.9, .zoom(s, on: element, cap: cap))])
        stageLayer(ctx) {
            drawCard(ctx, img, cam: cam)
            drawHighlight(
                ctx, element: element, imageSize: s, cam: cam,
                alpha: easeOut(progress(t, start + 0.9, start + 1.3)))
        }
        caption.draw(ctx, t: t, start: start)
    }

    func presets(_ ctx: CGContext, _ t: CGFloat) {
        let s = size(a.presets)
        let cam = camera(
            t, from: .fit(s),
            moves: [
                (8.15, 9.7, .zoom(s, on: Element.presetCards, cap: 1.0)),
                (10.0, 11.3, .zoom(s, on: Element.addMenu, cap: 1.05)),
            ])
        let menu = easeInOut(progress(t, 10.0, 10.25))
        stageLayer(ctx) {
            drawCard(ctx, a.presets, cam: cam)
            if menu > 0 { drawCard(ctx, a.addMenu, cam: cam, alpha: menu) }
            drawHighlight(
                ctx, element: Element.presetCards, imageSize: s, cam: cam,
                alpha: easeOut(progress(t, 8.8, 9.2)) * (1 - menu))
            drawHighlight(
                ctx, element: Element.addMenu, imageSize: s, cam: cam,
                alpha: easeOut(progress(t, 10.15, 10.5)))
        }
        presetCaption.draw(ctx, t: t, start: 8)
    }

    func region(_ ctx: CGContext, _ t: CGFloat) {
        let s = size(a.screen)
        let cam = camera(t, from: .fit(s), moves: [(12.15, 15.1, .zoom(s, on: Element.selection, cap: 0.62))])
        stageLayer(ctx) {
            drawCard(ctx, a.screen, cam: cam)
            drawHighlight(
                ctx, element: Element.selection, imageSize: s, cam: cam,
                alpha: easeOut(progress(t, 12.9, 13.3)), tint: warm)
        }
        regionCaption.draw(ctx, t: t, start: 12)
    }

    func indicator(_ ctx: CGContext, _ t: CGFloat) {
        windowShot(ctx, t, start: 20, end: 24, img: a.indicators, element: Element.indicatorRows, caption: pillCaption)
        drawPill(ctx, a.pill, t: t, start: 21.0)
    }

    func themes(_ ctx: CGContext, _ t: CGFloat) {
        let s = size(a.generalLight)
        let cam = camera(t, from: .fit(s), moves: [(24.15, 25.2, .zoom(s, on: Element.themeRows, cap: 1.05))])
        let wipe = easeInOut(progress(t, 25.3, 25.8))
        stageLayer(ctx) {
            drawCard(ctx, a.generalLight, cam: cam)
            if wipe > 0 {
                // Diagonal front: x + slope·y = d, sweeping top-left to bottom-right.
                let slope: CGFloat = 0.7
                let d = lerp(-60, W + slope * H + 60, wipe)
                ctx.saveGState()
                ctx.addLines(between: [
                    CGPoint(x: -100, y: -100), CGPoint(x: d + 100 * slope, y: -100),
                    CGPoint(x: d - (H + 100) * slope, y: H + 100), CGPoint(x: -100, y: H + 100),
                ])
                ctx.clip()
                drawCard(ctx, a.generalDark, cam: cam)
                ctx.restoreGState()
            }
            drawHighlight(
                ctx, element: Element.themeRows, imageSize: s, cam: cam,
                alpha: easeOut(progress(t, 24.8, 25.15)))
        }
        themeCaption.draw(ctx, t: t, start: 24)
    }

    func outro(_ ctx: CGContext, _ t: CGFloat) {
        let fadeOut = 1 - easeInOut(progress(t, 29.4, 30.0))
        let iconSide: CGFloat = 220
        let blockH = iconSide + 48 + outroTitle.ascent + outroTitle.descent + 18 + outroSub.ascent + outroSub.descent
        let top = (H - blockH) / 2

        ctx.saveGState()
        ctx.setAlpha(progress(t, 26.8, 27.0) * fadeOut)
        let k = lerp(0.86, 1, easeOutBack(progress(t, 27.0, 27.5)))
        ctx.translateBy(x: W / 2, y: top + iconSide / 2)
        ctx.scaleBy(x: k, y: k)
        ctx.setShadow(offset: CGSize(width: 0, height: -18), blur: 50, color: color(0x000000, 0.5))
        drawImage(ctx, a.icon, in: CGRect(x: -iconSide / 2, y: -iconSide / 2, width: iconSide, height: iconSide))
        ctx.restoreGState()

        let p1 = easeOut(progress(t, 27.2, 27.65))
        let p2 = easeOut(progress(t, 27.45, 27.9))
        let titleBase = top + iconSide + 48 + outroTitle.ascent
        ctx.saveGState()
        ctx.setAlpha(p1 * fadeOut)
        drawLine(ctx, outroTitle, x: (W - outroTitle.width) / 2, baseline: titleBase + (1 - p1) * 24)
        ctx.setAlpha(p2 * fadeOut)
        drawLine(
            ctx, outroSub, x: (W - outroSub.width) / 2,
            baseline: titleBase + outroTitle.descent + 18 + outroSub.ascent + (1 - p2) * 24)
        ctx.restoreGState()
    }

    // Accent times in music.wav. Each push ends exactly on one.
    let starts: [CGFloat] = [0, 4, 8, 12, 16, 20, 24, 27]
    let push: CGFloat = 0.4

    func scene(_ i: Int, _ ctx: CGContext, _ t: CGFloat) {
        switch i {
        case 0: hook(ctx, t)
        case 1:
            windowShot(
                ctx, t, start: 4, end: 8, img: a.recording, element: Element.bufferRows, caption: rollCaption)
        case 2: presets(ctx, t)
        case 3: region(ctx, t)
        case 4:
            windowShot(ctx, t, start: 16, end: 20, img: a.hotkeys, element: Element.hotkeyRows, caption: hotkeyCaption)
        case 5: indicator(ctx, t)
        case 6: themes(ctx, t)
        default: outro(ctx, t)
        }
    }

    func render(_ ctx: CGContext, t: CGFloat) {
        drawBackground(ctx, t: t)
        for i in 0..<6 {
            let start = starts[i], end = starts[i + 1]
            let enter = i == 0 ? start : start - push
            guard t >= enter, t < end else { continue }
            var x: CGFloat = 0
            if t < start { x = W * (1 - easeInOut(progress(t, start - push, start))) }
            if t >= end - push { x = -W * easeInOut(progress(t, end - push, end)) }
            ctx.saveGState()
            ctx.translateBy(x: x, y: 0)
            ctx.clip(to: CGRect(x: 0, y: 0, width: W, height: H))
            scene(i, ctx, t)
            ctx.restoreGState()
        }
        // Themes enter with a push; they leave for the outro with a quick zoom and fade.
        if t >= 24 - push, t < 27 {
            var x: CGFloat = 0
            if t < 24 { x = W * (1 - easeInOut(progress(t, 24 - push, 24))) }
            let out = easeInOut(progress(t, 26.75, 27.0))
            ctx.saveGState()
            ctx.translateBy(x: x + W / 2, y: H / 2)
            ctx.scaleBy(x: 1 + 0.1 * out, y: 1 + 0.1 * out)
            ctx.translateBy(x: -W / 2, y: -H / 2)
            ctx.setAlpha(1 - out)
            ctx.beginTransparencyLayer(auxiliaryInfo: nil)
            scene(6, ctx, t)
            ctx.endTransparencyLayer()
            ctx.restoreGState()
        }
        if t >= 26.8 { scene(7, ctx, t) }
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
            let ctx = CGContext(
                data: CVPixelBufferGetBaseAddress(pb), width: Int(W), height: Int(H), bitsPerComponent: 8,
                bytesPerRow: CVPixelBufferGetBytesPerRow(pb), space: srgb,
                bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)!
            ctx.translateBy(x: 0, y: H)
            ctx.scaleBy(x: 1, y: -1)
            promo.render(ctx, t: CGFloat(frame) / CGFloat(fps))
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
