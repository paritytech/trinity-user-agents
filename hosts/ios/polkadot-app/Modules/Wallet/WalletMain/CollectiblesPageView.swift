import UIKit

/// The Collectibles page, cropped to the book's size while it rests under the book.
final class CollectiblesPageView: UIView {
    private let crop: UIView = {
        let crop = UIView()
        crop.backgroundColor = .black
        crop.layer.cornerCurve = .continuous
        return crop
    }()

    /// Crops the page to the book's height and corners, in its own coordinates, which `scale` shrinks to the book's.
    func cropToBook(bookHeight: CGFloat, scale: CGFloat) {
        mask = crop
        crop.frame = CGRect(x: 0, y: 0, width: bounds.width, height: bookHeight / scale)
        crop.layer.cornerRadius = CollectiblesBookTiming.pageCornerRadius / scale
    }

    /// Puts the crop on the page without cropping anything, so a change of size can animate it.
    func cropToFullPage() {
        mask = crop
        crop.frame = bounds
        crop.layer.cornerRadius = 0
    }

    func removeCrop() {
        mask = nil
    }
}
