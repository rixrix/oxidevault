// Use AppKit for SVG rendering and ImageIO for the macOS icon container.
import AppKit
import ImageIO

enum IconError: Error { case invalidArguments, invalidImage, couldNotRender, couldNotWrite }

guard CommandLine.arguments.count == 3 else { throw IconError.invalidArguments }
guard let image = NSImage(contentsOfFile: CommandLine.arguments[1]) else {
  throw IconError.invalidImage
}
let output = URL(fileURLWithPath: CommandLine.arguments[2])
let sizes = [16, 32, 128, 256, 512]
guard
  let icon = CGImageDestinationCreateWithURL(
    output as CFURL, "com.apple.icns" as CFString, sizes.count * 2, nil
  )
else { throw IconError.couldNotWrite }

for size in sizes {
  for scale in [1, 2] {
    let pixels = size * scale
    guard
      let bitmap = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels, bitsPerSample: 8,
        samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
        bytesPerRow: 0, bitsPerPixel: 0
      ), let context = NSGraphicsContext(bitmapImageRep: bitmap)
    else { throw IconError.couldNotRender }

    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = context
    image.draw(in: NSRect(x: 0, y: 0, width: pixels, height: pixels))
    NSGraphicsContext.restoreGraphicsState()

    guard let frame = bitmap.cgImage else { throw IconError.couldNotRender }
    // The same pixel dimensions can represent different point sizes on Retina displays.
    let dpi = 72 * scale
    let properties = [kCGImagePropertyDPIWidth: dpi, kCGImagePropertyDPIHeight: dpi]
    CGImageDestinationAddImage(icon, frame, properties as CFDictionary)
  }
}
guard CGImageDestinationFinalize(icon) else { throw IconError.couldNotWrite }
