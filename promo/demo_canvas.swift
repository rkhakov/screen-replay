// Demo content for the promo shots: a generated landscape, so no real or
// personal screen content appears in the video.
//
//   swiftc -O promo/demo_canvas.swift -o promo/build/DemoCanvas
//   promo/build/DemoCanvas --png out.png      # render 3024×1964 and exit
//   promo/build/DemoCanvas --show             # cover the main screen with it
import AppKit

func render(width: Int, height: Int) -> CGImage {
    let w = CGFloat(width), h = CGFloat(height)
    let ctx = CGContext(
        data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    let space = CGColorSpace(name: CGColorSpace.sRGB)!
    func color(_ hex: UInt32, _ a: CGFloat = 1) -> CGColor {
        CGColor(
            red: CGFloat((hex >> 16) & 0xff) / 255, green: CGFloat((hex >> 8) & 0xff) / 255,
            blue: CGFloat(hex & 0xff) / 255, alpha: a)
    }

    // Sky: CG's origin is bottom-left, so the top of the image is y = h.
    let sky = CGGradient(
        colorsSpace: space,
        colors: [color(0x1b1446), color(0x5b2a86), color(0xd9576b), color(0xffb26b)] as CFArray,
        locations: [0, 0.45, 0.78, 1])!
    ctx.drawLinearGradient(sky, start: CGPoint(x: 0, y: h), end: CGPoint(x: 0, y: h * 0.3), options: [.drawsAfterEndLocation])

    // Stars with a fixed seed, so every run draws the same picture.
    var seed: UInt64 = 0x5eed
    func rnd() -> CGFloat {
        seed = seed &* 6364136223846793005 &+ 1442695040888963407
        return CGFloat(seed >> 33) / CGFloat(1 << 31)
    }
    for _ in 0..<260 {
        let x = rnd() * w, y = h * (0.62 + rnd() * 0.38), r = 1 + rnd() * 2.6
        ctx.setFillColor(color(0xffffff, 0.35 + rnd() * 0.6))
        ctx.fillEllipse(in: CGRect(x: x, y: y, width: r, height: r))
    }

    // Sun with a soft glow.
    let sun = CGPoint(x: w * 0.68, y: h * 0.46)
    let glow = CGGradient(
        colorsSpace: space, colors: [color(0xffe2a0, 0.9), color(0xff9e6b, 0)] as CFArray,
        locations: [0, 1])!
    ctx.drawRadialGradient(glow, startCenter: sun, startRadius: 0, endCenter: sun, endRadius: h * 0.32, options: [])
    ctx.setFillColor(color(0xfff1c9))
    ctx.fillEllipse(in: CGRect(x: sun.x - h * 0.09, y: sun.y - h * 0.09, width: h * 0.18, height: h * 0.18))

    // Mountain ridges, back to front.
    let ridges: [(UInt32, CGFloat, CGFloat, CGFloat)] = [
        (0x6b3a8c, 0.42, 0.10, 1.3), (0x47286e, 0.34, 0.08, 2.1),
        (0x2c1b52, 0.25, 0.07, 3.4), (0x170f33, 0.14, 0.05, 5.0),
    ]
    for (hex, base, amp, freq) in ridges {
        let path = CGMutablePath()
        path.move(to: CGPoint(x: 0, y: 0))
        var x: CGFloat = 0
        while x <= w {
            let t = x / w
            let y = h * (base + amp * (0.55 * sin(t * .pi * freq + base * 9)
                + 0.3 * sin(t * .pi * freq * 2.7 + 1.3) + 0.15 * sin(t * .pi * freq * 6.1)))
            path.addLine(to: CGPoint(x: x, y: y))
            x += 6
        }
        path.addLine(to: CGPoint(x: w, y: 0))
        path.closeSubpath()
        ctx.addPath(path)
        ctx.setFillColor(color(hex))
        ctx.fillPath()
    }
    return ctx.makeImage()!
}

final class Delegate: NSObject, NSApplicationDelegate {
    func applicationDidFinishLaunching(_ note: Notification) {
        let screen = NSScreen.main!
        let px = screen.frame.size.applying(CGAffineTransform(scaleX: screen.backingScaleFactor, y: screen.backingScaleFactor))
        let image = NSImage(cgImage: render(width: Int(px.width), height: Int(px.height)), size: screen.frame.size)
        let window = NSWindow(contentRect: screen.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.title = "Sunset — demo canvas"
        let view = NSImageView(frame: screen.frame)
        view.image = image
        view.imageScaling = .scaleAxesIndependently
        window.contentView = view
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }
}

let args = CommandLine.arguments
if let i = args.firstIndex(of: "--png"), i + 1 < args.count {
    let rep = NSBitmapImageRep(cgImage: render(width: 3024, height: 1964))
    try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: args[i + 1]))
} else if args.contains("--show") {
    let app = NSApplication.shared
    let delegate = Delegate()
    app.delegate = delegate
    app.setActivationPolicy(.regular)
    app.run()
} else {
    print("usage: DemoCanvas --png <out.png> | --show")
    exit(2)
}
