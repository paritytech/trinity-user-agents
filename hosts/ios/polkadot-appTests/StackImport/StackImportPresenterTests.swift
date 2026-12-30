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

    @Test("cancelling a running import stops it")
    func cancellingTheImport() throws {
        let link = makeStackLink()
        try presenter.open(link: #require(URL(string: link)))
        wireframe.simulateConfirm()

        wireframe.simulateCancel()

        #expect(events.all == [.cancelled, .imported(link: link), .declined])
    }

    @Test("a declined stack is dropped")
    func declining() {
        presenter.didOffer(.bundled, isNewAddress: false)

        wireframe.simulateCancel()

        #expect(events.all == [.declined])
    }

    /// The person decides on these, and each names a different risk.
    @Test("the question names each risk the core reports", arguments: [
        (makePrompt(), []),
        (makePrompt(unsigned: true), [LocalizedStringResource.Stack.importPromptUnsigned]),
        (makePrompt(localUnencrypted: true), [.Stack.importPromptUnencrypted]),
        (makePrompt(sharesBundledTld: true), [.Stack.importPromptSharedAccounts])
    ])
    func namingTheRisks(prompt: StackImportPrompt, risks: [LocalizedStringResource]) {
        presenter.didOffer(.imported(prompt: prompt), isNewAddress: false)

        let expected = ([.Stack.importPromptMessage] + risks).map { String(localized: $0) }
        #expect(wireframe.question == expected.joined(separator: "\n\n"))
    }

    /// Someone else's link with the stack's key could stop its updates, and the person already uses the stack.
    @Test("the question about the running stack's new address says what changes")
    func offeringANewAddress() {
        presenter.didOffer(.imported(prompt: makePrompt()), isNewAddress: true)

        #expect(wireframe.question == String(localized: .Stack.importMovedMessage))
    }

    @Test("each failed import has its own text, and a refused or unreachable stack the core's reason", arguments: [
        (NativeRuntimeConfigError.Invalid(reason: "bad key"), String(localized: .Stack.importFailedLink)),
        (StackImportError.ImportsNotAccepted, String(localized: .Stack.importFailedNotAccepted)),
        (StackImportError.Expired(renewal: .unreachable), String(localized: .Stack.importFailedExpiredUnreachable)),
        (StackImportError.Expired(renewal: .tldChanged), String(localized: .Stack.importFailedExpired)),
        (StackImportError.Expired(renewal: .noUsableCopy), String(localized: .Stack.importFailedExpired)),
        (StackImportError.Unreachable(reason: "no answer"), "no answer"),
        (StackImportError.Refused(reason: "no Bulletin chain"), "no Bulletin chain"),
        (CancellationError(), String(localized: .Stack.importFailedOther))
    ] as [(any Error, String)])
    func failing(error: any Error, message: String) {
        presenter.didFail(with: error)

        #expect(wireframe.message == message)
    }

    @Test("the app closes once the confirmed stack is picked")
    func confirming() {
        presenter.didOffer(.bundled, isNewAddress: false)
        #expect(events.all == [])

        wireframe.simulateConfirm()

        #expect(events.all == [.picked, .closedApp])
    }

    @Test("the app stays open and says so when the stack cannot be picked")
    func failingToConfirm() {
        interactor.confirmError = CocoaError(.fileWriteOutOfSpace)
        presenter.didOffer(.bundled, isNewAddress: false)

        wireframe.simulateConfirm()

        #expect(events.all == [])
        #expect(wireframe.message == String(localized: .Stack.importFailedOther))
    }

    /// Closing would look like a switch, and the next launch would open the old stack.
    @Test("the app stays open when the offer is gone")
    func confirmingAfterTheOfferIsGone() {
        interactor.hasOffer = false
        presenter.didOffer(.bundled, isNewAddress: false)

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
