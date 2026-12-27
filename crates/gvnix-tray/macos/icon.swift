// Draws the app's icon for the Finder: `icon DIR.iconset`. The page's `>_` in blue, with the
// empty edge that macOS icons have.
import AppKit

let dir = URL(fileURLWithPath: CommandLine.arguments[1])
try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)

func png(_ pixels: Int) -> Data {
    let b = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels, bitsPerSample: 8,
        samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
        bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: b)
    // the drawing is 16 to a side and takes 13/16 of the picture, from the top left
    let t = NSAffineTransform()
    t.scale(by: CGFloat(pixels) / 16)
    t.translateX(by: 1.5, yBy: 14.5)
    t.scaleX(by: 13.0 / 16, yBy: -13.0 / 16)
    t.concat()
    NSColor(deviceRed: 47 / 255, green: 111 / 255, blue: 219 / 255, alpha: 1).setFill()
    NSBezierPath(roundedRect: NSRect(x: 0, y: 0, width: 16, height: 16), xRadius: 4, yRadius: 4)
        .fill()
    let line = NSBezierPath()
    line.lineWidth = 1.6
    line.lineCapStyle = .round
    line.lineJoinStyle = .round
    line.move(to: NSPoint(x: 4, y: 5))
    line.line(to: NSPoint(x: 7, y: 8))
    line.line(to: NSPoint(x: 4, y: 11))
    line.move(to: NSPoint(x: 8.5, y: 11))
    line.line(to: NSPoint(x: 12, y: 11))
    NSColor.white.setStroke()
    line.stroke()
    NSGraphicsContext.current?.flushGraphics()
    return b.representation(using: .png, properties: [:])!
}

for size in [16, 32, 128, 256, 512] {
    try png(size).write(to: dir.appendingPathComponent("icon_\(size)x\(size).png"))
    try png(size * 2).write(to: dir.appendingPathComponent("icon_\(size)x\(size)@2x.png"))
}
