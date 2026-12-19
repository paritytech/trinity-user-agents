import Foundation
import Materials
import PolkadotUI
import TrUAPIHost

enum MaterialImageLoaderError: Error {
    case notReachable(ImageSource)
}

/// A product-rendered body's image arguments: Bulletin images through the core, which checks the bytes against their
/// CID, and archive paths from the product's worker archive, or the app's own copy where the caller gives one.
struct ProductMaterialImageLoader: MaterialImageLoaderProtocol {
    let runtimeProvider: TrUAPIHostRuntimeProviding
    /// Nil while the product's archive cannot be named, which leaves every archive path unreachable.
    let images: ProductImageResolver?
    /// The app's own copy of an archive path, checked before the product's archive.
    /// Nil reads every archive path from the product.
    let bundledImage: (@Sendable (String) -> URL?)?

    func bytes(for source: ImageSource) async throws -> Data {
        switch source {
        case let .bulletin(cid):
            try await runtimeProvider.sharedRuntime()
                .loadImage(reference: .bulletin(cid: cid, declaredFormat: nil))
                .bytes
        case let .archive(path):
            try await archived(path)
        case let .inline(bytes):
            bytes
        }
    }
}

private extension ProductMaterialImageLoader {
    func archived(_ path: String) async throws -> Data {
        if let shipped = bundledImage?(path) {
            return try Data(contentsOf: shipped)
        }
        guard let file = await images?.resolve(.archive(path: path)) else {
            throw MaterialImageLoaderError.notReachable(.archive(path))
        }
        return try Data(contentsOf: file)
    }
}
