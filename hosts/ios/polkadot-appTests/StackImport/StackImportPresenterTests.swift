import Foundation
import Testing
import TrUAPIHost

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
        #expect(events.all == [.cancelled])

        wireframe.simulateConfirm()

        #expect(events.all == [.cancelled, .imported(link: link)])
    }

    @Test("a declined stack is dropped")
    func declining() {
        presenter.didOffer(.bundled)

        wireframe.simulateCancel()

        #expect(events.all == [.cancelled])
    }

    /// The person decides on these, and each names a different risk.
    @Test("the question names each risk the core reports", arguments: [
        (makePrompt(), []),
        (makePrompt(unsigned: true), [LocalizedStringResource.Stack.importPromptUnsigned]),
        (makePrompt(localUnencrypted: true), [.Stack.importPromptUnencrypted]),
        (makePrompt(sharesBundledTld: true), [.Stack.importPromptSharedAccounts])
    ])
    func namingTheRisks(prompt: StackImportPrompt, risks: [LocalizedStringResource]) {
        presenter.didOffer(.imported(prompt: prompt))

        let expected = ([.Stack.importPromptMessage] + risks).map { String(localized: $0) }
        #expect(wireframe.question == expected.joined(separator: "\n\n"))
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

private func makePrompt(
    unsigned: Bool = false,
    localUnencrypted: Bool = false,
    sharesBundledTld: Bool = false
) -> StackImportPrompt {
    StackImportPrompt(
        name: "Fork",
        unsigned: unsigned,
        localUnencrypted: localUnencrypted,
        sharesBundledTld: sharesBundledTld
    )
}
