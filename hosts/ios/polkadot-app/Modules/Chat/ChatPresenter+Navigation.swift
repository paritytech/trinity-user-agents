import Foundation

@MainActor
extension ChatPresenter {
    func goBack() {
        wireframe.goBack(from: view)
    }
}
