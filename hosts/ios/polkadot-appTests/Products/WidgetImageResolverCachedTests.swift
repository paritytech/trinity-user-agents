import Foundation
import ImageIO
import Kingfisher
import PolkadotUI
import SVGKit
import Testing
import UIKit
import UniformTypeIdentifiers
@testable import polkadot_app

/// A card image that cannot be shown draws a placeholder rather than an
/// error, so the log is the only place a broken source shows up.
struct WidgetImageResolverCachedTests {
    @Test
    func loadsThePictureAtTheLocatedAddress() async throws {
        let file = try writeTestPicture(size: CGSize(width: 3, height: 2))
        defer { try? FileManager.default.removeItem(at: file) }
        let images = WidgetImageResolver.cached(logger: MockLogger()) { _ in file }

        let image = await images(.archive(path: "art/prize.png"))

        #expect(image?.size == CGSize(width: 3, height: 2))
    }

    /// A face can show one picture several times, and a load that never
    /// returns leaves its cell on a spinner. The loads start together and the
    /// server holds its answer, so all of them register for one download.
    @Test(.timeLimit(.minutes(1)))
    func overlappingLoadsOfOneAddressAllReturn() async {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [LatePictureServer.self]
        let downloader = ImageDownloader(name: "overlapping-loads")
        downloader.sessionConfiguration = configuration
        let cache = ImageCache(name: "overlapping-loads")
        let address = URL(string: "https://pictures.test/stamp.png")
        let images = WidgetImageResolver.cached(
            logger: MockLogger(),
            options: { _ in [.downloader(downloader), .targetCache(cache), .forceRefresh, .cacheMemoryOnly] },
            locate: { _ in address }
        )

        let loaded = await withTaskGroup(of: UIImage?.self) { group in
            for _ in 0 ..< 20 {
                group.addTask { await images(.archive(path: "stamp.png")) }
            }
            return await group.reduce(into: []) { $0.append($1) }
        }

        #expect(loaded.allSatisfy { $0 != nil })
    }

    /// Read back from the disk cache too, where the picture outlives the
    /// memory cache.
    @Test
    func loadsAnSVGAtTheSizeItDeclares() async throws {
        let file = URL.temporaryDirectory.appending(path: "test-picture-\(UUID().uuidString).svg")
        let svg = ##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10" viewBox="0 0 20 10">"## +
            ##"<rect width="20" height="10" fill="#2a6"/><circle cx="10" cy="5" r="4" fill="#d22"/></svg>"##
        try Data(svg.utf8).write(to: file)
        defer { try? FileManager.default.removeItem(at: file) }
        // SVGKit's first parse in a debug build asserts on a device its PPI table
        // does not list, such as the simulator. Release builds skip the assert.
        _ = SVGKImage(data: Data(svg.utf8))
        let cache = ImageCache(name: "svg-\(UUID().uuidString)")
        defer { cache.clearDiskCache() }
        let images = WidgetImageResolver.cached(
            logger: MockLogger(),
            options: { _ in [.targetCache(cache), .waitForCache] },
            locate: { _ in file }
        )

        let drawn = await images(.archive(path: "art/logo.svg"))
        cache.clearMemoryCache()
        let readBack = await images(.archive(path: "art/logo.svg"))

        #expect(drawn?.size == CGSize(width: 20, height: 10))
        #expect(readBack?.size == CGSize(width: 20, height: 10))
    }

    /// A chat message plays every frame, so a disk cache read back must keep
    /// them, not only the first one.
    @Test
    func loadsEveryFrameOfAnAnimatedGIF() async throws {
        let file = URL.temporaryDirectory.appending(path: "test-picture-\(UUID().uuidString).gif")
        defer { try? FileManager.default.removeItem(at: file) }
        try writeTestGIF(to: file, colors: [.red, .green, .blue], frameDelay: 0.1)
        let cache = ImageCache(name: "gif-\(UUID().uuidString)")
        defer { cache.clearDiskCache() }
        let images = WidgetImageResolver.cached(
            logger: MockLogger(),
            options: { _ in [.targetCache(cache), .waitForCache] },
            locate: { _ in file }
        )

        let drawn = try #require(await images(.archive(path: "art/spinner.gif")))
        cache.clearMemoryCache()
        let readBack = try #require(await images(.archive(path: "art/spinner.gif")))

        #expect(drawn.images?.count == 3)
        #expect(abs(drawn.duration - 0.3) < 0.01)
        #expect(readBack.images?.count == 3)
    }

    /// Bytes no decoder reads are a failure, not an empty picture, and are not
    /// kept: the next draw of the same address reads it again.
    @Test
    func logsBytesThatAreNotAPictureAndTriesThemAgain() async throws {
        let file = URL.temporaryDirectory.appending(path: "test-picture-\(UUID().uuidString).png")
        try Data("not a picture".utf8).write(to: file)
        defer { try? FileManager.default.removeItem(at: file) }
        let logger = MockLogger()
        let images = WidgetImageResolver.cached(logger: logger) { _ in file }

        let broken = await images(.archive(path: "art/broken.png"))
        try await logger.waitForError(containing: "failed to load")
        try Data(contentsOf: writeTestPicture(size: CGSize(width: 3, height: 2))).write(to: file)
        let fixed = await images(.archive(path: "art/broken.png"))

        #expect(broken == nil)
        #expect(fixed?.size == CGSize(width: 3, height: 2))
    }

    @Test
    func logsASourceWithNoAddress() async throws {
        let logger = MockLogger()
        let images = WidgetImageResolver.cached(logger: logger) { _ in nil }

        let image = await images(.archive(path: "art/missing.png"))

        #expect(image == nil)
        try await logger.waitForError(containing: "has no address")
    }

    @Test
    func logsAnAddressThatDoesNotLoad() async throws {
        let logger = MockLogger()
        let missing = URL.temporaryDirectory.appending(path: "absent-\(UUID().uuidString).png")
        let images = WidgetImageResolver.cached(logger: logger) { _ in missing }

        let image = await images(.bulletin(cid: "bafymissing"))

        #expect(image == nil)
        try await logger.waitForError(containing: "failed to load")
    }
}

func writeTestPicture(size: CGSize) throws -> URL {
    let file = URL.temporaryDirectory.appending(path: "test-picture-\(UUID().uuidString).png")
    try testPicturePNG(size: size).write(to: file)
    return file
}

func testPicturePNG(size: CGSize) -> Data {
    let format = UIGraphicsImageRendererFormat()
    format.scale = 1
    return UIGraphicsImageRenderer(size: size, format: format).pngData { context in
        UIColor.red.setFill()
        context.fill(CGRect(origin: .zero, size: size))
    }
}

private func writeTestGIF(to file: URL, colors: [UIColor], frameDelay: Double) throws {
    let destination = try #require(
        CGImageDestinationCreateWithURL(file as CFURL, UTType.gif.identifier as CFString, colors.count, nil)
    )
    let frameProperties = [
        kCGImagePropertyGIFDictionary as String: [kCGImagePropertyGIFDelayTime as String: frameDelay]
    ] as CFDictionary
    let format = UIGraphicsImageRendererFormat()
    format.scale = 1
    let size = CGSize(width: 3, height: 2)
    for color in colors {
        let frame = UIGraphicsImageRenderer(size: size, format: format).image { context in
            color.setFill()
            context.fill(CGRect(origin: .zero, size: size))
        }
        let cgImage = try #require(frame.cgImage)
        CGImageDestinationAddImage(destination, cgImage, frameProperties)
    }
    try #require(CGImageDestinationFinalize(destination))
}

/// Answers every request with a small picture after a pause, so loads that
/// start together are all still waiting when it answers.
private final class LatePictureServer: URLProtocol {
    private static let picture = testPicturePNG(size: CGSize(width: 3, height: 2))

    private var answer: DispatchWorkItem?

    override class func canInit(with _: URLRequest) -> Bool { true }

    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

    override func startLoading() {
        let answer = DispatchWorkItem { [self] in respond() }
        self.answer = answer
        DispatchQueue.global().asyncAfter(deadline: .now() + .milliseconds(200), execute: answer)
    }

    override func stopLoading() {
        answer?.cancel()
    }

    private func respond() {
        guard let url = request.url,
              let response = HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: nil)
        else {
            client?.urlProtocol(self, didFailWithError: URLError(.badURL))
            return
        }
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: Self.picture)
        client?.urlProtocolDidFinishLoading(self)
    }
}
