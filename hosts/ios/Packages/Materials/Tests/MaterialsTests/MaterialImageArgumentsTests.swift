import Foundation
import os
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
            try await layers.materialImages(loader: StubMaterialImageLoader(images: [:]))
        }
    }

    @Test func bytesThatAreNotAnImageFailTheCoresCheck() async {
        let loader = StubMaterialImageLoader(images: [Self.mask: Data("not an image".utf8)])

        await #expect(throws: MaterialImageFailure(layer: 0, reason: .invalidStack)) {
            try await [layer(args: [.samplerVec2(.source(Self.mask))])].materialImages(loader: loader)
        }
    }

    @Test func eachImageArgumentKeepsTheChannelsItsParameterReads() async throws {
        let png = try #require(Self.png(width: 3, height: 2))
        let loader = StubMaterialImageLoader(images: [Self.mask: png])
        let layers = [layer(args: [.samplerFloat(.noise), .samplerVec3(.source(Self.mask))])]

        let images = try await layers.materialImages(loader: loader)

        let shapes = images.mapValues { layerImages in
            layerImages.mapValues { [$0.channels, $0.image.width, $0.image.height] }
        }
        #expect(shapes == [0: [1: [3, 3, 2]]])
    }

    @Test func aSourceNamedByTwoLayersIsLoadedOnce() async throws {
        let png = try #require(Self.png(width: 3, height: 2))
        let loader = StubMaterialImageLoader(images: [Self.mask: png])
        let layers = [
            layer(args: [.samplerFloat(.source(Self.mask))]),
            layer(args: [.samplerFloat(.source(Self.mask))])
        ]

        _ = try await layers.materialImages(loader: loader)

        #expect(loader.requests.withLock { $0 } == [Self.mask])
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

private struct StubMaterialImageLoader: MaterialImageLoaderProtocol {
    struct Missing: Error {}

    let images: [ImageSource: Data]
    let requests = OSAllocatedUnfairLock(initialState: [ImageSource]())

    func bytes(for source: ImageSource) async throws -> Data {
        requests.withLock { $0.append(source) }
        guard let bytes = images[source] else { throw Missing() }
        return bytes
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
