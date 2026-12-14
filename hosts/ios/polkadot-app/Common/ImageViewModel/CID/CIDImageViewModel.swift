import PolkadotUI
import enum TrUAPIHost.ImageReference
import UIKit

/// An image the core loads from Bulletin, named by its reference.
@MainActor
final class CIDImageViewModel: ImageViewModelProtocol {
    private let reference: ImageReference
    private let imageLoader: CIDImageLoader

    nonisolated init(reference: ImageReference, imageLoader: CIDImageLoader) {
        self.reference = reference
        self.imageLoader = imageLoader
    }

    func loadImage(
        on imageView: UIImageView,
        settings: ImageViewModelSettings,
        animated: Bool,
        completion: ((Bool) -> Void)?
    ) {
        imageLoader.load(reference, on: imageView, settings: settings, animated: animated, completion: completion)
    }

    func cancel(on imageView: UIImageView) {
        imageLoader.cancel(on: imageView)
    }
}
