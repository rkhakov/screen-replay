// The 30 s "live desktop" promo: one continuous shot of a drawn desktop (the generated canvas as
// wallpaper, a drawn menu bar and tray menu), the real settings-window captures placed where the
// app puts them, a drawn cursor that clicks every state change, and a camera that auto-zooms
// toward the action.
//
// Inputs: promo/build/frames/*.png, app/src-tauri/icons/{32x32,recording}.png, and
// promo/build/music-desktop.wav. The cursor click times are read from promo/music-desktop.swift,
// so the click sounds and the clicks on screen come from one list.
//
//   swiftc -O promo/promo-desktop.swift -o promo/build/Promo-desktop
//   promo/build/Promo-desktop            # promo/screen-replay-promo-desktop.mp4 (~6 Mbit/s)
//   promo/build/Promo-desktop --github   # promo/build/screen-replay-promo-desktop-github.mp4 (< 10 MB)
//   promo/build/Promo-desktop --grab <mp4> <t1,t2,...> <outdir>
//   promo/build/Promo-desktop --info <mp4>
//   promo/build/Promo-desktop --stills <t1,t2,...> <outdir>   # PNG frames without encoding
//   promo/build/Promo-desktop --motion   # where the camera moves fast enough to smear text
//
// Run from the repository root: paths come from #filePath.
import AVFoundation
import AppKit
import CoreImage
import CoreText

let promoDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
let buildDir = promoDir.appendingPathComponent("build")
let framesDir = buildDir.appendingPathComponent("frames")
let iconsDir = promoDir.deletingLastPathComponent().appendingPathComponent("app/src-tauri/icons")

let W: CGFloat = 1920, H: CGFloat = 1080
let fps: Int32 = 30
/// Motion-blur exposure, in frames.
let shutter: CGFloat = 0.5
let frameTotal = 900
let srgb = CGColorSpace(name: CGColorSpace.sRGB)!

func loadImage(_ url: URL) -> CGImage {
    guard let src = CGImageSourceCreateWithURL(url as CFURL, nil),
        let img = CGImageSourceCreateImageAtIndex(src, 0, nil)
    else { fatalError("cannot read \(url.path)") }
    return img
}
func frame(_ name: String) -> CGImage { loadImage(framesDir.appendingPathComponent(name)) }

func color(_ hex: UInt32, _ a: CGFloat = 1) -> CGColor {
    CGColor(
        srgbRed: CGFloat((hex >> 16) & 0xff) / 255, green: CGFloat((hex >> 8) & 0xff) / 255,
        blue: CGFloat(hex & 0xff) / 255, alpha: a)
}

/// Reads `let <name>: [Double] = [...]` from music-desktop.swift.
func musicList(_ name: String) -> [CGFloat] {
    let url = promoDir.appendingPathComponent("music-desktop.swift")
    guard let src = try? String(contentsOf: url, encoding: .utf8),
        let line = src.split(separator: "\n").first(where: { $0.hasPrefix("let \(name): [Double] = [") }),
        let list = line.components(separatedBy: "= [").last
    else { fatalError("no \(name) in \(url.path)") }
    let body = list.prefix { $0 != "]" }
    return body.split(separator: ",").map { CGFloat(Double($0.trimmingCharacters(in: .whitespaces))!) }
}

/// Every cursor click and key press, by what it does; the times come from the music script.
struct Events {
    let tray, settings, presets, add, region, dragDown, dragUp, hotkeys, indicators, general, dark: CGFloat
    let stopKey, enterKey, startKey: CGFloat

    init() {
        let c = musicList("clickTimes"), k = musicList("keyTimes")
        guard c.count == 11, k.count == 3 else { fatalError("expected 11 clicks and 3 key presses") }
        (tray, settings, presets, add, region, dragDown) = (c[0], c[1], c[2], c[3], c[4], c[5])
        (dragUp, hotkeys, indicators, general, dark) = (c[6], c[7], c[8], c[9], c[10])
        (stopKey, enterKey, startKey) = (k[0], k[1], k[2])
    }
    var clicks: [CGFloat] { [tray, settings, presets, add, region, dragDown, dragUp, hotkeys, indicators, general, dark] }
}
let ev = Events()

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

func pointLerp(_ a: CGPoint, _ b: CGPoint, _ p: CGFloat) -> CGPoint { CGPoint(x: lerp(a.x, b.x, p), y: lerp(a.y, b.y, p)) }
/// Rises to 1 over `up` seconds from `t0`, falls back to 0 over `down`.
func bump(_ t: CGFloat, _ t0: CGFloat, up: CGFloat, down: CGFloat) -> CGFloat {
    if t < t0 || t > t0 + up + down { return 0 }
    return t < t0 + up ? easeOut((t - t0) / up) : 1 - easeInOut((t - t0 - up) / down)
}

// MARK: - The desktop (world space: display pixels of the 3024×1964 capture, cropped to 16:9 at the bottom)

let world = CGSize(width: 3024, height: 1701)
let k0 = W / world.width
let menuBarH: CGFloat = 64
let winOrigin = CGPoint(x: 612, y: 236)
let winSize = CGSize(width: 1800, height: 1282)
var winRect: CGRect { CGRect(origin: winOrigin, size: winSize) }
func win(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: winOrigin.x + x, y: winOrigin.y + y) }
func win(_ r: CGRect) -> CGRect { r.offsetBy(dx: winOrigin.x, dy: winOrigin.y) }
let pillWorld = CGRect(x: world.width - 44 - 400, y: menuBarH + 26, width: 400, height: 80)

// Element bounds in the 1800×1282 captures, measured from the pixels.
enum Element {
    static let bufferRows = CGRect(x: 450, y: 298, width: 1262, height: 275)
    static let presetCards = CGRect(x: 450, y: 346, width: 1286, height: 448)
    static let addMenu = CGRect(x: 1176, y: 203, width: 560, height: 332)
    static let addButton = CGPoint(x: 1638, y: 162)
    static let addButtonBottom = CGPoint(x: 1638, y: 196)
    static let regionItem = CGPoint(x: 1430, y: 372)
    static let hotkeyRows = CGRect(x: 450, y: 306, width: 1286, height: 412)
    static let indicatorRows = CGRect(x: 450, y: 298, width: 1262, height: 296)
    static let themeRows = CGRect(x: 450, y: 242, width: 1286, height: 275)
    static let darkButton = CGPoint(x: 1618, y: 312)
    static let sidebarPresets = CGPoint(x: 160, y: 228)
    static let sidebarHotkeys = CGPoint(x: 164, y: 468)
    static let sidebarIndicators = CGPoint(x: 175, y: 388)
    static let sidebarGeneral = CGPoint(x: 162, y: 548)
    /// The region picker's selection, in region-overlay.png (= world) pixels.
    static let selection = CGRect(x: 1600, y: 586, width: 880, height: 790)
    static let hint = CGRect(x: 850, y: 18, width: 690, height: 120)
}

func pixels(_ img: CGImage) -> [UInt8] {
    var buf = [UInt8](repeating: 0, count: img.width * img.height * 4)
    let ctx = CGContext(
        data: &buf, width: img.width, height: img.height, bitsPerComponent: 8, bytesPerRow: img.width * 4,
        space: srgb, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    ctx.draw(img, in: CGRect(x: 0, y: 0, width: img.width, height: img.height))
    return buf
}

let ciContext = CIContext(options: [.workingColorSpace: srgb, .outputColorSpace: srgb])

func blurred(_ img: CGImage, radius: CGFloat) -> CGImage {
    let ci = CIImage(cgImage: img)
    let out = ci.clampedToExtent().applyingGaussianBlur(sigma: radius).cropped(to: ci.extent)
    return ciContext.createCGImage(out, from: ci.extent)!
}

struct Assets {
    let wallpaper = frame("canvas.png")
    let wallpaperSoft: CGImage
    let wallpaperBlur: CGImage
    let overlay = frame("region-overlay.png")
    let pill = frame("pill.png")
    let icon = frame("icon.png")
    let recording = frame("recording-light.png")
    let presets = frame("presets-light.png")
    let addMenu = frame("add-menu-light.png")
    let hotkeys = frame("hotkeys-light.png")
    let indicators = frame("indicators-light.png")
    let generalLight = frame("general-light.png")
    let generalDark = frame("general-dark.png")
    let trayIcon = loadImage(iconsDir.appendingPathComponent("32x32.png"))
    let trayRecording = loadImage(iconsDir.appendingPathComponent("recording.png"))
    /// The open Add menu alone: add-menu-light.png where it differs from presets-light.png.
    let menu: CGImage

    init() {
        wallpaperSoft = blurred(wallpaper, radius: 30)
        wallpaperBlur = blurred(wallpaper, radius: 22)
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

// MARK: - Menu bar and tray menu (drawn; there is no capture of the native menu)

let barFont: CGFloat = 26
let white = color(0xffffff)
let clockLine = layout("Wed 9:41", size: barFont, weight: .medium, color: white, maxWidth: 400)
let clockX = world.width - 40 - clockLine.width
let wifiRect = CGRect(x: clockX - 40 - 36, y: 18, width: 36, height: 28)
let batteryRect = CGRect(x: wifiRect.minX - 34 - 50, y: 21, width: 50, height: 22)
let trayRect = CGRect(x: batteryRect.minX - 40 - 32, y: 16, width: 32, height: 32)
let leftMenus: [TextLine] = ["Desktop", "File", "Edit", "View", "Window", "Help"].enumerated().map { i, s in
    layout(s, size: barFont, weight: i == 0 ? .bold : .medium, color: white, maxWidth: 400)
}

enum MenuRow {
    case item(String, enabled: Bool, checked: Bool)
    case separator
}

let trayRows: [MenuRow] = [
    .item("Buffering", enabled: false, checked: false), .separator,
    .item("Sunset canvas", enabled: true, checked: true), .item("Built-in display", enabled: true, checked: false),
    .item("Sun close-up", enabled: true, checked: false), .separator,
    .item("Start recording", enabled: true, checked: false), .item("Stop recording", enabled: false, checked: false),
    .separator,
    .item("Settings…", enabled: true, checked: false), .item("Open recordings folder", enabled: true, checked: false),
    .separator,
    .item("Exit", enabled: true, checked: false),
]
let menuItemH: CGFloat = 44, menuSepH: CGFloat = 20, menuPad: CGFloat = 10, menuW: CGFloat = 470
let trayMenuOrigin = CGPoint(x: min(trayRect.minX - 16, world.width - 16 - menuW), y: menuBarH + 4)
/// Each row's rect in world space.
let trayRowRects: [CGRect] = {
    var y = trayMenuOrigin.y + menuPad
    return trayRows.map { row in
        let h: CGFloat
        if case .separator = row { h = menuSepH } else { h = menuItemH }
        defer { y += h }
        return CGRect(x: trayMenuOrigin.x, y: y, width: menuW, height: h)
    }
}()
let trayMenuRect = CGRect(
    x: trayMenuOrigin.x, y: trayMenuOrigin.y, width: menuW, height: trayRowRects.last!.maxY + menuPad - trayMenuOrigin.y)
let settingsRow = trayRows.firstIndex {
    if case .item("Settings…", _, _) = $0 { return true }
    return false
}!

// MARK: - Cursor

struct Move {
    let t0, t1: CGFloat
    let to: CGPoint
    /// Sideways bow of the path, as a fraction of its length.
    let bend: CGFloat
}

let cursorStart = CGPoint(x: 1780, y: 1060)
let cursorMoves: [Move] = [
    Move(t0: 0.2, t1: 1.9, to: CGPoint(x: 2050, y: 860), bend: 0.12),
    Move(t0: ev.tray - 0.7, t1: ev.tray - 0.08, to: CGPoint(x: trayRect.midX + 2, y: trayRect.midY + 2), bend: -0.14),
    Move(
        t0: ev.tray + 0.2, t1: ev.settings - 0.18,
        to: CGPoint(x: trayRowRects[settingsRow].minX + 150, y: trayRowRects[settingsRow].midY + 4), bend: 0.1),
    Move(t0: ev.settings + 0.35, t1: ev.settings + 1.1, to: win(1752, 470), bend: 0.12),
    Move(t0: ev.presets - 0.85, t1: ev.presets - 0.1, to: win(Element.sidebarPresets.x + 6, Element.sidebarPresets.y + 4), bend: -0.12),
    Move(t0: ev.add - 0.9, t1: ev.add - 0.12, to: win(Element.addButton.x - 4, Element.addButton.y + 4), bend: 0.12),
    Move(t0: ev.add + 0.8, t1: ev.region - 0.35, to: win(Element.regionItem.x, Element.regionItem.y), bend: 0.1),
    Move(t0: ev.region + 0.25, t1: ev.dragDown - 0.1, to: Element.selection.origin, bend: -0.1),
    Move(
        t0: ev.dragDown + 0.04, t1: ev.dragUp - 0.06,
        to: CGPoint(x: Element.selection.maxX, y: Element.selection.maxY), bend: 0.04),
    Move(t0: ev.enterKey + 0.3, t1: ev.hotkeys - 0.12, to: win(Element.sidebarHotkeys.x + 6, Element.sidebarHotkeys.y + 4), bend: 0.12),
    Move(t0: ev.hotkeys + 0.35, t1: ev.hotkeys + 1.1, to: win(1760, 520), bend: -0.1),
    Move(t0: ev.indicators - 0.75, t1: ev.indicators - 0.1, to: win(Element.sidebarIndicators.x + 6, Element.sidebarIndicators.y + 4), bend: 0.12),
    Move(t0: ev.indicators + 0.4, t1: ev.indicators + 1.1, to: win(1760, 640), bend: -0.1),
    Move(t0: ev.general - 0.8, t1: ev.general - 0.1, to: win(Element.sidebarGeneral.x + 6, Element.sidebarGeneral.y + 4), bend: 0.12),
    Move(t0: ev.general + 0.35, t1: ev.dark - 0.15, to: win(Element.darkButton.x - 6, Element.darkButton.y + 2), bend: -0.12),
    Move(t0: ev.dark + 0.4, t1: ev.dark + 1.0, to: win(1740, 520), bend: 0.1),
]

func cursorPosition(_ t: CGFloat) -> CGPoint {
    var p = cursorStart
    for m in cursorMoves {
        if t >= m.t1 {
            p = m.to
            continue
        }
        guard t > m.t0 else { break }
        let e = easeInOut(progress(t, m.t0, m.t1))
        let d = CGPoint(x: m.to.x - p.x, y: m.to.y - p.y)
        let mid = CGPoint(x: (p.x + m.to.x) / 2 - d.y * m.bend, y: (p.y + m.to.y) / 2 + d.x * m.bend)
        let a = pointLerp(p, mid, e), b = pointLerp(mid, m.to, e)
        return pointLerp(a, b, e)
    }
    return p
}

/// 0 = up, 1 = fully pressed. The drag holds the button down.
func pressed(_ t: CGFloat) -> CGFloat {
    if t >= ev.dragDown, t <= ev.dragUp { return min(easeOut(progress(t, ev.dragDown, ev.dragDown + 0.06)), 1) }
    if t > ev.dragUp, t < ev.dragUp + 0.14 { return 1 - easeInOut(progress(t, ev.dragUp, ev.dragUp + 0.14)) }
    return ev.clicks.filter { $0 != ev.dragDown && $0 != ev.dragUp }.map { bump(t, $0 - 0.03, up: 0.06, down: 0.14) }.max()!
}

/// The classic arrow, tip at the origin, 1 unit = 1/24 of its height.
let arrowPath: CGPath = {
    let p = CGMutablePath()
    let pts: [(CGFloat, CGFloat)] = [(0, 0), (0, 17), (4, 13.2), (6.9, 19.6), (9.6, 18.4), (6.8, 12.2), (12.1, 12.2)]
    p.move(to: CGPoint(x: pts[0].0, y: pts[0].1))
    for q in pts.dropFirst() { p.addLine(to: CGPoint(x: q.0, y: q.1)) }
    p.closeSubpath()
    return p
}()

// MARK: - Camera

/// Shows world point `focus` at screen point `at`, scaled by `k`.
struct Cam {
    var focus: CGPoint
    var at: CGPoint
    var k: CGFloat

    func map(_ p: CGPoint) -> CGPoint { CGPoint(x: at.x + (p.x - focus.x) * k, y: at.y + (p.y - focus.y) * k) }
    func unmap(_ p: CGPoint) -> CGPoint { CGPoint(x: focus.x + (p.x - at.x) / k, y: focus.y + (p.y - at.y) / k) }

    static let wide = Cam(focus: CGPoint(x: world.width / 2, y: world.height / 2), at: CGPoint(x: W / 2, y: H / 2), k: k0)

    /// `r` (world) centred on `at`, as large as `k` allows.
    static func on(_ r: CGRect, k: CGFloat, at: CGPoint = CGPoint(x: 1010, y: 440)) -> Cam {
        Cam(focus: CGPoint(x: r.midX, y: r.midY), at: at, k: k)
    }

    static func mix(_ a: Cam, _ b: Cam, _ p: CGFloat) -> Cam {
        Cam(focus: pointLerp(a.focus, b.focus, p), at: pointLerp(a.at, b.at, p), k: exp(lerp(log(a.k), log(b.k), p)))
    }

    /// Keeps the view inside the desktop.
    func clamped() -> Cam {
        let k = max(self.k, k0)
        let o = CGPoint(x: focus.x - at.x / k, y: focus.y - at.y / k)
        let x = min(max(o.x, 0), world.width - W / k), y = min(max(o.y, 0), world.height - H / k)
        return Cam(focus: CGPoint(x: x + at.x / k, y: y + at.y / k), at: at, k: k)
    }
}

let windowView = Cam.on(winRect.insetBy(dx: -60, dy: -40), k: 0.8, at: CGPoint(x: 1000, y: 500))

/// Eased moves; overlapping moves blend, so a far move can pass through a wider shot without stopping.
/// The top-right corner: the pill and the tray icon at their largest at frame 0.
let cornerClose = Cam(focus: CGPoint(x: world.width, y: 0), at: CGPoint(x: W, y: 0), k: 1.25)
/// Anchored top-right: the tray, its menu, the pill and the whole settings window fit at once.
let cornerView = Cam(focus: CGPoint(x: world.width, y: 0), at: CGPoint(x: W, y: 0), k: 0.8)

/// Eased moves; overlapping moves blend. Every move with UI text on screen is slow or short,
/// and far jumps go through `cornerView` or `windowView`, which keep most of the action in shot.
let cameraMoves: [(CGFloat, CGFloat, Cam)] = [
    (0.2, 2.9, cornerView),
    (ev.settings + 0.3, ev.settings + 2.0, Cam.on(win(Element.bufferRows), k: 1.1)),
    (ev.presets - 1.8, ev.presets - 0.1, windowView),
    (ev.presets + 0.1, ev.add - 0.05, Cam.on(win(CGRect(x: 450, y: 120, width: 1310, height: 680)), k: 1.0, at: CGPoint(x: 1000, y: 470))),
    (ev.region + 0.1, ev.region + 1.25, .wide),
    (ev.dragDown + 0.1, ev.dragUp + 0.4, Cam.on(Element.selection.insetBy(dx: -150, dy: -110), k: 0.82, at: CGPoint(x: 1150, y: 470))),
    (ev.enterKey, ev.hotkeys - 0.05, windowView),
    (ev.hotkeys + 0.1, ev.hotkeys + 1.6, Cam.on(win(Element.hotkeyRows), k: 1.05)),
    (ev.startKey - 1.3, ev.startKey + 0.3, cornerView),
    (ev.indicators + 0.05, ev.indicators + 1.6, Cam.on(win(Element.indicatorRows), k: 1.05)),
    (ev.indicators + 1.8, ev.indicators + 3.4, cornerView),
    (ev.general + 0.05, ev.dark - 0.05, Cam.on(win(Element.themeRows), k: 1.0)),
    (25.9, 27.4, cornerView),
]

/// How far the screen corners move while the shutter is open, in output pixels.
func cameraTravel(_ t: CGFloat) -> CGFloat {
    let h = shutter / 2 / CGFloat(fps)
    let a = camera(t - h), b = camera(t + h)
    return [CGPoint(x: 0, y: 0), CGPoint(x: W, y: H), CGPoint(x: W, y: 0), CGPoint(x: 0, y: H)].map { s in
        let q = b.map(a.unmap(s))
        return hypot(q.x - s.x, q.y - s.y)
    }.max()!
}

func camera(_ t: CGFloat) -> Cam {
    var cam = cornerClose
    for (a, b, target) in cameraMoves where t > a {
        cam = Cam.mix(cam, target, easeInOut(progress(t, a, b)))
    }
    return cam.clamped()
}

// MARK: - Captions: a lower third on a frosted plate

let capX: CGFloat = 80, capBottom: CGFloat = H - 80, capPadX: CGFloat = 34, capPadY: CGFloat = 24

struct Caption {
    let title: TextLine
    let subtitle: TextLine

    init(_ title: String, _ subtitle: String) {
        let maxWidth = W - 2 * capX - 2 * capPadX
        self.title = layout(title, size: 46, weight: .bold, color: color(0xffffff), maxWidth: maxWidth)
        self.subtitle = layout(subtitle, size: 29, weight: .regular, color: color(0xffffff, 0.78), maxWidth: maxWidth)
    }
    var size: CGSize {
        CGSize(
            width: max(title.width, subtitle.width) + 2 * capPadX,
            height: title.ascent + title.descent + 10 + subtitle.ascent + subtitle.descent + 2 * capPadY)
    }
}

let captions = [
    Caption("Missed the moment?", "Screen Replay was already recording."),
    Caption("Keep the minute before you hit Start", "Pre-roll and post-roll, up to 300 s each"),
    Caption("A window, a region or a whole monitor", "Save each one as a preset"),
    Caption("Drag to pick a region", "Any rectangle on any monitor"),
    Caption("Start and stop from anywhere", "Global hotkeys, all configurable"),
    Caption("A REC pill that stays out of your clips", "It's excluded from screen capture"),
    Caption("Light or dark, English or Russian", "Switches live, no restart"),
]
let accents: [CGFloat] = [0, 4, 8, 12, 16, 20, 24, 27]

func plateRect(_ s: CGSize) -> CGRect { CGRect(x: capX, y: capBottom - s.height, width: s.width, height: s.height) }
let plateRadius: CGFloat = 22

// MARK: - The film

final class Promo {
    let a = Assets()
    let outroTitle = layout("Screen Replay", size: 84, weight: .bold, color: color(0xffffff), maxWidth: W - 200)
    let outroSub = layout("For Windows and macOS", size: 36, weight: .regular, color: color(0xffffff, 0.75), maxWidth: W - 200)

    init() {
        // The cursor tip must never sit under the caption plate when it clicks.
        for c in ev.clicks + [ev.stopKey, ev.enterKey, ev.startKey] {
            let p = camera(c).map(cursorPosition(c))
            let plate = plateRect(plateSize(c)).insetBy(dx: -20, dy: -20)
            if plate.contains(p) { print(String(format: "WARNING: cursor at %.2f s is under the caption plate", c)) }
            if p.x < 0 || p.y < 0 || p.x > W || p.y > H { print(String(format: "WARNING: cursor at %.2f s is off screen", c)) }
        }
    }

    // MARK: World layers

    func drawWallpaper(_ ctx: CGContext, _ t: CGFloat) {
        let full = CGRect(x: 0, y: 0, width: a.wallpaper.width, height: a.wallpaper.height)
        drawImage(ctx, a.wallpaper, in: full)
        let blur = easeInOut(progress(t, 26.6, 27.2))
        if blur > 0 {
            ctx.saveGState()
            ctx.setAlpha(blur)
            drawImage(ctx, a.wallpaperBlur, in: full)
            ctx.setFillColor(color(0x0c0818, 0.3))
            ctx.fill(full)
            ctx.restoreGState()
        }
    }

    func recordingIcon(_ t: CGFloat) -> Bool { t < ev.stopKey + 0.08 || (t >= ev.startKey + 0.08 && t < 27) }

    func drawMenuBar(_ ctx: CGContext, _ t: CGFloat) {
        let bar = CGRect(x: 0, y: 0, width: world.width, height: menuBarH)
        ctx.saveGState()
        ctx.clip(to: bar)
        drawImage(ctx, a.wallpaperSoft, in: CGRect(x: 0, y: 0, width: a.wallpaper.width, height: a.wallpaper.height))
        ctx.setFillColor(color(0x1a1230, 0.32))
        ctx.fill(bar)
        ctx.restoreGState()

        var x: CGFloat = 40
        for l in leftMenus {
            drawLine(ctx, l, x: x, baseline: 42)
            x += l.width + 44
        }
        drawLine(ctx, clockLine, x: clockX, baseline: 42)

        // Wi-Fi-like fan and a battery, generic glyphs.
        ctx.saveGState()
        ctx.setStrokeColor(white)
        ctx.setLineCap(.round)
        ctx.setLineWidth(3.4)
        let o = CGPoint(x: wifiRect.midX, y: wifiRect.maxY - 2)
        for r in [CGFloat(8), 16, 24] {
            ctx.addArc(center: o, radius: r, startAngle: -.pi * 0.77, endAngle: -.pi * 0.23, clockwise: false)
            ctx.strokePath()
        }
        ctx.setLineWidth(2.4)
        ctx.addPath(CGPath(roundedRect: batteryRect, cornerWidth: 6, cornerHeight: 6, transform: nil))
        ctx.strokePath()
        ctx.setFillColor(white)
        ctx.fill(CGRect(x: batteryRect.maxX + 3, y: batteryRect.midY - 4, width: 3, height: 8))
        ctx.addPath(CGPath(roundedRect: batteryRect.insetBy(dx: 4, dy: 4).divided(atDistance: 30, from: .minXEdge).slice,
                           cornerWidth: 3, cornerHeight: 3, transform: nil))
        ctx.fillPath()
        ctx.restoreGState()

        // The tray icon, highlighted while its menu is open.
        let open = progress(t, ev.tray, ev.tray + 0.05) * (1 - progress(t, ev.settings + 0.05, ev.settings + 0.15))
        if open > 0 {
            ctx.setFillColor(color(0xffffff, 0.26 * open))
            ctx.addPath(CGPath(roundedRect: trayRect.insetBy(dx: -12, dy: -8), cornerWidth: 10, cornerHeight: 10, transform: nil))
            ctx.fillPath()
        }
        if recordingIcon(t) {
            drawImage(ctx, a.trayRecording, in: trayRect.insetBy(dx: 3, dy: 3))
        } else {
            drawImage(ctx, a.trayIcon, in: trayRect)
        }
    }

    func drawTrayMenu(_ ctx: CGContext, _ t: CGFloat, cursor: CGPoint) {
        let show = easeOut(progress(t, ev.tray, ev.tray + 0.12)) * (1 - easeIn(progress(t, ev.settings + 0.04, ev.settings + 0.16)))
        guard show > 0 else { return }
        ctx.saveGState()
        ctx.setAlpha(show)
        ctx.translateBy(x: 0, y: -8 * (1 - show))
        let shape = CGPath(roundedRect: trayMenuRect, cornerWidth: 14, cornerHeight: 14, transform: nil)
        ctx.saveGState()
        ctx.setShadow(offset: CGSize(width: 0, height: 16), blur: 44, color: color(0x000000, 0.4))
        ctx.addPath(shape)
        ctx.setFillColor(color(0xf4f2f7, 0.97))
        ctx.fillPath()
        ctx.restoreGState()
        ctx.addPath(shape)
        ctx.setStrokeColor(color(0x000000, 0.18))
        ctx.setLineWidth(1.5)
        ctx.strokePath()

        // Settings… blinks once on the click, as native menus do.
        let blink = t >= ev.settings && t < ev.settings + 0.06
        for (row, r) in zip(trayRows, trayRowRects) {
            switch row {
            case .separator:
                ctx.setFillColor(color(0x000000, 0.12))
                ctx.fill(CGRect(x: r.minX + 20, y: r.midY - 1, width: r.width - 40, height: 2))
            case let .item(text, enabled, checked):
                let hover = enabled && r.contains(cursor) && t > ev.tray + 0.1 && !blink
                if hover {
                    ctx.setFillColor(color(0x2f6fe4))
                    ctx.addPath(CGPath(roundedRect: r.insetBy(dx: 10, dy: 1), cornerWidth: 8, cornerHeight: 8, transform: nil))
                    ctx.fillPath()
                }
                let c = hover ? white : enabled ? color(0x1d1d1f) : color(0x1d1d1f, 0.35)
                let line = layout(text, size: barFont, weight: .regular, color: c, maxWidth: 500)
                drawLine(ctx, line, x: r.minX + 52, baseline: r.midY + 9)
                if checked {
                    let mark = layout("✓", size: barFont, weight: .semibold, color: c, maxWidth: 40)
                    drawLine(ctx, mark, x: r.minX + 22, baseline: r.midY + 9)
                }
            }
        }
        ctx.restoreGState()
    }

    /// The settings window returns once the region is confirmed and the ↩ badge has gone.
    let windowBack = ev.enterKey + 0.55

    /// The settings window's visibility and scale, macOS-style: it opens at 0.96 and settles.
    func windowState(_ t: CGFloat) -> (alpha: CGFloat, scale: CGFloat) {
        guard t >= ev.settings else { return (0, 1) }
        let outro = 1 - easeInOut(progress(t, 26.55, 27.0))
        if t < windowBack {
            let open = easeOut(progress(t, ev.settings, ev.settings + 0.28))
            let hide = easeIn(progress(t, ev.region + 0.05, ev.region + 0.25))
            return (open * (1 - hide), lerp(0.96, 1, open) - 0.03 * hide)
        }
        let back = easeOut(progress(t, windowBack, windowBack + 0.26))
        return (back * outro, lerp(0.97, 1, back))
    }

    /// The page on screen: each sidebar click swaps it with a 0.12 s cross-fade.
    func pages(_ t: CGFloat) -> [(CGImage, CGFloat)] {
        let timeline: [(CGFloat, CGImage)] = [
            (0, a.recording), (ev.presets, a.presets), (ev.hotkeys, a.hotkeys), (ev.indicators, a.indicators),
            (ev.general, a.generalLight),
        ]
        let i = timeline.lastIndex { $0.0 <= t }!
        let p = progress(t, timeline[i].0, timeline[i].0 + 0.12)
        if i > 0, p < 1 { return [(timeline[i - 1].1, 1), (timeline[i].1, p)] }
        return [(timeline[i].1, 1)]
    }

    func drawWindow(_ ctx: CGContext, _ t: CGFloat) {
        let (alpha, scale) = windowState(t)
        guard alpha > 0 else { return }
        let r = winRect
        let full = CGRect(origin: .zero, size: winSize)
        ctx.saveGState()
        ctx.translateBy(x: r.midX, y: r.midY)
        ctx.scaleBy(x: scale, y: scale)
        ctx.translateBy(x: -winSize.width / 2, y: -winSize.height / 2)
        ctx.setAlpha(alpha)
        ctx.setShadow(offset: CGSize(width: 0, height: 30), blur: 80, color: color(0x000000, 0.5))
        ctx.beginTransparencyLayer(auxiliaryInfo: nil)
        for (img, p) in pages(t) {
            ctx.saveGState()
            ctx.setAlpha(p)
            drawImage(ctx, img, in: full)
            ctx.restoreGState()
        }
        // The Add menu grows out of its button.
        let open = progress(t, ev.add, ev.add + 0.22) * (1 - progress(t, ev.region + 0.02, ev.region + 0.1))
        if open > 0, t < ev.hotkeys {
            let anchor = Element.addButtonBottom
            let k = lerp(0.85, 1, easeOutBack(progress(t, ev.add, ev.add + 0.22), 1.2))
            ctx.saveGState()
            ctx.setAlpha(clamp01(open * 2.2))
            ctx.translateBy(x: anchor.x, y: anchor.y)
            ctx.scaleBy(x: k, y: k)
            ctx.translateBy(x: -anchor.x, y: -anchor.y)
            drawImage(ctx, a.menu, in: full)
            ctx.restoreGState()
        }
        // The dark theme spreads from the Dark segment in a circle with a glowing rim.
        let wipe = easeInOut(progress(t, ev.dark, ev.dark + 0.65))
        if wipe > 0 {
            let o = Element.darkButton
            let far = [0, winSize.width].flatMap { x in [0, winSize.height].map { hypot(x - o.x, $0 - o.y) } }.max()!
            let rad = lerp(0, far + 40, wipe)
            let soft = min(40, 0.25 * rad)
            ctx.beginTransparencyLayer(auxiliaryInfo: nil)
            drawImage(ctx, a.generalDark, in: full)
            ctx.setBlendMode(.destinationIn)
            let edge = CGGradient(
                colorsSpace: srgb, colors: [color(0, 1), color(0, 1), color(0, 0)] as CFArray,
                locations: [0, max(0, rad - soft) / (rad + soft), 1])!
            ctx.drawRadialGradient(edge, startCenter: o, startRadius: 0, endCenter: o, endRadius: rad + soft,
                                   options: [.drawsAfterEndLocation])
            ctx.endTransparencyLayer()
            ctx.saveGState()
            ctx.addPath(CGPath(roundedRect: full, cornerWidth: 24, cornerHeight: 24, transform: nil))
            ctx.clip()
            ctx.setAlpha(min(1, 6 * wipe) * min(1, 5 * (1 - wipe)))
            ctx.setShadow(offset: .zero, blur: 22, color: color(0x8fb4ff, 1))
            ctx.addEllipse(in: CGRect(x: o.x - rad, y: o.y - rad, width: 2 * rad, height: 2 * rad))
            ctx.setStrokeColor(color(0xd6e4ff, 0.9))
            ctx.setLineWidth(3)
            ctx.strokePath()
            ctx.restoreGState()
        }
        ctx.endTransparencyLayer()
        ctx.restoreGState()
    }

    func pillState(_ t: CGFloat) -> (alpha: CGFloat, scale: CGFloat) {
        if t < ev.stopKey + 0.1 { return (1, 1) }
        if t < ev.startKey { return (1 - easeIn(progress(t, ev.stopKey + 0.1, ev.stopKey + 0.3)), 1 - 0.3 * easeIn(progress(t, ev.stopKey + 0.1, ev.stopKey + 0.3))) }
        let p = progress(t, ev.startKey + 0.1, ev.startKey + 0.5)
        return (clamp01(p * 3) * (1 - easeInOut(progress(t, 26.55, 27.0))), easeOutBack(p))
    }

    func drawPill(_ ctx: CGContext, _ t: CGFloat) {
        let (alpha, s) = pillState(t)
        guard alpha > 0, s > 0 else { return }
        let r = pillWorld
        ctx.saveGState()
        ctx.setAlpha(alpha)
        ctx.translateBy(x: r.midX, y: r.midY)
        ctx.scaleBy(x: s, y: s)
        ctx.setShadow(offset: CGSize(width: 0, height: 10), blur: 30, color: color(0x000000, 0.45))
        drawImage(ctx, a.pill, in: CGRect(x: -r.width / 2, y: -r.height / 2, width: r.width, height: r.height))
        ctx.restoreGState()
    }

    /// The region picker: a dim layer over the whole screen with the selection cut out.
    func drawOverlay(_ ctx: CGContext, _ t: CGFloat) {
        let show = easeOut(progress(t, ev.region + 0.05, ev.region + 0.2)) * (1 - easeIn(progress(t, ev.enterKey, ev.enterKey + 0.15)))
        guard show > 0 else { return }
        let full = CGRect(x: 0, y: 0, width: a.overlay.width, height: a.overlay.height)
        ctx.saveGState()
        ctx.setAlpha(show)
        let settle = progress(t, ev.dragUp, ev.dragUp + 0.15)
        if settle < 1 {
            var sel: CGRect?
            if t >= ev.dragDown {
                let c = cursorPosition(min(t, ev.dragUp))
                let o = Element.selection.origin
                sel = CGRect(x: o.x, y: o.y, width: max(0, c.x - o.x), height: max(0, c.y - o.y))
            }
            ctx.saveGState()
            ctx.setAlpha(1 - settle)
            ctx.saveGState()
            ctx.addRect(full)
            ctx.addRect(Element.hint)
            if let sel { ctx.addRect(sel) }
            ctx.clip(using: .evenOdd)
            ctx.setFillColor(color(0x000000, 0.4))
            ctx.fill(full)
            ctx.restoreGState()
            ctx.saveGState()
            ctx.clip(to: Element.hint)
            drawImage(ctx, a.overlay, in: full)
            ctx.restoreGState()
            if let sel, sel.width > 4, sel.height > 4 {
                ctx.setStrokeColor(color(0xbfbfbf, 0.85))
                ctx.setLineWidth(1.5)
                ctx.stroke(sel.insetBy(dx: 0.75, dy: 0.75))
                ctx.setStrokeColor(color(0x0167c0))
                ctx.setLineWidth(5)
                ctx.stroke(sel.insetBy(dx: 4, dy: 4))
            }
            ctx.restoreGState()
        }
        if settle > 0 {
            ctx.setAlpha(show * settle)
            drawImage(ctx, a.overlay, in: full)
        }
        ctx.restoreGState()
    }

    /// A key-combo badge, popping in at `t0` around world point `c`.
    func drawKeys(_ ctx: CGContext, _ t: CGFloat, _ t0: CGFloat, _ keys: [String], at c: CGPoint, hold: CGFloat = 0.6) {
        let p = progress(t, t0 - 0.05, t0 + 0.15)
        let out = progress(t, t0 + hold, t0 + hold + 0.18)
        guard p > 0, out < 1 else { return }
        let lines = keys.map { layout($0, size: 46, weight: .semibold, color: color(0xffffff), maxWidth: 300) }
        let capH: CGFloat = 84, gap: CGFloat = 14, pad: CGFloat = 16
        let widths = lines.map { max(capH, $0.width + 32) }
        let total = widths.reduce(0, +) + gap * CGFloat(lines.count - 1) + 2 * pad
        let plate = CGRect(x: c.x - total / 2, y: c.y - capH / 2 - pad, width: total, height: capH + 2 * pad)
        ctx.saveGState()
        ctx.setAlpha(clamp01(p * 2) * (1 - out))
        let s = lerp(0.8, 1, easeOutBack(p, 1.6))
        ctx.translateBy(x: c.x, y: c.y - 20 * out)
        ctx.scaleBy(x: s, y: s)
        ctx.translateBy(x: -c.x, y: -c.y)
        ctx.saveGState()
        ctx.setShadow(offset: CGSize(width: 0, height: 12), blur: 34, color: color(0x000000, 0.45))
        ctx.addPath(CGPath(roundedRect: plate, cornerWidth: 22, cornerHeight: 22, transform: nil))
        ctx.setFillColor(color(0x17131f, 0.82))
        ctx.fillPath()
        ctx.restoreGState()
        var x = plate.minX + pad
        for (i, (l, w)) in zip(lines, widths).enumerated() {
            // Each key goes down in turn.
            let down = bump(t, t0 + 0.04 * CGFloat(i), up: 0.05, down: 0.2)
            let key = CGRect(x: x, y: plate.minY + pad + 3 * down, width: w, height: capH)
            ctx.addPath(CGPath(roundedRect: key, cornerWidth: 12, cornerHeight: 12, transform: nil))
            ctx.setFillColor(color(0xffffff, 0.14 + 0.14 * down))
            ctx.fillPath()
            ctx.addPath(CGPath(roundedRect: key.insetBy(dx: 0.75, dy: 0.75), cornerWidth: 12, cornerHeight: 12, transform: nil))
            ctx.setStrokeColor(color(0xffffff, 0.25))
            ctx.setLineWidth(1.5)
            ctx.strokePath()
            drawLine(ctx, l, x: key.midX - l.width / 2, baseline: key.midY + (l.ascent - l.descent) / 2)
            x += w + gap
        }
        ctx.restoreGState()
    }

    func drawCursor(_ ctx: CGContext, _ t: CGFloat, cam: Cam) {
        let fade = 1 - easeInOut(progress(t, 26.4, 26.9))
        guard fade > 0 else { return }
        let p = cursorPosition(t)
        // About 40 px on screen, a little larger when zoomed in.
        let height = min(max(46 * cam.k, 34), 52) / cam.k
        let u = height / 20 * (1 - 0.12 * pressed(t))

        for c in ev.clicks {
            let q = progress(t, c, c + 0.45)
            guard q > 0, q < 1 else { continue }
            let at = cursorPosition(c)
            let r = (10 + 44 * easeOut(q)) / cam.k
            ctx.saveGState()
            ctx.setAlpha(0.75 * (1 - q) * fade)
            ctx.setShadow(offset: .zero, blur: 10, color: color(0x6fa8ff, 0.9))
            ctx.addEllipse(in: CGRect(x: at.x - r, y: at.y - r, width: 2 * r, height: 2 * r))
            ctx.setStrokeColor(color(0xffffff, 0.95))
            ctx.setLineWidth(3.5 / cam.k)
            ctx.strokePath()
            ctx.restoreGState()
        }

        ctx.saveGState()
        ctx.setAlpha(fade)
        ctx.translateBy(x: p.x, y: p.y)
        ctx.scaleBy(x: u, y: u)
        ctx.setShadow(offset: CGSize(width: 0, height: 1.2), blur: 3, color: color(0x000000, 0.45))
        ctx.addPath(arrowPath)
        ctx.setFillColor(color(0x000000))
        ctx.setStrokeColor(color(0xffffff))
        ctx.setLineWidth(1.5)
        ctx.setLineJoin(.round)
        ctx.drawPath(using: .fillStroke)
        ctx.restoreGState()
    }

    func drawWorld(_ ctx: CGContext, _ t: CGFloat) {
        let cam = camera(t)
        ctx.saveGState()
        ctx.translateBy(x: cam.at.x - cam.focus.x * cam.k, y: cam.at.y - cam.focus.y * cam.k)
        ctx.scaleBy(x: cam.k, y: cam.k)
        drawWallpaper(ctx, t)
        let chrome = 1 - easeInOut(progress(t, 26.55, 27.0))
        if chrome > 0 {
            ctx.saveGState()
            ctx.setAlpha(chrome)
            ctx.beginTransparencyLayer(auxiliaryInfo: nil)
            drawMenuBar(ctx, t)
            drawWindow(ctx, t)
            drawPill(ctx, t)
            drawTrayMenu(ctx, t, cursor: cursorPosition(t))
            drawOverlay(ctx, t)
            let below = CGPoint(x: pillWorld.midX - 60, y: pillWorld.maxY + 90)
            drawKeys(ctx, t, ev.stopKey, ["⌘", "⇧", "F10"], at: below)
            drawKeys(ctx, t, ev.enterKey, ["↩"], at: CGPoint(x: Element.selection.midX - 60, y: Element.selection.maxY + 110),
                     hold: 0.32)
            drawKeys(ctx, t, ev.startKey, ["⌘", "⇧", "F9"], at: below)
            drawCursor(ctx, t, cam: cam)
            ctx.endTransparencyLayer()
            ctx.restoreGState()
        }
        ctx.restoreGState()
    }

    // MARK: Outro

    func outro(_ ctx: CGContext, _ t: CGFloat) {
        let fadeOut = 1 - easeInOut(progress(t, 29.3, 30.0))
        let iconSide: CGFloat = 220
        let blockH = iconSide + 48 + outroTitle.ascent + outroTitle.descent + 18 + outroSub.ascent + outroSub.descent
        let top = (H - blockH) / 2
        let iconCenter = CGPoint(x: W / 2, y: top + iconSide / 2)

        let bloom = t < 27 ? easeIn(progress(t, 26.75, 27.0)) : exp(-(t - 27) / 0.25)
        if bloom > 0.003 {
            ctx.saveGState()
            ctx.setBlendMode(.screen)
            let g = CGGradient(
                colorsSpace: srgb,
                colors: [color(0xffe2c4, 0.55 * bloom), color(0xff9f8a, 0.16 * bloom), color(0xff9f8a, 0)] as CFArray,
                locations: [0, 0.35, 1])!
            ctx.drawRadialGradient(g, startCenter: iconCenter, startRadius: 0, endCenter: iconCenter, endRadius: 1150, options: [])
            ctx.restoreGState()
        }
        ctx.saveGState()
        ctx.setAlpha(easeOut(progress(t, 26.8, 27.02)) * fadeOut)
        let k = lerp(0.55, 1, easeOutBack(progress(t, 26.8, 27.4), 1.4))
        ctx.translateBy(x: iconCenter.x, y: iconCenter.y)
        ctx.scaleBy(x: k, y: k)
        ctx.setShadow(offset: CGSize(width: 0, height: 18), blur: 50, color: color(0x000000, 0.5))
        drawImage(ctx, a.icon, in: CGRect(x: -iconSide / 2, y: -iconSide / 2, width: iconSide, height: iconSide))
        ctx.restoreGState()

        let titleBase = top + iconSide + 48 + outroTitle.ascent
        reveal(ctx, outroTitle, x: (W - outroTitle.width) / 2, baseline: titleBase, t: t, start: 27.12, byWord: true, alpha: fadeOut)
        reveal(ctx, outroSub, x: (W - outroSub.width) / 2, baseline: titleBase + outroTitle.descent + 18 + outroSub.ascent,
               t: t, start: 27.24, byWord: false, alpha: fadeOut)
        if t > 29.3 {
            ctx.setFillColor(color(0x000000, 1 - fadeOut))
            ctx.fill(CGRect(x: 0, y: 0, width: W, height: H))
        }
    }

    /// Everything that moves with the camera; it gets motion blur.
    func render(_ ctx: CGContext, t: CGFloat) {
        drawWorld(ctx, t)
        if t >= 26.75 { outro(ctx, t) }
    }

    // MARK: Lower third (drawn once per frame, after the motion blur)

    /// The plate's size: it morphs between captions around each accent.
    func plateSize(_ t: CGFloat) -> CGSize {
        let i = min(max(accents.lastIndex { $0 <= t } ?? 0, 0), captions.count - 1)
        var s = captions[i].size
        if i + 1 < captions.count, t > accents[i + 1] - 0.2 {
            let p = easeInOut(progress(t, accents[i + 1] - 0.2, accents[i + 1] + 0.15))
            let n = captions[i + 1].size
            s = CGSize(width: lerp(s.width, n.width, p), height: lerp(s.height, n.height, p))
        }
        if i > 0, t < accents[i] + 0.15 {
            let p = easeInOut(progress(t, accents[i] - 0.2, accents[i] + 0.15))
            let o = captions[i - 1].size, n = captions[i].size
            s = CGSize(width: lerp(o.width, n.width, p), height: lerp(o.height, n.height, p))
        }
        return s
    }

    func overlay(_ ctx: CGContext, t: CGFloat) {
        let plateAlpha = 1 - easeInOut(progress(t, 26.45, 26.8))
        guard plateAlpha > 0 else { return }
        let plate = plateRect(plateSize(t))
        let shape = CGPath(roundedRect: plate, cornerWidth: plateRadius, cornerHeight: plateRadius, transform: nil)
        // Frosted glass: the frame under the plate, blurred.
        if let img = ctx.makeImage(), let crop = img.cropping(to: plate.insetBy(dx: -40, dy: -40).integral) {
            let soft = blurred(crop, radius: 16)
            ctx.saveGState()
            ctx.setAlpha(plateAlpha)
            ctx.addPath(shape)
            ctx.clip()
            drawImage(ctx, soft, in: plate.insetBy(dx: -40, dy: -40).integral)
            ctx.restoreGState()
        }
        ctx.saveGState()
        ctx.setAlpha(plateAlpha)
        ctx.setShadow(offset: CGSize(width: 0, height: 10), blur: 30, color: color(0x000000, 0.35))
        ctx.addPath(shape)
        ctx.setFillColor(color(0x120d1c, 0.55))
        ctx.fillPath()
        ctx.restoreGState()
        ctx.saveGState()
        ctx.setAlpha(plateAlpha)
        ctx.addPath(CGPath(roundedRect: plate.insetBy(dx: 0.75, dy: 0.75), cornerWidth: plateRadius, cornerHeight: plateRadius, transform: nil))
        ctx.setStrokeColor(color(0xffffff, 0.16))
        ctx.setLineWidth(1.5)
        ctx.strokePath()
        ctx.restoreGState()

        ctx.saveGState()
        ctx.addPath(shape)
        ctx.clip()
        for (i, c) in captions.enumerated() {
            let enter = i == 0 ? -1 : accents[i] - 0.04
            let leave = i == 6 ? 26.4 : accents[i + 1] - 0.22
            guard t >= enter, t < leave + 0.3 else { continue }
            let titleBase = plate.minY + capPadY + c.title.ascent
            let subBase = titleBase + c.title.descent + 10 + c.subtitle.ascent
            let lt = easeIn(progress(t, leave, leave + 0.2)), ls = easeIn(progress(t, leave + 0.05, leave + 0.25))
            let x = plate.minX + capPadX
            reveal(ctx, c.title, x: x, baseline: titleBase - 30 * lt, t: t, start: enter, byWord: true, alpha: (1 - lt) * plateAlpha)
            reveal(ctx, c.subtitle, x: x, baseline: subBase - 30 * ls, t: t, start: enter + 0.08, byWord: false,
                   alpha: (1 - ls) * plateAlpha)
        }
        ctx.restoreGState()
    }

    /// Sub-frame renders for motion blur: about one per 4 px that the camera or the cursor
    /// moves on screen while the shutter is open.
    func blurSamples(_ t: CGFloat) -> Int {
        let h = shutter / 2 / CGFloat(fps)
        let a = camera(t - h), b = camera(t + h)
        let c0 = a.map(cursorPosition(t - h)), c1 = b.map(cursorPosition(t + h))
        let d = max(cameraTravel(t), hypot(c1.x - c0.x, c1.y - c0.y))
        let n = Int(d / 4)
        return n < 2 ? 1 : min(maxSamples, n)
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
        let ctx = bitmap(base, bytesPerRow: bytesPerRow)
        promo.render(ctx, t: t)
        promo.overlay(ctx, t: t)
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
    promo.overlay(bitmap(base, bytesPerRow: bytesPerRow), t: t)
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

    let (reader, pcm) = try pcmReader(buildDir.appendingPathComponent("music-desktop.wav"))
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
case "--stills" where args.count == 3:
    // Renders single frames to PNG without encoding, for quick looks while editing.
    let promo = Promo()
    let dir = URL(fileURLWithPath: args[2])
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    for t in args[1].split(separator: ",").compactMap({ Double($0) }) {
        let ctx = bitmap(nil, bytesPerRow: Int(W) * 4)
        renderFrame(promo, t: CGFloat(t), into: ctx.data!, bytesPerRow: Int(W) * 4)
        let out = dir.appendingPathComponent(String(format: "s%05.2f.png", t))
        let dest = CGImageDestinationCreateWithURL(out as CFURL, "public.png" as CFString, 1, nil)!
        CGImageDestinationAddImage(dest, ctx.makeImage()!, nil)
        CGImageDestinationFinalize(dest)
    }
case "--motion":
    // Camera travel per shutter for every frame; lists the stretches where text would smear.
    var run: [(Int, CGFloat)] = []
    func flush() {
        if let first = run.first, let last = run.last {
            print(String(format: "%6.2f-%6.2f s  %2d frames  max %5.1f px", CGFloat(first.0) / 30, CGFloat(last.0) / 30,
                         run.count, run.map(\.1).max()!))
        }
        run = []
    }
    for f in 0..<frameTotal {
        let d = cameraTravel(CGFloat(f) / CGFloat(fps))
        if d > 12 { run.append((f, d)) } else { flush() }
    }
    flush()
case "--info" where args.count == 2:
    info(URL(fileURLWithPath: args[1]))
case "--github":
    // GitHub's free-plan limit for video attachments is 10 MB.
    let url = buildDir.appendingPathComponent("screen-replay-promo-desktop-github.mp4")
    try renderVideo(to: url, videoBitrate: 2_300_000, audioBitrate: 128_000)
    info(url)
case nil:
    let url = promoDir.appendingPathComponent("screen-replay-promo-desktop.mp4")
    try renderVideo(to: url, videoBitrate: 6_000_000, audioBitrate: 192_000)
    info(url)
default:
    print("usage: Promo-desktop [--github | --stills <t1,t2,...> <outdir> | --grab <mp4> <t1,t2,...> <outdir> | --info <mp4>]")
    exit(2)
}
