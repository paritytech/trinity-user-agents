import ImageIO
import SwiftUI
import UniformTypeIdentifiers
import XCTest
@testable import CottonCandyAvatar

/// Writes PNGs of the SwiftUI drawing so they can be compared with the reference SVG.
/// Runs only when CC_RENDER_DIR names a folder: CC_RENDER_DIR=/path swift test --filter RenderTests
final class RenderTests: XCTestCase {
    @MainActor
    func testWritePNGs() throws {
        guard let dir = ProcessInfo.processInfo.environment["CC_RENDER_DIR"]
        else { throw XCTSkip("CC_RENDER_DIR not set") }
        let names = [
            "Alice",
            "Bob",
            "Charlie",
            "Dave",
            "Eve",
            "Ferdie",
            "Anna",
            "Amir",
            "Chen",
            "Diego",
            "Elena",
            "Fatima"
        ]
        for name in names {
            let spec = CottonCandySpec(seed: CottonCandySpec.seed(text: name))
            try write(CottonCandyBackground(spec: spec).frame(width: 256, height: 256), to: "\(dir)/\(name)-disc.png")
            let avatar = CottonCandyAvatar(
                spec: spec,
                letter: String(name.prefix(1)),
                size: 256,
                font: .system(size: 120, weight: .light)
            )
            try write(avatar, to: "\(dir)/\(name)-letter.png")
        }
    }

    @MainActor
    private func write(_ view: some View, to path: String) throws {
        let renderer = ImageRenderer(content: view)
        renderer.scale = 1
        let image = try XCTUnwrap(renderer.cgImage)
        let dest = try XCTUnwrap(CGImageDestinationCreateWithURL(
            URL(fileURLWithPath: path) as CFURL,
            UTType.png.identifier as CFString,
            1,
            nil
        ))
        CGImageDestinationAddImage(dest, image, nil)
        XCTAssertTrue(CGImageDestinationFinalize(dest))
    }
}
