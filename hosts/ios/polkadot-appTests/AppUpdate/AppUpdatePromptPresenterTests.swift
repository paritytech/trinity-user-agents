import Foundation
import Testing

@testable import polkadot_app

@MainActor
@Suite("App update prompt presenter")
struct AppUpdatePromptPresenterTests {
    private let wireframe = RecordingWireframe()
    private let presenter: AppUpdatePromptPresenter

    init() {
        presenter = AppUpdatePromptPresenter(wireframe: wireframe, interactor: IdleInteractor())
    }

    @Test("A dismissed update stays hidden until a newer build is offered")
    func dismissedUntilNewerBuild() {
        let nightly = AppUpdatePrompt.recommended(latestBuild: 1_120, updateUrl: nil)
        let newerNightly = AppUpdatePrompt.recommended(latestBuild: 1_121, updateUrl: nil)

        presenter.didReceive(prompt: nightly)
        wireframe.tapLater()
        presenter.didReceive(prompt: nightly)
        presenter.didReceive(prompt: newerNightly)

        #expect(wireframe.events == [.show(nightly), .hide, .show(newerNightly)])
    }

    @Test("Dismissing does not hide a required update")
    func dismissDoesNotHideRequired() {
        let nightly = AppUpdatePrompt.recommended(latestBuild: 1_121, updateUrl: nil)
        let required = AppUpdatePrompt.required(updateUrl: nil)

        presenter.didReceive(prompt: nightly)
        wireframe.tapLater()
        presenter.didReceive(prompt: required)

        #expect(wireframe.events == [.show(nightly), .hide, .show(required)])
    }
}

@MainActor
private final class RecordingWireframe: AppUpdatePromptWireframeProtocol {
    enum Event: Equatable {
        case show(AppUpdatePrompt)
        case hide
    }

    private(set) var events: [Event] = []
    private var onLater: () -> Void = {}

    func show(_ prompt: AppUpdatePrompt, onLater: @escaping () -> Void) {
        events.append(.show(prompt))
        self.onLater = onLater
    }

    func hide() {
        events.append(.hide)
    }

    func tapLater() {
        onLater()
    }
}

private final class IdleInteractor: AppUpdatePromptInteractorInputProtocol {
    func setup() {}
}
