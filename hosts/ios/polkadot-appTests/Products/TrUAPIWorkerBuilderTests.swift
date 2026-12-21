import Foundation
import BulletinChain
import Products
import Testing
import TrUAPIHost
@testable import polkadot_app

struct TrUAPIWorkerBuilderTests {
    @MainActor
    @Test
    func fetchesThePublishedWorkerArchiveBeforeReturningItsEntry() async throws {
        let id = try ProductId("provider.dot")
        let archive = try ProductId("worker.provider.dot")
        let loader = StubProductContentLoader(product: Self.product(id, worker: Self.worker(archive)))
        let resolver = StubDotNsResolver()
        let builder = Self.makeBuilder(loader: loader, resolver: resolver, files: NoChatProductFiles())

        let source = try await builder.workerSource(for: id)

        #expect(loader.openedWorkerIds == [id])
        #expect(resolver.resolvedNames == [archive.rawValue])
        #expect(source == ProductWorkerSource(contentId: archive, entryRelativePath: "chat.js"))
    }

    /// The core confines module loading to the folder it is given, so a published
    /// worker has to be handed its own archive, not the product's.
    @MainActor
    @Test
    func aPublishedWorkersScriptIsItsEntryInItsOwnArchive() async throws {
        let id = try ProductId("provider.dot")
        let archive = try ProductId("worker.provider.dot")
        let loader = StubProductContentLoader(product: Self.product(id, worker: Self.worker(archive)))
        let resolver = StubDotNsResolver()
        let builder = Self.makeBuilder(loader: loader, resolver: resolver, files: NoChatProductFiles())

        let script = try await builder.workerScript(for: id)

        #expect(resolver.resolvedNames == [archive.rawValue])
        #expect(script == ProductWorkerScript(folder: resolver.contentURL, entry: "chat.js"))
    }

    @MainActor
    @Test
    func aScriptInstalledByHandRunsFromItsOwnFolder() async throws {
        let id = try ProductId("provider.dot")
        let loader = StubProductContentLoader(product: Self.product(id, worker: nil))
        let files = InstalledScriptFiles()
        let builder = Self.makeBuilder(loader: loader, resolver: StubDotNsResolver(), files: files)

        let script = try await builder.workerScript(for: id)

        #expect(script == ProductWorkerScript(folder: files.folder, entry: files.entry))
    }
}

private extension TrUAPIWorkerBuilderTests {
    static func worker(_ archive: ProductId) -> ProductExecutable.Worker {
        ProductExecutable.Worker(identifier: archive, appVersion: .zero, entrypoint: "chat.js", modalities: [.chat])
    }

    static func product(_ id: ProductId, worker: ProductExecutable.Worker?) -> ResolvedProduct {
        ResolvedProduct(
            id: id,
            displayName: "Provider",
            description: nil,
            icon: nil,
            executables: ProductExecutables(app: nil, widget: nil, worker: worker),
            hasManifest: true
        )
    }

    @MainActor
    static func makeBuilder(
        loader: StubProductContentLoader,
        resolver: StubDotNsResolver,
        files: any ChatProductFileProviding
    ) -> TrUAPIWorkerBuilder {
        TrUAPIWorkerBuilder(
            contentLoader: loader,
            dotNsResolver: resolver,
            productFileProvider: files,
            contexts: ProductWorkerContexts(presentationFallback: { nil }),
            services: ProductExecutionServices(
                hostProvider: StubProductHostProvider(syncHostResult: nil, asyncHostResult: .success(nil)),
                gameReminders: nil,
                logger: Logger.shared,
                chainRegistry: MockChainRegistry(),
                notificationScheduler: MockNotificationScheduler(),
                ipfsFetcher: IpfsFetcher(ipfsBaseURL: .temporaryDirectory),
                themeManager: MockThemeManager()
            ),
            appConfig: NoAppConfig()
        )
    }
}

private struct NoAppConfig: AppConfigProviding {
    func getRemoteConfig() -> RemoteAppConfig? { nil }
}

private struct InstalledScriptFiles: ChatProductFileProviding {
    let folder = URL(fileURLWithPath: "/tmp/installed-script")
    let entry = "ChatExtension/index.js"

    func load(for _: ProductId, relativePath _: String) -> Data? { nil }
    func manualScriptEntryPath(productId _: ProductId) -> String? { entry }
    func manualScriptFolder(productId _: ProductId) -> URL? { folder }
}
