import Combine
import UIKit

final class ChatScreenObservation {
    private let visible = CurrentValueSubject<Bool, Never>(false)
    private var subscription: AnyCancellable?

    func setVisible(_ value: Bool) {
        visible.send(value)
    }

    func bind(
        center: NotificationCenter = .default,
        foreground: Bool,
        update: @escaping (Bool) -> Void
    ) {
        let background = center.publisher(for: UIApplication.didEnterBackgroundNotification).map { _ in false }
        let resume = center.publisher(for: UIApplication.willEnterForegroundNotification).map { _ in true }
        let application = background.merge(with: resume)
            .prepend(foreground)

        subscription = visible.combineLatest(application)
            .map { $0 && $1 }
            .removeDuplicates()
            .sink(receiveValue: update)
    }
}
