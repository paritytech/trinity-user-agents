import struct TrUAPIHost.ProductId
import Testing
import UIKit
import UIKitExt
import Products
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
        let router = ProductsRouter(queue: ProductPresentationQueue())

        #expect(!router.isReady)

        router.setPresentationView(anchor)

        #expect(router.isReady)
    }

    @Test
    func dropsAtOnceWhenNothingIsAnchored() {
        let drops = Drops()

        ProductsRouter(queue: ProductPresentationQueue()).present(view: StubView()) { drops.count += 1 }
        ProductsRouter(fallback: { nil }, queue: ProductPresentationQueue())
            .present(view: StubView()) { drops.count += 1 }

        #expect(drops.count == 2)
    }

    /// A worker running headless has no screen of its own, so its prompts
    /// present from the fallback until a view is anchored.
    @Test
    func presentsFromTheFallbackUntilAViewIsAnchored() async throws {
        let fallback = StubView()
        let fallbackWindow = try makeTestWindow(root: fallback)
        let anchor = StubView()
        let anchorWindow = try makeTestWindow(root: anchor)
        let router = ProductsRouter(fallback: { fallback }, queue: ProductPresentationQueue())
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
        let router = ProductsRouter(queue: ProductPresentationQueue())
        router.setPresentationView(page)
        let first = StubView()
        let second = StubView()
        let drops = Drops()

        router.present(view: first) { drops.count += 1 }
        router.present(view: second) { drops.count += 1 }
        try await waitUntil { page.presentedViewController === first && !first.isBeingPresented }
        try await Task.sleep(for: .milliseconds(100))

        #expect(first.presentedViewController == nil)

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
        let router = ProductsRouter(queue: ProductPresentationQueue())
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
        var router: ProductsRouter? = ProductsRouter(queue: ProductPresentationQueue())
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
        let router = ProductsRouter(queue: ProductPresentationQueue())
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
    func aStackingRouterPresentsOverTheViewBefore() async throws {
        let page = StubView()
        let window = try makeTestWindow(root: page)
        let router = ProductsRouter(stacksViews: true, queue: ProductPresentationQueue())
        router.setPresentationView(page)
        let first = StubView()
        let second = StubView()

        router.present(view: first) {}
        router.present(view: second) {}
        try await waitUntil { first.presentedViewController === second }

        withExtendedLifetime(window) {}
    }

    @Test
    func aWithdrawnPromptIsDroppedAndNeverShown() async throws {
        let page = StubView()
        let window = try makeTestWindow(root: page)
        let router = ProductsRouter(queue: ProductPresentationQueue())
        router.setPresentationView(page)
        let shown = StubView()
        let withdrawn = StubView()
        let drops = Drops()

        router.present(view: shown) {}
        router.present(view: withdrawn) { drops.count += 1 }
        try await waitUntil { page.presentedViewController === shown && !shown.isBeingPresented }
        router.withdraw(view: withdrawn)

        #expect(drops.count == 1)

        shown.dismiss(animated: true)
        try await waitUntil { page.presentedViewController == nil }
        try await Task.sleep(for: .milliseconds(200))

        #expect(page.presentedViewController == nil)
        withExtendedLifetime(window) {}
    }

    @Test
    func aPromptNoLongerWantedWhenItsTurnComesIsDropped() async throws {
        let page = StubView()
        let window = try makeTestWindow(root: page)
        let router = ProductsRouter(queue: ProductPresentationQueue())
        router.setPresentationView(page)
        let shown = StubView()
        let stale = StubView()
        let drops = Drops()
        var isWanted = true

        router.present(view: shown) {}
        router.present(view: stale, isWanted: { isWanted }) { drops.count += 1 }
        try await waitUntil { page.presentedViewController === shown && !shown.isBeingPresented }
        isWanted = false
        shown.dismiss(animated: true)
        try await waitUntil { drops.count == 1 }

        #expect(stale.presentingViewController == nil)
        withExtendedLifetime(window) {}
    }

    /// A prompt covered by a full-screen view is off the window when the
    /// whole stack is dismissed at once.
    @Test
    func aPromptClosedWithTheScreenCoveringItLetsTheNextOneShow() async throws {
        let page = StubView()
        let window = try makeTestWindow(root: page)
        let router = ProductsRouter(queue: ProductPresentationQueue())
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
    func promptsFromRoutersOnTheSameAnchorTakeTurns() async throws {
        let page = StubView()
        let window = try makeTestWindow(root: page)
        let queue = ProductPresentationQueue()
        let first = ProductsRouter(queue: queue)
        let second = ProductsRouter(queue: queue)
        first.setPresentationView(page)
        second.setPresentationView(page)
        let firstPrompt = StubView()
        let secondPrompt = StubView()

        first.present(view: firstPrompt) {}
        second.present(view: secondPrompt) {}
        try await waitUntil { page.presentedViewController === firstPrompt && !firstPrompt.isBeingPresented }
        try await Task.sleep(for: .milliseconds(100))

        #expect(firstPrompt.presentedViewController == nil)

        firstPrompt.dismiss(animated: true)
        try await waitUntil { page.presentedViewController === secondPrompt }

        withExtendedLifetime(window) {}
    }

    /// Funding's screens stack over each other, and a prompt from another
    /// router opens over them rather than waiting for them to close.
    @Test
    func aPromptOpensOverStackedScreensWhileThoseWaitForIt() async throws {
        let page = StubView()
        let window = try makeTestWindow(root: page)
        let queue = ProductPresentationQueue()
        let funding = ProductsRouter(stacksViews: true, queue: queue)
        let prompts = ProductsRouter(queue: queue)
        funding.setPresentationView(page)
        prompts.setPresentationView(page)
        let sheet = StubView()
        let prompt = StubView()
        let laterSheet = StubView()

        funding.present(view: sheet) {}
        prompts.present(view: prompt) {}
        funding.present(view: laterSheet) {}
        try await waitUntil { sheet.presentedViewController === prompt && !prompt.isBeingPresented }
        try await Task.sleep(for: .milliseconds(100))

        #expect(prompt.presentedViewController == nil)

        prompt.dismiss(animated: true)
        try await waitUntil { sheet.presentedViewController === laterSheet }

        withExtendedLifetime(window) {}
    }

    @Test
    func actionReviewsOfferOnlyConfirmationAndRejection() async throws {
        let request = TrUAPIActionConfirmationRequest.productSubtree(productId: try! ProductId("test.product.dot"))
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
            #expect(body.contains("test.product.dot"))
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
}
