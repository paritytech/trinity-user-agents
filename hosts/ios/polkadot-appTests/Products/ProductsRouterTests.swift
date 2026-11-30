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
        let router = ProductsRouter()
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
    func tearingDownTheRouterDropsTheQueuedPrompts() async throws {
        let page = StubView()
        let window = try makeTestWindow(root: page)
        var router: ProductsRouter? = ProductsRouter()
        router?.setPresentationView(page)
        let shown = StubView()
        let drops = Drops()
        var shownDropped = false

        router?.present(view: shown) { shownDropped = true }
        router?.present(view: StubView()) { drops.count += 1 }
        router?.present(view: StubView()) { drops.count += 1 }
        try await waitUntil { page.presentedViewController === shown }
        router = nil
        try await waitUntil { drops.count == 2 }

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
    func aStackingRouterPresentsOverTheViewBefore() async throws {
        let page = StubView()
        let window = try makeTestWindow(root: page)
        let router = ProductsRouter(stacksViews: true)
        router.setPresentationView(page)
        let first = StubView()
        let second = StubView()

        router.present(view: first) {}
        router.present(view: second) {}
        try await waitUntil { first.presentedViewController === second }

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
