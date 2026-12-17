// Draws a vector icon (SVG) as the ten PNGs of a macOS iconset. Run on the Mac by mac/apps/icon.sh, with the system's
// own frameworks only:
//   swift mac/apps/icons/render.swift NAME.svg DIR.iconset
// DIR is an existing directory; it gets icon_16x16.png to icon_512x512@2x.png, each at its exact pixel size, on a
// transparent ground. Where the SVG cannot be read or a PNG cannot be written it says why on stderr and exits 1.
import AppKit
import Foundation

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data("render.swift: \(message)\n".utf8))
    exit(1)
}

let args = CommandLine.arguments
guard args.count == 3 else { fail("usage: swift render.swift NAME.svg DIR.iconset") }
guard let image = NSImage(contentsOf: URL(fileURLWithPath: args[1])), image.size.width > 0, image.size.height > 0 else {
    fail("cannot read \(args[1]) as an image")
}

// The names and pixel sizes that iconutil reads from an iconset.
let sizes: [(String, Int)] = [
    ("16x16", 16), ("16x16@2x", 32), ("32x32", 32), ("32x32@2x", 64), ("128x128", 128),
    ("128x128@2x", 256), ("256x256", 256), ("256x256@2x", 512), ("512x512", 512), ("512x512@2x", 1024),
]

for (name, px) in sizes {
    guard let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: px, pixelsHigh: px, bitsPerSample: 8, samplesPerPixel: 4,
        hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)
    else { fail("cannot make a \(px) pixel bitmap") }
    // One point is one pixel, so that the image is drawn at exactly px by px.
    rep.size = NSSize(width: px, height: px)
    guard let context = NSGraphicsContext(bitmapImageRep: rep) else { fail("cannot draw into a \(px) pixel bitmap") }
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = context
    context.imageInterpolation = .high
    let box = NSRect(x: 0, y: 0, width: px, height: px)
    NSColor.clear.set()
    box.fill(using: .copy)
    image.draw(in: box, from: .zero, operation: .sourceOver, fraction: 1)
    NSGraphicsContext.restoreGraphicsState()
    guard let png = rep.representation(using: .png, properties: [:]) else { fail("cannot make the PNG of \(name)") }
    do { try png.write(to: URL(fileURLWithPath: args[2]).appendingPathComponent("icon_\(name).png")) } catch {
        fail("cannot write icon_\(name).png into \(args[2]): \(error)")
    }
}
