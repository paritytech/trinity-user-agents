import Foundation
import Testing

@testable import polkadot_app

@MainActor
@Suite(.timeLimit(.minutes(1)))
struct StackNoticeInteractorTests {
    private let presenter = RecordingNoticePresenter()
    private let interactor = makeStackNoticeInteractor()

    init() {
        interactor.presenter = presenter
    }

    /// A status that comes before the services first start, or while they are stopped, still reaches the tracker, or
    /// the banner would show a notice that no longer applies when they start again.
    @Test
    func everyStatusReachesThePresenterWhateverTheServicesDo() async {
        interactor.receive(status: makeStackStatus(generation: "1"))
        interactor.setup()
        await presenter.changes.wait { presenter.statuses.count == 1 }
        interactor.throttle()
        interactor.receive(status: makeStackStatus(generation: "2"))
        await presenter.changes.wait { presenter.statuses.count == 2 }

        #expect(presenter.statuses.map(\.generation) == ["1", "2"])
    }
}
