// Run on macOS: swift scripts/generate-logo-icons.swift
// Uses the approved paths directly; never substitutes a font or redraws the mark.
import AppKit

let fm = FileManager.default
let root = URL(fileURLWithPath: fm.currentDirectoryPath)
let work = root.appendingPathComponent(".local-logs/logo-icons")
let icons = root.appendingPathComponent("src-tauri/icons")
try fm.createDirectory(at: work, withIntermediateDirectories: true)
let canonical = try String(contentsOf: root.appendingPathComponent("docs/assets/wise-logo.svg"), encoding: .utf8)
let matches = try NSRegularExpression(pattern: "<path\\b[^>]*/>")
    .matches(in: canonical, range: NSRange(canonical.startIndex..., in: canonical))
precondition(matches.count == 4, "Expected the approved canonical paths")
let paths = matches.prefix(2).map { String(canonical[Range($0.range, in: canonical)!]) }
    .joined().replacingOccurrences(of: "#005B58", with: "#FFFFFF")
// Original mark bounds: 134 x 96. Uniform scaling, 16% horizontal safe margin.
let scale = 1024.0 * 0.68 / 134.0
let mark = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1024\" height=\"1024\" viewBox=\"0 0 1024 1024\"><rect width=\"1024\" height=\"1024\" rx=\"224\" fill=\"#005B58\"/><g transform=\"translate(163.84 \((1024.0 - 96.0 * scale) / 2)) scale(\(scale))\">\(paths)</g></svg>"
let source = work.appendingPathComponent("mark.svg")
try mark.write(to: source, atomically: true, encoding: .utf8)

func raster(_ image: NSImage, width: Int, height: Int, to url: URL) throws {
    let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: width, pixelsHigh: height,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
    NSGraphicsContext.current!.imageInterpolation = .high
    image.draw(in: NSRect(x: 0, y: 0, width: width, height: height))
    NSGraphicsContext.restoreGraphicsState()
    try bitmap.representation(using: .png, properties: [:])!.write(to: url)
}

func run(_ executable: String, _ arguments: [String]) throws {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: executable)
    process.arguments = arguments
    try process.run()
    process.waitUntilExit()
    precondition(process.terminationStatus == 0, "Native image tool failed")
}

try raster(NSImage(contentsOf: source)!, width: 1024, height: 1024, to: icons.appendingPathComponent("icon.png"))
let iconset = work.appendingPathComponent("WISE.iconset")
try fm.createDirectory(at: iconset, withIntermediateDirectories: true)
for size in [16, 32, 128, 256, 512] {
    for factor in [1, 2] {
        let name = "icon_\(size)x\(size)\(factor == 2 ? "@2x" : "").png"
        try run("/usr/bin/sips", ["-z", "\(size * factor)", "\(size * factor)",
            icons.appendingPathComponent("icon.png").path, "--out", iconset.appendingPathComponent(name).path])
    }
}
try run("/usr/bin/iconutil", ["-c", "icns", iconset.path, "-o", icons.appendingPathComponent("icon.icns").path])

// ICO directory plus PNG-compressed entries, supported by current Windows.
func little(_ value: UInt32, bytes: Int) -> Data {
    Data((0..<bytes).map { UInt8(truncatingIfNeeded: value >> ($0 * 8)) })
}
let sizes = [16, 24, 32, 40, 48, 64, 128, 256]
var directory = Data([0, 0, 1, 0]) + little(UInt32(sizes.count), bytes: 2)
var payload = Data()
var offset = 6 + sizes.count * 16
for size in sizes {
    let pngURL = work.appendingPathComponent("icon-\(size).png")
    try run("/usr/bin/sips", ["-z", "\(size)", "\(size)", icons.appendingPathComponent("icon.png").path, "--out", pngURL.path])
    let png = try Data(contentsOf: pngURL)
    directory += Data([UInt8(truncatingIfNeeded: size), UInt8(truncatingIfNeeded: size), 0, 0])
    directory += little(1, bytes: 2) + little(32, bytes: 2)
    directory += little(UInt32(png.count), bytes: 4) + little(UInt32(offset), bytes: 4)
    payload += png
    offset += png.count
}
try (directory + payload).write(to: icons.appendingPathComponent("icon.ico"))

// Ignored contact sheet: native-size horizontal logos and app icons.
let sheet = NSImage(size: NSSize(width: 720, height: 560))
sheet.lockFocus()
NSColor.white.setFill()
NSRect(x: 0, y: 0, width: 720, height: 560).fill()
let teal = NSColor(srgbRed: 0, green: 91.0/255, blue: 88.0/255, alpha: 1)
teal.setFill()
NSRect(x: 360, y: 150, width: 360, height: 410).fill()
let normal = NSImage(contentsOf: root.appendingPathComponent("ui/wise.svg"))!
let inverse = NSImage(contentsOf: root.appendingPathComponent("ui/wise-inverse.svg"))!
var top = 540.0
for width in [246, 148, 96, 64] {
    let height = Double(width) * 102 / 246
    for (x, image, color) in [(24.0, normal, NSColor.black), (384.0, inverse, NSColor.white)] {
        ("\(width) px" as NSString).draw(at: NSPoint(x: x, y: top - 16),
            withAttributes: [.font: NSFont.systemFont(ofSize: 12), .foregroundColor: color])
        image.draw(in: NSRect(x: x, y: top - 24 - height, width: Double(width), height: height))
    }
    top -= height + 40
}
var x = 24.0
for size in [64, 40, 32, 16] {
    ("\(size) px" as NSString).draw(at: NSPoint(x: x, y: 110), withAttributes: [.font: NSFont.systemFont(ofSize: 12)])
    NSImage(contentsOf: work.appendingPathComponent("icon-\(size).png"))!
        .draw(in: NSRect(x: x, y: 30, width: Double(size), height: Double(size)))
    x += 110
}
sheet.unlockFocus()
try raster(sheet, width: 720, height: 560, to: work.appendingPathComponent("contact-sheet.png"))
print("Generated PNG, ICNS, ICO and local contact sheet from canonical paths.")
