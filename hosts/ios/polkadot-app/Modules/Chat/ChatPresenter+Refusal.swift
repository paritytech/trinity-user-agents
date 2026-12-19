import PolkadotUI
import UIKit

extension ChatPresenter {
    /// Tells the user that the product of the room refused something they did.
    @MainActor
    func didReceiveRefusal(_ notice: String) {
        view?.controller.showToast(message: notice, type: .error, duration: 4)
    }
}
