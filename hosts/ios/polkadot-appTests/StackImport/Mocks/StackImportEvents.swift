/// What the import's presenter asked of its interactor and wireframe, in order.
final class StackImportEvents {
    enum Event: Equatable {
        case imported(link: String)
        case cancelled
        case declined
        case picked
        case closedApp
    }

    private(set) var all: [Event] = []

    func record(_ event: Event) {
        all.append(event)
    }
}
