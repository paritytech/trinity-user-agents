import Foundation
import ImageIO
import Kingfisher
import PolkadotUI
import UIKit
import UniformTypeIdentifiers

extension WidgetImageResolver {
    /// Fetches the picture at the address `locate` gives a source, through
    /// Kingfisher's cache, and logs a source that cannot be located or loaded.
    static func cached(
        logger: any LoggerProtocol & Sendable = Logger.shared,
        options: @escaping @Sendable (CustomMessageWidgetNode.ImageSource) -> KingfisherOptionsInfo = { _ in [] },
        locate: @escaping @Sendable (CustomMessageWidgetNode.ImageSource) async -> URL?
    ) -> WidgetImageResolver {
        WidgetImageResolver { source in
            guard let url = await locate(source) else {
                logger.error("Widget image \(source) has no address")
                return nil
            }
            do {
                let processor = WidgetImageProcessor()
                let image = try await KingfisherManager.shared.retrieveImage(
                    with: url,
                    options: [.processor(processor), .cacheSerializer(WidgetImageSerializer())] + options(source)
                ).image
                // The SVG serializer answers bytes it cannot read with an empty
                // image, which is not kept, so a later draw tries again.
                guard image.size != .zero else {
                    try? await KingfisherManager.shared.cache.removeImage(
                        forKey: url.cacheKey,
                        processorIdentifier: processor.identifier
                    )
                    logger.error("Widget image \(source) failed to load from \(url): not a picture")
                    return nil
                }
                return image
            } catch {
                guard !Task.isCancelled else { return nil }
                logger.error("Widget image \(source) failed to load from \(url): \(error)")
                return nil
            }
        }
    }
}

/// Keeps a picture's own bytes on disk, so an SVG read back is drawn again at
/// its declared size rather than as a bitmap of the screen's scale.
struct WidgetImageSerializer: CacheSerializer {
    let originalDataUsed = true

    func data(with image: KFCrossPlatformImage, original: Data?) -> Data? {
        original ?? RemoteImageSerializer.shared.data(with: image, original: nil)
    }

    func image(with data: Data, options: KingfisherParsedOptionsInfo) -> KFCrossPlatformImage? {
        widgetImage(from: data, options: options)
    }
}

final class WidgetImageProcessor: ImageProcessor {
    let identifier = "io.papp.kf.widget.processor"

    func process(item: ImageProcessItem, options: KingfisherParsedOptionsInfo) -> KFCrossPlatformImage? {
        switch item {
        case let .image(image):
            image
        case let .data(data):
            widgetImage(from: data, options: options)
        }
    }
}

/// Keeps every frame of an animated GIF or WebP, spread evenly over the total
/// of the frame delays. Other pictures decode as `RemoteImageSerializer` reads them.
private func widgetImage(from data: Data, options: KingfisherParsedOptionsInfo) -> UIImage? {
    guard let source = CGImageSourceCreateWithData(data as CFData, nil),
          let type = CGImageSourceGetType(source) as String?,
          [UTType.gif.identifier, UTType.webP.identifier].contains(type),
          CGImageSourceGetCount(source) > 1
    else {
        return RemoteImageSerializer.shared.image(with: data, options: options)
    }
    var frames: [UIImage] = []
    var duration: TimeInterval = 0
    for index in 0 ..< CGImageSourceGetCount(source) {
        guard let frame = CGImageSourceCreateImageAtIndex(source, index, nil) else { continue }
        let properties = CGImageSourceCopyPropertiesAtIndex(source, index, nil) as? [String: Any]
        let delays = properties?[kCGImagePropertyGIFDictionary as String]
            ?? properties?[kCGImagePropertyWebPDictionary as String]
        duration += GIFAnimatedImage.getFrameDuration(from: delays as? [String: Any])
        frames.append(UIImage(cgImage: frame, scale: options.scaleFactor, orientation: .up))
    }
    return UIImage.animatedImage(with: frames, duration: duration)
}
