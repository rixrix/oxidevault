// Rasterize the supplied square SVG before sips generates the macOS icon set.
import AppKit

enum IconError: Error { case invalidArguments, invalidImage, couldNotRender }
let args = CommandLine.arguments
guard args.count == 3 else { throw IconError.invalidArguments }
guard let image = NSImage(contentsOfFile: args[1]) else { throw IconError.invalidImage }
guard let bitmap = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: 1024, pixelsHigh: 1024, bitsPerSample: 8,
    samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
    bytesPerRow: 0, bitsPerPixel: 0
), let context = NSGraphicsContext(bitmapImageRep: bitmap) else { throw IconError.couldNotRender }

NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = context
image.draw(in: NSRect(x: 0, y: 0, width: 1024, height: 1024))
NSGraphicsContext.restoreGraphicsState()
guard let png = bitmap.representation(using: .png, properties: [:]) else { throw IconError.couldNotRender }
try png.write(to: URL(fileURLWithPath: args[2]))
