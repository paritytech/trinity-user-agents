import UIKit

@MainActor
protocol ModalPresenting: AnyObject {
    var presentedViewController: UIViewController? { get }
    func dismiss(animated flag: Bool, completion: (() -> Void)?)
}

extension UIViewController: ModalPresenting {}

@MainActor
extension ModalPresenting {
    func dismissPresented(
        unless isPinned: (UIViewController) -> Bool = { _ in false },
        then navigate: @escaping () -> Void
    ) {
        guard let presented = presentedViewController else {
            navigate()
            return
        }

        let presentedChain = sequence(first: presented, next: \.presentedViewController)
        guard !presentedChain.contains(where: isPinned) else {
            navigate()
            return
        }

        dismiss(animated: false, completion: navigate)
    }
}
