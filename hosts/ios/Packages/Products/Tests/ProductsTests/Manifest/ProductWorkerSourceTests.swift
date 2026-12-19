import struct TrUAPIHost.ProductId
import Testing
@testable import Products

/// One rule for where a worker is served from, so chat and the Pocket cannot
/// drift apart about which product has one.
struct ProductWorkerSourceTests {
    @Test func chatUsesTheSamePublishedWorkerAsThePocket() throws {
        let resolved = product(worker: worker(modalities: [.chat, .pocket([])]))
        let archive = try ProductId("worker.game.dot")

        #expect(resolved.workerSource(installedEntrypoint: "bot.js") == .archive(
            contentId: archive, entrypoint: "index.js"
        ))
        #expect(resolved.chatWorkerContentId(installedEntrypoint: "bot.js") == archive)
    }

    /// A worker that does not declare the modality serves none of it. Falling
    /// back to a hand-installed script here would hand a product's cards to a
    /// file the product never published.
    @Test func pocketOnlyWorkerCannotEnableChatThroughAnInstalledScript() {
        let resolved = product(worker: worker(modalities: [.pocket([])]))

        #expect(resolved.workerSource() != nil)
        #expect(resolved.chatWorkerContentId(installedEntrypoint: "bot.js") == nil)
    }

    @Test func invalidPublishedPathCannotEnableAnInstalledScript() {
        let resolved = product(worker: worker(modalities: [.chat], entrypoint: "../other.js"))

        #expect(resolved.workerSource(installedEntrypoint: "bot.js") == nil)
        #expect(resolved.chatWorkerContentId(installedEntrypoint: "bot.js") == nil)
    }

    /// The fallback is for a product that published no worker at all, which is
    /// what a script installed through debug settings stands in for.
    @Test func fallsBackOnlyWhenNoWorkerIsPublished() {
        let resolved = product(worker: nil)

        #expect(resolved.workerSource() == nil)
        #expect(resolved.chatWorkerContentId(installedEntrypoint: "bot.js") == resolved.id)
        #expect(resolved.chatWorkerContentId(installedEntrypoint: nil) == nil)
    }

    private func worker(
        modalities: [ProductExecutable.Worker.Modality],
        entrypoint: String = "index.js"
    ) -> ProductExecutable.Worker {
        ProductExecutable.Worker(
            identifier: try! ProductId("worker.game.dot"),
            appVersion: SemVer(major: 1, minor: 0, patch: 0, build: nil),
            entrypoint: entrypoint,
            modalities: modalities
        )
    }

    private func product(worker: ProductExecutable.Worker?) -> ResolvedProduct {
        ResolvedProduct(
            id: try! ProductId("game.dot"),
            displayName: "Game",
            description: nil,
            icon: nil,
            executables: ProductExecutables(app: nil, widget: nil, worker: worker),
            hasManifest: true
        )
    }
}
