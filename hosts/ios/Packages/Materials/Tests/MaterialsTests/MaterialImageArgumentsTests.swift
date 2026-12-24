import Foundation
import GPURendering
import Metal
import Testing
import TrUAPIHost
import UIKit

@testable import Materials

/// An image argument reaches its Material only as bytes that loaded and passed the core's image check. One that did
/// not names its layer and the reason the core is told, so the node goes Plain for the right cause.
@Suite("Material image arguments", .timeLimit(.minutes(2)))
struct MaterialImageArgumentsTests {
    private static let mask = ImageSource.archive("mask.png")

    @Test func anImageThatDoesNotLoadIsNotFound() async {
        let layers = [layer(args: [.float(0)]), layer(args: [.samplerFloat(.source(Self.mask))])]

        await #expect(throws: MaterialImageFailure(layer: 1, reason: .notFound)) {
            try await Self.images(of: layers, loader: StubMaterialImageLoader(images: [:]))
        }
    }

    @Test func bytesThatAreNotAnImageFailTheCoresCheck() async {
        let loader = StubMaterialImageLoader(images: [Self.mask: Data("not an image".utf8)])

        await #expect(throws: MaterialImageFailure(layer: 0, reason: .invalidStack)) {
            try await Self.images(of: [layer(args: [.samplerVec2(.source(Self.mask))])], loader: loader)
        }
    }

    @Test func eachImageArgumentKeepsTheChannelsItsParameterReads() async throws {
        let png = try #require(Self.png(width: 3, height: 2))
        let loader = StubMaterialImageLoader(images: [Self.mask: png])
        let layers = [layer(args: [.samplerFloat(.noise), .samplerVec3(.source(Self.mask))])]

        let images = try await Self.images(of: layers, loader: loader)

        let shapes = images.mapValues { layerImages in
            layerImages.mapValues { [Int($0.pixelFormat.rawValue), $0.width, $0.height] }
        }
        #expect(shapes == [0: [1: [Int(MTLPixelFormat.rgba32Float.rawValue), 3, 2]]])
    }

    @Test func aSourceNamedByTwoLayersIsLoadedOnce() async throws {
        let png = try #require(Self.png(width: 3, height: 2))
        let loader = StubMaterialImageLoader(images: [Self.mask: png])
        let layers = [
            layer(args: [.samplerFloat(.source(Self.mask))]),
            layer(args: [.samplerFloat(.source(Self.mask))])
        ]

        _ = try await Self.images(of: layers, loader: loader)

        #expect(loader.requests.withLock { $0 } == [Self.mask])
    }

    private static func images(
        of layers: [ReadyLayer],
        loader: StubMaterialImageLoader
    ) async throws -> MaterialImages {
        try await MaterialTextureLoader(
            imageLoader: loader,
            cache: MaterialTextureCache(),
            context: #require(GPUContext.shared)
        ).images(for: layers)
    }

    private static func png(width: Int, height: Int) -> Data? {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        return UIGraphicsImageRenderer(size: CGSize(width: width, height: height), format: format).pngData { context in
            UIColor.white.setFill()
            context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        }
    }
}

private func layer(args: [Parameter]) -> ReadyLayer {
    ReadyLayer(
        material: Data(repeating: 0, count: 32),
        shader: MaterialShader(
            vertex: "",
            fragment: "",
            uniforms: [],
            vertexBlockSize: 0,
            fragmentBlockSize: 0,
            textures: [],
            readsTime: false,
            readsMotion: false
        ),
        args: args
    )
}
