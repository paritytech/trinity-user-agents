import Foundation
import Testing

@testable import polkadot_app

@MainActor
struct ImportedStackNoticePresenterTests {
    private let wireframe = RecordingNoticeWireframe()

    @Test("the launch names the imported stack the app runs, or the one that did not open", arguments: [
        (StackPick.bundled, []),
        (.running(name: "Fork"), [.shown(.Stack.noticeImported(name: "Fork"))]),
        (.notOpened(name: "Fork"), [.shown(.Stack.noticeImportedNotOpened(name: "Fork"))])
    ] as [(StackPick, [RecordingNoticeWireframe.Event])])
    func launch(pick: StackPick, events: [RecordingNoticeWireframe.Event]) {
        ImportedStackNoticePresenter(stackPick: pick, wireframe: wireframe).setup()

        #expect(wireframe.events == events)
    }
}
