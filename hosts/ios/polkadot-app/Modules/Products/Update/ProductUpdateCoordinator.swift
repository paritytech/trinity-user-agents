import Foundation
import FoundationExt
import IssueMonitoring
import Products
import TrUAPIHost

@MainActor
protocol SPAProductReloading: AnyObject {
    var servedContentHash: String? { get }

    func serveAppliedBuild()
}

protocol ProductWorkerReloading {
    func reloadWorker(of productId: ProductId) async
}

@MainActor
protocol ProductPresenceRegistering: AnyObject {
    func register(
        productId: ProductId,
        contentId: ProductId,
        displayName: String,
        reloader: SPAProductReloading
    ) -> UUID
    func unregister(_ presenceId: UUID)
    func requestRefresh(of productId: ProductId)
    func applyPendingUpdate(of contentId: ProductId) -> Bool
}

@MainActor
final class ProductUpdateCoordinator {
    private static let privilegedProductsKey = "privilegedProducts"

    private struct Presence {
        let productId: ProductId
        let contentId: ProductId
        let displayName: String
        weak var reloader: SPAProductReloading?
    }

    private let contentLoader: ProductContentLoading
    private let workerReloader: ProductWorkerReloading
    private let noticePresenter: ProductUpdateNoticePresenting
    private let activity: ApplicationActivityProviding
    private let privilegedProducts: PrivilegedProductsProviding
    private let privilegedProductsDiagnostic: IssueDiagnostic
    private let logger: LoggerProtocol

    private var presences: [UUID: Presence] = [:]
    private var pendingUpdates: [ProductId: ExecutableRelease] = [:]
    private var dismissedContentIds: Set<ProductId> = []
    private var noticeContentId: ProductId?
    private var updatesTask: Task<Void, Never>?
    private var foregroundTask: Task<Void, Never>?

    init(
        contentLoader: ProductContentLoading,
        workerReloader: ProductWorkerReloading,
        noticePresenter: ProductUpdateNoticePresenting,
        activity: ApplicationActivityProviding,
        privilegedProducts: PrivilegedProductsProviding,
        logger: LoggerProtocol,
        privilegedProductsDiagnostic: IssueDiagnostic = NoopIssueDiagnostic()
    ) {
        self.contentLoader = contentLoader
        self.workerReloader = workerReloader
        self.noticePresenter = noticePresenter
        self.activity = activity
        self.privilegedProducts = privilegedProducts
        self.privilegedProductsDiagnostic = privilegedProductsDiagnostic
        self.logger = logger
    }

    deinit {
        updatesTask?.cancel()
        foregroundTask?.cancel()
    }

    func start() {
        guard updatesTask == nil else { return }

        let updates = contentLoader.updates()
        updatesTask = Task { [weak self] in
            await self?.removeSupersededContent()

            do {
                for try await update in updates {
                    self?.handle(update)
                }
            } catch {
                self?.logger.error("Product updates stream ended: \(error)")
            }
        }

        let foregroundEvents = activity.stream(for: .willEnterForeground)
        let isLaunchedInBackground = activity.isInBackground
        foregroundTask = Task { [weak self] in
            // A background launch (BG task, VoIP) must not download product archives.
            if !isLaunchedInBackground {
                await self?.refreshProducts()
            }

            for await _ in foregroundEvents {
                await self?.refreshProducts()
            }
        }
    }
}

extension ProductUpdateCoordinator: ProductPresenceRegistering {
    func register(
        productId: ProductId,
        contentId: ProductId,
        displayName: String,
        reloader: SPAProductReloading
    ) -> UUID {
        let presenceId = UUID()
        presences[presenceId] = Presence(
            productId: productId,
            contentId: contentId,
            displayName: displayName,
            reloader: reloader
        )
        return presenceId
    }

    func unregister(_ presenceId: UUID) {
        guard let presence = presences.removeValue(forKey: presenceId),
              !isPresented(presence.contentId),
              let update = pendingUpdates.removeValue(forKey: presence.contentId) else {
            return
        }

        dismissedContentIds.remove(presence.contentId)
        hideNotice(of: presence.contentId)
        apply(update, reloadingPresentations: false)
    }

    func requestRefresh(of productId: ProductId) {
        Task { [contentLoader] in
            await contentLoader.refresh(productId)
        }
    }

    func applyPendingUpdate(of contentId: ProductId) -> Bool {
        guard let update = pendingUpdates.removeValue(forKey: contentId) else {
            return false
        }

        dismissedContentIds.remove(contentId)
        hideNotice(of: contentId)
        apply(update, reloadingPresentations: true)

        return true
    }
}

private extension ProductUpdateCoordinator {
    func handle(_ update: ExecutableRelease) {
        guard isPresented(update.contentId) else {
            apply(update, reloadingPresentations: false)
            return
        }

        pendingUpdates[update.contentId] = update
        dismissedContentIds.remove(update.contentId)
        showNextNotice()
    }

    func apply(_ update: ExecutableRelease, reloadingPresentations: Bool) {
        let contentId = update.contentId

        logger.debug("Applying the update of \(contentId), reloading open SPAs: \(reloadingPresentations)")

        Task { [weak self, contentLoader, workerReloader] in
            await contentLoader.apply(update)

            if reloadingPresentations {
                self?.reloaders(of: contentId).forEach { $0.serveAppliedBuild() }
            }

            if let productId = Self.productIdOfWorker(servedFrom: contentId) {
                await workerReloader.reloadWorker(of: productId)
            }

            await self?.removeSupersededContent()
        }

        showNextNotice()
    }

    /// A legacy product runs its worker from its base name, so a base-name release reloads it too.
    static func productIdOfWorker(servedFrom contentId: ProductId) -> ProductId? {
        guard let productId = try? productIdOwner(productId: contentId) else {
            return nil
        }

        if contentId == productId {
            return productId
        }

        let workerContentId = try? productIdExecutable(productId: productId, kind: .worker)
        return contentId == workerContentId ? productId : nil
    }

    func isPresented(_ contentId: ProductId) -> Bool {
        !reloaders(of: contentId).isEmpty
    }

    func reloaders(of contentId: ProductId) -> [SPAProductReloading] {
        presences.values.filter { $0.contentId == contentId }.compactMap(\.reloader)
    }

    func showNextNotice() {
        guard noticeContentId == nil,
              let contentId = pendingUpdates.keys.first(where: { !dismissedContentIds.contains($0) }),
              let presence = presences.values.first(where: { $0.contentId == contentId }) else {
            return
        }

        noticeContentId = contentId

        noticePresenter.show(
            productId: presence.productId,
            productName: presence.displayName,
            onUpdate: { [weak self] in _ = self?.applyPendingUpdate(of: contentId) },
            onDismiss: { [weak self] in self?.dismissNotice(of: contentId) }
        )
    }

    func dismissNotice(of contentId: ProductId) {
        logger.debug("Product update dismissed for \(contentId)")
        dismissedContentIds.insert(contentId)
        hideNotice(of: contentId)
        showNextNotice()
    }

    func hideNotice(of contentId: ProductId) {
        guard noticeContentId == contentId else { return }

        noticeContentId = nil
        noticePresenter.hide()
    }

    func removeSupersededContent() async {
        let servedHashes = presences.values.compactMap { $0.reloader?.servedContentHash }
        let pendingHashes = pendingUpdates.values.compactMap { $0.archive?.contentHash }

        await contentLoader.removeSupersededContent(keeping: Set(servedHashes + pendingHashes))
    }

    func refreshProducts() async {
        let privileged = await readPrivilegedTargets()
        let presented = Set(presences.values.map(\.productId))

        for target in privileged {
            Task { [contentLoader] in
                await contentLoader.refresh(target.productId, including: target.kinds)
            }
        }

        presented.subtracting(privileged.map(\.productId)).forEach(requestRefresh(of:))
    }

    /// Without the list no privileged product is downloaded ahead of its first open, and nothing
    /// else shows that it was skipped.
    func readPrivilegedTargets() async -> [PrivilegedProducts.RefreshTarget] {
        do {
            let targets = try await privilegedProducts.refreshTargets()
            privilegedProductsDiagnostic.recordRecovery(for: Self.privilegedProductsKey)

            return targets
        } catch {
            logger.error("Privileged products are unavailable for refresh: \(error)")
            privilegedProductsDiagnostic.recordFailure(for: Self.privilegedProductsKey, error: error, counters: [:])

            return []
        }
    }
}
