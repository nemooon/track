// Renders an SVG to a PNG of the given size, keeping transparency (NSImage reads SVG).
// Used by scripts/build-icon.sh and scripts/build-dmg-background.sh: svg2png in.svg out.png width [height]
// (a square without the height).
import AppKit
let a = CommandLine.arguments
guard let src = NSImage(contentsOfFile: a[1]) else { print("cannot read"); exit(1) }
let w = Int(a[3])!, h = a.count > 4 ? Int(a[4])! : w
let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: w, pixelsHigh: h, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
rep.size = NSSize(width: w, height: h)
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
NSGraphicsContext.current?.imageInterpolation = .high
src.draw(in: NSRect(x: 0, y: 0, width: w, height: h))
NSGraphicsContext.restoreGraphicsState()
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: a[2]))
