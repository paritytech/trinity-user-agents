import UIKit

public protocol ChatInputViewConfigurationProtocol {
    var activateOnAppear: Bool { get }
    var safeAreaFillColor: UIColor? { get }

    func makeContentView(for handler: ChatInputHandling?) -> UIView
    func equalsTo(configuration: any ChatInputViewConfigurationProtocol) -> Bool
}

public extension ChatInputViewConfigurationProtocol {
    var safeAreaFillColor: UIColor? { nil }
}

public protocol ChatInputReplyPresenting: AnyObject {
    func showReplyBanner(title: String, messageText: String)
    func hideReplyBanner()
}

public protocol ChatInputEditPresenting: AnyObject {
    var isEditing: Bool { get }

    func showEditBanner(title: String, currentText: String)
    func hideEditBanner()
}

public protocol ChatTextInputPresenting: AnyObject {
    func activateTextField()
}

public protocol ChatInputDraftPresenting: AnyObject {
    var isTextEmpty: Bool { get }

    /// Puts back the text of a send that failed. Text typed since then stays whole, after it.
    /// Does nothing while a reply or an edit is shown, so the text never joins another message.
    func restoreUnsentText(_ text: String)
}

public extension ChatInputDraftPresenting {
    /// An input that cannot tell reads as holding text, so nothing is restored into it with a reply or edit.
    var isTextEmpty: Bool { false }
}
