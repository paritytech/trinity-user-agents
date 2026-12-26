import Foundation
import Testing

@testable import polkadot_app

@MainActor
struct StackImportPresenterTests {
    private let events = StackImportEvents()
    private let interactor: RecordingStackImportInteractor
    private let wireframe: RecordingStackImportWireframe
    private let presenter: StackImportPresenter

    init() {
        interactor = RecordingStackImportInteractor(events: events)
        wireframe = RecordingStackImportWireframe(events: events)
        presenter = StackImportPresenter(interactor: interactor, wireframe: wireframe)
    }

    /// A product or a web page can open a link without a tap, and an import connects to the servers the link names.
    @Test("a link is imported only after the person agrees")
    func askingBeforeTheImport() throws {
        let link = makeStackLink()
        try presenter.open(link: #require(URL(string: link)))
        #expect(events.all == [])

        wireframe.simulateConfirm()

        #expect(events.all == [.imported(link: link)])
    }

    @Test("the app closes once the confirmed stack is picked")
    func confirming() {
        presenter.didOffer(.bundled)
        #expect(events.all == [])

        wireframe.simulateConfirm()

        #expect(events.all == [.picked, .closedApp])
    }

    /// Closing would look like a switch, and the next launch would open the old stack.
    @Test("the app stays open when the offer is gone")
    func confirmingAfterTheOfferIsGone() {
        interactor.hasOffer = false
        presenter.didOffer(.bundled)

        wireframe.simulateConfirm()

        #expect(events.all == [])
    }
}
