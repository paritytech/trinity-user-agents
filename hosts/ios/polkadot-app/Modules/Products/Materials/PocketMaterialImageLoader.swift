import Foundation
import Materials
import PolkadotUI
import TrUAPIHost

enum MaterialImageLoaderError: Error {
    case notReachable(ImageSource)
}

/// A Pocket card's image arguments: Bulletin images through the core, which checks the bytes against their CID, and
/// archive paths from the product's worker archive, or the app's own copy for a privileged card.
struct PocketMaterialImageLoader: MaterialImageLoaderProtocol {
    let runtimeProvider: TrUAPIHostRuntimeProviding
    /// Nil while the product's archive cannot be named, which leaves every archive path unreachable.
    let images: ProductImageResolver?
    let privileged: Bool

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

private extension PocketMaterialImageLoader {
    func archived(_ path: String) async throws -> Data {
        if privileged, let shipped = AssetPinnedPocketCards.image(at: path) {
            return try Data(contentsOf: shipped)
        }
        guard let file = await images?.resolve(.archive(path: path)) else {
            throw MaterialImageLoaderError.notReachable(.archive(path))
        }
        return try Data(contentsOf: file)
    }
}
