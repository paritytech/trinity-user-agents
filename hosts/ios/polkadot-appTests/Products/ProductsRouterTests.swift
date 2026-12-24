import struct TrUAPIHost.ProductId
import Testing
import UIKit
import UIKitExt
@testable import Products
@testable import struct PolkadotUI.MessageSheetAction
@testable import struct PolkadotUI.TitleDetailsSheetViewModel
@testable import polkadot_app

@Suite(.timeLimit(.minutes(1)))
@MainActor
struct ProductsRouterTests {
    private final class StubView: UIViewController, ControllerBackedProtocol {}

    @MainActor
    private final class Drops {
        var count = 0
    }

    @MainActor
    private final class Events {
        var list: [String] = []
    }

    /// Answers from its deinit, like a real prompt closing unanswered.
    private final class AnsweringView: UIViewController, ControllerBackedProtocol {
        private let events: Events

        init(events: Events) {
            self.events = events
            super.init(nibName: nil, bundle: nil)
        }

        @available(*, unavailable)
        required init?(coder _: NSCoder) {
            fatalError("init(coder:) has not been implemented")
        }

        deinit {
            MainActor.assumeIsolated { events.list.append("answered") }
        }
    }

    @Test
    func notReadyUntilPresentationViewAttached() {
        let anchor = StubView()
        let router = ProductsRouter()

        #expect(!router.isReady)

        router.setPresentationView(anchor)

        #expect(router.isReady)
    }

    @Test
    func dropsAtOnceWhenNothingIsAnchored() {
        let drops = Drops()

        ProductsRouter().present(view: StubView()) { drops.count += 1 }
        ProductsRouter(fallback: { nil }).present(view: StubView()) { drops.count += 1 }

        #expect(drops.count == 2)
    }

    @Test
    func dropsAtOnceWhenTheAnchorIsOffTheWindow() {
        let router = ProductsRouter()
        router.setPresentationView(StubView())
        let drops = Drops()

        router.present(view: StubView()) { drops.count += 1 }

        #expect(drops.count == 1)
    }

    /// A worker running headless has no screen of its own, so its prompts
    /// present from the fallback until a view is anchored.
    @Test
    func presentsFromTheFallbackUntilAViewIsAnchored() async throws {
        let fallback = StubView()
        let fallbackWindow = try makeTestWindow(root: fallback)
        let anchor = StubView()
        let anchorWindow = try makeTestWindow(root: anchor)
        let router = ProductsRouter(fallback: { fallback })
        let drops = Drops()

        #expect(router.isReady)
        let first = StubView()
        router.present(view: first) { drops.count += 1 }
        try await waitUntil { fallback.presentedViewController === first }

        first.dismiss(animated: false)
        router.setPresentationView(anchor)
        let second = StubView()
        router.present(view: second) { drops.count += 1 }
        try await waitUntil { anchor.presentedViewController === second }

        #expect(drops.count == .zero)
        withExtendedLifetime((fallbackWindow, anchorWindow)) {}
    }

    @Test
    func backToBackPromptsShowOneAfterTheOther() async throws {
        let page = StubView()
        let window = try makeTestWindow(root: page)
        let queue = window.productPresentationQueue
        let router = ProductsRouter()
        router.setPresentationView(page)
        let first = StubView()
        let second = StubView()
        let drops = Drops()

        router.present(view: first) { drops.count += 1 }
        router.present(view: second) { drops.count += 1 }
        try await waitUntil { page.presentedViewController === first && !first.isBeingPresented && queue.isSettled }

        #expect(first.presentedViewController == nil)
        #expect(queue.waitingCount == 1)

        first.dismiss(animated: true)
        try await waitUntil { page.presentedViewController === second }

        #expect(second.presentedViewController == nil)
        #expect(drops.count == .zero)
        withExtendedLifetime(window) {}
    }

    @Test
    func promptAskedForWhileAScreenClosesShowsOnceItIsGone() async throws {
        let page = StubView()
        let window = try makeTestWindow(root: page)
        let router = ProductsRouter()
        router.setPresentationView(page)
        let closing = StubView()
        await present(closing, over: page)
        let prompt = StubView()
        let drops = Drops()

        closing.dismiss(animated: true)
        #expect(closing.isBeingDismissed)
        router.present(view: prompt) { drops.count += 1 }
        try await waitUntil { page.presentedViewController === prompt }

        #expect(drops.count == .zero)
        withExtendedLifetime(window) {}
    }

    @Test
    func tearingDownTheRouterDropsTheQueuedPromptsBeforeReleasingThem() async throws {
        let page = StubView()
        let window = try makeTestWindow(root: page)
        var router: ProductsRouter? = ProductsRouter()
        router?.setPresentationView(page)
        let shown = StubView()
        let events = Events()
        var shownDropped = false

        router?.present(view: shown) { shownDropped = true }
        router?.present(view: AnsweringView(events: events)) { events.list.append("dropped") }
        router?.present(view: AnsweringView(events: events)) { events.list.append("dropped") }
        try await waitUntil { page.presentedViewController === shown }
        router = nil
        try await waitUntil { events.list.count == 4 }

        #expect(events.list == ["dropped", "dropped", "answered", "answered"])
        #expect(!shownDropped)
        withExtendedLifetime(window) {}
    }

    @Test
    func promptsWaitingForAClosedProductAreDropped() async throws {
        let root = StubView()
        let window = try makeTestWindow(root: root)
        let page = StubView()
        await present(page, over: root)
        let router = ProductsRouter()
        router.setPresentationView(page)
        let shown = StubView()
        let waiting = StubView()
        let drops = Drops()

        router.present(view: shown) {}
        router.present(view: waiting) { drops.count += 1 }
        try await waitUntil { page.presentedViewController === shown && !shown.isBeingPresented }
        root.dismiss(animated: true)
        try await waitUntil { drops.count == 1 }

        #expect(waiting.presentingViewController == nil)
        withExtendedLifetime(window) {}
    }

    @Test
    func viewsThatDoNotHoldTheQueuePresentOverEachOther() async throws {
        let page = StubView()
        let window = try makeTestWindow(root: page)
        let router = ProductsRouter(holdsQueue: false)
        router.setPresentationView(page)
        let first = StubView()
        let second = StubView()

        router.present(view: first) {}
        router.present(view: second) {}
        try await waitUntil { first.presentedViewController === second }

        withExtendedLifetime(window) {}
    }

    @Test
    func aCancelledWaitingPromptIsDroppedAndNeverShown() async throws {
        let page = StubView()
        let window = try makeTestWindow(root: page)
        let queue = window.productPresentationQueue
        let router = ProductsRouter()
        router.setPresentationView(page)
        let shown = StubView()
        let cancelled = StubView()
        let drops = Drops()

        router.present(view: shown) {}
        let cancellation = router.present(view: cancelled) { drops.count += 1 }
        try await waitUntil { page.presentedViewController === shown && !shown.isBeingPresented }
        cancellation.cancel()

        #expect(drops.count == 1)
        #expect(queue.waitingCount == .zero)

        shown.dismiss(animated: true)
        try await waitUntil { page.presentedViewController == nil && queue.isSettled }

        #expect(cancelled.presentingViewController == nil)
        withExtendedLifetime(window) {}
    }

    @Test
    func aCancelledShownPromptCloses() async throws {
        let page = StubView()
        let window = try makeTestWindow(root: page)
        let router = ProductsRouter()
        router.setPresentationView(page)
        let shown = StubView()
        let drops = Drops()

        let cancellation = router.present(view: shown) { drops.count += 1 }
        try await waitUntil { page.presentedViewController === shown && !shown.isBeingPresented }
        cancellation.cancel()
        try await waitUntil { page.presentedViewController == nil }

        #expect(drops.count == .zero)
        withExtendedLifetime(window) {}
    }

    /// A prompt covered by a full-screen view is off the window when the
    /// whole stack is dismissed at once.
    @Test
    func aPromptClosedWithTheScreenCoveringItLetsTheNextOneShow() async throws {
        let page = StubView()
        let window = try makeTestWindow(root: page)
        let router = ProductsRouter()
        router.setPresentationView(page)
        let shown = StubView()
        let next = StubView()
        let cover = StubView()
        cover.modalPresentationStyle = .fullScreen

        router.present(view: shown) {}
        router.present(view: next) {}
        try await waitUntil { page.presentedViewController === shown && !shown.isBeingPresented }
        await present(cover, over: shown)
        try await waitUntil { shown.viewIfLoaded?.window == nil }
        page.dismiss(animated: true)
        try await waitUntil { page.presentedViewController === next }

        withExtendedLifetime(window) {}
    }

    @Test
    func promptsFromRoutersOnTheSameWindowTakeTurns() async throws {
        let page = StubView()
        let window = try makeTestWindow(root: page)
        let queue = window.productPresentationQueue
        let first = ProductsRouter()
        let second = ProductsRouter()
        first.setPresentationView(page)
        second.setPresentationView(page)
        let firstPrompt = StubView()
        let secondPrompt = StubView()

        first.present(view: firstPrompt) {}
        second.present(view: secondPrompt) {}
        try await waitUntil {
            page.presentedViewController === firstPrompt && !firstPrompt.isBeingPresented && queue.isSettled
        }

        #expect(firstPrompt.presentedViewController == nil)
        #expect(queue.waitingCount == 1)

        firstPrompt.dismiss(animated: true)
        try await waitUntil { page.presentedViewController === secondPrompt }
        withExtendedLifetime(window) {}
    }

    /// Funding's screens stack over each other, and a prompt from another
    /// router opens over them rather than waiting for them to close.
    @Test
    func aPromptOpensOverViewsThatDoNotHoldTheQueueWhileThoseWaitForIt() async throws {
        let page = StubView()
        let window = try makeTestWindow(root: page)
        let queue = window.productPresentationQueue
        let funding = ProductsRouter(holdsQueue: false)
        let prompts = ProductsRouter()
        funding.setPresentationView(page)
        prompts.setPresentationView(page)
        let sheet = StubView()
        let prompt = StubView()
        let laterSheet = StubView()

        funding.present(view: sheet) {}
        prompts.present(view: prompt) {}
        funding.present(view: laterSheet) {}
        try await waitUntil { sheet.presentedViewController === prompt && !prompt.isBeingPresented && queue.isSettled }

        #expect(prompt.presentedViewController == nil)
        #expect(queue.waitingCount == 1)

        prompt.dismiss(animated: true)
        try await waitUntil { sheet.presentedViewController === laterSheet }
        withExtendedLifetime(window) {}
    }

    @Test(arguments: [
        (
            TrUAPIActionConfirmationRequest.productSubtree(productId: try! ProductId("test.product.dot")),
            "test.product.dot"
        ),
        (
            TrUAPIActionConfirmationRequest.honour(
                productId: try! ProductId("caller.dot"),
                subject: "chess.dot",
                action: .vote(.up),
                sheet: .confirm(removal: .otherSubject(direction: .down, voteTime: 7))
            ),
            "chess.dot"
        )
    ])
    func actionReviewConfirmAndRejectButtons(
        request: TrUAPIActionConfirmationRequest,
        bodyText: String
    ) async throws {
        for approved in [true, false] {
            let context = TrUAPIActionConfirmationContext(request: request)
            let model = TrUAPIActionPromptViewFactory.makeViewModel(for: context)
            let confirm = try #require(model.mainAction)
            let reject = try #require(model.secondaryAction)
            #expect([
                confirm.title.value(for: .current),
                reject.title.value(for: .current),
                model.tertiaryAction?.title.value(for: .current)
            ] == [String(localized: .Common.confirm), String(localized: .Common.reject), nil])
            let body =
                switch model.message.value(for: .current) {
                case let .normal(text): text
                case let .attributed(text): text.string
                }
            #expect(body.contains(bodyText))
            #expect(!body.contains(String(localized: .Products.permissionBodyManageInSettingsHint)))

            let decision = await withCheckedContinuation { continuation in
                context.setContinuation(continuation)
                if approved {
                    confirm.handler()
                    reject.handler()
                } else {
                    reject.handler()
                    confirm.handler()
                }
            }
            #expect(decision == approved)
        }
    }

    @Test
    func honourNoticeCloseButton() async throws {
        let request = TrUAPIActionConfirmationRequest.honour(
            productId: try! ProductId("caller.dot"),
            subject: "chess.dot",
            action: .vote(.down),
            sheet: .notice(reason: .changeTooSoon(availableAt: 5))
        )
        let context = TrUAPIActionConfirmationContext(request: request)
        let model = TrUAPIActionPromptViewFactory.makeViewModel(for: context)
        let close = try #require(model.mainAction)

        #expect([
            close.title.value(for: .current),
            model.secondaryAction?.title.value(for: .current),
            model.tertiaryAction?.title.value(for: .current)
        ] == [String(localized: .Common.close), nil, nil])
        let decision = await withCheckedContinuation { continuation in
            context.setContinuation(continuation)
            close.handler()
        }
        #expect(decision)
    }
}
